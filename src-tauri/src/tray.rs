//! 選單列圖示與選單。狀態一變（暫停、新紀錄）就重建選單。

use crate::commands::{apply_pause, do_paste, show_main};
use crate::state::{AppState, PAUSE_FOREVER};
use pastes_core::store::now_ms;
use pastes_core::SearchOpts;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

pub(crate) const TRAY_ID: &str = "pastes";

fn icon(paused: bool) -> Image<'static> {
    let bytes: &'static [u8] = if paused { include_bytes!("../icons/tray-paused.png") } else { include_bytes!("../icons/tray.png") };
    Image::from_bytes(bytes).expect("選單列圖示讀取失敗")
}

fn hotkey_label(hk: &str) -> String {
    hk.replace("CommandOrControl", "⌘").replace("Command", "⌘").replace("Cmd", "⌘").replace("Shift", "⇧").replace("Alt", "⌥").replace("Option", "⌥").replace("Control", "⌃").replace('+', "")
}

fn build_menu(app: &AppHandle) -> tauri::Result<(Menu<Wry>, bool, String)> {
    let state = app.state::<AppState>();
    // 這裡每次複製都會跑，只查便宜的東西（不掃 blobs 資料夾）
    let (today, hotkey) = {
        let store = state.store();
        let today = store.day_count(chrono::Local::now().date_naive()).unwrap_or(0);
        let hk = store.settings().map(|s| s.hotkey).unwrap_or_default();
        (today, hotkey_label(&hk))
    };
    let (paused, until, ignore_next) = {
        let mut rt = state.rt();
        (rt.is_paused(), rt.paused_until, rt.ignore_next)
    };
    let status_text = if paused && until == Some(PAUSE_FOREVER) {
        "已暫停記錄（直到手動恢復）".to_string()
    } else if paused {
        let mins = ((until.unwrap_or(0) - now_ms()) as f64 / 60_000.0).ceil().max(1.0) as i64;
        if mins >= 60 { format!("已暫停記錄，剩 {} 小時 {} 分", mins / 60, mins % 60) } else { format!("已暫停記錄，剩 {mins} 分鐘") }
    } else if ignore_next {
        format!("記錄中 · 下一次複製會略過 · 今天 {today} 筆")
    } else {
        format!("記錄中 · 今天 {today} 筆")
    };

    let header = MenuItem::with_id(app, "noop", &status_text, false, None::<&str>)?;
    let recent = state.store().search(&SearchOpts { limit: 5, ..Default::default() }).unwrap_or_default();
    let mut recent_items = Vec::new();
    for c in recent.iter().filter(|c| !c.pinned).take(5) {
        let label = match c.kind {
            pastes_core::Kind::Image => match &c.image {
                Some(i) => format!("圖片 {}×{}", i.width, i.height),
                None => "圖片".into(),
            },
            _ => {
                let t: String = c.title.chars().take(40).collect();
                if t.is_empty() { "（空白）".into() } else { t }
            }
        };
        recent_items.push(MenuItem::with_id(app, format!("recent:{}", c.id), label, true, None::<&str>)?);
    }

    let pause_menu: Box<dyn tauri::menu::IsMenuItem<Wry>> = if paused {
        Box::new(MenuItem::with_id(app, "resume", "恢復記錄", true, None::<&str>)?)
    } else {
        Box::new(Submenu::with_items(
            app,
            "暫停記錄",
            true,
            &[
                &MenuItem::with_id(app, "pause:30", "30 分鐘", true, None::<&str>)?,
                &MenuItem::with_id(app, "pause:60", "1 小時", true, None::<&str>)?,
                &MenuItem::with_id(app, "pause:-2", "到明天", true, None::<&str>)?,
                &MenuItem::with_id(app, "pause:-1", "直到手動恢復", true, None::<&str>)?,
            ],
        )?)
    };

    let menu = Menu::new(app)?;
    menu.append(&header)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if recent_items.is_empty() {
        menu.append(&MenuItem::with_id(app, "noop2", "還沒有紀錄", false, None::<&str>)?)?;
    }
    for it in &recent_items {
        menu.append(it)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "panel", format!("打開快速面板　{hotkey}"), true, None::<&str>)?)?;
    menu.append(pause_menu.as_ref())?;
    menu.append(&MenuItem::with_id(app, "capture", "框選截圖", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "pin_clipboard", "把剪貼簿釘到螢幕", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "ignore", "忽略下一次複製", !paused, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "delete15", "刪除最近 15 分鐘", true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "summary", "今日總結", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "timeline", "時間軸", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "pins", "釘選分組", true, None::<&str>)?)?;
    let pins_open = state.rt().pins.len();
    if pins_open > 0 {
        menu.append(&MenuItem::with_id(app, "unpin_all", format!("關閉所有釘圖（{pins_open} 張）"), true, None::<&str>)?)?;
    }
    let through = state.rt().pins_click_through;
    if pins_open > 0 || through {
        menu.append(&CheckMenuItem::with_id(app, "click_through", "釘圖讓滑鼠穿透", true, through, None::<&str>)?)?;
    }
    menu.append(&MenuItem::with_id(app, "settings", "設定…", true, Some("CmdOrCtrl+,"))?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "結束 pastes", true, Some("CmdOrCtrl+Q"))?)?;
    Ok((menu, paused, status_text))
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let (menu, paused, tip) = build_menu(app)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(icon(paused))
        .tooltip(format!("pastes：{tip}"))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .build(app)?;
    Ok(())
}

