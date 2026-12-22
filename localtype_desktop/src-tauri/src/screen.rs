//! 手机远程查看/控制电脑（M5-①②）
//!
//! 两件事：
//! 1. 屏幕下行：GDI `StretchBlt` 抓取整个虚拟桌面 → 缩放到目标宽度 → JPEG，
//!    按 `LTF2`（channel = screen, stream_id = 1）推给手机；
//! 2. 输入上行：手机发 `remoteinput` JSON，这里用 enigo 注入鼠标/键盘。
//!
//! 抓屏线程长期持有 GDI 句柄，避免每帧重建；输入注入放在独立线程里持有
//! `Enigo`，避免每次事件重新初始化。

use std::{
    mem::size_of,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use enigo::{Axis, Button as MouseButton, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use log::{info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, HGDIOBJ, ROP_CODE, SRCCOPY,
    },
    UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    },
};

use crate::{
    protocol,
    server_state::{ConnSender, Outbound},
};

/// 下行屏幕流标识
const STREAM_ID: u32 = 1;
/// 默认目标宽度（越大越清晰，带宽也越高）
const DEFAULT_WIDTH: u32 = 1280;
/// 默认帧率
const DEFAULT_FPS: u32 = 10;
/// JPEG 质量
const JPEG_QUALITY: u8 = 55;

#[derive(Clone, Serialize, Default)]
struct ScreenEvent {
    active: bool,
    width: u32,
    height: u32,
    fps: u32,
    frames: u64,
    bytes: u64,
    error: Option<String>,
}

pub struct ScreenShare {
    app: AppHandle,
    session: Mutex<Option<Session>>,
    input_tx: mpsc::Sender<InputEvent>,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    width: Arc<AtomicU64>,
    height: Arc<AtomicU64>,
    fps: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
}

struct Session {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

enum InputEvent {
    Move { x: f32, y: f32 },
    Tap { x: f32, y: f32, button: MouseButton },
    Button { button: MouseButton, pressed: bool },
    Scroll { dy: i32 },
    Key { key: String, mods: Vec<String> },
    Text { text: String },
}

impl ScreenShare {
    pub fn new(app: AppHandle) -> Arc<Self> {
        let (input_tx, input_rx) = mpsc::channel::<InputEvent>();
        std::thread::Builder::new()
            .name("localtype-remote-input".into())
            .spawn(move || input_loop(input_rx))
            .ok();

        Arc::new(Self {
            app,
            session: Mutex::new(None),
            input_tx,
            frames: Arc::new(AtomicU64::new(0)),
            bytes: Arc::new(AtomicU64::new(0)),
            active: Arc::new(AtomicBool::new(false)),
            width: Arc::new(AtomicU64::new(0)),
            height: Arc::new(AtomicU64::new(0)),
            fps: Arc::new(AtomicU64::new(0)),
            error: Arc::new(Mutex::new(None)),
        })
    }

    pub fn status(&self) -> serde_json::Value {
        serde_json::to_value(ScreenEvent {
            active: self.active.load(Ordering::Relaxed),
            width: self.width.load(Ordering::Relaxed) as u32,
            height: self.height.load(Ordering::Relaxed) as u32,
            fps: self.fps.load(Ordering::Relaxed) as u32,
            frames: self.frames.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            error: self.error.lock().unwrap().clone(),
        })
        .unwrap_or(serde_json::Value::Null)
    }

