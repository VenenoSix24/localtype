#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    net::{IpAddr, SocketAddr},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};
use tauri_plugin_autostart::MacosLauncher;
use tokio::{
    net::{TcpListener, UdpSocket},
    sync::{mpsc, oneshot},
};
use tokio_tungstenite::tungstenite::Message;

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use tokio_rustls::{
    rustls::{Certificate, PrivateKey, ServerConfig},
    TlsAcceptor,
};

mod server_state;
use server_state::{PairingVerifyError, ServerState};

const UDP_PORT: u16 = 45678;
const CLIENT_IDLE_TIMEOUT: Duration = Duration::from_secs(75);

#[derive(Clone, Serialize)]
struct StatusPayload {
    text: String,
}

#[derive(Clone, Serialize)]
struct ConnectionPayload {
    count: i32,
}

#[derive(Clone, Serialize)]
struct PairingPayload {
    code: String,
    device_name: String,
    device_id: String,
}

#[derive(Clone, Serialize)]
struct DevicePayload {
    id: String,
    name: String,
    alias: Option<String>,
    os: Option<String>,
    current_ip: Option<String>,
}

#[derive(Clone, Serialize)]
struct NetworkInterfacePayload {
    name: String,
    ip: String,
}

struct PortRestartRequest {
    port: u16,
    reply: oneshot::Sender<Result<(), String>>,
}

struct PortController {
    tx: mpsc::UnboundedSender<PortRestartRequest>,
}

struct InjectionJob {
    text: String,
    method: String,
    reply: oneshot::Sender<Result<(), String>>,
}

#[derive(Clone)]
struct InjectionWorker {
    tx: mpsc::UnboundedSender<InjectionJob>,
}

impl InjectionWorker {
    /// 启动单线程串行文本注入工作器
    fn spawn() -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<InjectionJob>();
        std::thread::spawn(move || {
            while let Some(job) = rx.blocking_recv() {
                let result = if job.method == "clipboard" {
                    execute_clipboard_injection(&job.text)
                } else {
                    execute_unicode_injection(&job.text)
                };
                let _ = job.reply.send(result);
            }
        });
        Self { tx }
    }

    async fn inject(&self, text: String, method: String) -> Result<(), String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(InjectionJob {
                text,
                method,
                reply: reply_tx,
            })
            .map_err(|_| "注入服务不可用".to_string())?;
        reply_rx
            .await
            .map_err(|_| "注入任务中断".to_string())?
    }
}

fn list_network_interfaces() -> Vec<(String, IpAddr)> {
    let mut interfaces: Vec<(String, IpAddr)> = local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, ip)| matches!(ip, IpAddr::V4(v4) if !v4.is_loopback()))
        .collect();
    interfaces.sort_by(|a, b| a.0.cmp(&b.0));
    interfaces
}

fn resolve_discovery_ip(config: &server_state::AppConfig) -> IpAddr {
    if let Some(interface_name) = config.discovery_interface.as_deref() {
        if let Some((_, ip)) = list_network_interfaces()
            .into_iter()
            .find(|(name, _)| name == interface_name)
        {
            return ip;
        }
    }

    local_ip_address::local_ip().unwrap_or("127.0.0.1".parse().unwrap())
}

fn validate_device_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("设备名称不能为空".to_string());
    }
    if trimmed.contains('|') {
        return Err("设备名称不能包含 | 字符".to_string());
    }
    Ok(trimmed.to_string())
}

fn format_bind_error(port: u16, err: &std::io::Error) -> String {
    if matches!(
        err.kind(),
        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
    ) {
        format!("端口 {} 已被占用或不可用，请在设置中更换端口或关闭占用程序", port)
    } else {
        format!("端口 {} 启动失败: {}", port, err)
    }
}

#[cfg(windows)]
async fn bind_wss_listener(port: u16) -> std::io::Result<TcpListener> {
    use std::os::windows::io::AsRawSocket;

    const SOL_SOCKET: i32 = 0xffff;
    const SO_EXCLUSIVEADDRUSE: i32 = !0x0004_i32;

    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(
            s: usize,
            level: i32,
            optname: i32,
            optval: *const u8,
            optlen: i32,
        ) -> i32;
    }

    let socket = tokio::net::TcpSocket::new_v4()?;
    let exclusive: i32 = 1;
    let res = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&exclusive as *const i32).cast::<u8>(),
            std::mem::size_of::<i32>() as i32,
        )
    };
    if res != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let addr: SocketAddr = format!("0.0.0.0:{}", port).parse().unwrap();
    socket.bind(addr)?;
    socket.listen(1024)
}

#[cfg(not(windows))]
async fn bind_wss_listener(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(format!("0.0.0.0:{}", port)).await
}

// ====== Tauri Commands ======

