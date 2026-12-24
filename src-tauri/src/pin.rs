//! 把圖片釘到螢幕：每張是一個無邊框、置頂的小視窗（pin.html），可以拖曳、滾輪縮放、Esc 或雙擊關閉。
//!
//! 第三期起也能釘文字與顏色（卡片）；⌥＋滾輪調透明度；選單列可以切換滑鼠穿透；開著的釘圖存在資料庫，重開 App 會還原。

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

/// 開著的一張釘圖：位置與大小（邏輯像素）、透明度。存進資料庫，下次開 App 還原。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Geom {
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default = "one")]
    pub alpha: f64,
}
fn one() -> f64 {
    1.0
}

/// 資料庫 settings 表裡存開著的釘圖的鍵。
const OPEN_KEY: &str = "open_pins";

/// 文字卡片的大小：寬固定，高依行數估算。
pub fn text_card_size(body: &str) -> (f64, f64) {
    const W: f64 = 320.0;
    // 每行約 22 個中文字寬；英數算半個
    let per_line = 22.0;
    let lines: f64 = body
        .lines()
        .take(40)
        .map(|l| {
            let width: f64 = l.chars().map(|c| if c.is_ascii() { 0.5 } else { 1.0 }).sum();
            (width / per_line).ceil().max(1.0)
        })
        .sum::<f64>()
        .max(1.0);
    let h = (lines * 20.0 + 28.0).clamp(56.0, 420.0);
    (W, h.round())
}

pub fn open(app: &AppHandle, id: i64) -> Result<String, String> {
    open_with(app, id, None)
}

fn open_with(app: &AppHandle, id: i64, geom: Option<Geom>) -> Result<String, String> {
    let state = app.state::<AppState>();
    let clip = state.store().get(id).map_err(|e| format!("{e:#}"))?.ok_or("找不到這筆紀錄")?;
    let n = {
        let mut rt = state.rt();
        rt.pin_seq += 1;
        rt.pin_seq
    };
    let label = format!("pin-{n}");

    // 放在滑鼠所在的螢幕中央，多張時往右下錯開
    let (mut x, mut y, mut scale) = (200.0, 160.0, 1.0);
    let open_now = state.rt().pins.len() as f64;
    let screen = crate::capture::cursor_screen(app).map(|(sx, sy, sw, sh, s)| {
        scale = s;
        (sx, sy, sw, sh)
    });
    let (w, h) = match (&clip.kind, &clip.image) {
        (pastes_core::Kind::Image, Some(img)) => fit_size(img.width, img.height, scale),
        (pastes_core::Kind::Image, None) => return Err("這張圖片的檔案不見了".into()),
        (pastes_core::Kind::Color, _) => (180.0, 110.0),
        _ => text_card_size(&clip.body),
    };
    if let Some((sx, sy, sw, sh)) = screen {
        x = sx + (sw - w) / 2.0 + open_now * 28.0;
        y = sy + (sh - h) / 2.5 + open_now * 28.0;
    }
    let (x, y, w, h, alpha) = match geom {
        Some(g) => (g.x, g.y, g.w.max(40.0), g.h.max(40.0), g.alpha),
        None => (x, y, w, h, 1.0),
    };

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
    let through = {
        let mut rt = state.rt();
        rt.pins.insert(label.clone(), id);
        rt.pin_alpha.insert(label.clone(), alpha);
        rt.pins_click_through
    };
    if through {
        let _ = win.set_ignore_cursor_events(true);
    }
    let w2 = win.clone();
    let _ = app.run_on_main_thread(move || {
        platform::float_window(&w2, platform::LEVEL_PIN);
        if alpha < 1.0 {
            platform::set_alpha(&w2, alpha);
        }
    });
    crate::tray::refresh(app);
    save_soon(app);
    Ok(label)
}

/// 調整一張釘圖的透明度（⌥＋滾輪），回傳新的值。
pub fn change_alpha(app: &AppHandle, label: &str, delta: f64) -> Result<f64, String> {
    let win = app.get_webview_window(label).ok_or("找不到這張釘圖")?;
    let a = {
        let state = app.state::<AppState>();
        let mut rt = state.rt();
        let a = rt.pin_alpha.get(label).copied().unwrap_or(1.0);
        let a = ((a + delta).clamp(0.2, 1.0) * 100.0).round() / 100.0;
        rt.pin_alpha.insert(label.to_string(), a);
        a
    };
    let _ = app.run_on_main_thread(move || platform::set_alpha(&win, a));
    save_soon(app);
    Ok(a)
}

/// 滑鼠穿透：開了以後所有釘圖都點不到，滑鼠直接操作底下的視窗；之後新開的釘圖也一樣。從選單列關掉。
pub fn set_click_through(app: &AppHandle, on: bool) {
    let labels: Vec<String> = {
        let state = app.state::<AppState>();
        let mut rt = state.rt();
        rt.pins_click_through = on;
        rt.pins.keys().cloned().collect()
    };
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.set_ignore_cursor_events(on);
        }
    }
    crate::tray::refresh(app);
}

/// 目前開著的釘圖的位置、大小、透明度。
pub fn snapshot(app: &AppHandle) -> Vec<Geom> {
    let state = app.state::<AppState>();
    let (pins, alphas): (Vec<(String, i64)>, std::collections::HashMap<String, f64>) = {
        let rt = state.rt();
        let mut v: Vec<(String, i64)> = rt.pins.iter().map(|(k, v)| (k.clone(), *v)).collect();
        // 依開啟順序，還原時疊放順序一樣
        v.sort_by_key(|(k, _)| k.trim_start_matches("pin-").parse::<u64>().unwrap_or(0));
        (v, rt.pin_alpha.clone())
    };
    let mut out = Vec::new();
    for (label, id) in pins {
        let Some(win) = app.get_webview_window(&label) else { continue };
        let scale = win.scale_factor().unwrap_or(1.0);
        let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) else { continue };
        let pos = pos.to_logical::<f64>(scale);
        let size = size.to_logical::<f64>(scale);
        out.push(Geom { id, x: pos.x, y: pos.y, w: size.width, h: size.height, alpha: alphas.get(&label).copied().unwrap_or(1.0) });
    }
    out
}

