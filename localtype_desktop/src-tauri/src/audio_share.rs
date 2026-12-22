//! 电脑系统音频 → 手机（M3）
//!
//! 使用 WASAPI loopback 采集默认播放设备的混音，转成 PCM16LE 立体声，
//! 每 20ms 打包成一帧 `LTF2`（channel = audio.down）经 WebSocket 下发，
//! 手机端用 AudioTrack 播放。
//!
//! 不引入额外 crate，直接复用已有的 `windows` 依赖（COM + Media::Audio）。

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use log::{info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use windows::{
    core::{GUID, IUnknown},
    Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
        WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    },
    Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    },
};

use crate::{
    protocol,
    server_state::{ConnSender, Outbound},
};

/// 每次下发的音频时长（毫秒）
const FRAME_MS: u32 = 20;
/// 下行音频流标识（单路）
const STREAM_ID: u32 = 1;

/// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa00389b71);

const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

#[derive(Clone, Serialize, Default)]
struct ShareEvent {
    active: bool,
    sample_rate: u32,
    channels: u16,
    frames: u64,
    bytes: u64,
    error: Option<String>,
}

pub struct AudioShare {
    app: AppHandle,
    session: Mutex<Option<Session>>,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    sample_rate: Arc<AtomicU64>,
    channels: Arc<AtomicU64>,
}

struct Session {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl AudioShare {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            session: Mutex::new(None),
            frames: Arc::new(AtomicU64::new(0)),
            bytes: Arc::new(AtomicU64::new(0)),
            active: Arc::new(AtomicBool::new(false)),
            sample_rate: Arc::new(AtomicU64::new(0)),
            channels: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn status(&self) -> serde_json::Value {
        serde_json::json!({
            "active": self.active.load(Ordering::Relaxed),
            "sample_rate": self.sample_rate.load(Ordering::Relaxed),
            "channels": self.channels.load(Ordering::Relaxed),
            "frames": self.frames.load(Ordering::Relaxed),
            "bytes": self.bytes.load(Ordering::Relaxed),
        })
    }

    /// 开始把系统声音推给指定连接
    pub fn start(&self, tx: ConnSender, target: String) -> Result<(), String> {
        let mut guard = self.session.lock().unwrap();
        if guard.is_some() {
            return Err("已经在共享电脑声音".to_string());
        }

        let stop = Arc::new(AtomicBool::new(false));
        let (init_tx, init_rx) = mpsc::channel::<Result<(u32, u16), String>>();

        let stop_for_thread = stop.clone();
        let frames = self.frames.clone();
        let bytes = self.bytes.clone();
        let active = self.active.clone();
        let sample_rate = self.sample_rate.clone();
        let channels = self.channels.clone();
        let app = self.app.clone();

        let join = std::thread::Builder::new()
            .name("localtype-audio-share".into())
            .spawn(move || {
                capture_thread(
                    tx,
                    stop_for_thread,
                    frames,
                    bytes,
                    active,
                    sample_rate,
                    channels,
                    app,
                    target,
                    init_tx,
                );
            })
            .map_err(|e| format!("创建音频采集线程失败: {e}"))?;

        // 等待采集线程完成初始化（COM + WASAPI 起流），最多 5 秒
        match init_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok((rate, ch))) => {
                info!("系统音频共享已启动: {}Hz / {} 声道", rate, ch);
                self.frames.store(0, Ordering::Relaxed);
                self.bytes.store(0, Ordering::Relaxed);
                *guard = Some(Session {
                    stop,
                    join: Some(join),
                });
                self.emit(None);
                Ok(())
            }
            Ok(Err(e)) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                self.emit(Some(e.clone()));
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                let msg = "音频采集启动超时".to_string();
                self.emit(Some(msg.clone()));
                Err(msg)
            }
        }
    }

    /// 停止共享，并通知手机停止播放
    pub fn stop(&self) {
        let session = {
            let mut guard = self.session.lock().unwrap();
            guard.take()
        };
        if let Some(mut session) = session {
            session.stop.store(true, Ordering::Relaxed);
            if let Some(join) = session.join.take() {
                let _ = join.join();
            }
        }
        self.active.store(false, Ordering::Relaxed);
        self.sample_rate.store(0, Ordering::Relaxed);
        self.channels.store(0, Ordering::Relaxed);
        self.emit(None);
    }

    fn emit(&self, error: Option<String>) {
        let payload = ShareEvent {
            active: self.active.load(Ordering::Relaxed),
            sample_rate: self.sample_rate.load(Ordering::Relaxed) as u32,
            channels: self.channels.load(Ordering::Relaxed) as u16,
            frames: self.frames.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            error,
        };
        let _ = self.app.emit("audio-share-state", payload);
    }
}

