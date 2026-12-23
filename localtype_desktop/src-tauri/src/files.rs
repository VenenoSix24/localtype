//! 双向文件传输
//!
//! 手机 → 电脑：`fileoffer` 协商 offset → 二进制帧（ch=file，seq=块序号）→
//! `filedone` 校验 sha256 后落到接收目录。
//! 电脑 → 手机：`fileoffer` → 手机 `fileaccept` 带 offset → 桌面按窗口发送分块，
//! 手机用 `fileack` 回报已收字节数。
//!
//! 分块默认 512KB，支持断点续传（`.ltpart` 临时文件），文件名做路径穿越校验。

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use log::{info, warn};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Notify;

use crate::protocol::{Frame, CH_FILE, FLAG_LAST};
use crate::server_state::{ConnSender, Outbound};

/// 单块大小（与手机端保持一致）
pub const CHUNK_SIZE: u64 = 512 * 1024;
/// 发送窗口（未确认数据上限）
const WINDOW_BYTES: u64 = CHUNK_SIZE * 8;

/// 默认接收目录：`<下载目录>/LocalType`
pub fn default_receive_dir() -> PathBuf {
    if let Some(dirs) = directories::UserDirs::new() {
        if let Some(download) = dirs.download_dir() {
            return download.join("LocalType");
        }
    }
    directories::ProjectDirs::from("com", "localtype", "desktop")
        .map(|d| d.config_dir().join("received"))
        .unwrap_or_else(|| PathBuf::from("received"))
}

#[derive(Clone, Serialize)]
pub struct TransferInfo {
    pub transfer_id: u32,
    pub name: String,
    pub size: u64,
}

struct Inbound {
    part_path: PathBuf,
    name: String,
    size: u64,
    expected_hash: Option<String>,
    received: u64,
    next_seq: u32,
    file: File,
    hasher: Sha256,
}

struct OutboundState {
    name: String,
    size: u64,
    accepted: Arc<Notify>,
    accept_offset: Arc<AtomicU64>,
    acked: Arc<AtomicU64>,
    ack_notify: Arc<Notify>,
}

pub struct FileManager {
    app: AppHandle,
    receive_dir: PathBuf,
    inbound: Mutex<HashMap<u32, Inbound>>,
    outbound: Mutex<HashMap<u32, OutboundState>>,
    next_id: AtomicU32,
}

impl FileManager {
    pub fn new(app: AppHandle, receive_dir: PathBuf) -> Arc<Self> {
        let _ = fs::create_dir_all(&receive_dir);
        Arc::new(FileManager {
            app,
            receive_dir,
            inbound: Mutex::new(HashMap::new()),
            outbound: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
        })
    }

    pub fn receive_dir(&self) -> PathBuf {
        self.receive_dir.clone()
    }

    // ===== 手机 → 电脑 =====