    /// 开始向指定设备推屏幕（width/fps 由手机或前端指定，做范围限制）
    pub fn start(&self, tx: ConnSender, fps: Option<u32>, width: Option<u32>) -> Result<(), String> {
        self.stop();

        let fps = fps.unwrap_or(DEFAULT_FPS).clamp(2, 20);
        let max_width = width.unwrap_or(DEFAULT_WIDTH).clamp(480, 1920);

        let stop = Arc::new(AtomicBool::new(false));
        let frames = self.frames.clone();
        let bytes = self.bytes.clone();
        let active = self.active.clone();
        let width_atom = self.width.clone();
        let height_atom = self.height.clone();
        let fps_atom = self.fps.clone();
        let error_atom = self.error.clone();
        let app = self.app.clone();
        let stop_flag = stop.clone();

        *self.error.lock().unwrap() = None;
        frames.store(0, Ordering::Relaxed);
        bytes.store(0, Ordering::Relaxed);
        active.store(true, Ordering::Relaxed);
        fps_atom.store(fps as u64, Ordering::Relaxed);

        let join = std::thread::Builder::new()
            .name("localtype-screen-share".into())
            .spawn(move || {
                let mut ctx = match Capture::new(max_width) {
                    Ok(ctx) => ctx,
                    Err(e) => {
                        warn!("抓屏初始化失败: {}", e);
                        let msg = serde_json::json!({
                            "type": "error",
                            "message": format!("屏幕共享失败: {}", e),
                        })
                        .to_string();
                        let _ = tx.send(Outbound::Text(msg));
                        *error_atom.lock().unwrap() = Some(e);
                        active.store(false, Ordering::Relaxed);
                        let _ = app.emit("screen-state", status_of(&active, &width_atom, &height_atom, &fps_atom, &frames, &bytes, &error_atom));
                        return;
                    }
                };

                width_atom.store(ctx.tw as u64, Ordering::Relaxed);
                height_atom.store(ctx.th as u64, Ordering::Relaxed);

                let start_msg = protocol::screen_stream_start_msg(ctx.tw as u32, ctx.th as u32, fps);
                if tx.send(Outbound::Text(start_msg)).is_err() {
                    *error_atom.lock().unwrap() = Some("手机已断开".into());
                    active.store(false, Ordering::Relaxed);
                    return;
                }

                let frame_time = Duration::from_millis((1000 / fps.max(1)) as u64);
                let mut seq: u32 = 0;
                let mut last_emit = Instant::now();
                let mut rgb = vec![0u8; (ctx.tw * ctx.th * 3) as usize];

                info!("开始共享屏幕: {}x{} @{}fps", ctx.tw, ctx.th, fps);

                while !stop_flag.load(Ordering::Relaxed) {
                    let t0 = Instant::now();
                    match ctx.capture(&mut rgb) {
                        Ok(()) => {
                            let jpeg = match encode_jpeg(&rgb, ctx.tw as u32, ctx.th as u32) {
                                Ok(j) => j,
                                Err(e) => {
                                    *error_atom.lock().unwrap() = Some(e);
                                    break;
                                }
                            };
                            let len = jpeg.len() as u64;
                            let frame = protocol::Frame::new(
                                protocol::CH_SCREEN,
                                STREAM_ID,
                                seq,
                                jpeg,
                            );
                            seq = seq.wrapping_add(1);
                            if tx.send(Outbound::Binary(frame.encode())).is_err() {
                                *error_atom.lock().unwrap() = Some("手机已断开".into());
                                break;
                            }
                            frames.fetch_add(1, Ordering::Relaxed);
                            bytes.fetch_add(len, Ordering::Relaxed);
                        }
                        Err(e) => {
                            // 锁屏/UAC 安全桌面会抓不到画面，记录但不中断
                            *error_atom.lock().unwrap() = Some(e);
                        }
                    }

                    if last_emit.elapsed() >= Duration::from_millis(500) {
                        last_emit = Instant::now();
                        let _ = app.emit(
                            "screen-state",
                            status_of(&active, &width_atom, &height_atom, &fps_atom, &frames, &bytes, &error_atom),
                        );
                    }

                    let elapsed = t0.elapsed();
                    if elapsed < frame_time {
                        std::thread::sleep(frame_time - elapsed);
                    }
                }

                active.store(false, Ordering::Relaxed);
                let _ = tx.send(Outbound::Text(protocol::screen_stream_stop_msg()));
                let _ = app.emit(
                    "screen-state",
                    status_of(&active, &width_atom, &height_atom, &fps_atom, &frames, &bytes, &error_atom),
                );
                info!("停止共享屏幕");
            })
            .map_err(|e| format!("无法启动抓屏线程: {}", e))?;

        *self.session.lock().unwrap() = Some(Session {
            stop,
            join: Some(join),
        });
        Ok(())
    }

