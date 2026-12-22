//! 语音会话管理：热键 → 通知手机录音 → 接收 PCM → 识别/虚拟麦克风

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use log::{info, warn};
use serde_json::json;
use tauri::{AppHandle, Emitter};

use crate::{
    asr::{pcm16_slice_to_f32, trim_silence, AsrEngine},
    audio_out::VirtualMic,
    server_state::{Outbound, ServerState},
};

/// 二进制帧头长度
const FRAME_HEADER_LEN: usize = 16;
/// 单次录音最大时长（秒）
const MAX_RECORD_SECS: u64 = 120;
const SAMPLE_RATE: u32 = 16000;

struct Session {
    request_id: u64,
    mode: String,
    /// 目标手机设备 ID（用于提示文案）
    device: String,
    /// 手机是否已确认开始录音
    mic_started: bool,
    /// 已收到的音频字节数
    bytes: u64,
    pcm: Vec<i16>,
    released: bool,
    finalized: bool,
}

pub struct VoiceController {
    app: AppHandle,
    state: ServerState,
    paused: Arc<AtomicBool>,
    pub asr: Arc<AsrEngine>,
    session: Mutex<Option<Session>>,
    mic: Mutex<Option<Arc<VirtualMic>>>,
    counter: AtomicU64,
}

fn wants_inject(mode: &str) -> bool {
    mode == "inject" || mode == "both"
}

fn wants_virtual_mic(mode: &str) -> bool {
    mode == "virtual_mic" || mode == "both"
}

