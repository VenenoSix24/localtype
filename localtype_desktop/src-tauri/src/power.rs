//! 电源与音量（M5-③）
//!
//! 只做「睡眠 / 休眠 / 锁屏」和系统主音量，不做关机与注销（用户明确要求）。
//! 睡眠/休眠前需要启用 `SeShutdownPrivilege`（普通用户默认是禁用状态）。

use log::{info, warn};

#[cfg(windows)]
use windows::{
    core::{w, Result as WinResult},
    Win32::{
        Foundation::{CloseHandle, HANDLE, LUID},
        Media::Audio::{
            eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
            MMDeviceEnumerator,
        },
        Security::{
            AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
            Power::SetSuspendState,
            Shutdown::LockWorkStation,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
};

/// 睡眠：内存保持供电，唤醒快
pub fn sleep() -> Result<(), String> {
    suspend(false)
}

/// 休眠：写入磁盘后断电，唤醒慢但省电
pub fn hibernate() -> Result<(), String> {
    suspend(true)
}

pub fn lock() -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        LockWorkStation().map_err(|e| format!("锁屏失败: {}", e))?;
    }
    info!("已锁屏");
    Ok(())
}

#[cfg(windows)]
fn suspend(hibernate: bool) -> Result<(), String> {
    unsafe {
        enable_shutdown_privilege().map_err(|e| format!("启用休眠权限失败: {}", e))?;
    }
    info!("{}", if hibernate { "休眠" } else { "睡眠" });
    // SetSuspendState 会阻塞到系统唤醒，需要放到独立线程
    std::thread::spawn(move || {
        #[cfg(windows)]
        unsafe {
            let ok = SetSuspendState(hibernate, false, false);
            if !ok {
                warn!("SetSuspendState 返回失败（hibernate={}）", hibernate);
            }
        }
    });
    Ok(())
}

#[cfg(windows)]
unsafe fn enable_shutdown_privilege() -> WinResult<()> {
    let mut token = HANDLE::default();
    OpenProcessToken(
        GetCurrentProcess(),
        TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
        &mut token,
    )?;

    let mut luid = LUID::default();
    let lookup = LookupPrivilegeValueW(None, w!("SeShutdownPrivilege"), &mut luid);
    if let Err(e) = lookup {
        let _ = CloseHandle(token);
        return Err(e);
    }

    let mut state = TOKEN_PRIVILEGES::default();
    state.PrivilegeCount = 1;
    state.Privileges[0].Luid = luid;
    state.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;

    let result = AdjustTokenPrivileges(token, false, Some(&state), 0, None, None);
    let _ = CloseHandle(token);
    result
}

#[cfg(not(windows))]
fn suspend(_hibernate: bool) -> Result<(), String> {
    Err("当前平台不支持".into())
}

// ====== 系统主音量 ======

#[derive(Clone, Debug, serde::Serialize)]
pub struct VolumeState {
    pub level: f32,
    pub muted: bool,
}

#[cfg(windows)]
fn with_endpoint_volume<T>(f: impl FnOnce(&IAudioEndpointVolume) -> T) -> Result<T, String> {
    unsafe {
        // 命令可能在工作线程执行，重复初始化是安全的（返回 RPC_E_CHANGED_MODE 时忽略）
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> WinResult<T> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            Ok(f(&volume))
        })();
        CoUninitialize();
        result.map_err(|e| format!("音量控制失败: {}", e))
    }
}

pub fn get_volume() -> Result<VolumeState, String> {
    #[cfg(windows)]
    {
        return with_endpoint_volume(|v| unsafe {
            let level = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            let muted = v.GetMute().map(|m| m.as_bool()).unwrap_or(false);
            VolumeState { level, muted }
        });
    }
    #[cfg(not(windows))]
    Err("当前平台不支持".into())
}

/// 设置音量（0..100）与可选的静音状态
pub fn set_volume(percent: f32, mute: Option<bool>) -> Result<VolumeState, String> {
    #[cfg(windows)]
    {
        let level = (percent / 100.0).clamp(0.0, 1.0);
        return with_endpoint_volume(|v| unsafe {
            let _ = v.SetMasterVolumeLevelScalar(level, std::ptr::null());
            if let Some(m) = mute {
                let _ = v.SetMute(m, std::ptr::null());
            }
            let level = v.GetMasterVolumeLevelScalar().unwrap_or(level);
            let muted = v.GetMute().map(|x| x.as_bool()).unwrap_or(false);
            VolumeState { level, muted }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (percent, mute);
        Err("当前平台不支持".into())
    }
}