    pub fn stop(&self) {
        let session = self.session.lock().unwrap().take();
        if let Some(Session { stop, join }) = session {
            stop.store(true, Ordering::Relaxed);
            if let Some(join) = join {
                let _ = join.join();
            }
        }
        self.active.store(false, Ordering::Relaxed);
        let _ = self.app.emit(
            "screen-state",
            status_of(
                &self.active,
                &self.width,
                &self.height,
                &self.fps,
                &self.frames,
                &self.bytes,
                &self.error,
            ),
        );
    }

    /// 处理手机发来的 `remoteinput` JSON
    pub fn input(&self, kind: &str, x: Option<f32>, y: Option<f32>, button: Option<&str>, dy: Option<f32>, key: Option<&str>, mods: Option<&Vec<String>>, text: Option<&str>) {
        let event = match kind {
            "move" => InputEvent::Move {
                x: x.unwrap_or(0.0),
                y: y.unwrap_or(0.0),
            },
            "tap" | "click" => InputEvent::Tap {
                x: x.unwrap_or(0.0),
                y: y.unwrap_or(0.0),
                button: parse_button(button),
            },
            "down" => InputEvent::Button {
                button: parse_button(button),
                pressed: true,
            },
            "up" => InputEvent::Button {
                button: parse_button(button),
                pressed: false,
            },
            "scroll" => InputEvent::Scroll {
                dy: dy.unwrap_or(0.0).round() as i32,
            },
            "key" => InputEvent::Key {
                key: key.unwrap_or("").to_string(),
                mods: mods.cloned().unwrap_or_default(),
            },
            "text" => InputEvent::Text {
                text: text.unwrap_or("").to_string(),
            },
            other => {
                warn!("未知远程输入: {}", other);
                return;
            }
        };
        let _ = self.input_tx.send(event);
    }
}

fn status_of(
    active: &Arc<AtomicBool>,
    width: &Arc<AtomicU64>,
    height: &Arc<AtomicU64>,
    fps: &Arc<AtomicU64>,
    frames: &Arc<AtomicU64>,
    bytes: &Arc<AtomicU64>,
    error: &Arc<Mutex<Option<String>>>,
) -> serde_json::Value {
    serde_json::to_value(ScreenEvent {
        active: active.load(Ordering::Relaxed),
        width: width.load(Ordering::Relaxed) as u32,
        height: height.load(Ordering::Relaxed) as u32,
        fps: fps.load(Ordering::Relaxed) as u32,
        frames: frames.load(Ordering::Relaxed),
        bytes: bytes.load(Ordering::Relaxed),
        error: error.lock().unwrap().clone(),
    })
    .unwrap_or(serde_json::Value::Null)
}

// ====== GDI 抓屏 ======

struct Capture {
    screen: windows::Win32::Graphics::Gdi::HDC,
    mem: windows::Win32::Graphics::Gdi::HDC,
    bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    tw: i32,
    th: i32,
}

impl Capture {
    fn new(max_width: u32) -> Result<Self, String> {
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);

            let scale = (max_width as f32 / vw as f32).min(1.0);
            let tw = ((vw as f32 * scale) as i32).max(2) & !1;
            let th = ((vh as f32 * scale) as i32).max(2) & !1;

            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("无法获取屏幕 DC".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.is_invalid() {
                return Err("无法创建内存 DC".into());
            }
            let bmp = CreateCompatibleBitmap(screen, tw, th);
            if bmp.is_invalid() {
                return Err("无法创建位图".into());
            }
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let _ = SetStretchBltMode(mem, HALFTONE);

            Ok(Self {
                screen,
                mem,
                bmp,
                old,
                vx,
                vy,
                vw,
                vh,
                tw,
                th,
            })
        }
    }