    /// 准备接收：返回（已收到的字节数, 分块大小）
    pub fn begin_inbound(
        &self,
        transfer_id: u32,
        raw_name: &str,
        size: u64,
        expected_hash: Option<String>,
    ) -> Result<(u64, u64), String> {
        let name = sanitize_name(raw_name).ok_or_else(|| "文件名非法".to_string())?;

        {
            let inbound = self.inbound.lock().unwrap();
            if let Some(existing) = inbound.get(&transfer_id) {
                return Ok((existing.received, CHUNK_SIZE));
            }
        }

        fs::create_dir_all(&self.receive_dir).map_err(|e| format!("创建接收目录失败: {e}"))?;
        let part_path = self
            .receive_dir
            .join(format!(".{}.{}.ltpart", name, transfer_id));

        // 断点续传：按块对齐已下载长度
        let mut offset = 0u64;
        let mut hasher = Sha256::new();
        if let Ok(meta) = fs::metadata(&part_path) {
            let aligned = meta.len() - meta.len() % CHUNK_SIZE;
            if aligned > 0 && aligned <= size {
                if let Ok(mut old) = File::open(&part_path) {
                    let mut buf = vec![0u8; 256 * 1024];
                    let mut left = aligned;
                    while left > 0 {
                        let want = buf.len().min(left as usize);
                        match old.read(&mut buf[..want]) {
                            Ok(0) => break,
                            Ok(n) => {
                                hasher.update(&buf[..n]);
                                left -= n as u64;
                            }
                            Err(_) => break,
                        }
                    }
                    offset = aligned - left;
                }
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .open(&part_path)
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        file.set_len(offset).map_err(|e| format!("重置临时文件失败: {e}"))?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| format!("定位失败: {e}"))?;

        info!(
            "开始接收文件: {} ({} bytes, transfer={}, offset={})",
            name, size, transfer_id, offset
        );

        self.inbound.lock().unwrap().insert(
            transfer_id,
            Inbound {
                part_path,
                name,
                size,
                expected_hash,
                received: offset,
                next_seq: (offset / CHUNK_SIZE) as u32,
                file,
                hasher,
            },
        );

        Ok((offset, CHUNK_SIZE))
    }

    /// 收到一块数据，返回当前已接收字节数（用于回 ACK）
    pub fn write_chunk(&self, transfer_id: u32, seq: u32, data: &[u8]) -> Result<u64, String> {
        let mut inbound = self.inbound.lock().unwrap();
        let entry = inbound
            .get_mut(&transfer_id)
            .ok_or_else(|| "未知的传输任务".to_string())?;

        // 乱序/重复块：忽略，让发送方按 ACK 的 offset 续传
        if seq != entry.next_seq {
            return Ok(entry.received);
        }
        if entry.received + data.len() as u64 > entry.size {
            return Err("数据超出声明大小".to_string());
        }

        entry
            .file
            .write_all(data)
            .map_err(|e| format!("写入失败: {e}"))?;
        entry.hasher.update(data);
        entry.received += data.len() as u64;
        entry.next_seq += 1;
        let (received, name, size) = (entry.received, entry.name.clone(), entry.size);
        drop(inbound);

        let _ = self.app.emit(
            "file-progress",
            serde_json::json!({
                "direction": "in",
                "transfer_id": transfer_id,
                "name": name,
                "received": received,
                "total": size,
            }),
        );

        Ok(received)
    }

    /// 完成接收：校验大小与 hash，重命名到最终路径
    pub fn finish_inbound(&self, transfer_id: u32) -> Result<(String, String, u64), String> {
        let mut entry = self
            .inbound
            .lock()
            .unwrap()
            .remove(&transfer_id)
            .ok_or_else(|| "未知的传输任务".to_string())?;

        let _ = entry.file.flush();
        let _ = entry.file.sync_all();
        drop(entry.file);

        if entry.received != entry.size {
            warn!(
                "接收不完整: {} ({}/{} bytes)",
                entry.name, entry.received, entry.size
            );
            return Err(format!(
                "接收不完整（{}/{} 字节）",
                entry.received, entry.size
            ));
        }

        if let Some(expected) = entry.expected_hash.as_deref() {
            let actual = to_hex(&entry.hasher.finalize());
            if !expected.is_empty() && !actual.eq_ignore_ascii_case(expected) {
                warn!("sha256 校验失败: {} (期望 {}, 实际 {})", entry.name, expected, actual);
                return Err("sha256 校验失败，文件可能损坏".to_string());
            }
        }

        let final_path = unique_path(&self.receive_dir, &entry.name);
        fs::rename(&entry.part_path, &final_path).map_err(|e| format!("重命名失败: {e}"))?;

        let final_name = final_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| entry.name.clone());
        let path_str = final_path.to_string_lossy().into_owned();
        info!("文件已接收: {} ({} bytes)", path_str, entry.size);

        let _ = self.app.emit(
            "file-received",
            serde_json::json!({
                "name": final_name,
                "path": path_str,
                "size": entry.size,
            }),
        );

        Ok((final_name, path_str, entry.size))
    }

    /// 中止接收（保留 `.ltpart` 以便续传）
    pub fn abort_inbound(&self, transfer_id: u32, reason: &str) {
        if let Some(entry) = self.inbound.lock().unwrap().remove(&transfer_id) {
            warn!("接收中止: {} ({})", entry.name, reason);
        }
    }

    // ===== 电脑 → 手机 =====

    /// 发起发送：向手机推 `fileoffer`，并在收到 accept 后按窗口发送分块
    pub fn start_outbound(self: &Arc<Self>, tx: ConnSender, path: PathBuf) -> Result<TransferInfo, String> {
        let meta = fs::metadata(&path).map_err(|e| format!("读取文件失败: {e}"))?;
        if !meta.is_file() {
            return Err("只能发送文件".to_string());
        }
        let size = meta.len();
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| "文件名非法".to_string())?;

        let transfer_id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let accepted = Arc::new(Notify::new());
        let accept_offset = Arc::new(AtomicU64::new(0));
        let acked = Arc::new(AtomicU64::new(0));
        let ack_notify = Arc::new(Notify::new());

        self.outbound.lock().unwrap().insert(
            transfer_id,
            OutboundState {
                name: name.clone(),
                size,
                accepted: accepted.clone(),
                accept_offset: accept_offset.clone(),
                acked: acked.clone(),
                ack_notify: ack_notify.clone(),
            },
        );

        let manager = self.clone();
        let app = self.app.clone();
        let offer_name = name.clone();