/// 把開著的釘圖存進資料庫。結束 App 時不存：結束前視窗會一張張關掉，存了下次就沒有釘圖可以還原。
pub fn save(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.rt().quitting {
        return;
    }
    let geoms = snapshot(app);
    let json = serde_json::to_string(&geoms).unwrap_or_else(|_| "[]".into());
    let res = state.store().set_value(OPEN_KEY, &json);
    if let Err(e) = res {
        eprintln!("[pastes] 釘圖位置存不進資料庫：{e:#}");
    }
}

/// 拖曳、縮放時事件很多，等 400ms 沒有新的變動才存一次。
pub fn save_soon(app: &AppHandle) {
    let gen = {
        let state = app.state::<AppState>();
        let mut rt = state.rt();
        rt.pin_save_gen += 1;
        rt.pin_save_gen
    };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        if app.state::<AppState>().rt().pin_save_gen == gen {
            save(&app);
        }
    });
}

/// 開 App 時把上次開著的釘圖放回去。紀錄已經刪掉的跳過；位置已經不在任何螢幕上的移回滑鼠所在螢幕。
pub fn restore(app: &AppHandle) {
    let state = app.state::<AppState>();
    let raw = state.store().value(OPEN_KEY).ok().flatten().unwrap_or_default();
    let geoms: Vec<Geom> = serde_json::from_str(&raw).unwrap_or_default();
    if geoms.is_empty() {
        return;
    }
    let screens: Vec<(f64, f64, f64, f64)> = crate::capture::monitors(app)
        .iter()
        .map(|m| {
            let s = m.scale_factor();
            let p = m.position().to_logical::<f64>(s);
            let z = m.size().to_logical::<f64>(s);
            (p.x, p.y, z.width, z.height)
        })
        .collect();
    let mut opened = 0;
    for g in geoms {
        let visible = screens.is_empty() || screens.iter().any(|&(sx, sy, sw, sh)| g.x + 40.0 > sx && g.x < sx + sw - 40.0 && g.y + 20.0 > sy && g.y < sy + sh - 20.0);
        let geom = if visible { Some(g) } else { None };
        match open_with(app, g.id, geom) {
            Ok(_) => opened += 1,
            Err(e) => eprintln!("[pastes] 還原釘圖 {} 略過：{e}", g.id),
        }
    }
    if opened > 0 {
        eprintln!("[pastes] 還原 {opened} 張釘圖");
    }
}

/// 把剪貼簿現在的內容釘到螢幕（預設 F3）。先照常記錄（已經記過的會對到同一筆），再釘那一筆。
pub fn pin_clipboard(app: &AppHandle) -> Result<String, String> {
    let state = app.state::<AppState>();
    let mut cap = platform::read_capture();
    // 密碼管理器標成機密的內容不會被讀出來，看起來是空的：先講清楚原因
    if cap.types.iter().any(|t| pastes_core::privacy::CONCEALED_TYPES.iter().any(|c| c.eq_ignore_ascii_case(t))) {
        return Err("剪貼簿的內容標成機密（例如密碼管理器），不能釘".into());
    }
    if cap.is_empty() {
        return Err("剪貼簿是空的，沒有東西可以釘".into());
    }
    if let Some(front) = platform::frontmost() {
        cap.source = front.app;
    }
    cap.at_ms = pastes_core::store::now_ms();
    let settings = state.store().settings().unwrap_or_default();
    // 隱私規則照樣適用：機密格式、不記錄的 App 不能因為釘圖就寫進資料庫（暫停中仍可以釘：這是主動的操作）
    let guard = pastes_core::privacy::Guard { excluded_apps: &settings.excluded_apps, paused: false, ignore_next: false };
    match pastes_core::privacy::decide(&cap, &guard) {
        pastes_core::privacy::Decision::Record => {}
        _ => return Err("剪貼簿的內容來自不記錄的 App 或是機密內容，不能釘".into()),
    }
    let max = settings.max_image_mb as usize * 1_048_576;
    let rec = state.store().record(&cap, max).map_err(|e| format!("{e:#}"))?;
    open(app, rec.id)
}

pub fn close_all(app: &AppHandle) {
    let labels: Vec<String> = app.state::<AppState>().rt().pins.keys().cloned().collect();
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.destroy();
        }
    }
    {
        let state = app.state::<AppState>();
        let mut rt = state.rt();
        rt.pins.clear();
        rt.pin_alpha.clear();
    }
    crate::tray::refresh(app);
    save(app);
}

#[cfg(test)]
mod tests {
    use super::{fit_size, text_card_size, Geom};

    #[test]
    fn text_cards() {
        assert_eq!(text_card_size("hi"), (320.0, 56.0), "一行文字用最小高度");
        let (_, h) = text_card_size(&"一二三四五六七八九十".repeat(10));
        assert_eq!(h, 128.0, "100 個中文字折成 5 行");
        let (_, h) = text_card_size(&"line\n".repeat(200));
        assert_eq!(h, 420.0, "很長的文字有上限，卡片裡可以捲動");
    }

    #[test]
    fn geom_json() {
        let g: Vec<Geom> = serde_json::from_str(r#"[{"id":3,"x":10,"y":20,"w":300,"h":200}]"#).unwrap();
        assert_eq!(g[0].alpha, 1.0, "舊資料沒有透明度時當作不透明");
    }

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