impl VoiceController {
    pub fn new(
        app: AppHandle,
        state: ServerState,
        paused: Arc<AtomicBool>,
    ) -> Arc<Self> {
        let controller = Arc::new(Self {
            app,
            state,
            paused,
            asr: Arc::new(AsrEngine::default()),
            session: Mutex::new(None),
            mic: Mutex::new(None),
            counter: AtomicU64::new(0),
        });

        // 启动后预热模型（若已存在）
        let warm = controller.clone();
        tauri::async_runtime::spawn(async move {
            let dir = warm
                .state
                .config
                .lock()
                .unwrap()
                .asr_model_dir
                .clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = warm.asr.ensure_loaded(dir.as_deref());
            })
            .await;
        });

        controller
    }

    fn config(&self) -> crate::server_state::AppConfig {
        self.state.config.lock().unwrap().clone()
    }

    fn emit_state(&self, state: &str, message: Option<String>) {
        let _ = self.app.emit(
            "voice-state",
            json!({ "state": state, "message": message }),
        );
        // 全局小图标：灰=基础态，绿闪=手机已连接正在用语音，红=失败，识别完成立即消失
        match state {
            // 指令已成功发给手机（说明连接正常）→ 立即绿色，不等识别结果
            "connecting" | "listening" | "processing" => {
                crate::overlay::set_state(&self.app, crate::overlay::GREEN, None)
            }
            "done" => crate::overlay::hide(&self.app),
            "warning" | "error" => {
                crate::overlay::set_state(&self.app, crate::overlay::RED, Some(3000))
            }
            "idle" => crate::overlay::hide(&self.app),
            _ => {}
        }
    }

    fn emit_error(&self, message: impl Into<String>) {
        let message = message.into();
        warn!("语音错误: {}", message);
        let _ = self.app.emit("voice-error", json!({ "message": message }));
        let _ = self.app.emit(
            "voice-state",
            json!({ "state": "error", "message": message }),
        );
        crate::overlay::set_state(&self.app, crate::overlay::RED, Some(3000));
    }

    /// 选择语音指令目标设备（优先最近认证的设备）
    fn target_device(&self) -> Option<String> {
        let last = self.state.last_device.lock().unwrap().clone();
        if let Some(device) = last {
            if self
                .state
                .active_connections
                .lock()
                .unwrap()
                .contains_key(&device)
            {
                return Some(device);
            }
        }
        self.state
            .active_connections
            .lock()
            .unwrap()
            .keys()
            .next()
            .cloned()
    }

    fn send_to_device(&self, device: &str, payload: serde_json::Value) -> bool {
        let connections = self.state.active_connections.lock().unwrap();
        if let Some(tx) = connections.get(device) {
            tx.send(Outbound::Text(payload.to_string())).is_ok()
        } else {
            false
        }
    }

    /// 按住热键：开始录音
    pub fn on_hotkey_start(self: &Arc<Self>) {
        {
            let guard = self.session.lock().unwrap();
            if let Some(s) = guard.as_ref() {
                if !s.finalized {
                    return;
                }
            }
        }

        // 按下的瞬间先显示灰色（基础态），随后按连接结果变绿/红
        crate::overlay::set_state(&self.app, crate::overlay::GRAY, None);

        let config = self.config();
        let device = match self.target_device() {
            Some(d) => d,
            None => {
                self.emit_error("没有已连接的手机，无法使用语音输入");
                return;
            }
        };

        let mode = match config.voice_mode.as_str() {
            "virtual_mic" | "both" => config.voice_mode.clone(),
            _ => "inject".to_string(),
        };
        let request_id = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let display_name = self.state.get_client_display_name(&device);

        *self.session.lock().unwrap() = Some(Session {
            request_id,
            mode: mode.clone(),
            device: device.clone(),
            mic_started: false,
            bytes: 0,
            pcm: Vec::new(),
            released: false,
            finalized: false,
        });

        // 预留虚拟麦克风，避免首帧延迟
        if wants_virtual_mic(&mode) {
            let name = config
                .audio_output_device
                .clone()
                .unwrap_or_else(|| "CABLE Input".to_string());
            if let Err(e) = self.ensure_mic(&name) {
                self.emit_error(e);
            }
        }

        let sent = self.send_to_device(
            &device,
            json!({
                "type": "startmic",
                "request_id": request_id,
                "mode": mode,
                "sample_rate": SAMPLE_RATE,
            }),
        );
        if !sent {
            *self.session.lock().unwrap() = None;
            self.emit_error("向手机发送录音指令失败（连接可能已断开）");
            return;
        }

        info!("语音开始 request_id={} mode={}", request_id, mode);
        self.emit_state(
            "connecting",
            Some(format!("已请求「{}」开启麦克风…", display_name)),
        );

        // 看门狗：2.5 秒内手机既没确认也没回传音频，提示可能被后台限制
        let this = self.clone();
        let device_name = display_name.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(2500)).await;
            let (pending, released) = {
                let guard = this.session.lock().unwrap();
                match guard.as_ref() {
                    Some(s) if s.request_id == request_id && !s.finalized => {
                        (!s.mic_started && s.bytes == 0, s.released)
                    }
                    _ => (false, false),
                }
            };
            if pending && !released {
                let _ = this.app.emit(
                    "voice-state",
                    json!({
                        "state": "warning",
                        "message": format!("「{}」还没有回传音频：请确认手机 App 仍在运行（可能在后台被系统暂停）", device_name),
                    }),
                );
            }
        });
    }

    /// 松开热键：停止录音并进入识别
    pub fn on_hotkey_release(self: &Arc<Self>) {
        let request_id = {
            let guard = self.session.lock().unwrap();
            match guard.as_ref() {
                Some(s) if !s.finalized && !s.released => s.request_id,
                _ => return,
            }
        };

        {
            let mut guard = self.session.lock().unwrap();
            if let Some(s) = guard.as_mut() {
                if s.request_id == request_id {
                    s.released = true;
                }
            }
        }

        if let Some(device) = self.target_device() {
            self.send_to_device(
                &device,
                json!({ "type": "stopmic", "request_id": request_id }),
            );
        }

        info!("语音结束 request_id={}，等待剩余音频", request_id);
        self.emit_state("processing", None);

        // 兜底：若手机未回复 micstopped，延时后直接收尾
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            this.finalize(request_id).await;
        });
    }

    pub fn handle_mic_started(&self, request_id: u64) {
        let device = {
            let mut guard = self.session.lock().unwrap();
            match guard.as_mut() {
                Some(s) if s.request_id == request_id && !s.finalized => {
                    s.mic_started = true;
                    Some(s.device.clone())
                }
                _ => None,
            }
        };
        if let Some(device) = device {
            info!("手机已开始录音 request_id={}", request_id);
            let name = self.state.get_client_display_name(&device);
            let _ = self.app.emit(
                "voice-state",
                json!({ "state": "listening", "message": format!("「{}」麦克风已开启，正在录音…", name) }),
            );
        }
    }

    pub fn handle_mic_stopped(self: &Arc<Self>, request_id: u64) {
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            this.finalize(request_id).await;
        });
    }

    pub fn handle_mic_error(self: &Arc<Self>, request_id: u64, message: String) {
        let matches = {
            let guard = self.session.lock().unwrap();
            guard
                .as_ref()
                .map(|s| s.request_id == request_id)
                .unwrap_or(false)
        };
        if matches {
            *self.session.lock().unwrap() = None;
            self.emit_error(format!("手机录音失败: {message}"));
        }
    }

    /// 处理二进制音频帧（LTV1 + kind + request_id + PCM16LE）
    pub fn handle_frame(self: &Arc<Self>, data: &[u8]) {
        if data.len() <= FRAME_HEADER_LEN || &data[0..4] != b"LTV1" {
            return;
        }
        let kind = data[4];
        if kind != 1 {
            return;
        }
        let request_id = u64::from_le_bytes(match data[8..16].try_into() {
            Ok(v) => v,
            Err(_) => return,
        });
        let payload = &data[FRAME_HEADER_LEN..];

        let (mode, over_limit) = {
            let mut guard = self.session.lock().unwrap();
            let session = match guard.as_mut() {
                Some(s) if s.request_id == request_id && !s.finalized => s,
                _ => return,
            };
            session.bytes = session.bytes.saturating_add(payload.len() as u64);

            let max_samples = (SAMPLE_RATE as u64 * MAX_RECORD_SECS) as usize;
            if session.pcm.len() >= max_samples {
                (session.mode.clone(), true)
            } else {
                let samples: Vec<i16> = payload
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]))
                    .collect();
                session.pcm.extend_from_slice(&samples);
                (session.mode.clone(), false)
            }
        };

        if wants_virtual_mic(&mode) {
            let name = self
                .config()
                .audio_output_device
                .unwrap_or_else(|| "CABLE Input".to_string());
            match self.ensure_mic(&name) {
                Ok(mic) => mic.push_pcm16(payload),
                Err(e) => {
                    warn!("虚拟麦克风不可用: {}", e);
                }
            }
        }

        if over_limit {
            self.emit_error("录音超过 120 秒，已自动结束");
            if let Some(device) = self.target_device() {
                self.send_to_device(
                    &device,
                    json!({ "type": "stopmic", "request_id": request_id }),
                );
            }
            self.handle_mic_stopped(request_id);
        }
    }

    fn ensure_mic(&self, device: &str) -> Result<Arc<VirtualMic>, String> {
        let mut guard = self.mic.lock().unwrap();
        if let Some(mic) = guard.as_ref() {
            return Ok(mic.clone());
        }
        let mic = Arc::new(VirtualMic::start(device)?);
        *guard = Some(mic.clone());
        Ok(mic)
    }

    /// 重新创建虚拟麦克风（设置变更后调用）
    pub fn reset_mic(&self) {
        *self.mic.lock().unwrap() = None;
    }

    /// 收尾：识别并注入
    async fn finalize(self: Arc<Self>, request_id: u64) {
        let (mode, pcm, device, bytes) = {
            let mut guard = self.session.lock().unwrap();
            let session = match guard.as_mut() {
                Some(s) if s.request_id == request_id && !s.finalized => s,
                _ => return,
            };
            session.finalized = true;
            (
                session.mode.clone(),
                std::mem::take(&mut session.pcm),
                session.device.clone(),
                session.bytes,
            )
        };
        {
            let mut guard = self.session.lock().unwrap();
            if guard.as_ref().map(|s| s.request_id) == Some(request_id) {
                *guard = None;
            }
        }

        if !wants_inject(&mode) {
            self.emit_state("idle", None);
            return;
        }

        if self.paused.load(Ordering::Relaxed) {
            self.emit_error("文本注入已暂停，语音结果未注入");
            return;
        }

        if pcm.is_empty() {
            let name = self.state.get_client_display_name(&device);
            if bytes == 0 {
                self.emit_error(format!(
                    "「{}」没有回传任何音频：请确认手机 App 未被杀、连接未断开",
                    name
                ));
            } else {
                self.emit_error("未采集到有效音频");
            }
            return;
        }

        let samples = trim_silence(&pcm16_slice_to_f32(&pcm));
        if samples.is_empty() {
            self.emit_error("语音音量过低，请靠近麦克风重试");
            return;
        }

        let asr = self.asr.clone();
        let model_dir = self.config().asr_model_dir.clone();
        let result = tokio::task::spawn_blocking(move || {
            asr.ensure_loaded(model_dir.as_deref())?;
            asr.transcribe(&samples)
        })
        .await;

        let text = match result {
            Ok(Ok(text)) => text,
            Ok(Err(e)) => {
                self.emit_error(e);
                return;
            }
            Err(e) => {
                self.emit_error(format!("识别线程异常: {e}"));
                return;
            }
        };

        if text.is_empty() {
            self.emit_error("未识别到语音内容");
            return;
        }

        info!("语音识别结果: {}", text);
        let _ = self.app.emit("asr-result", json!({ "text": text }));
        // 使用剪贴板粘贴：对 Electron 应用（Trae/VS Code 等）比 Unicode 注入更可靠
        crate::perform_injection(&text, "clipboard").await;
        let _ = self.app.emit(
            "voice-state",
            json!({ "state": "done", "message": format!("已输入：{}", text) }),
        );
    }

    /// 当前状态（供前端初始化展示）
    pub fn status(&self) -> serde_json::Value {
        let session = self.session.lock().unwrap();
        let state = match session.as_ref() {
            Some(s) if !s.finalized && s.released => "processing",
            Some(s) if !s.finalized => "listening",
            _ => "idle",
        };
        json!({
            "state": state,
            "asr_loaded": self.asr.is_loaded(),
            "asr_dir": self.asr.loaded_dir().map(|p| p.to_string_lossy().into_owned()),
            "default_model": crate::asr::default_model_dir().to_string_lossy(),
        })
    }
}
