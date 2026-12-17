use std::{
    collections::HashMap,
    fs::{self, File},
    io::BufReader,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use directories::ProjectDirs;
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

pub const DEFAULT_WSS_PORT: u16 = 8765;
const PAIRING_CODE_TTL_SECS: u64 = 60;
const MAX_PAIRING_ATTEMPTS: u8 = 5;

fn default_wss_port() -> u16 {
    DEFAULT_WSS_PORT
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrustedClient {
    pub id: String,
    pub name: String,
    pub alias: Option<String>,
    pub os: Option<String>,
    pub token: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppConfig {
    pub device_name: String,
    pub server_id: String,
    pub discovery_interface: Option<String>,
    #[serde(default = "default_wss_port")]
    pub port: u16,
    #[serde(default)]
    pub skipped_version: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: hostname::get()
                .map(|h| h.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "LocalType Desktop".to_string()),
            server_id: uuid::Uuid::new_v4().to_string(),
            discovery_interface: None,
            port: DEFAULT_WSS_PORT,
            skipped_version: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingPairCode {
    pub code: String,
    pub expires_at: Instant,
    pub attempts: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairingVerifyError {
    Expired,
    Invalid,
    TooManyAttempts,
}

#[derive(Serialize, Clone, Debug)]
pub struct ServerRuntimeStatus {
    pub running: bool,
    pub port: u16,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct ServerState {
    pub trusted_clients: Arc<Mutex<HashMap<String, TrustedClient>>>,
    pub config: Arc<Mutex<AppConfig>>,
    pub pending_pair_codes: Arc<Mutex<HashMap<String, PendingPairCode>>>,
    pub active_sessions: Arc<Mutex<HashMap<String, (String, u64)>>>,
    pub active_connections: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<String>>>>,
    pub pending_pair_connections: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<String>>>>,
    pub runtime_status: Arc<Mutex<ServerRuntimeStatus>>,
    pub session_counter: Arc<AtomicU64>,
    devices_path: PathBuf,
    config_path: PathBuf,
}

impl ServerState {
    pub fn new() -> Self {
        let proj_dirs = ProjectDirs::from("com", "localtype", "desktop")
            .expect("Could not determine config directory");
        Self::from_dir(proj_dirs.config_dir().to_path_buf())
    }

    pub fn from_dir(config_dir: PathBuf) -> Self {
        fs::create_dir_all(&config_dir).ok();

        let devices_path = config_dir.join("trusted_devices.json");
        let config_path = config_dir.join("config.json");

        let trusted_clients =
            Self::load_trusted_clients(&devices_path).unwrap_or_else(|_| HashMap::new());

        let (config, should_persist_config) = match Self::load_config(&config_path) {
            Some(cfg) => (cfg, false),
            None => (AppConfig::default(), true),
        };
        let initial_port = config.port;

        let state = ServerState {
            trusted_clients: Arc::new(Mutex::new(trusted_clients)),
            config: Arc::new(Mutex::new(config)),
            pending_pair_codes: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_connections: Arc::new(Mutex::new(HashMap::new())),
            pending_pair_connections: Arc::new(Mutex::new(HashMap::new())),
            runtime_status: Arc::new(Mutex::new(ServerRuntimeStatus {
                running: false,
                port: initial_port,
                error: None,
            })),
            session_counter: Arc::new(AtomicU64::new(0)),
            devices_path,
            config_path,
        };

        if should_persist_config {
            let _ = state.save_config();
        }

        state
    }

    pub fn next_session_id(&self) -> u64 {
        self.session_counter.fetch_add(1, Ordering::SeqCst)
    }

    fn load_config(path: &PathBuf) -> Option<AppConfig> {
        let file = File::open(path).ok()?;
        let reader = BufReader::new(file);
        serde_json::from_reader(reader).ok()
    }

    pub fn save_config(&self) -> anyhow::Result<()> {
        let config = self.config.lock().unwrap();
        let file = File::create(&self.config_path)?;
        serde_json::to_writer_pretty(file, &*config)?;
        Ok(())
    }

    fn load_trusted_clients(path: &PathBuf) -> anyhow::Result<HashMap<String, TrustedClient>> {
        let file = File::open(path)?;
        let reader = BufReader::new(file);
        let clients: HashMap<String, TrustedClient> = serde_json::from_reader(reader)?;
        Ok(clients)
    }

    pub fn save_trusted_clients(&self) -> anyhow::Result<()> {
        let clients = self.trusted_clients.lock().unwrap();
        let file = File::create(&self.devices_path)?;
        serde_json::to_writer_pretty(file, &*clients)?;
        Ok(())
    }

    pub fn get_client_display_name(&self, device_id: &str) -> String {
        let clients = self.trusted_clients.lock().unwrap();
        clients
            .get(device_id)
            .map(|c| c.alias.clone().unwrap_or_else(|| c.name.clone()))
            .unwrap_or_else(|| device_id.to_string())
    }

    pub fn is_trusted(&self, client_id: &str, token: &str) -> bool {
        let clients = self.trusted_clients.lock().unwrap();
        clients
            .get(client_id)
            .map(|client| client.token == token)
            .unwrap_or(false)
    }

    pub fn generate_pairing_code(&self, client_id: &str) -> String {
        let mut rng = rand::thread_rng();
        let code: String = (0..6).map(|_| rng.gen_range(0..10).to_string()).collect();

        let now = Instant::now();
        let mut pending = self.pending_pair_codes.lock().unwrap();
        pending.retain(|_, item| item.expires_at > now);
        pending.insert(
            client_id.to_string(),
            PendingPairCode {
                code: code.clone(),
                expires_at: now + Duration::from_secs(PAIRING_CODE_TTL_SECS),
                attempts: 0,
            },
        );

        log::info!("==== 配对码: {} (设备: {}) ====", code, client_id);
        code
    }

    pub fn register_pending_pairing(&self, client_id: &str, tx: mpsc::UnboundedSender<String>) {
        let mut pending_conns = self.pending_pair_connections.lock().unwrap();
        pending_conns.insert(client_id.to_string(), tx);
    }

    pub fn unregister_pending_pairing(&self, client_id: &str) {
        let mut pending_conns = self.pending_pair_connections.lock().unwrap();
        pending_conns.remove(client_id);
    }

    pub fn cancel_pairing(&self, client_id: &str) {
        let mut pending = self.pending_pair_codes.lock().unwrap();
        pending.remove(client_id);
        drop(pending);

        let mut pending_conns = self.pending_pair_connections.lock().unwrap();
        if let Some(tx) = pending_conns.remove(client_id) {
            let _ = tx.send("pairing_cancelled".to_string());
        }
    }

    pub fn verify_pairing_code(
        &self,
        client_id: &str,
        code: &str,
        client_name: &str,
        os: Option<String>,
    ) -> Result<String, PairingVerifyError> {
        let mut pending = self.pending_pair_codes.lock().unwrap();

        let entry = match pending.get_mut(client_id) {
            Some(entry) => entry,
            None => return Err(PairingVerifyError::Expired),
        };

        if Instant::now() > entry.expires_at {
            pending.remove(client_id);
            return Err(PairingVerifyError::Expired);
        }

        if entry.code != code {
            entry.attempts += 1;
            if entry.attempts >= MAX_PAIRING_ATTEMPTS {
                pending.remove(client_id);
                return Err(PairingVerifyError::TooManyAttempts);
            }
            return Err(PairingVerifyError::Invalid);
        }

        let token: String = rand::thread_rng()
            .sample_iter(&rand::distributions::Alphanumeric)
            .take(32)
            .map(char::from)
            .collect();

        let mut clients = self.trusted_clients.lock().unwrap();
        let existing_alias = clients.get(client_id).and_then(|c| c.alias.clone());
        clients.insert(
            client_id.to_string(),
            TrustedClient {
                id: client_id.to_string(),
                name: client_name.to_string(),
                alias: existing_alias,
                os,
                token: token.clone(),
            },
        );

        drop(clients);
        let _ = self.save_trusted_clients();
        pending.remove(client_id);
        Ok(token)
    }

    /// 注册活跃会话并踢出该设备的旧连接
    pub fn register_active_session(
        &self,
        device_id: &str,
        ip: String,
        session_id: u64,
        tx: mpsc::UnboundedSender<String>,
    ) -> i32 {
        let active_count = {
            let mut active = self.active_sessions.lock().unwrap();
            active.insert(device_id.to_string(), (ip, session_id));
            active.len() as i32
        };

        let old_tx = {
            let mut connections = self.active_connections.lock().unwrap();
            connections.insert(device_id.to_string(), tx)
        };

        if let Some(old_tx) = old_tx {
            let _ = old_tx.send("kick".to_string());
        }

        active_count
    }

    /// 注销活跃会话并返回剩余连接数与任一在线设备名称
    pub fn unregister_active_session(
        &self,
        device_id: &str,
        session_id: u64,
    ) -> (i32, Option<String>) {
        let (active_count, remaining_id) = {
            let mut active = self.active_sessions.lock().unwrap();
            if let Some((_, sid)) = active.get(device_id) {
                if *sid == session_id {
                    active.remove(device_id);
                    self.active_connections.lock().unwrap().remove(device_id);
                }
            }
            (active.len() as i32, active.keys().next().cloned())
        };

        let remaining_name = remaining_id.map(|id| self.get_client_display_name(&id));
        (active_count, remaining_name)
    }

    pub fn get_device_list(&self) -> Vec<TrustedClient> {
        let clients = self.trusted_clients.lock().unwrap();
        clients.values().cloned().collect()
    }

    pub fn remove_device(&self, device_id: &str) {
        let mut clients = self.trusted_clients.lock().unwrap();
        clients.remove(device_id);
        drop(clients);
        let _ = self.save_trusted_clients();

        self.unpair_device(device_id);
    }

    pub fn unpair_device(&self, device_id: &str) {
        let mut connections = self.active_connections.lock().unwrap();
        if let Some(tx) = connections.remove(device_id) {
            let _ = tx.send("unpaired".to_string());
        }
    }

    /// 通知所有在线连接端口已变更并断开旧会话
    pub fn notify_port_changed(&self, new_port: u16) {
        let active_txs: Vec<_> = {
            let mut connections = self.active_connections.lock().unwrap();
            connections.drain().map(|(_, tx)| tx).collect()
        };
        let cmd = format!("port_changed:{}", new_port);
        for tx in active_txs {
            let _ = tx.send(cmd.clone());
        }

        let pending_txs: Vec<_> = {
            let mut pending = self.pending_pair_connections.lock().unwrap();
            pending.drain().map(|(_, tx)| tx).collect()
        };
        for tx in pending_txs {
            let _ = tx.send("kick".to_string());
        }
    }

    pub fn update_client_os(&self, device_id: &str, os: &str) {
        let mut clients = self.trusted_clients.lock().unwrap();
        if let Some(client) = clients.get_mut(device_id) {
            if client.os.as_deref() != Some(os) {
                client.os = Some(os.to_string());
                drop(clients);
                let _ = self.save_trusted_clients();
            }
        }
    }

    pub fn set_runtime_status(&self, running: bool, port: u16, error: Option<String>) -> ServerRuntimeStatus {
        let status = ServerRuntimeStatus { running, port, error };
        *self.runtime_status.lock().unwrap() = status.clone();
        status
    }

    pub fn get_runtime_status(&self) -> ServerRuntimeStatus {
        self.runtime_status.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "localtype_test_{}_{}",
            label,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn persists_server_id_on_first_startup() {
        let dir = temp_dir("server_id");
        let first = ServerState::from_dir(dir.clone());
        let first_id = first.config.lock().unwrap().server_id.clone();

        let second = ServerState::from_dir(dir.clone());
        let second_id = second.config.lock().unwrap().server_id.clone();

        assert_eq!(first_id, second_id);
        assert_eq!(second.config.lock().unwrap().port, DEFAULT_WSS_PORT);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pairing_code_locks_after_max_failed_attempts() {
        let dir = temp_dir("pairing_lock");
        let state = ServerState::from_dir(dir.clone());
        let code = state.generate_pairing_code("dev-1");
        let wrong = if code == "000000" { "111111" } else { "000000" };

        for _ in 0..(MAX_PAIRING_ATTEMPTS - 1) {
            assert_eq!(
                state.verify_pairing_code("dev-1", wrong, "Phone", None),
                Err(PairingVerifyError::Invalid)
            );
        }

        assert_eq!(
            state.verify_pairing_code("dev-1", wrong, "Phone", None),
            Err(PairingVerifyError::TooManyAttempts)
        );
        assert_eq!(
            state.verify_pairing_code("dev-1", &code, "Phone", None),
            Err(PairingVerifyError::Expired)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cancel_pairing_invalidates_code() {
        let dir = temp_dir("pairing_cancel");
        let state = ServerState::from_dir(dir.clone());
        let code = state.generate_pairing_code("dev-1");
        state.cancel_pairing("dev-1");
        assert_eq!(
            state.verify_pairing_code("dev-1", &code, "Phone", None),
            Err(PairingVerifyError::Expired)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn register_session_protects_new_connection_from_old_cleanup() {
        let dir = temp_dir("session_race");
        let state = ServerState::from_dir(dir.clone());
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, _rx2) = mpsc::unbounded_channel();

        let s1 = state.next_session_id();
        assert_eq!(state.register_active_session("dev-1", "1.1.1.1".into(), s1, tx1), 1);

        let s2 = state.next_session_id();
        assert_eq!(state.register_active_session("dev-1", "1.1.1.2".into(), s2, tx2), 1);
        assert_eq!(rx1.try_recv().ok().as_deref(), Some("kick"));

        // Old session cleanup must not remove the new session or its sender.
        let (count, _) = state.unregister_active_session("dev-1", s1);
        assert_eq!(count, 1);
        assert!(state.active_connections.lock().unwrap().contains_key("dev-1"));

        let (count_after, _) = state.unregister_active_session("dev-1", s2);
        assert_eq!(count_after, 0);
        assert!(!state.active_connections.lock().unwrap().contains_key("dev-1"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn notifies_clients_on_port_change_and_cancel_pairing() {
        let dir = temp_dir("port_and_cancel");
        let state = ServerState::from_dir(dir.clone());
        let (active_tx, mut active_rx) = mpsc::unbounded_channel();
        let (pending_tx, mut pending_rx) = mpsc::unbounded_channel();

        let s1 = state.next_session_id();
        state.register_active_session("dev-1", "1.1.1.1".into(), s1, active_tx);
        state.generate_pairing_code("dev-2");
        state.register_pending_pairing("dev-2", pending_tx);

        state.cancel_pairing("dev-2");
        assert_eq!(pending_rx.try_recv().ok().as_deref(), Some("pairing_cancelled"));

        state.notify_port_changed(9000);
        assert_eq!(active_rx.try_recv().ok().as_deref(), Some("port_changed:9000"));
        assert!(state.active_connections.lock().unwrap().is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
