//! 全局热键（修饰键组合 / 修饰键+主键，按住说话）
//!
//! Windows 的 `RegisterHotKey` 无法注册「Ctrl+Win+Alt」这类纯修饰键组合，
//! 因此这里使用 `WH_KEYBOARD_LL` 低级键盘钩子自行判定：
//! - 纯修饰键组合：全部按下 → on_start；任一松开 → on_stop
//! - 修饰键+主键（如 Ctrl+Alt+Z）：修饰键全部按下后，主键按下 → on_start
//!   （同时吞掉主键，避免把字母输入到当前程序）；主键或任一修饰键松开 → on_stop

use std::collections::HashSet;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

use log::{info, warn};

/// 修饰键
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Modifier {
    Ctrl,
    Alt,
    Win,
    Shift,
}

const VK_TAB: u32 = 0x09;
const VK_ENTER: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;
const VK_BACKQUOTE: u32 = 0xC0;

const LETTER_LABELS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];
const DIGIT_LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const FUNCTION_LABELS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// 热键中的主键（字母 / 数字 / F1-F24 / Space / Tab / Enter / `）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainKey {
    pub vk: u32,
    pub label: &'static str,
}

/// 由虚拟键码得到展示名（同时用于校验该键是否可作为主键）
fn key_label(vk: u32) -> Option<&'static str> {
    match vk {
        0x41..=0x5A => Some(LETTER_LABELS[(vk - 0x41) as usize]),
        0x30..=0x39 => Some(DIGIT_LABELS[(vk - 0x30) as usize]),
        0x70..=0x87 => Some(FUNCTION_LABELS[(vk - 0x70) as usize]),
        VK_TAB => Some("Tab"),
        VK_ENTER => Some("Enter"),
        VK_SPACE => Some("Space"),
        VK_BACKQUOTE => Some("`"),
        _ => None,
    }
}

fn main_key(vk: u32) -> Option<MainKey> {
    key_label(vk).map(|label| MainKey { vk, label })
}

/// 解析配置中的主键部分，如 "z" / "F5" / "Space"
fn parse_main_key(part: &str) -> Option<MainKey> {
    let lower = part.trim().to_ascii_lowercase();
    match lower.as_str() {
        "" => return None,
        "space" => return main_key(VK_SPACE),
        "tab" => return main_key(VK_TAB),
        "enter" | "return" => return main_key(VK_ENTER),
        "`" | "backquote" | "grave" => return main_key(VK_BACKQUOTE),
        _ => {}
    }

    let mut chars = lower.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if ch.is_ascii_alphabetic() {
            return main_key(ch.to_ascii_uppercase() as u32);
        }
        if ch.is_ascii_digit() {
            return main_key(ch as u32);
        }
        return None;
    }

    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return main_key(0x70 + n - 1);
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub win: bool,
    pub shift: bool,
    /// 主键；为空表示纯修饰键组合
    pub key: Option<MainKey>,
}

impl Hotkey {
    /// 解析 "Ctrl+Win+Alt" / "Ctrl+Alt+Z" / "Ctrl+Shift+F8" 形式的配置
    pub fn parse(input: &str) -> Option<Self> {
        let mut hotkey = Hotkey {
            ctrl: false,
            alt: false,
            win: false,
            shift: false,
            key: None,
        };
        for part in input.split('+') {
            let part = part.trim();
            match part.to_ascii_lowercase().as_str() {
                "" => continue,
                "ctrl" | "control" => hotkey.ctrl = true,
                "alt" | "option" => hotkey.alt = true,
                "win" | "meta" | "cmd" | "super" => hotkey.win = true,
                "shift" => hotkey.shift = true,
                _ => {
                    if hotkey.key.is_some() {
                        // 只允许一个主键
                        return None;
                    }
                    hotkey.key = Some(parse_main_key(part)?);
                }
            }
        }
        hotkey.is_valid().then_some(hotkey)
    }

    pub fn modifier_count(&self) -> usize {
        [self.ctrl, self.alt, self.win, self.shift]
            .iter()
            .filter(|v| **v)
            .count()
    }

    /// 至少一个修饰键，且「有主键」或「至少两个修饰键」
    pub fn is_valid(&self) -> bool {
        self.modifier_count() >= 1 && (self.key.is_some() || self.modifier_count() >= 2)
    }

