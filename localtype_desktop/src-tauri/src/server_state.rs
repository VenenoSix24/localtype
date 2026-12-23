use std::{
    collections::HashMap,
    fs::{self, File},
    io::BufReader,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use directories::ProjectDirs;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TrustedClient {
    pub id: String,
    pub name: String,
    pub alias: Option<String>,
    pub os: Option<String>,
    pub token: String,
}

fn default_voice_hotkey() -> String {
    "Ctrl+Win+Alt".to_string()
}

fn default_voice_mode() -> String {
    "inject".to_string()
}

/// 发往某个已连接设备的出站消息（JSON 文本或二进制帧）
#[derive(Clone, Debug)]
pub enum Outbound {
    Text(String),
    Binary(Vec<u8>),
}

pub type ConnSender = mpsc::UnboundedSender<Outbound>;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppConfig {
    pub device_name: String,
    pub server_id: String,
    pub discovery_interface: Option<String>,
    #[serde(default)]
    pub skipped_version: Option<String>,
    /// 语音输入热键，如 "Ctrl+Win+Alt"
    #[serde(default = "default_voice_hotkey")]
    pub voice_hotkey: String,
    /// 语音输出模式：inject（转为文字注入）| virtual_mic | both
    #[serde(default = "default_voice_mode")]
    pub voice_mode: String,
    /// 虚拟麦克风输出设备名（包含匹配，默认 CABLE Input）
    #[serde(default)]
    pub audio_output_device: Option<String>,
    /// ASR 模型目录（为空则使用默认目录）
    #[serde(default)]
    pub asr_model_dir: Option<String>,
    /// 文件接收目录（为空则使用默认 Downloads/LocalType）
    #[serde(default)]
    pub files_receive_dir: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: hostname::get()
                .map(|h| h.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "LocalType Desktop".to_string()),
            server_id: uuid::Uuid::new_v4().to_string(),
            discovery_interface: None,
            skipped_version: None,
            voice_hotkey: default_voice_hotkey(),
            voice_mode: default_voice_mode(),
            audio_output_device: None,
            asr_model_dir: None,
            files_receive_dir: None,
        }
    }
}

#[derive(Clone)]
pub struct ServerState {
    pub trusted_clients: Arc<Mutex<HashMap<String, TrustedClient>>>,
    pub config: Arc<Mutex<AppConfig>>,
    pub pending_pair_codes: Arc<Mutex<HashMap<String, (String, Instant)>>>,
    pub active_sessions: Arc<Mutex<HashMap<String, (String, u64)>>>, // device_id -> (IP, session_id)
    pub active_connections: Arc<Mutex<HashMap<String, ConnSender>>>, // device_id -> sender
    /// 最近一次认证成功的设备（语音指令默认发送目标）
    pub last_device: Arc<Mutex<Option<String>>>,
    pub session_counter: Arc<AtomicU64>,
    devices_path: PathBuf,
    config_path: PathBuf,
}

impl ServerState {
    pub fn new() -> Self {
        let proj_dirs = ProjectDirs::from("com", "localtype", "desktop")
            .expect("Could not determine config directory");
        let config_dir = proj_dirs.config_dir();
        fs::create_dir_all(config_dir).ok();
        
        let devices_path = config_dir.join("trusted_devices.json");
        let config_path = config_dir.join("config.json");

        let trusted_clients = Self::load_trusted_clients(&devices_path)
            .unwrap_or_else(|_| HashMap::new());
            
        let config = Self::load_config(&config_path)
            .unwrap_or_default();

        ServerState {
            trusted_clients: Arc::new(Mutex::new(trusted_clients)),
            config: Arc::new(Mutex::new(config)),
            pending_pair_codes: Arc::new(Mutex::new(HashMap::new())),
            active_sessions: Arc::new(Mutex::new(HashMap::new())),
            active_connections: Arc::new(Mutex::new(HashMap::new())),
            last_device: Arc::new(Mutex::new(None)),
            session_counter: Arc::new(AtomicU64::new(0)),
            devices_path,
            config_path,
        }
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
            .map(|c| c.alias.clone().unwrap_or(c.name.clone()))
            .unwrap_or_else(|| device_id.to_string())
    }

    pub fn is_trusted(&self, client_id: &str, token: &str) -> bool {
        let clients = self.trusted_clients.lock().unwrap();
        if let Some(client) = clients.get(client_id) {
            return client.token == token;
        }
        false
    }

    pub fn generate_pairing_code(&self, client_id: &str) -> String {
        let mut rng = rand::thread_rng();
        let code: String = (0..6).map(|_| rng.gen_range(0..10).to_string()).collect();

        let mut pending = self.pending_pair_codes.lock().unwrap();
        pending.insert(
            client_id.to_string(),
            (code.clone(), Instant::now() + Duration::from_secs(60)),
        );

        log::info!("==== 配对码: {} (设备: {}) ====", code, client_id);
        code
    }

    pub fn verify_pairing_code(
        &self,
        client_id: &str,
        code: &str,
        client_name: &str,
        os: Option<String>,
    ) -> Option<String> {
        let mut pending = self.pending_pair_codes.lock().unwrap();

        if let Some((stored_code, expiry)) = pending.get(client_id) {
            if Instant::now() > *expiry {
                pending.remove(client_id);
                return None;
            }
            if stored_code == code {
                let token: String = rand::thread_rng()
                    .sample_iter(&rand::distributions::Alphanumeric)
                    .take(32)
                    .map(char::from)
                    .collect();

                let mut clients = self.trusted_clients.lock().unwrap();
                clients.insert(
                    client_id.to_string(),
                    TrustedClient {
                        id: client_id.to_string(),
                        name: client_name.to_string(),
                        alias: None,
                        os,
                        token: token.clone(),
                    },
                );

                drop(clients);
                let _ = self.save_trusted_clients();
                pending.remove(client_id);
                return Some(token);
            }
        }
        None
    }

    /// 获取已信任设备列表（用于前端展示）
    pub fn get_device_list(&self) -> Vec<TrustedClient> {
        let clients = self.trusted_clients.lock().unwrap();
        clients.values().cloned().collect()
    }

    /// 移除已信任设备
    pub fn remove_device(&self, device_id: &str) {
        let mut clients = self.trusted_clients.lock().unwrap();
        clients.remove(device_id);
        drop(clients);
        let _ = self.save_trusted_clients();
        
        // 同时也尝试断开活跃连接并正式通知解除配对
        self.unpair_device(device_id);
    }

    /// 断开特定设备的连接并发送解除配对通知
    pub fn unpair_device(&self, device_id: &str) {
        let mut connections = self.active_connections.lock().unwrap();
        if let Some(tx) = connections.remove(device_id) {
            let _ = tx.send(Outbound::Text("unpaired".to_string()));
        }
    }

    /// 仅断开旧连接（重连场景）
    pub fn kick_device(&self, device_id: &str) {
        let mut connections = self.active_connections.lock().unwrap();
        if let Some(tx) = connections.remove(device_id) {
            let _ = tx.send(Outbound::Text("kick".to_string()));
        }
    }

    /// 更新设备操作系统信息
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
}