/// 获取服务器运行信息
#[tauri::command]
fn get_server_info(state: tauri::State<'_, ServerState>) -> serde_json::Value {
    let config = state.config.lock().unwrap();
    let ip = resolve_discovery_ip(&config).to_string();
    let runtime = state.get_runtime_status();
    serde_json::json!({
        "ip": ip,
        "port": runtime.port,
        "device_name": config.device_name,
        "server_id": config.server_id,
        "discovery_interface": config.discovery_interface,
        "running": runtime.running,
        "error": runtime.error,
    })
}

/// 获取应用配置
#[tauri::command]
fn get_app_config(state: tauri::State<'_, ServerState>) -> server_state::AppConfig {
    state.config.lock().unwrap().clone()
}

/// 更新设备名称
#[tauri::command]
fn update_device_name(name: String, state: tauri::State<'_, ServerState>) -> Result<String, String> {
    let valid_name = validate_device_name(&name)?;
    let mut config = state.config.lock().unwrap();
    config.device_name = valid_name.clone();
    drop(config);
    state.save_config().map_err(|e| e.to_string())?;
    Ok(valid_name)
}

/// 更新通信端口并热重启监听
#[tauri::command]
async fn update_server_port(
    port: u16,
    state: tauri::State<'_, ServerState>,
    controller: tauri::State<'_, PortController>,
) -> Result<u16, String> {
    if port < 1024 {
        return Err("端口号需在 1024 到 65535 之间".to_string());
    }

    let (reply_tx, reply_rx) = oneshot::channel();
    controller
        .tx
        .send(PortRestartRequest {
            port,
            reply: reply_tx,
        })
        .map_err(|_| "网络服务未就绪".to_string())?;

    reply_rx
        .await
        .map_err(|_| "端口切换超时".to_string())??;

    {
        let mut config = state.config.lock().unwrap();
        config.port = port;
    }
    state.save_config().map_err(|e| e.to_string())?;
    Ok(port)
}

/// 取消待确认配对码
#[tauri::command]
fn cancel_pairing(device_id: String, state: tauri::State<'_, ServerState>) -> bool {
    state.cancel_pairing(&device_id);
    true
}

/// 获取可用网卡列表
#[tauri::command]
fn get_network_interfaces(state: tauri::State<'_, ServerState>) -> serde_json::Value {
    let interfaces: Vec<NetworkInterfacePayload> = list_network_interfaces()
        .into_iter()
        .map(|(name, ip)| NetworkInterfacePayload {
            name,
            ip: ip.to_string(),
        })
        .collect();

    let selected = state.config.lock().unwrap().discovery_interface.clone();
    serde_json::json!({
        "interfaces": interfaces,
        "selected": selected
    })
}

/// 更新发现响应网卡
#[tauri::command]
fn update_discovery_interface(
    interface_name: Option<String>,
    state: tauri::State<'_, ServerState>,
) -> bool {
    let normalized = interface_name.and_then(|name| {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    });

    let mut config = state.config.lock().unwrap();
    config.discovery_interface = normalized;
    drop(config);
    let _ = state.save_config();
    true
}

/// 获取已信任设备列表
#[tauri::command]
fn get_devices(state: tauri::State<'_, ServerState>) -> Vec<DevicePayload> {
    let active = state.active_sessions.lock().unwrap();
    state
        .get_device_list()
        .into_iter()
        .map(|c| DevicePayload {
            current_ip: active.get(&c.id).map(|(ip, _)| ip.clone()),
            id: c.id,
            name: c.name,
            alias: c.alias,
            os: c.os,
        })
        .collect()
}

/// 更新设备备注名
#[tauri::command]
fn update_device_alias(
    device_id: String,
    alias: String,
    state: tauri::State<'_, ServerState>,
) -> bool {
    let mut clients = state.trusted_clients.lock().unwrap();
    if let Some(client) = clients.get_mut(&device_id) {
        let trimmed = alias.trim();
        client.alias = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        drop(clients);
        let _ = state.save_trusted_clients();
        return true;
    }
    false
}

/// 移除已信任设备
#[tauri::command]
fn remove_device(device_id: String, state: tauri::State<'_, ServerState>) -> bool {
    info!("移除设备: {}", device_id);
    state.remove_device(&device_id);
    true
}

/// 切换注入暂停状态
#[tauri::command]
fn toggle_pause(paused: tauri::State<'_, Arc<AtomicBool>>) -> bool {
    let current = paused.load(Ordering::Relaxed);
    let new_state = !current;
    paused.store(new_state, Ordering::Relaxed);
    info!("注入 {}", if new_state { "已暂停" } else { "已恢复" });
    new_state
}

/// 获取当前版本号
#[tauri::command]
fn get_current_version(app: tauri::AppHandle) -> String {
    app.config()
        .version
        .clone()
        .unwrap_or_else(|| "unknown".to_string())
}