    pub fn requires(&self, m: Modifier) -> bool {
        match m {
            Modifier::Ctrl => self.ctrl,
            Modifier::Alt => self.alt,
            Modifier::Win => self.win,
            Modifier::Shift => self.shift,
        }
    }

    /// 当前按下的修饰键是否已满足组合要求
    fn modifiers_ready(&self, pressed: &HashSet<Modifier>) -> bool {
        (!self.ctrl || pressed.contains(&Modifier::Ctrl))
            && (!self.alt || pressed.contains(&Modifier::Alt))
            && (!self.win || pressed.contains(&Modifier::Win))
            && (!self.shift || pressed.contains(&Modifier::Shift))
    }

    /// 组合键展示串，主键放在最后
    fn describe(&self, pressed: &HashSet<Modifier>) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if pressed.contains(&Modifier::Ctrl) {
            parts.push("Ctrl");
        }
        if pressed.contains(&Modifier::Alt) {
            parts.push("Alt");
        }
        if pressed.contains(&Modifier::Shift) {
            parts.push("Shift");
        }
        if pressed.contains(&Modifier::Win) {
            parts.push("Win");
        }
        if let Some(k) = self.key {
            parts.push(k.label);
        }
        parts.join("+")
    }
}

pub type Callback = Box<dyn Fn() + Send + Sync>;

/// 捕获超时，避免用户点了「捕获」后忘记按键导致键盘被一直吞掉
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(8);

struct Shared {
    hotkey: Mutex<Hotkey>,
    on_start: Mutex<Option<Callback>>,
    on_stop: Mutex<Option<Callback>>,
    /// 是否处于「捕获热键」模式
    capturing: AtomicBool,
    /// 捕获模式启动后需要清空上一次按下的状态
    capture_reset: AtomicBool,
    capture_deadline: Mutex<Option<Instant>>,
    on_capture: Mutex<Option<Arc<dyn Fn(String) + Send + Sync>>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared {
        hotkey: Mutex::new(Hotkey::parse("Ctrl+Win+Alt").expect("默认热键应可解析")),
        on_start: Mutex::new(None),
        on_stop: Mutex::new(None),
        capturing: AtomicBool::new(false),
        capture_reset: AtomicBool::new(false),
        capture_deadline: Mutex::new(None),
        on_capture: Mutex::new(None),
    })
}

/// 注册热键捕获回调（由 Tauri 层注入，用于把结果推给前端）
pub fn set_capture_handler(handler: Arc<dyn Fn(String) + Send + Sync>) {
    *shared().on_capture.lock().unwrap() = Some(handler);
}

/// 进入捕获模式：下一次按下的组合键会被记录并回调（超时回传空串）
pub fn begin_capture() {
    let shared = shared();
    shared.capturing.store(true, Ordering::SeqCst);
    shared.capture_reset.store(true, Ordering::SeqCst);
    *shared.capture_deadline.lock().unwrap() = Some(Instant::now() + CAPTURE_TIMEOUT);
    info!("进入热键捕获模式");
}

/// 更新热键配置（应用运行期间可随时修改）
pub fn set_hotkey(input: &str) {
    match Hotkey::parse(input) {
        Some(hk) => {
            *shared().hotkey.lock().unwrap() = hk;
            info!("语音热键已更新: {}", input);
        }
        None => warn!("无效的热键配置: {}（保持原配置）", input),
    }
}

