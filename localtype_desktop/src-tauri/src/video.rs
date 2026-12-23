//! 手机画面预览（M4 摄像头 / M5 手机投屏）
//!
//! 手机通过 `LTF2`（channel = video）回传 JPEG 帧，用 `stream_id` 区分来源：
//! - `1` = 手机摄像头 → `http://127.0.0.1:8766/stream`
//! - `2` = 手机屏幕投屏 → `http://127.0.0.1:8766/phone`
//!
//! 前端直接用 `<img src>` 显示 MJPEG；`/snapshot`、`/phone/snapshot` 返回单帧。
//! 后续接入虚拟摄像头（UnityCapture / OBS）时，只需在 `push_jpeg`
//! 里再分发一路给 `VirtualCameraSink`，不影响现有预览。

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use log::{error, info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::broadcast,
};

/// 本地预览端口（仅监听 127.0.0.1）
pub const PREVIEW_PORT: u16 = 8766;

/// 手机投屏流（摄像头流为 1）
pub const STREAM_PHONE: u32 = 2;

#[derive(Clone, Serialize)]
struct StreamStatus {
    frames: u64,
    bytes: u64,
    streaming: bool,
    url: String,
}

#[derive(Clone, Serialize)]
struct VideoEvent {
    server_ready: bool,
    /// 兼容旧字段：摄像头流
    url: String,
    frames: u64,
    bytes: u64,
    streaming: bool,
    phone_url: String,
    phone_frames: u64,
    phone_bytes: u64,
    phone_streaming: bool,
}

struct Stream {
    tx: broadcast::Sender<Arc<Vec<u8>>>,
    latest: Mutex<Option<Arc<Vec<u8>>>>,
    frames: AtomicU64,
    bytes: AtomicU64,
    last_frame_ms: AtomicU64,
    path: &'static str,
}

impl Stream {
    fn new(path: &'static str) -> Self {
        let (tx, _rx) = broadcast::channel(2);
        Self {
            tx,
            latest: Mutex::new(None),
            frames: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            last_frame_ms: AtomicU64::new(0),
            path,
        }
    }

    fn push(&self, data: Vec<u8>) {
        let arc = Arc::new(data);
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(arc.len() as u64, Ordering::Relaxed);
        self.last_frame_ms.store(now_ms(), Ordering::Relaxed);
        *self.latest.lock().unwrap() = Some(arc.clone());
        let _ = self.tx.send(arc);
    }

    fn status(&self) -> StreamStatus {
        let last = self.last_frame_ms.load(Ordering::Relaxed);
        StreamStatus {
            frames: self.frames.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            streaming: last > 0 && now_ms().saturating_sub(last) < 3000,
            url: format!("http://127.0.0.1:{}{}", PREVIEW_PORT, self.path),
        }
    }
}

pub struct VideoHub {
    app: AppHandle,
    camera: Stream,
    phone: Stream,
    server_ready: AtomicBool,
    last_emit: Mutex<Instant>,
}

