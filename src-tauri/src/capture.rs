//! 第三期 B：框選截圖（Snipaste 式）。
//!
//! 按快捷鍵（預設 ⌃⇧⌘A）時，先把每個螢幕截成一張圖（系統的 screencapture，原始解析度），
//! 再在每個螢幕開一個蓋滿整個螢幕的框選層（capture.html），背景就是剛截的圖，看起來像畫面凍結。
//! 在框選層裡框範圍、標註，按 ↵／⌘C 複製、⌘T 釘圖、⌘S 存檔、Esc 取消。
//! 框選層用和快速面板一樣的視窗設定（NSPanel、層級 1000），全螢幕 App 上也看得到。
//!
//! 截圖需要「螢幕與系統錄音」權限。驗證時用 `PASTES_CAPTURE_IMAGE=<png>` 代替真的截圖（不需要權限）。

use crate::platform;
use crate::state::AppState;
use pastes_core::{AppInfo, Capture, ImageData};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

/// 一個螢幕的框選層。座標都是全域的邏輯像素（左上角原點，和 screencapture -R 一樣）。
#[derive(Serialize, Clone, Debug)]
pub struct Screen {
    pub index: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    #[serde(skip)]
    pub file: PathBuf,
    /// 這個螢幕上看得到的視窗（相對這個螢幕左上角），由前到後；游標停在上面就框那個視窗
    pub windows: Vec<[f64; 4]>,
}

const PREFIX: &str = "cap-";

pub fn is_capture_window(label: &str) -> bool {
    label.starts_with(PREFIX)
}

fn tmp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("pastes-capture-{}", std::process::id()))
}

/// 存檔資料夾：PASTES_CAPTURE_SAVE_DIR，否則設定的資料夾，否則桌面（和 macOS 截圖一樣）。
fn save_dir(setting: &str) -> PathBuf {
    if let Some(d) = std::env::var_os("PASTES_CAPTURE_SAVE_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let s = setting.trim();
    if s.is_empty() {
        home.join("Desktop")
    } else if let Some(rest) = s.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(s)
    }
}

