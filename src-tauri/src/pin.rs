//! 把圖片釘到螢幕：每張是一個無邊框、置頂的小視窗（pin.html），可以拖曳、滾輪縮放、Esc 或雙擊關閉。
//!
//! 第二期只釘圖片；文字、顏色、重開後還原、滑鼠穿透是第三期。

use crate::state::AppState;
use crate::platform;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

/// 釘圖預設最長邊（邏輯像素）。比這大的截圖先縮小，滾輪可以再放大。
const MAX_SIDE: f64 = 480.0;
const MIN_SIDE: f64 = 80.0;

/// 依圖片像素與螢幕縮放比例，算出視窗的邏輯大小。Retina 截圖是 2 倍像素，除以 2 才是原本看到的大小。
pub fn fit_size(px_w: u32, px_h: u32, scale: f64) -> (f64, f64) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (mut w, mut h) = (px_w.max(1) as f64 / scale, px_h.max(1) as f64 / scale);
    let longest = w.max(h);
    if longest > MAX_SIDE {
        let k = MAX_SIDE / longest;
        w *= k;
        h *= k;
    }
    // 太小的圖放大到短邊至少 MIN_SIDE，但長邊不超過 MAX_SIDE 的兩倍（很細長的截圖）
    let (shortest, longest) = (w.min(h), w.max(h));
    if shortest < MIN_SIDE {
        let k = (MIN_SIDE / shortest).min(2.0 * MAX_SIDE / longest).max(1.0);
        w *= k;
        h *= k;
    }
    (w.round(), h.round())
}

pub fn open(app: &AppHandle, id: i64) -> Result<String, String> {
    let state = app.state::<AppState>();
    let clip = state.store().get(id).map_err(|e| format!("{e:#}"))?.ok_or("找不到這筆紀錄")?;
    let img = match (&clip.kind, &clip.image) {
        (pastes_core::Kind::Image, Some(img)) => img.clone(),
        _ => return Err("目前只能釘圖片；文字和顏色在第三期加入".into()),
    };
    let n = {
        let mut rt = state.rt();
        rt.pin_seq += 1;
        rt.pin_seq
    };
    let label = format!("pin-{n}");

    // 放在滑鼠所在的螢幕中央，多張時往右下錯開
    let (mut x, mut y, mut scale) = (200.0, 160.0, 1.0);
    let open_now = state.rt().pins.len() as f64;
    if let Ok(cursor) = app.cursor_position() {
        if let Ok(Some(mon)) = app.monitor_from_point(cursor.x, cursor.y) {
            scale = mon.scale_factor();
            let pos = mon.position().to_logical::<f64>(scale);
            let size = mon.size().to_logical::<f64>(scale);
            let (w, h) = fit_size(img.width, img.height, scale);
            x = pos.x + (size.width - w) / 2.0 + open_now * 28.0;
            y = pos.y + (size.height - h) / 2.5 + open_now * 28.0;
        }
    }
    let (w, h) = fit_size(img.width, img.height, scale);

    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("pin.html".into()))
        .title("pastes 釘圖")
        .inner_size(w, h)
        .min_inner_size(40.0, 40.0)
        .position(x, y)
        .decorations(false)
        .resizable(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .shadow(true)
        .focused(false)
        .build()
        .map_err(|e| format!("無法建立釘圖視窗：{e}"))?;
    let _ = win.set_size(LogicalSize::new(w, h));
    let _ = win.set_position(LogicalPosition::new(x, y));
    state.rt().pins.insert(label.clone(), id);
    let w2 = win.clone();
    let _ = app.run_on_main_thread(move || platform::float_window(&w2, platform::LEVEL_PIN));
    crate::tray::refresh(app);
    Ok(label)
}

pub fn close_all(app: &AppHandle) {
    let labels: Vec<String> = app.state::<AppState>().rt().pins.keys().cloned().collect();
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.destroy();
        }
    }
    app.state::<AppState>().rt().pins.clear();
    crate::tray::refresh(app);
}

#[cfg(test)]
mod tests {
    use super::fit_size;

    #[test]
    fn sizes() {
        assert_eq!(fit_size(2880, 1800, 2.0), (480.0, 300.0), "Retina 全螢幕截圖縮到最長邊 480");
        assert_eq!(fit_size(400, 300, 2.0), (200.0, 150.0), "小截圖照原本看到的大小");
        assert_eq!(fit_size(1000, 40, 1.0), (960.0, 38.0), "很細長的圖長邊最多 960");
        let (w, h) = fit_size(100, 100, 1.0);
        assert_eq!((w, h), (100.0, 100.0));
        let (_, h) = fit_size(30, 10, 1.0);
        assert_eq!(h, 80.0, "太小的圖放大到至少 80");
    }
}