fn compare_versions(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> Vec<i32> {
        s.split('-')
            .next()
            .unwrap_or(s)
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    let a_parts = parse(a);
    let b_parts = parse(b);
    for i in 0..3 {
        let av = a_parts.get(i).copied().unwrap_or(0);
        let bv = b_parts.get(i).copied().unwrap_or(0);
        if av != bv {
            return av - bv;
        }
    }
    0
}

/// 检查更新
#[tauri::command]
async fn check_for_updates(
    app: tauri::AppHandle,
    state: tauri::State<'_, ServerState>,
) -> Result<serde_json::Value, String> {
    let current_version = app
        .config()
        .version
        .clone()
        .unwrap_or_else(|| "0.0.0".to_string());

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get("https://api.github.com/repos/VenenoSix24/localtype/releases/latest")
        .header("Accept", "application/vnd.github.v3+json")
        .header("User-Agent", "LocalType")
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API 返回状态码: {}", resp.status()));
    }

    let data: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let tag_name = data["tag_name"].as_str().unwrap_or("");
    let latest_version = tag_name.trim_start_matches('v');
    let release_notes = data["body"].as_str().unwrap_or("").to_string();
    let html_url = data["html_url"].as_str().unwrap_or("").to_string();

    let mut download_url = find_download_url(&data["assets"]);
    if download_url.is_empty() {
        download_url = html_url;
    }

    if compare_versions(latest_version, &current_version) <= 0 {
        return Ok(serde_json::json!({
            "available": false,
            "current_version": current_version,
        }));
    }

    let skipped = {
        let config = state.config.lock().unwrap();
        config.skipped_version.as_deref() == Some(latest_version)
    };

    Ok(serde_json::json!({
        "available": true,
        "current_version": current_version,
        "latest_version": latest_version,
        "release_notes": release_notes,
        "download_url": download_url,
        "skipped": skipped,
    }))
}

/// 打开下载页面
#[tauri::command]
async fn open_download_page(url: String, app: tauri::AppHandle) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("无效的下载链接".to_string());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

fn find_download_url(assets: &serde_json::Value) -> String {
    find_download_url_for(assets, std::env::consts::OS, std::env::consts::ARCH)
}

fn find_download_url_for(assets: &serde_json::Value, os: &str, arch: &str) -> String {
    let assets = match assets.as_array() {
        Some(a) => a,
        None => return String::new(),
    };

    let mut fallback = String::new();

    for asset in assets {
        let name = asset["name"].as_str().unwrap_or("");
        let lower = name.to_lowercase();
        let url = asset["browser_download_url"].as_str().unwrap_or("");
        if url.is_empty() {
            continue;
        }

        let valid_ext = lower.ends_with(".dmg")
            || lower.ends_with(".msi")
            || lower.ends_with(".exe")
            || lower.ends_with(".appimage")
            || lower.ends_with(".deb");
        if !valid_ext {
            continue;
        }

        match os {
            "macos" => {
                if !lower.contains("darwin") && !lower.contains("macos") {
                    continue;
                }
                if arch == "aarch64" && (lower.contains("aarch64") || lower.contains("arm64")) {
                    return url.to_string();
                }
                if arch == "x86_64" && (lower.contains("x64") || lower.contains("x86_64")) {
                    return url.to_string();
                }
            }
            "windows" => {
                if !lower.contains("windows") {
                    continue;
                }
                let is_32bit = lower.contains("i686") || lower.contains("x86-") || lower.contains("-x86");
                let is_64bit = lower.contains("x64") || lower.contains("x86_64");
                if arch == "x86_64" {
                    if is_64bit {
                        return url.to_string();
                    }
                    if !is_32bit && fallback.is_empty() {
                        fallback = url.to_string();
                    }
                } else if arch == "x86" {
                    if is_32bit {
                        return url.to_string();
                    }
                } else if fallback.is_empty() {
                    fallback = url.to_string();
                }
            }
            "linux" => {
                if lower.contains("linux") {
                    return url.to_string();
                }
            }
            _ => {}
        }
    }

    fallback
}