/// 開始框選。已經在框選中就不做事。
pub fn start(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if !state.rt().capture.is_empty() {
        eprintln!("[pastes] 框選截圖已經開著");
        return Ok(());
    }
    let fake = std::env::var_os("PASTES_CAPTURE_IMAGE").filter(|s| !s.is_empty()).map(PathBuf::from);
    if fake.is_none() && !platform::screen_capture_allowed() {
        platform::request_screen_capture();
        let msg = "框選截圖需要「螢幕與系統錄音」權限：在系統設定打開 pastes，再按一次快捷鍵。".to_string();
        state.rt().last_note = Some(msg.clone());
        crate::tray::refresh(app);
        return Err(msg);
    }
    crate::hide_panel(app, false);
    if let Some(front) = platform::frontmost() {
        if !front.is_self {
            state.rt().prev_app = Some(front);
        }
    }
    let monitors = monitors(app);
    if monitors.is_empty() {
        return Err("找不到螢幕".into());
    }
    let dir = tmp_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("無法建立暫存資料夾：{e}"))?;
    let all_windows = platform::window_rects();

    let mut screens: Vec<Screen> = Vec::new();
    for (i, m) in monitors.iter().enumerate() {
        let scale = m.scale_factor();
        let pos = m.position().to_logical::<f64>(scale);
        let size = m.size().to_logical::<f64>(scale);
        let windows = all_windows
            .iter()
            .filter_map(|&(x, y, w, h)| {
                // 和這個螢幕重疊的部分，換成這個螢幕的座標
                let (l, t) = (x.max(pos.x), y.max(pos.y));
                let (r, b) = ((x + w).min(pos.x + size.width), (y + h).min(pos.y + size.height));
                (r - l >= 40.0 && b - t >= 40.0).then_some([l - pos.x, t - pos.y, r - l, b - t])
            })
            .collect();
        screens.push(Screen { index: i, x: pos.x, y: pos.y, width: size.width, height: size.height, scale, file: dir.join(format!("screen-{i}.png")), windows });
    }
    // 每個螢幕同時截，總共大約 0.2～0.4 秒
    let jobs: Vec<_> = screens
        .iter()
        .map(|s| {
            let (file, fake) = (s.file.clone(), fake.clone());
            let rect = format!("-R{},{},{},{}", s.x, s.y, s.width, s.height);
            std::thread::spawn(move || -> Result<(), String> {
                match fake {
                    Some(src) => std::fs::copy(&src, &file).map(|_| ()).map_err(|e| format!("讀不到 {}：{e}", src.display())),
                    None => {
                        let out = std::process::Command::new("/usr/sbin/screencapture")
                            .args(["-x", "-t", "png", &rect])
                            .arg(&file)
                            .output()
                            .map_err(|e| format!("無法執行 screencapture：{e}"))?;
                        if file.exists() { Ok(()) } else { Err(format!("截圖失敗：{}", String::from_utf8_lossy(&out.stderr).trim())) }
                    }
                }
            })
        })
        .collect();
    for j in jobs {
        j.join().map_err(|_| "截圖失敗".to_string())??;
    }

    for s in &screens {
        let label = format!("{PREFIX}{}", s.index);
        state.rt().capture.insert(label.clone(), s.clone());
        // 框選層建一次之後重複使用（結束時只隱藏）：換成 NSPanel 的視窗銷毀時會丟出 Objective-C 例外讓 App 結束，
        // 而且不用每次重建網頁，第二次以後叫出來比較快
        let win = match app.get_webview_window(&label) {
            Some(w) => {
                let _ = w.emit("capture-begin", ());
                w
            }
            None => {
                let w = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("capture.html".into()))
                    .title("pastes 框選截圖")
                    .inner_size(s.width, s.height)
                    .position(s.x, s.y)
                    .decorations(false)
                    .resizable(false)
                    .shadow(false)
                    .skip_taskbar(true)
                    .always_on_top(true)
                    .visible(false)
                    .build()
                    .map_err(|e| format!("無法建立框選層：{e}"))?;
                let w2 = w.clone();
                let _ = app.run_on_main_thread(move || platform::prepare_panel(&w2));
                w
            }
        };
        // 蓋滿整個螢幕（包含選單列）：無邊框視窗不受選單列限制
        let _ = win.set_size(LogicalSize::new(s.width, s.height));
        let _ = win.set_position(LogicalPosition::new(s.x, s.y));
    }
    eprintln!("[pastes] 框選截圖：{} 個螢幕 {:?}", screens.len(), screens.iter().map(|s| (s.x, s.y, s.width, s.height, s.scale, s.windows.len())).collect::<Vec<_>>());
    let _ = app.emit("capture-started", screens.len());
    Ok(())
}

/// 框選層準備好（背景圖畫上去了）才顯示，避免先閃一下空白。游標所在的螢幕拿到鍵盤焦點。
pub fn show(app: &AppHandle, label: &str) {
    let Some(win) = app.get_webview_window(label) else { return };
    let _ = win.show();
    let focus_here = app
        .cursor_position()
        .ok()
        .and_then(|c| app.state::<AppState>().rt().capture.get(label).map(|s| (c, s.clone())))
        .map(|(c, s)| {
            let (cx, cy) = (c.x / s.scale, c.y / s.scale);
            cx >= s.x && cx < s.x + s.width && cy >= s.y && cy < s.y + s.height
        })
        .unwrap_or(label == "cap-0");
    if focus_here {
        let _ = win.set_focus();
    }
}

/// 收起所有框選層（隱藏，不銷毀）、刪掉暫存截圖。`restore` 為真時把焦點還給原本的 App。
pub fn close(app: &AppHandle, restore: bool) {
    let labels: Vec<String> = app.state::<AppState>().rt().capture.drain().map(|(l, _)| l).collect();
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.hide();
            // 讓網頁放掉大張的截圖畫布
            let _ = w.emit("capture-end", ());
        }
    }
    let _ = std::fs::remove_dir_all(tmp_dir());
    if restore {
        let prev = app.state::<AppState>().rt().prev_app.clone();
        if let Some(p) = prev {
            platform::activate(p.pid);
        }
    }
}

