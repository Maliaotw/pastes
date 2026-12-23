//! 平台相關的剪貼簿與鍵盤操作。介面在這裡統一，實作依作業系統切換。

use pastes_core::AppInfo;

#[derive(Debug, Clone)]
pub struct Frontmost {
    pub app: AppInfo,
    pub pid: i32,
    /// 前景就是 pastes 自己（例如面板開著時）。
    pub is_self: bool,
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(not(target_os = "macos"))]
pub use other::*;

/// 讓 Tauri 視窗蓋在全螢幕 App 上（macOS）；其他平台不做事。必須在主執行緒呼叫。
pub fn float_window<R: tauri::Runtime>(win: &tauri::WebviewWindow<R>, level: isize) {
    #[cfg(target_os = "macos")]
    if let Ok(ptr) = win.ns_window() {
        float_over_fullscreen(ptr, level);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (win, level);
}