impl Drop for AudioShare {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn capture_thread(
    tx: ConnSender,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    sample_rate: Arc<AtomicU64>,
    channels: Arc<AtomicU64>,
    app: AppHandle,
    target: String,
    init: mpsc::Sender<Result<(u32, u16), String>>,
) {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr.is_err() {
            let msg = format!("COM 初始化失败: 0x{:08X}", hr.0);
            let _ = init.send(Err(msg));
            return;
        }
    }

    let (client, capture, rate, src_channels, is_float) = match unsafe { open_loopback() } {
        Ok(v) => v,
        Err(e) => {
            let _ = init.send(Err(e));
            unsafe { CoUninitialize() };
            return;
        }
    };

    info!("系统音频采集: {}Hz / {} 声道 / {}", rate, src_channels, if is_float { "f32" } else { "pcm16" });
    sample_rate.store(rate as u64, Ordering::Relaxed);
    channels.store(2, Ordering::Relaxed);

    // 先让手机准备播放，再开始推流
    let _ = tx.send(Outbound::Text(protocol::audio_stream_start_msg(rate, 2)));

    if let Err(e) = unsafe { client.Start() } {
        let _ = tx.send(Outbound::Text(protocol::audio_stream_stop_msg()));
        let _ = init.send(Err(format!("启动音频采集失败: {e}")));
        unsafe { CoUninitialize() };
        return;
    }
    active.store(true, Ordering::Relaxed);
    let _ = init.send(Ok((rate, 2)));

    let chunk_frames = (rate as usize * FRAME_MS as usize / 1000).max(160);
    let mut acc: Vec<i16> = Vec::with_capacity(chunk_frames * 4);
    let mut seq: u32 = 0;
    let mut last_emit = Instant::now();
    let mut last_error: Option<String> = None;

    'outer: while !stop.load(Ordering::Relaxed) {
        let mut got_packet = false;
        loop {
            let packet_frames = match unsafe { capture.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => {
                    last_error = Some(format!("读取音频包失败: {e}"));
                    break 'outer;
                }
            };
            if packet_frames == 0 {
                break;
            }

            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames_in_buffer: u32 = 0;
            let mut flags: u32 = 0;
            if let Err(e) = unsafe {
                capture.GetBuffer(&mut data, &mut frames_in_buffer, &mut flags, None, None)
            } {
                last_error = Some(format!("读取音频数据失败: {e}"));
                break 'outer;
            }

            if frames_in_buffer > 0 {
                got_packet = true;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if silent || data.is_null() {
                    acc.extend(std::iter::repeat(0i16).take(frames_in_buffer as usize * 2));
                } else {
                    let sample_bytes = if is_float { 4 } else { 2 };
                    let len = frames_in_buffer as usize * src_channels as usize * sample_bytes;
                    let raw = unsafe { std::slice::from_raw_parts(data, len) };
                    append_stereo(raw, is_float, src_channels as usize, frames_in_buffer as usize, &mut acc);
                }
            }
            let _ = unsafe { capture.ReleaseBuffer(frames_in_buffer) };
        }

        while acc.len() >= chunk_frames * 2 {
            let payload: Vec<u8> = acc[..chunk_frames * 2]
                .iter()
                .flat_map(|s| s.to_le_bytes())
                .collect();
            acc.drain(..chunk_frames * 2);

            let frame = protocol::Frame::new(protocol::CH_AUDIO_DOWN, STREAM_ID, seq, payload);
            if tx.send(Outbound::Binary(frame.encode())).is_err() {
                // 手机已断开
                last_error = Some("手机连接已断开".to_string());
                break 'outer;
            }
            seq = seq.wrapping_add(1);
            frames.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(chunk_frames as u64 * 4, Ordering::Relaxed);
        }

        if !got_packet {
            std::thread::sleep(Duration::from_millis(5));
        }