        tokio::spawn(async move {
            let offer = serde_json::json!({
                "type": "fileoffer",
                "transfer_id": transfer_id,
                "name": offer_name,
                "size": size,
            });
            if tx.send(Outbound::Text(offer.to_string())).is_err() {
                manager.outbound.lock().unwrap().remove(&transfer_id);
                let _ = app.emit("file-error", serde_json::json!({ "message": "设备已断开" }));
                return;
            }

            // 等待手机接受
            if tokio::time::timeout(Duration::from_secs(20), accepted.notified())
                .await
                .is_err()
            {
                manager.outbound.lock().unwrap().remove(&transfer_id);
                let _ = app.emit(
                    "file-error",
                    serde_json::json!({ "message": "手机未接受文件传输请求" }),
                );
                return;
            }

            let start = accept_offset.load(Ordering::SeqCst).min(size);
            let mut offset = start - start % CHUNK_SIZE;
            let mut seq = (offset / CHUNK_SIZE) as u32;
            let mut file = match tokio::fs::File::open(&path).await {
                Ok(f) => f,
                Err(e) => {
                    manager.outbound.lock().unwrap().remove(&transfer_id);
                    let _ = app.emit("file-error", serde_json::json!({ "message": format!("打开文件失败: {e}") }));
                    return;
                }
            };
            if file.seek(std::io::SeekFrom::Start(offset)).await.is_err() {
                manager.outbound.lock().unwrap().remove(&transfer_id);
                return;
            }

            let mut buf = vec![0u8; CHUNK_SIZE as usize];
            loop {
                let n = match file.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) => {
                        let _ = app.emit("file-error", serde_json::json!({ "message": format!("读取失败: {e}") }));
                        break;
                    }
                };

                // 背压：未确认数据超过窗口时等待 ACK
                loop {
                    let notified = ack_notify.notified();
                    if offset < acked.load(Ordering::SeqCst) + WINDOW_BYTES {
                        break;
                    }
                    if tokio::time::timeout(Duration::from_secs(30), notified)
                        .await
                        .is_err()
                    {
                        let _ = app.emit(
                            "file-error",
                            serde_json::json!({ "message": "等待手机确认超时，传输已停止" }),
                        );
                        manager.outbound.lock().unwrap().remove(&transfer_id);
                        return;
                    }
                }

                let last = offset + n as u64 >= size;
                let mut frame = Frame::new(CH_FILE, transfer_id, seq, buf[..n].to_vec());
                if last {
                    frame.flags |= FLAG_LAST;
                }
                if tx.send(Outbound::Binary(frame.encode())).is_err() {
                    manager.outbound.lock().unwrap().remove(&transfer_id);
                    return;
                }
                offset += n as u64;
                seq += 1;
                if last {
                    break;
                }
            }
        });

        Ok(TransferInfo {
            transfer_id,
            name,
            size,
        })
    }

    /// 手机接受发送请求（可带断点位置）
    pub fn accept_outbound(&self, transfer_id: u32, offset: u64) {
        let outbound = self.outbound.lock().unwrap();
        if let Some(state) = outbound.get(&transfer_id) {
            state.accept_offset.store(offset, Ordering::SeqCst);
            if offset > 0 {
                state.acked.store(offset - offset % CHUNK_SIZE, Ordering::SeqCst);
            }
            state.accepted.notify_one();
        }
    }

    /// 手机回报已接收字节数
    pub fn ack_outbound(&self, transfer_id: u32, received: u64) {
        let finished = {
            let outbound = self.outbound.lock().unwrap();
            match outbound.get(&transfer_id) {
                Some(state) => {
                    state.acked.store(received, Ordering::SeqCst);
                    state.ack_notify.notify_one();
                    received >= state.size
                }
                None => false,
            }
        };

        if let Some(state) = self.outbound.lock().unwrap().get(&transfer_id) {
            let _ = self.app.emit(
                "file-progress",
                serde_json::json!({
                    "direction": "out",
                    "transfer_id": transfer_id,
                    "name": state.name,
                    "received": received.min(state.size),
                    "total": state.size,
                }),
            );
        }

        if finished {
            if let Some(state) = self.outbound.lock().unwrap().remove(&transfer_id) {
                info!("文件已发送: {} ({} bytes)", state.name, state.size);
                let _ = self.app.emit(
                    "file-sent",
                    serde_json::json!({ "name": state.name, "size": state.size }),
                );
            }
        }
    }
}

/// 过滤路径分隔符与非法字符，只保留文件名部分
fn sanitize_name(raw: &str) -> Option<String> {
    let normalized = raw.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("").trim();
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// 同名文件自动加序号，避免覆盖
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let base = Path::new(name);
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let ext = base
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..1000 {
        let next = dir.join(format!("{} ({}){}", stem, i, ext));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}-{}{}", stem, chrono_like_stamp(), ext))
}

fn chrono_like_stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}