/// 跳过指定版本
#[tauri::command]
fn skip_version(version: String, state: tauri::State<'_, ServerState>) -> bool {
    let mut config = state.config.lock().unwrap();
    config.skipped_version = Some(version);
    drop(config);
    let _ = state.save_config();
    true
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

// ====== 应用入口 ======

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));

    let server_state = ServerState::new();
    let is_paused = Arc::new(AtomicBool::new(false));
    let injection_worker = InjectionWorker::spawn();
    let (restart_tx, mut restart_rx) = mpsc::unbounded_channel::<PortRestartRequest>();
    let port_controller = PortController { tx: restart_tx };

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ));

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }));
    }

    builder
        .manage(server_state.clone())
        .manage(is_paused.clone())
        .manage(port_controller)
        .invoke_handler(tauri::generate_handler![
            get_server_info,
            get_devices,
            remove_device,
            toggle_pause,
            get_app_config,
            update_device_name,
            update_server_port,
            cancel_pairing,
            update_device_alias,
            get_network_interfaces,
            update_discovery_interface,
            get_current_version,
            check_for_updates,
            open_download_page,
            skip_version,
        ])
        .setup(move |app| {
            let app_handle = app.handle().clone();
            let state = server_state.clone();
            let paused = is_paused.clone();
            let worker = injection_worker.clone();

            let quit_i = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let show_i = MenuItem::with_id(app, "show", "显示主界面", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            #[cfg(target_os = "macos")]
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;

            #[cfg(not(target_os = "macos"))]
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray_all.png"))?;

            let _tray = TrayIconBuilder::new()
                .icon(tray_icon)
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => app.exit(0),
                    "show" => show_main_window(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                if std::env::args().any(|arg| arg == "--minimized") {
                    let _ = window.hide();
                }

                let window_clone = window.clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = window_clone.hide();
                    }
                });
            }

            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().unwrap();
                rt.block_on(async {
                    let tls_acceptor = match get_tls_acceptor() {
                        Ok(a) => a,
                        Err(e) => {
                            error!("TLS 配置错误: {}", e);
                            let port = state.config.lock().unwrap().port;
                            let status = state.set_runtime_status(false, port, Some(format!("TLS 初始化失败: {}", e)));
                            let _ = app_handle.emit("server-state-changed", status);
                            return;
                        }
                    };

                    let discovery_state = state.clone();
                    tokio::spawn(async move {
                        if let Err(e) = run_discovery_service(discovery_state).await {
                            error!("UDP 发现服务错误: {}", e);
                        }
                    });

                    let mut current_port = state.config.lock().unwrap().port;
                    let mut listener = match bind_wss_listener(current_port).await {
                        Ok(l) => {
                            info!("WSS 监听: 0.0.0.0:{}", current_port);
                            let status = state.set_runtime_status(true, current_port, None);
                            let _ = app_handle.emit("server-state-changed", status);
                            let _ = app_handle.emit(
                                "status-changed",
                                StatusPayload {
                                    text: "就绪".to_string(),
                                },
                            );
                            Some(l)
                        }
                        Err(e) => {
                            let msg = format_bind_error(current_port, &e);
                            error!("{}", msg);
                            let status = state.set_runtime_status(false, current_port, Some(msg.clone()));
                            let _ = app_handle.emit("server-state-changed", status);
                            let _ = app_handle.emit("status-changed", StatusPayload { text: msg });
                            None
                        }
                    };

                    loop {
                        tokio::select! {
                            accept_res = async {
                                match listener.as_ref() {
                                    Some(l) => l.accept().await,
                                    None => std::future::pending().await,
                                }
                            } => {
                                match accept_res {
                                    Ok((stream, addr)) => {
                                        let state = state.clone();
                                        let app_handle = app_handle.clone();
                                        let paused = paused.clone();
                                        let acceptor = tls_acceptor.clone();
                                        let worker = worker.clone();

                                        tokio::spawn(async move {
                                            match acceptor.accept(stream).await {
                                                Ok(tls_stream) => {
                                                    accept_connection(
                                                        tls_stream,
                                                        addr,
                                                        state,
                                                        app_handle,
                                                        paused,
                                                        worker,
                                                    )
                                                    .await;
                                                }
                                                Err(e) => error!("TLS 握手错误 {}: {}", addr, e),
                                            }
                                        });
                                    }
                                    Err(e) => error!("TCP 接收连接错误: {}", e),
                                }
                            }
                            Some(req) = restart_rx.recv() => {
                                if listener.is_some() && current_port == req.port {
                                    let _ = req.reply.send(Ok(()));
                                    continue;
                                }

                                match bind_wss_listener(req.port).await {
                                    Ok(new_listener) => {
                                        listener = Some(new_listener);
                                        current_port = req.port;
                                        info!("WSS 监听切换至: 0.0.0.0:{}", current_port);
                                        let status = state.set_runtime_status(true, current_port, None);
                                        state.notify_port_changed(current_port);
                                        let _ = app_handle.emit("server-state-changed", status);
                                        let _ = app_handle.emit("status-changed", StatusPayload {
                                            text: format!("服务已切换至端口 {}", current_port),
                                        });
                                        let _ = req.reply.send(Ok(()));
                                    }
                                    Err(e) => {
                                        let msg = format_bind_error(req.port, &e);
                                        error!("{}", msg);
                                        if listener.is_none() {
                                            let status = state.set_runtime_status(false, req.port, Some(msg.clone()));
                                            let _ = app_handle.emit("server-state-changed", status);
                                        }
                                        let _ = req.reply.send(Err(msg));
                                    }
                                }
                            }
                        }
                    }
                });
            });

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("LocalType 启动失败");
}

// ====== 网络服务 ======