    /// 抓一帧并把 BGRA 转成 RGB（供 JPEG 编码）
    fn capture(&mut self, rgb: &mut [u8]) -> Result<(), String> {
        unsafe {
            let rop = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
            if !StretchBlt(
                self.mem,
                0,
                0,
                self.tw,
                self.th,
                Some(self.screen),
                self.vx,
                self.vy,
                self.vw,
                self.vh,
                rop,
            )
            .as_bool()
            {
                return Err("StretchBlt 失败（可能处于锁屏/安全桌面）".into());
            }

            // GetDIBits 要求位图未被选入 DC
            SelectObject(self.mem, self.old);

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.tw,
                    biHeight: -self.th,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra = vec![0u8; (self.tw * self.th * 4) as usize];
            let lines = GetDIBits(
                self.mem,
                self.bmp,
                0,
                self.th as u32,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(self.mem, HGDIOBJ(self.bmp.0));
            if lines == 0 {
                return Err("GetDIBits 失败".into());
            }

            let count = (self.tw * self.th) as usize;
            if rgb.len() < count * 3 {
                return Err("像素缓冲不足".into());
            }
            for i in 0..count {
                let s = i * 4;
                let d = i * 3;
                rgb[d] = bgra[s + 2];
                rgb[d + 1] = bgra[s + 1];
                rgb[d + 2] = bgra[s];
            }
            Ok(())
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem);
            let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(HWND::default()), self.screen);
        }
    }
}

fn encode_jpeg(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    use image::{codecs::jpeg::JpegEncoder, ExtendedColorType};
    let mut out = Vec::with_capacity((width * height / 4) as usize);
    let mut encoder = JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
    encoder
        .encode(rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(|e| format!("JPEG 编码失败: {}", e))?;
    Ok(out)
}

// ====== 输入注入 ======

fn input_loop(rx: mpsc::Receiver<InputEvent>) {
    let mut enigo: Option<Enigo> = None;
    while let Ok(event) = rx.recv() {
        if enigo.is_none() {
            match Enigo::new(&Settings::default()) {
                Ok(e) => enigo = Some(e),
                Err(e) => {
                    warn!("输入注入初始化失败: {:?}", e);
                    continue;
                }
            }
        }
        if let Some(engine) = enigo.as_mut() {
            apply(engine, event);
        }
    }
}

fn apply(enigo: &mut Enigo, event: InputEvent) {
    match event {
        InputEvent::Move { x, y } => {
            let (px, py) = absolute(x, y);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
        }
        InputEvent::Tap { x, y, button } => {
            let (px, py) = absolute(x, y);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
            let _ = enigo.button(button, Direction::Click);
        }
        InputEvent::Button { button, pressed } => {
            let dir = if pressed {
                Direction::Press
            } else {
                Direction::Release
            };
            let _ = enigo.button(button, dir);
        }
        InputEvent::Scroll { dy } => {
            if dy != 0 {
                let _ = enigo.scroll(dy, Axis::Vertical);
            }
        }
        InputEvent::Key { key, mods } => {
            let modifiers = parse_mods(&mods);
            for m in &modifiers {
                let _ = enigo.key(*m, Direction::Press);
            }
            if let Some(k) = parse_key(&key) {
                let _ = enigo.key(k, Direction::Click);
            }
            for m in modifiers.iter().rev() {
                let _ = enigo.key(*m, Direction::Release);
            }
        }
        InputEvent::Text { text } => {
            let _ = enigo.text(&text);
        }
    }
}

/// 归一化坐标（0..1，相对整个虚拟桌面）→ 屏幕绝对像素
fn absolute(x: f32, y: f32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        let px = vx + (x.clamp(0.0, 1.0) * vw as f32) as i32;
        let py = vy + (y.clamp(0.0, 1.0) * vh as f32) as i32;
        (px, py)
    }
}

fn parse_button(name: Option<&str>) -> MouseButton {
    match name.unwrap_or("left") {
        "right" => MouseButton::Right,
        "middle" => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

fn parse_mods(mods: &[String]) -> Vec<Key> {
    let mut out = Vec::new();
    for m in mods {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => out.push(Key::Control),
            "alt" => out.push(Key::Alt),
            "shift" => out.push(Key::Shift),
            "win" | "meta" | "cmd" | "super" => out.push(Key::Meta),
            _ => {}
        }
    }
    out
}

fn parse_key(name: &str) -> Option<Key> {
    let lower = name.to_ascii_lowercase();
    let key = match lower.as_str() {
        "enter" | "return" => Key::Return,
        "esc" | "escape" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" => Key::Insert,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "caps" | "capslock" => Key::CapsLock,
        "win" | "meta" | "cmd" => Key::Meta,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        other => {
            let mut chars = other.chars();
            let first = chars.next()?;
            if chars.next().is_none() {
                Key::Unicode(first)
            } else {
                return None;
            }
        }
    };
    Some(key)
}