pub fn refresh(app: &AppHandle) {
    let app2 = app.clone();
    // 選單只能在主執行緒改
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = app2.tray_by_id(TRAY_ID) else { return };
        if let Ok((menu, paused, tip)) = build_menu(&app2) {
            let _ = tray.set_menu(Some(menu));
            let _ = tray.set_icon_templated(Some(icon(paused)));
            let _ = tray.set_tooltip(Some(format!("pastes：{tip}")));
        }
    });
}

pub(crate) fn on_menu(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    match id {
        "panel" => crate::toggle_panel(app),
        "capture" => {
            if let Err(e) = crate::capture::start(app) {
                eprintln!("[pastes] 框選截圖：{e}");
            }
        }
        "resume" => apply_pause(app, 0),
        "ignore" => {
            state.rt().ignore_next = true;
            refresh(app);
        }
        "delete15" => {
            let _ = state.store().delete_recent(15);
            let _ = app.emit("clips-changed", 0);
            refresh(app);
        }
        "summary" => show_main(app, "summary"),
        "settings" => show_main(app, "settings"),
        "timeline" => show_main(app, "timeline"),
        "pins" => show_main(app, "pins"),
        "unpin_all" => crate::pin::close_all(app),
        "pin_clipboard" => {
            if let Err(e) = crate::pin::pin_clipboard(app) {
                eprintln!("[pastes] 釘剪貼簿：{e}");
            }
        }
        "click_through" => {
            let on = !state.rt().pins_click_through;
            crate::pin::set_click_through(app, on);
        }
        "quit" => {
            // 先把開著的釘圖存好，之後關視窗的事件就不再存
            crate::pin::save(app);
            state.rt().quitting = true;
            app.exit(0)
        }
        _ => {
            if let Some(m) = id.strip_prefix("pause:") {
                if let Ok(m) = m.parse::<i64>() {
                    apply_pause(app, m);
                }
            } else if let Some(cid) = id.strip_prefix("recent:") {
                if let Ok(cid) = cid.parse::<i64>() {
                    // 選單列點選時前景 App 沒變，直接貼到它
                    state.rt().prev_app = None;
                    let app2 = app.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        let _ = do_paste(&app2, cid, "paste");
                    });
                }
            }
        }
    }
}