async fn run_discovery_service(state: ServerState) -> std::io::Result<()> {
    let socket = UdpSocket::bind(format!("0.0.0.0:{}", UDP_PORT)).await?;
    socket.set_broadcast(true)?;
    info!("UDP 发现服务监听: {}", UDP_PORT);

    let mut buf = [0u8; 1024];

    loop {
        let (len, addr) = socket.recv_from(&mut buf).await?;
        let msg = String::from_utf8_lossy(&buf[..len]);
        debug!("收到 UDP 广播 from {}: {}", addr, msg);

        if msg.trim() == "localtype_discovery" {
            let (local_ip, device_name, server_id, interface_name, port) = {
                let config = state.config.lock().unwrap();
                let runtime_port = state.get_runtime_status().port;
                (
                    resolve_discovery_ip(&config),
                    config.device_name.clone(),
                    config.server_id.clone(),
                    config.discovery_interface.clone(),
                    runtime_port,
                )
            };
            let os_name = std::env::consts::OS;

            let response = format!(
                "localtype_server:{}|{}|{}|{}|{}",
                local_ip, device_name, os_name, server_id, port
            );
            socket.send_to(response.as_bytes(), addr).await?;
            info!(
                "已响应发现请求 from {}: {} (IP: {}, 端口: {}, 网卡: {}, OS: {}, ID: {})",
                addr,
                device_name,
                local_ip,
                port,
                interface_name.unwrap_or_else(|| "auto".to_string()),
                os_name,
                server_id
            );
        }
    }
}

// ====== WebSocket 连接处理 ======