        if last_emit.elapsed() >= Duration::from_secs(1) {
            last_emit = Instant::now();
            let payload = ShareEvent {
                active: true,
                sample_rate: rate,
                channels: 2,
                frames: frames.load(Ordering::Relaxed),
                bytes: bytes.load(Ordering::Relaxed),
                error: None,
            };
            let _ = app.emit("audio-share-state", payload);
        }
    }

    let _ = unsafe { client.Stop() };
    let _ = tx.send(Outbound::Text(protocol::audio_stream_stop_msg()));
    active.store(false, Ordering::Relaxed);

    if let Some(err) = last_error {
        warn!("系统音频共享结束: {}（目标: {}）", err, target);
        let _ = app.emit("audio-share-state", ShareEvent {
            active: false,
            sample_rate: rate,
            channels: 2,
            frames: frames.load(Ordering::Relaxed),
            bytes: bytes.load(Ordering::Relaxed),
            error: Some(err),
        });
    }

    unsafe { CoUninitialize() };
}

/// 打开默认播放设备的 loopback 采集
unsafe fn open_loopback(
) -> Result<(IAudioClient, IAudioCaptureClient, u32, u16, bool), String> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_ALL)
            .map_err(|e| format!("创建音频设备枚举器失败: {e}"))?;
    let device = enumerator
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .map_err(|e| format!("获取默认播放设备失败: {e}"))?;
    let client: IAudioClient = device
        .Activate(CLSCTX_ALL, None)
        .map_err(|e| format!("激活音频客户端失败: {e}"))?;

    let format_ptr = client
        .GetMixFormat()
        .map_err(|e| format!("读取混音格式失败: {e}"))?;
    let format: WAVEFORMATEX = *format_ptr;
    let mut is_float = format.wFormatTag == WAVE_FORMAT_IEEE_FLOAT_TAG;
    if format.wFormatTag == WAVE_FORMAT_EXTENSIBLE_TAG {
        let ext: WAVEFORMATEXTENSIBLE = *(format_ptr as *const WAVEFORMATEXTENSIBLE);
        let sub_format = ext.SubFormat;
        is_float = sub_format == SUBTYPE_IEEE_FLOAT;
    }
    let rate = format.nSamplesPerSec;
    let channels = format.nChannels;
    let bits = format.wBitsPerSample;

    if rate == 0 || channels == 0 {
        CoTaskMemFree(Some(format_ptr as *const _));
        return Err("音频设备返回了无效格式".to_string());
    }
    if !is_float && bits != 16 {
        CoTaskMemFree(Some(format_ptr as *const _));
        return Err(format!("暂不支持 {bits} 位的系统音频格式"));
    }

    let init_result = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
        10_000_000, // 1 秒缓冲（100ns 单位）
        0,
        format_ptr,
        None,
    );
    CoTaskMemFree(Some(format_ptr as *const _));
    init_result.map_err(|e| format!("初始化音频采集失败: {e}"))?;

    let capture: IAudioCaptureClient = client
        .GetService()
        .map_err(|e| format!("获取音频采集接口失败: {e}"))?;

    Ok((client, capture, rate, channels, is_float))
}

/// 把源格式的采样转成 PCM16LE 立体声
fn append_stereo(src: &[u8], is_float: bool, channels: usize, frames: usize, out: &mut Vec<i16>) {
    let ch = channels.max(1);
    if is_float {
        let step = ch * 4;
        for i in 0..frames {
            let base = i * step;
            if base + step > src.len() {
                break;
            }
            let l = read_f32(src, base);
            let r = if ch >= 2 { read_f32(src, base + 4) } else { l };
            out.push((l.clamp(-1.0, 1.0) * 32767.0) as i16);
            out.push((r.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    } else {
        let step = ch * 2;
        for i in 0..frames {
            let base = i * step;
            if base + step > src.len() {
                break;
            }
            let l = i16::from_ne_bytes([src[base], src[base + 1]]);
            let r = if ch >= 2 {
                i16::from_ne_bytes([src[base + 2], src[base + 3]])
            } else {
                l
            };
            out.push(l);
            out.push(r);
        }
    }
}

fn read_f32(src: &[u8], offset: usize) -> f32 {
    f32::from_ne_bytes([src[offset], src[offset + 1], src[offset + 2], src[offset + 3]])
}