impl VideoHub {
    pub fn new(app: AppHandle) -> Arc<Self> {
        let hub = Arc::new(Self {
            app,
            camera: Stream::new("/stream"),
            phone: Stream::new("/phone"),
            server_ready: AtomicBool::new(false),
            last_emit: Mutex::new(Instant::now() - Duration::from_secs(1)),
        });

        let server_hub = hub.clone();
        std::thread::Builder::new()
            .name("localtype-mjpeg".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        error!("创建 MJPEG 服务运行时失败: {}", e);
                        return;
                    }
                };
                rt.block_on(async move {
                    match TcpListener::bind(("127.0.0.1", PREVIEW_PORT)).await {
                        Ok(listener) => {
                            server_hub.server_ready.store(true, Ordering::Relaxed);
                            info!(
                                "画面预览服务: http://127.0.0.1:{}/ （摄像头 /stream，投屏 /phone）",
                                PREVIEW_PORT
                            );
                            loop {
                                match listener.accept().await {
                                    Ok((stream, _)) => {
                                        let hub = server_hub.clone();
                                        tokio::spawn(async move { serve(hub, stream).await });
                                    }
                                    Err(e) => warn!("MJPEG 接受连接失败: {}", e),
                                }
                            }
                        }
                        Err(e) => {
                            error!(
                                "MJPEG 预览端口 {} 绑定失败（可能被占用）: {}",
                                PREVIEW_PORT, e
                            );
                        }
                    }
                });
            })
            .ok();

        hub
    }

    /// 收到手机推来的 JPEG 帧（stream_id 区分摄像头 / 投屏）
    pub fn push_jpeg(&self, stream_id: u32, data: Vec<u8>) {
        if data.is_empty() {
            return;
        }
        if stream_id == STREAM_PHONE {
            self.phone.push(data);
        } else {
            self.camera.push(data);
        }

        let mut last = self.last_emit.lock().unwrap();
        if last.elapsed() >= Duration::from_millis(500) {
            *last = Instant::now();
            drop(last);
            let _ = self.app.emit("video-state", self.status());
        }
    }

    fn status(&self) -> VideoEvent {
        let camera = self.camera.status();
        let phone = self.phone.status();
        VideoEvent {
            server_ready: self.server_ready.load(Ordering::Relaxed),
            url: camera.url,
            frames: camera.frames,
            bytes: camera.bytes,
            streaming: camera.streaming,
            phone_url: phone.url,
            phone_frames: phone.frames,
            phone_bytes: phone.bytes,
            phone_streaming: phone.streaming,
        }
    }

    pub fn status_json(&self) -> serde_json::Value {
        serde_json::to_value(self.status()).unwrap_or(serde_json::Value::Null)
    }

    fn stream_for(&self, path: &str) -> Option<(&Stream, bool)> {
        let snapshot = path.contains("snapshot");
        if path.starts_with("/phone") {
            Some((&self.phone, snapshot))
        } else if path.starts_with("/stream")
            || path.starts_with("/camera")
            || path.starts_with("/snapshot")
        {
            Some((&self.camera, snapshot))
        } else {
            None
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn serve(hub: Arc<VideoHub>, mut stream: TcpStream) {
    let mut buf = [0u8; 2048];
    let n = match stream.read(&mut buf).await {
        Ok(n) => n,
        Err(_) => return,
    };
    let request = String::from_utf8_lossy(&buf[..n]).to_string();
    let path = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();

    if path == "/" || path.starts_with("/?") {
        serve_index(&mut stream).await;
        let _ = stream.shutdown().await;
        return;
    }

    if let Some((source, snapshot)) = hub.stream_for(&path) {
        if snapshot {
            let frame = source.latest.lock().unwrap().clone();
            let response = match frame {
                Some(data) => {
                    let mut resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                        data.len()
                    )
                    .into_bytes();
                    resp.extend_from_slice(&data);
                    resp
                }
                None => b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&response).await;
        } else {
            serve_mjpeg(source, stream).await;
        }
        return;
    }

    let _ = stream
        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await;
    let _ = stream.shutdown().await;
}

async fn serve_mjpeg(source: &Stream, mut stream: TcpStream) {
    let mut rx = source.tx.subscribe();
    let header = "HTTP/1.1 200 OK\r\n\
                  Content-Type: multipart/x-mixed-replace; boundary=frame\r\n\
                  Cache-Control: no-store, no-cache, must-revalidate\r\n\
                  Pragma: no-cache\r\n\
                  Connection: close\r\n\r\n";
    if stream.write_all(header.as_bytes()).await.is_err() {
        return;
    }
    let first = source.latest.lock().unwrap().clone();
    if let Some(latest) = first {
        if write_part(&mut stream, &latest).await.is_err() {
            return;
        }
    }
    loop {
        match rx.recv().await {
            Ok(frame) => {
                if write_part(&mut stream, &frame).await.is_err() {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => break,
        }
    }
    let _ = stream.shutdown().await;
}

async fn serve_index(stream: &mut TcpStream) {
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>LocalType 手机画面</title>\
         <body style=\"margin:0;background:#0b0f14;color:#cbd5e1;font-family:system-ui;text-align:center\">\
         <h3 style=\"font-weight:600\">LocalType 手机画面预览</h3>\
         <h4 style=\"opacity:.7;font-weight:500\">摄像头</h4>\
         <img src=\"/stream\" style=\"max-width:100%;border-radius:12px\">\
         <h4 style=\"opacity:.7;font-weight:500;margin-top:24px\">手机投屏</h4>\
         <img src=\"/phone\" style=\"max-width:100%;border-radius:12px\">\
         <p style=\"opacity:.6;font-size:12px\">端口 {}</p></body>",
        PREVIEW_PORT
    );
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        html.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(html.as_bytes()).await;
}

async fn write_part(stream: &mut TcpStream, jpeg: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
        jpeg.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(jpeg).await?;
    stream.write_all(b"\r\n").await
}