async fn accept_connection<S>(
    stream: S,
    addr: SocketAddr,
    state: ServerState,
    app_handle: AppHandle,
    is_paused: Arc<AtomicBool>,
    injection_worker: InjectionWorker,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    info!("新连接: {}", addr);
    let _ = app_handle.emit(
        "status-changed",
        StatusPayload {
            text: format!("连接中: {}", addr.ip()),
        },
    );

    let ws_stream = match tokio_tungstenite::accept_async(stream).await {
        Ok(ws) => ws,
        Err(e) => {
            error!("WebSocket 握手失败: {}", e);
            let _ = app_handle.emit(
                "status-changed",
                StatusPayload {
                    text: "握手失败".to_string(),
                },
            );
            return;
        }
    };

    info!("WebSocket 已建立: {}", addr);
    let (mut ws_write, mut ws_read) = ws_stream.split();
    let mut authenticated_device_id: Option<String> = None;
    let mut pending_pairing_device_id: Option<String> = None;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let session_id = state.next_session_id();

    loop {
        tokio::select! {
            read_res = tokio::time::timeout(CLIENT_IDLE_TIMEOUT, ws_read.next()) => {
                let msg = match read_res {
                    Ok(Some(Ok(m))) => m,
                    Ok(_) => break,
                    Err(_) => {
                        warn!("连接超时，断开会话: {}", addr);
                        break;
                    }
                };

                match msg {
                    Message::Text(text) => {
                        debug!("收到: {}", text);

                        match serde_json::from_str::<ClientMessage>(&text) {
                            Ok(client_msg) => match client_msg {
                                ClientMessage::Ping => {
                                    let pong = serde_json::to_string(&ServerResponse::Pong).unwrap();
                                    if let Err(e) = ws_write.send(Message::Text(pong)).await {
                                        error!("发送 Pong 失败: {}", e);
                                        break;
                                    }
                                }
                                ClientMessage::RequestPairing {
                                    device_name,
                                    device_id,
                                    os: _,
                                } => {
                                    info!("配对请求: {} ({})", device_name, device_id);

                                    let code = state.generate_pairing_code(&device_id);
                                    pending_pairing_device_id = Some(device_id.clone());
                                    state.register_pending_pairing(&device_id, tx.clone());
                                    show_main_window(&app_handle);

                                    let _ = app_handle.emit(
                                        "status-changed",
                                        StatusPayload {
                                            text: format!("配对中: {}", device_name),
                                        },
                                    );

                                    let _ = app_handle.emit(
                                        "pairing-requested",
                                        PairingPayload {
                                            code,
                                            device_name,
                                            device_id,
                                        },
                                    );

                                    let response = serde_json::to_string(
                                        &ServerResponse::PairingCodeRequired,
                                    )
                                    .unwrap();
                                    let _ = ws_write.send(Message::Text(response)).await;
                                }
                                ClientMessage::VerifyPairing {
                                    device_id,
                                    code,
                                    device_name,
                                    os,
                                } => match state.verify_pairing_code(&device_id, &code, &device_name, os.clone()) {
                                    Ok(token) => {
                                        info!("配对成功: {}", device_name);
                                        state.unregister_pending_pairing(&device_id);
                                        pending_pairing_device_id = None;
                                        authenticated_device_id = Some(device_id.clone());

                                        if let Some(os_val) = os {
                                            state.update_client_os(&device_id, &os_val);
                                        }

                                        let active_count = state.register_active_session(
                                            &device_id,
                                            addr.ip().to_string(),
                                            session_id,
                                            tx.clone(),
                                        );

                                        let display_name = state.get_client_display_name(&device_id);
                                        if let Some(window) = app_handle.get_webview_window("main") {
                                            let _ = window.set_title(&format!("LocalType - {}", display_name));
                                        }

                                        let _ = app_handle.emit(
                                            "status-changed",
                                            StatusPayload {
                                                text: format!("已连接: {}", display_name),
                                            },
                                        );
                                        let _ = app_handle.emit(
                                            "connection-changed",
                                            ConnectionPayload { count: active_count },
                                        );
                                        let _ = app_handle.emit("devices-changed", ());
                                        let _ = app_handle.emit("pairing-success", ());

                                        let (server_name, server_id) = {
                                            let cfg = state.config.lock().unwrap();
                                            (cfg.device_name.clone(), cfg.server_id.clone())
                                        };
                                        let response = serde_json::to_string(&ServerResponse::PairingSuccess {
                                            token,
                                            os: std::env::consts::OS.to_string(),
                                            name: server_name,
                                            server_id,
                                        })
                                        .unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                    }
                                    Err(err) => {
                                        let err_msg = match err {
                                            PairingVerifyError::Expired => "验证码已过期，请重新配对",
                                            PairingVerifyError::Invalid => "验证码无效",
                                            PairingVerifyError::TooManyAttempts => "错误次数过多，请重新配对",
                                        };
                                        info!("配对失败 ({}): {}", device_name, err_msg);
                                        let response = serde_json::to_string(&ServerResponse::Error {
                                            message: err_msg.into(),
                                        })
                                        .unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                    }
                                },
                                ClientMessage::Auth {
                                    device_id,
                                    token,
                                    os,
                                } => {
                                    if state.is_trusted(&device_id, &token) {
                                        info!("认证成功: {}", device_id);
                                        authenticated_device_id = Some(device_id.clone());

                                        if let Some(os_val) = os {
                                            state.update_client_os(&device_id, &os_val);
                                        }

                                        let active_count = state.register_active_session(
                                            &device_id,
                                            addr.ip().to_string(),
                                            session_id,
                                            tx.clone(),
                                        );
                                        let display_name = state.get_client_display_name(&device_id);
                                        if let Some(window) = app_handle.get_webview_window("main") {
                                            let _ = window.set_title(&format!("LocalType - {}", display_name));
                                        }

                                        let _ = app_handle.emit(
                                            "status-changed",
                                            StatusPayload {
                                                text: format!("已连接: {}", display_name),
                                            },
                                        );
                                        let _ = app_handle.emit(
                                            "connection-changed",
                                            ConnectionPayload { count: active_count },
                                        );
                                        let _ = app_handle.emit("devices-changed", ());

                                        let (server_name, server_id) = {
                                            let cfg = state.config.lock().unwrap();
                                            (cfg.device_name.clone(), cfg.server_id.clone())
                                        };
                                        let response = serde_json::to_string(&ServerResponse::AuthSuccess {
                                            os: std::env::consts::OS.to_string(),
                                            name: server_name,
                                            server_id,
                                        })
                                        .unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                    } else {
                                        info!("认证失败: {}", device_id);
                                        let response =
                                            serde_json::to_string(&ServerResponse::AuthFailed).unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                    }
                                }
                                ClientMessage::Unpair => {
                                    if let Some(device_id) = &authenticated_device_id {
                                        info!("客户端请求解除配对: {}", device_id);
                                        state.remove_device(device_id);
                                        let _ = app_handle.emit("devices-changed", ());
                                        let response =
                                            serde_json::to_string(&ServerResponse::Unpaired).unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                        let _ = ws_write.close().await;
                                        break;
                                    }
                                }
                                ClientMessage::Send {
                                    content,
                                    method,
                                    msg_id,
                                } => {
                                    if authenticated_device_id.is_some() {
                                        if is_paused.load(Ordering::Relaxed) {
                                            if let Some(id) = msg_id {
                                                let ack = serde_json::to_string(&ServerResponse::Ack {
                                                    msg_id: id,
                                                    ok: Some(false),
                                                    error: Some("电脑端已暂停接收".to_string()),
                                                })
                                                .unwrap();
                                                let _ = ws_write.send(Message::Text(ack)).await;
                                            }
                                            continue;
                                        }

                                        let injection_method =
                                            method.unwrap_or_else(|| "unicode".to_string());
                                        let result = injection_worker
                                            .inject(content, injection_method)
                                            .await;

                                        match result {
                                            Ok(()) => {
                                                if let Some(id) = msg_id {
                                                    let ack = serde_json::to_string(&ServerResponse::Ack {
                                                        msg_id: id,
                                                        ok: Some(true),
                                                        error: None,
                                                    })
                                                    .unwrap();
                                                    let _ = ws_write.send(Message::Text(ack)).await;
                                                }
                                            }
                                            Err(err) => {
                                                error!("文本注入失败: {}", err);
                                                let _ = app_handle.emit(
                                                    "status-changed",
                                                    StatusPayload {
                                                        text: format!("注入失败: {}", err),
                                                    },
                                                );
                                                if let Some(id) = msg_id {
                                                    let ack = serde_json::to_string(&ServerResponse::Ack {
                                                        msg_id: id,
                                                        ok: Some(false),
                                                        error: Some(err),
                                                    })
                                                    .unwrap();
                                                    let _ = ws_write.send(Message::Text(ack)).await;
                                                } else {
                                                    let resp = serde_json::to_string(&ServerResponse::Error {
                                                        message: err,
                                                    })
                                                    .unwrap();
                                                    let _ = ws_write.send(Message::Text(resp)).await;
                                                }
                                            }
                                        }
                                    } else {
                                        let response = serde_json::to_string(&ServerResponse::Error {
                                            message: "尚未认证".into(),
                                        })
                                        .unwrap();
                                        let _ = ws_write.send(Message::Text(response)).await;
                                    }
                                }
                            },
                            Err(e) => error!("JSON 解析错误: {}", e),
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }

            ctrl_msg = rx.recv() => {
                if let Some(ctrl_text) = ctrl_msg {
                    if ctrl_text == "unpaired" {
                        info!("收到内部指令: 解除配对，关闭连接");
                        let response = serde_json::to_string(&ServerResponse::Unpaired).unwrap();
                        let _ = ws_write.send(Message::Text(response)).await;
                        let _ = ws_write.close().await;
                        break;
                    } else if ctrl_text == "pairing_cancelled" {
                        info!("收到内部指令: 取消配对");
                        let response = serde_json::to_string(&ServerResponse::Error {
                            message: "电脑端已取消配对".to_string(),
                        })
                        .unwrap();
                        let _ = ws_write.send(Message::Text(response)).await;
                        let _ = ws_write.close().await;
                        break;
                    } else if let Some(port_str) = ctrl_text.strip_prefix("port_changed:") {
                        if let Ok(new_port) = port_str.parse::<u16>() {
                            info!("收到内部指令: 端口切换至 {}", new_port);
                            let response =
                                serde_json::to_string(&ServerResponse::PortChanged { port: new_port })
                                    .unwrap();
                            let _ = ws_write.send(Message::Text(response)).await;
                            let _ = ws_write.close().await;
                        }
                        break;
                    } else if ctrl_text == "kick" {
                        info!("收到内部指令: 踢出旧会话，保留配对信息");
                        let _ = ws_write.close().await;
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }

    if let Some(pid) = &pending_pairing_device_id {
        state.unregister_pending_pairing(pid);
    }

    let (active_count, remaining_name) = if let Some(did) = &authenticated_device_id {
        state.unregister_active_session(did, session_id)
    } else {
        let active = state.active_sessions.lock().unwrap();
        let remaining_id = active.keys().next().cloned();
        let count = active.len() as i32;
        drop(active);
        (count, remaining_id.map(|id| state.get_client_display_name(&id)))
    };

    if active_count == 0 {
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = window.set_title("LocalType");
        }
        let _ = app_handle.emit(
            "status-changed",
            StatusPayload {
                text: "就绪".to_string(),
            },
        );
    } else if let Some(name) = remaining_name {
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = window.set_title(&format!("LocalType - {}", name));
        }
        let _ = app_handle.emit(
            "status-changed",
            StatusPayload {
                text: format!("设备断开，仍有 {} 台设备在线", active_count),
            },
        );
    }

    let _ = app_handle.emit("connection-changed", ConnectionPayload { count: active_count });
    let _ = app_handle.emit("devices-changed", ());
}

// ====== 消息协议 ======

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMessage {
    Ping,
    RequestPairing {
        device_name: String,
        device_id: String,
        os: Option<String>,
    },
    VerifyPairing {
        device_id: String,
        code: String,
        device_name: String,
        os: Option<String>,
    },
    Auth {
        device_id: String,
        token: String,
        os: Option<String>,
    },
    Send {
        content: String,
        method: Option<String>,
        msg_id: Option<String>,
    },
    Unpair,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ServerResponse {
    Pong,
    PairingCodeRequired,
    PairingSuccess {
        token: String,
        os: String,
        name: String,
        server_id: String,
    },
    AuthSuccess {
        os: String,
        name: String,
        server_id: String,
    },
    AuthFailed,
    Unpaired,
    PortChanged {
        port: u16,
    },
    Ack {
        msg_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ok: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Error {
        message: String,
    },
}

// ====== 文本注入 ======

enum SavedClipboard {
    Text(String),
    Image(arboard::ImageData<'static>),
    None,
}

fn execute_unicode_injection(text: &str) -> Result<(), String> {
    info!("注入文本 ({} 字符)", text.chars().count());
    let mut enigo =
        Enigo::new(&Settings::default()).map_err(|e| format!("键盘模拟初始化失败: {:?}", e))?;

    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    for (i, line) in lines.iter().enumerate() {
        if !line.is_empty() {
            enigo
                .text(line)
                .map_err(|e| format!("输入文本失败: {:?}", e))?;
        }
        if i < lines.len() - 1 {
            enigo
                .key(Key::Shift, Direction::Press)
                .map_err(|e| format!("按键模拟失败: {:?}", e))?;
            let click_res = enigo.key(Key::Return, Direction::Click);
            let _ = enigo.key(Key::Shift, Direction::Release);
            click_res.map_err(|e| format!("回车模拟失败: {:?}", e))?;
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    Ok(())
}

fn execute_clipboard_injection(text: &str) -> Result<(), String> {
    info!("剪贴板注入 ({} 字符)", text.chars().count());
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("打开剪贴板失败: {}", e))?;

    let saved = if let Ok(orig_text) = clipboard.get_text() {
        SavedClipboard::Text(orig_text)
    } else if let Ok(orig_img) = clipboard.get_image() {
        SavedClipboard::Image(orig_img)
    } else {
        SavedClipboard::None
    };

    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("写入剪贴板失败: {}", e))?;

    let mut enigo =
        Enigo::new(&Settings::default()).map_err(|e| format!("键盘模拟初始化失败: {:?}", e))?;

    #[cfg(target_os = "macos")]
    let paste_res = (|| -> Result<(), String> {
        enigo
            .key(Key::Meta, Direction::Press)
            .map_err(|e| format!("按键模拟失败: {:?}", e))?;
        let res = enigo.key(Key::Unicode('v'), Direction::Click);
        let _ = enigo.key(Key::Meta, Direction::Release);
        res.map_err(|e| format!("粘贴模拟失败: {:?}", e))
    })();

    #[cfg(not(target_os = "macos"))]
    let paste_res = (|| -> Result<(), String> {
        enigo
            .key(Key::Control, Direction::Press)
            .map_err(|e| format!("按键模拟失败: {:?}", e))?;
        let res = enigo.key(Key::Unicode('v'), Direction::Click);
        let _ = enigo.key(Key::Control, Direction::Release);
        res.map_err(|e| format!("粘贴模拟失败: {:?}", e))
    })();

    std::thread::sleep(Duration::from_millis(100));
    match saved {
        SavedClipboard::Text(orig) => {
            let _ = clipboard.set_text(orig);
        }
        SavedClipboard::Image(img) => {
            let _ = clipboard.set_image(img);
        }
        SavedClipboard::None => {}
    }

    paste_res
}

// ====== TLS ======

fn get_tls_acceptor() -> anyhow::Result<TlsAcceptor> {
    use rcgen::generate_simple_self_signed;

    let subject_alt_names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    let cert = generate_simple_self_signed(subject_alt_names)?;
    let cert_der = cert.serialize_der()?;
    let priv_key_der = cert.serialize_private_key_der();

    let cert_chain = vec![Certificate(cert_der)];
    let priv_key = PrivateKey(priv_key_der);

    let server_config = ServerConfig::builder()
        .with_safe_defaults()
        .with_no_client_auth()
        .with_single_cert(cert_chain, priv_key)
        .map_err(|e| anyhow::anyhow!("TLS 配置错误: {}", e))?;

    Ok(TlsAcceptor::from(Arc::new(server_config)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_device_name() {
        assert!(validate_device_name("").is_err());
        assert!(validate_device_name("   ").is_err());
        assert!(validate_device_name("My | Mac").is_err());
        assert_eq!(validate_device_name("  Work Mac  ").unwrap(), "Work Mac");
    }

    #[test]
    fn compares_semver_versions() {
        assert!(compare_versions("1.2.7", "1.2.6") > 0);
        assert!(compare_versions("1.2.6", "1.2.6") == 0);
        assert!(compare_versions("1.2.6-beta", "1.2.6") == 0);
        assert!(compare_versions("1.2.5", "1.2.6") < 0);
    }

    #[test]
    fn matches_windows_architecture_assets() {
        let assets = serde_json::json!([
            {
                "name": "LocalType-1.2.7-windows-i686-setup.exe",
                "browser_download_url": "https://example.com/win32.exe"
            },
            {
                "name": "LocalType-1.2.7-windows-x64-setup.exe",
                "browser_download_url": "https://example.com/win64.exe"
            }
        ]);

        assert_eq!(
            find_download_url_for(&assets, "windows", "x86_64"),
            "https://example.com/win64.exe"
        );
        assert_eq!(
            find_download_url_for(&assets, "windows", "x86"),
            "https://example.com/win32.exe"
        );
    }

    #[test]
    fn formats_port_bind_errors() {
        let in_use = std::io::Error::new(std::io::ErrorKind::AddrInUse, "in use");
        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        assert!(format_bind_error(8765, &in_use).contains("8765"));
        assert!(format_bind_error(8765, &denied).contains("已被占用或不可用"));
    }
}