/// 启动热键监听线程（仅首次调用生效）
pub fn start(hotkey: &str, on_start: Callback, on_stop: Callback) {
    let shared = shared();
    set_hotkey(hotkey);
    *shared.on_start.lock().unwrap() = Some(on_start);
    *shared.on_stop.lock().unwrap() = Some(on_stop);

    #[cfg(target_os = "windows")]
    {
        std::thread::Builder::new()
            .name("localtype-hotkey".into())
            .spawn(platform::run_hook_thread)
            .expect("启动热键线程失败");
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;

    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_ESCAPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION,
        KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    const LLKHF_INJECTED_FLAG: u32 = 0x10;

    fn normalize(vk: u32) -> Option<Modifier> {
        match vk {
            0x11 | 0xA2 | 0xA3 => Some(Modifier::Ctrl),
            0x12 | 0xA4 | 0xA5 => Some(Modifier::Alt),
            0x5B | 0x5C => Some(Modifier::Win),
            0x10 | 0xA0 | 0xA1 => Some(Modifier::Shift),
            _ => None,
        }
    }

    struct HookState {
        pressed: HashSet<Modifier>,
        active: bool,
        win_swallowed: bool,
        /// 主键是否处于按下状态（防长按重复触发）
        main_down: bool,
        /// 主键按下时被吞掉，松开时也需要吞掉
        main_swallowed: bool,
        /// 捕获模式：当前按住的虚拟键码
        capture_held: HashSet<u32>,
        capture_mods: HashSet<Modifier>,
        capture_key: Option<MainKey>,
    }

    impl HookState {
        fn clear_capture(&mut self) {
            self.capture_held.clear();
            self.capture_mods.clear();
            self.capture_key = None;
        }
    }

    thread_local! {
        static STATE: std::cell::RefCell<HookState> = std::cell::RefCell::new(HookState {
            pressed: HashSet::new(),
            active: false,
            win_swallowed: false,
            main_down: false,
            main_swallowed: false,
            capture_held: HashSet::new(),
            capture_mods: HashSet::new(),
            capture_key: None,
        });
    }

    fn close_start_menu() {
        // Win 键被吞掉时可能不会打开开始菜单；若已打开则发送 Esc 关闭，避免抢焦点
        unsafe {
            keybd_event(VK_ESCAPE.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_ESCAPE.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }

    /// 结束捕获并把结果回传（非法组合回传空串）
    fn finish_capture(st: &mut HookState) {
        let shared = shared();
        let probe = Hotkey {
            ctrl: st.capture_mods.contains(&Modifier::Ctrl),
            alt: st.capture_mods.contains(&Modifier::Alt),
            win: st.capture_mods.contains(&Modifier::Win),
            shift: st.capture_mods.contains(&Modifier::Shift),
            key: st.capture_key,
        };
        // 非法组合回传空串，由前端提示重试
        let text = if probe.is_valid() {
            probe.describe(&st.capture_mods)
        } else {
            String::new()
        };
        st.clear_capture();
        shared.capturing.store(false, Ordering::SeqCst);
        *shared.capture_deadline.lock().unwrap() = None;
        if text.is_empty() {
            info!("捕获失败：组合不完整或不受支持");
        } else {
            info!("捕获到热键: {}", text);
        }
        if let Some(cb) = shared.on_capture.lock().unwrap().as_ref() {
            cb(text);
        }
    }

    /// 捕获模式：吞掉所有按键，全部松开后上报「修饰键(+主键)」
    fn handle_capture(vk: u32, is_down: bool) -> bool {
        let shared = shared();

        // 超时保护：避免键盘被永久吞掉
        let expired = {
            let deadline = *shared.capture_deadline.lock().unwrap();
            match deadline {
                Some(d) => Instant::now() > d,
                None => true,
            }
        };
        if expired {
            shared.capturing.store(false, Ordering::SeqCst);
            *shared.capture_deadline.lock().unwrap() = None;
            STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.clear_capture();
                st.pressed.clear();
            });
            if let Some(cb) = shared.on_capture.lock().unwrap().as_ref() {
                cb(String::new());
            }
            // 超时后不再吞键，恢复正常逻辑
            return false;
        }

        STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            if shared.capture_reset.swap(false, Ordering::SeqCst) {
                st.pressed.clear();
                st.active = false;
                st.win_swallowed = false;
                st.main_down = false;
                st.main_swallowed = false;
                st.clear_capture();
            }

            if is_down {
                st.capture_held.insert(vk);
                match normalize(vk) {
                    Some(m) => {
                        st.pressed.insert(m);
                        st.capture_mods.insert(m);
                    }
                    None => {
                        if st.capture_key.is_none() {
                            if let Some(k) = main_key(vk) {
                                st.capture_key = Some(k);
                            }
                        }
                    }
                }
            } else {
                st.capture_held.remove(&vk);
                if let Some(m) = normalize(vk) {
                    st.pressed.remove(&m);
                }
                if st.capture_held.is_empty() {
                    finish_capture(&mut st);
                }
            }

            // 捕获期间吞掉所有按键，避免输入到当前窗口
            true
        })
    }

    fn handle_key(vk: u32, is_down: bool) -> bool {
        let shared = shared();
        if shared.capturing.load(Ordering::SeqCst) {
            return handle_capture(vk, is_down);
        }

        let hotkey = shared.hotkey.lock().unwrap().clone();
        let modifier = normalize(vk);
        let is_main = hotkey.key.map(|k| k.vk == vk).unwrap_or(false);
        if modifier.is_none() && !is_main {
            return false;
        }

        STATE.with(|cell| {
            let mut st = cell.borrow_mut();
            let mut swallow = false;

            if is_down {
                match modifier {
                    Some(m) => {
                        // 防止长按重复触发
                        let already = st.pressed.contains(&m);
                        st.pressed.insert(m);

                        // 组合里含 Win 时，只要 Ctrl 或 Alt 已按下就吞掉 Win：
                        // 1) 避免弹出开始菜单；2) 避免微信输入法/微信的 Ctrl+Win 全局热键被触发
                        if hotkey.win
                            && m == Modifier::Win
                            && (st.pressed.contains(&Modifier::Ctrl)
                                || st.pressed.contains(&Modifier::Alt)
                                || st.active)
                        {
                            st.win_swallowed = true;
                            swallow = true;
                        }

                        // 纯修饰键组合：修饰键齐了就触发
                        if hotkey.key.is_none()
                            && !st.active
                            && !already
                            && hotkey.modifiers_ready(&st.pressed)
                        {
                            st.active = true;
                            let need_close_start_menu = hotkey.win && !st.win_swallowed;
                            drop(st);
                            if need_close_start_menu {
                                close_start_menu();
                            }
                            if let Some(cb) = shared.on_start.lock().unwrap().as_ref() {
                                cb();
                            }
                            return swallow;
                        }
                    }
                    None => {
                        // 主键：修饰键已满足时触发，并吞掉按键避免输入到当前窗口
                        let already = st.main_down;
                        st.main_down = true;
                        if !st.active && !already && hotkey.modifiers_ready(&st.pressed) {
                            st.active = true;
                            st.main_swallowed = true;
                            swallow = true;
                            let need_close_start_menu = hotkey.win && !st.win_swallowed;
                            drop(st);
                            if need_close_start_menu {
                                close_start_menu();
                            }
                            if let Some(cb) = shared.on_start.lock().unwrap().as_ref() {
                                cb();
                            }
                            return swallow;
                        }
                    }
                }
            } else {
                match modifier {
                    Some(m) => {
                        if m == Modifier::Win && st.win_swallowed {
                            st.win_swallowed = false;
                            swallow = true;
                        }
                        st.pressed.remove(&m);

                        if st.active && hotkey.requires(m) {
                            st.active = false;
                            drop(st);
                            if let Some(cb) = shared.on_stop.lock().unwrap().as_ref() {
                                cb();
                            }
                            return swallow;
                        }
                    }
                    None => {
                        if is_main && st.main_down {
                            st.main_down = false;
                            if st.main_swallowed {
                                st.main_swallowed = false;
                                swallow = true;
                            }
                            if st.active {
                                st.active = false;
                                drop(st);
                                if let Some(cb) = shared.on_stop.lock().unwrap().as_ref() {
                                    cb();
                                }
                                return swallow;
                            }
                        }
                    }
                }
            }

            swallow
        })
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let data = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            if data.flags.0 & LLKHF_INJECTED_FLAG == 0 {
                let is_down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let is_up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
                if is_down || is_up {
                    // 注意：回调中会获取锁并调用用户回调，用户回调只做轻量转发
                    if handle_key(data.vkCode, is_down) {
                        return LRESULT(1);
                    }
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    pub fn run_hook_thread() {
        unsafe {
            let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) {
                Ok(h) => h,
                Err(e) => {
                    warn!("安装键盘钩子失败: {}", e);
                    return;
                }
            };
            info!("语音热键钩子已启动");

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                // 钩子回调在消息循环中派发，无需额外处理
            }
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}