/// 框好、標註完的圖片：記進 pastes（標成截圖、照常做文字辨識），再依動作複製、釘圖或存檔。回傳給畫面顯示的訊息。
pub fn finish(app: &AppHandle, action: &str, png: Vec<u8>) -> Result<String, String> {
    if png.len() < 8 || &png[1..4] != b"PNG" {
        return Err("框選的圖片格式不對".into());
    }
    close(app, action != "pin");
    let state = app.state::<AppState>();
    let cap = Capture {
        types: vec!["public.png".into()],
        image: Some(ImageData { bytes: png.clone(), format: "png".into() }),
        source: AppInfo { bundle_id: Some(platform::SELF_BUNDLE.into()), name: Some("pastes 框選截圖".into()) },
        at_ms: pastes_core::store::now_ms(),
        screenshot_hint: true,
        ..Default::default()
    };
    let settings = state.store().settings().unwrap_or_default();
    let rec = state.store().record(&cap, settings.max_image_mb as usize * 1_048_576).map_err(|e| format!("{e:#}"))?;
    let _ = state.store().set_shot(rec.id, true);
    if rec.is_new {
        state.rt().ocr_wake = true;
    }
    let _ = app.emit("clips-changed", rec.id);
    crate::tray::refresh(app);
    match action {
        "pin" => crate::pin::open(app, rec.id).map(|_| "已釘到螢幕".into()),
        "save" => {
            let dir = save_dir(&settings.capture_save_dir);
            std::fs::create_dir_all(&dir).map_err(|e| format!("無法建立 {}：{e}", dir.display()))?;
            let name = format!("pastes 截圖 {}.png", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
            let path = dir.join(name);
            std::fs::write(&path, &png).map_err(|e| format!("無法存檔：{e}"))?;
            Ok(format!("已存到 {}", path.display()))
        }
        _ => crate::commands::do_paste(app, rec.id, "copy").map(|_| "已複製".into()),
    }
}

/// 框選層按 C：結束框選，把色碼記成一筆並複製。
pub fn copy_text(app: &AppHandle, text: &str) -> Result<(), String> {
    close(app, true);
    let state = app.state::<AppState>();
    let cap = Capture {
        types: vec!["public.utf8-plain-text".into()],
        text: Some(text.to_string()),
        source: AppInfo { bundle_id: Some(platform::SELF_BUNDLE.into()), name: Some("pastes 框選截圖".into()) },
        at_ms: pastes_core::store::now_ms(),
        ..Default::default()
    };
    let rec = state.store().record(&cap, 0).map_err(|e| format!("{e:#}"))?;
    let _ = app.emit("clips-changed", rec.id);
    crate::commands::do_paste(app, rec.id, "copy").map(|_| ())
}

/// 所有螢幕。AppHandle 的 available_monitors 在選單列 App（沒有顯示中的視窗）時可能回空的，改問面板視窗。
pub fn monitors(app: &AppHandle) -> Vec<tauri::Monitor> {
    let mut monitors = app.get_webview_window("panel").and_then(|w| w.available_monitors().ok()).unwrap_or_default();
    if monitors.is_empty() {
        monitors = app.available_monitors().unwrap_or_default();
    }
    if monitors.is_empty() {
        monitors.extend(app.primary_monitor().ok().flatten());
    }
    monitors
}

/// 滑鼠所在的螢幕（找不到就第一個）：(x, y, 寬, 高, 縮放比例)，邏輯像素。
pub fn cursor_screen(app: &AppHandle) -> Option<(f64, f64, f64, f64, f64)> {
    let mons = monitors(app);
    let cursor = app.cursor_position().ok();
    let pick = cursor
        .and_then(|c| {
            mons.iter().find(|m| {
                let (p, z) = (m.position(), m.size());
                c.x >= p.x as f64 && c.x < (p.x + z.width as i32) as f64 && c.y >= p.y as f64 && c.y < (p.y + z.height as i32) as f64
            })
        })
        .or(mons.first())?;
    let s = pick.scale_factor();
    let p = pick.position().to_logical::<f64>(s);
    let z = pick.size().to_logical::<f64>(s);
    Some((p.x, p.y, z.width, z.height, s))
}
