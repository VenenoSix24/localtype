//! 桌面端「全局语音状态指示」
//!
//! 屏幕底部中央的一个小圆图标，任何程序在前台都能看到：
//! - 灰色：已按下热键，正在等待手机（尚未确认录音）
//! - 绿色闪烁：手机已开始录音 / 正在识别（语音正常工作）
//! - 红色：失败（未连接、手机无响应、识别失败等）
//!
//! 窗口无边框、置顶、鼠标穿透、不占任务栏，空闲时自动隐藏。

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use log::warn;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};

/// 灰色：等待手机
pub const GRAY: &str = "gray";
/// 绿色闪烁：语音正常工作中
pub const GREEN: &str = "green";
/// 红色：失败
pub const RED: &str = "red";

/// 每次状态变化自增，保证旧的隐藏定时器不会关掉新的提示
static TOKEN: AtomicU64 = AtomicU64::new(0);

const WINDOW_LABEL: &str = "overlay";
const WINDOW_SIZE: f64 = 96.0;

/// 创建提示窗口（隐藏状态，等待首次 set_state）
pub fn init(app: &AppHandle) {
    if app.get_webview_window(WINDOW_LABEL).is_some() {
        return;
    }
    let result = WebviewWindowBuilder::new(
        app,
        WINDOW_LABEL,
        WebviewUrl::App("overlay.html".into()),
    )
    .title("LocalType 状态")
    .inner_size(WINDOW_SIZE, WINDOW_SIZE)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .focused(false)
    .resizable(false)
    .shadow(false)
    .visible(false)
    .build();

    match result {
        Ok(win) => {
            // 鼠标穿透，绝不挡住用户操作
            let _ = win.set_ignore_cursor_events(true);
        }
        Err(e) => warn!("创建状态指示窗口失败: {}", e),
    }
}

/// 更新图标状态；`hide_after_ms` 为 Some 时在指定时间后自动隐藏
pub fn set_state(app: &AppHandle, state: &str, hide_after_ms: Option<u64>) {
    let Some(win) = app.get_webview_window(WINDOW_LABEL) else {
        return;
    };

    position_bottom_center(app, &win);
    let _ = win.show();
    let payload = serde_json::json!({ "state": state }).to_string();
    let _ = win.eval(format!("window.setOverlay && window.setOverlay({payload});"));

    let token = TOKEN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(ms) = hide_after_ms {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            if TOKEN.load(Ordering::SeqCst) != token {
                return;
            }
            if let Some(win) = app.get_webview_window(WINDOW_LABEL) {
                let _ = win.eval("window.hideOverlay && window.hideOverlay();".to_string());
                tokio::time::sleep(Duration::from_millis(220)).await;
                if TOKEN.load(Ordering::SeqCst) == token {
                    let _ = win.hide();
                }
            }
        });
    }
}

/// 立即隐藏（会话异常结束时兜底）
pub fn hide(app: &AppHandle) {
    TOKEN.fetch_add(1, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window(WINDOW_LABEL) {
        let _ = win.eval("window.hideOverlay && window.hideOverlay();".to_string());
        let _ = win.hide();
    }
}

/// 设备连接/断开：绿色 1.5s / 红色 1.8s
pub fn show_connection(app: &AppHandle, connected: bool, _name: &str) {
    if connected {
        set_state(app, GREEN, Some(1500));
    } else {
        set_state(app, RED, Some(1800));
    }
}

fn position_bottom_center(app: &AppHandle, win: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let scale = monitor.scale_factor();
        let size = win
            .outer_size()
            .unwrap_or_else(|_| PhysicalSize::new(WINDOW_SIZE as u32, WINDOW_SIZE as u32));
        let x = monitor.position().x
            + ((monitor.size().width as i32 - size.width as i32) / 2).max(0);
        let y = monitor.position().y + monitor.size().height as i32
            - size.height as i32
            - (96.0 * scale) as i32;
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
}
