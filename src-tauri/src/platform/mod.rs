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

/// 視窗整體透明度（0.2～1）。macOS 用 NSWindow.alphaValue，連陰影一起變淡；其他系統不支援。必須在主執行緒呼叫。
pub fn set_alpha<R: tauri::Runtime>(win: &tauri::WebviewWindow<R>, alpha: f64) {
    #[cfg(target_os = "macos")]
    if let Ok(ptr) = win.ns_window() {
        if !ptr.is_null() {
            let w: &objc2_app_kit::NSWindow = unsafe { &*(ptr as *const objc2_app_kit::NSWindow) };
            w.setAlphaValue(alpha.clamp(0.2, 1.0));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (win, alpha);
}
