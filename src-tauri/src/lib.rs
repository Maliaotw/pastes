//! pastes App：選單列常駐、⇧⌘V 快速面板、主視窗（日報與設定）。

mod commands;
mod platform;
mod state;
mod summary;
mod tray;

use pastes_core::privacy::{decide, Decision, Guard};
use pastes_core::store::{default_root, now_ms};
use pastes_core::Store;
use state::{AppState, Runtime};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub const PANEL: &str = "panel";
pub const MAIN: &str = "main";

pub fn run() {
    let root = default_root();
    let store = Store::open(&root).unwrap_or_else(|e| panic!("無法打開資料庫 {}：{e:#}", root.display()));
    let state = AppState { store: Mutex::new(store), rt: Mutex::new(Runtime::default()) };

    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_panel(app);
                    }
                })
                .build(),
        )
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::get_clip,
            commands::reveal,
            commands::paste,
            commands::paste_slot,
            commands::set_pinned,
            commands::delete_clip,
            commands::delete_recent,
            commands::status,
            commands::set_pause,
            commands::ignore_next,
            commands::hide_panel,
            commands::open_main,
            commands::take_page,
            commands::request_accessibility,
            commands::get_settings,
            commands::save_settings,
            commands::import_legacy,
            commands::summary_get,
            commands::summary_run,
            commands::reveal_in_finder,
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            if let Some(panel) = handle.get_webview_window(PANEL) {
                platform::prepare_panel(&panel);
            }
            let state = handle.state::<AppState>();
            let (settings, blob_dir) = {
                let store = state.store();
                (store.settings()?, store.blob_dir())
            };
            // 讓網頁可以用 asset:// 讀縮圖與原圖，只開放 blobs 資料夾
            let _ = app.asset_protocol_scope().allow_directory(&blob_dir, true);

            if let Err(e) = app.global_shortcut().register(settings.hotkey.as_str()) {
                eprintln!("[pastes] 快捷鍵 {} 註冊失敗：{e}", settings.hotkey);
                state.rt().last_note = Some(format!("快捷鍵 {} 註冊失敗：{e}。請到設定換一組。", settings.hotkey));
            }
            tray::create(&handle)?;
            start_watcher(handle.clone());
            start_housekeeping(handle.clone());
            summary::start_scheduler(handle.clone());

            // 開發與截圖用：PASTES_DEBUG_SHOW=panel 或 main，啟動後直接顯示那個視窗
            if let Ok(which) = std::env::var("PASTES_DEBUG_SHOW") {
                match which.as_str() {
                    "panel" => toggle_panel(&handle),
                    "main" => commands::show_main(&handle, "summary"),
                    "settings" => commands::show_main(&handle, "settings"),
                    _ => {}
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) if window.label() == PANEL => {
                if std::env::var_os("PASTES_DEBUG_PANEL").is_some() {
                    eprintln!("[pastes] 面板失去焦點，收起");
                }
                let _ = window.hide();
            }
            WindowEvent::CloseRequested { api, .. } => {
                // 關視窗只是收起來，App 留在選單列
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("pastes 無法啟動")
        .run(|_app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                // 沒有視窗開著時不要結束；只有選單的「結束」（帶 exit code）才真的結束
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}

/// 叫出或收起快速面板。
pub fn toggle_panel(app: &AppHandle) {
    let Some(panel) = app.get_webview_window(PANEL) else { return };
    if panel.is_visible().unwrap_or(false) && panel.is_focused().unwrap_or(false) {
        hide_panel(app, true);
        return;
    }
    let state = app.state::<AppState>();
    if let Some(front) = platform::frontmost() {
        if !front.is_self {
            state.rt().prev_app = Some(front);
        }
    }
    center_on_cursor_monitor(&panel);
    let _ = panel.show();
    // 面板是 NSPanel 後，仍用 set_focus（會啟動 App）：CI 上比較過，全螢幕 App 上兩種都叫得出面板、打得了字，
    // 但不啟動 App 時，用過選單列或輔助使用工具查詢後，面板會失去 key window 而被收起。
    // PASTES_PANEL_FOCUS=key 可改成不啟動 App 的做法（Spotlight 式）比較。
    if platform::panel_is_nonactivating(&panel) && std::env::var("PASTES_PANEL_FOCUS").as_deref() == Ok("key") {
        platform::make_key_without_activating(&panel);
    } else {
        let _ = panel.set_focus();
    }
    if std::env::var_os("PASTES_DEBUG_PANEL").is_some() {
        eprintln!("[pastes] 面板顯示後：{}", platform::panel_state(&panel));
        let p2 = panel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let p3 = p2.clone();
            let _ = p2.run_on_main_thread(move || eprintln!("[pastes] 面板 400ms 後：{}", platform::panel_state(&p3)));
        });
    }
    let _ = app.emit_to(PANEL, "panel-shown", ());
}

/// 收起面板；`restore` 為真時把焦點還給原本的 App。
pub fn hide_panel(app: &AppHandle, restore: bool) {
    if let Some(panel) = app.get_webview_window(PANEL) {
        let _ = panel.hide();
    }
    if restore {
        let prev = app.state::<AppState>().rt().prev_app.clone();
        if let Some(p) = prev {
            platform::activate(p.pid);
        }
    }
}

fn center_on_cursor_monitor(win: &tauri::WebviewWindow) {
    let Ok(cursor) = win.cursor_position() else { return };
    let Ok(Some(mon)) = win.monitor_from_point(cursor.x, cursor.y) else { return };
    let Ok(size) = win.outer_size() else { return };
    let (mp, ms) = (mon.position(), mon.size());
    let x = mp.x + (ms.width as i32 - size.width as i32) / 2;
    // 稍微偏上，視線比較自然
    let y = mp.y + (ms.height as i32 - size.height as i32) / 3;
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

/// 監看剪貼簿：macOS 每 250 毫秒看一次 changeCount（成本很低），有變化才讀內容。
fn start_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let interval = if cfg!(target_os = "macos") { Duration::from_millis(250) } else { Duration::from_millis(800) };
        let mut last = platform::change_count();
        loop {
            std::thread::sleep(interval);
            let cc = platform::change_count();
            if cc == last {
                continue;
            }
            last = cc;
            capture_once(&app, cc);
        }
    });
}

fn capture_once(app: &AppHandle, cc: i64) {
    let state = app.state::<AppState>();
    if state.rt().self_change == cc {
        return;
    }
    let mut cap = platform::read_capture();
    if cap.types.iter().any(|t| t == "tw.maliao.pastes.self") {
        return;
    }
    if let Some(front) = platform::frontmost() {
        cap.source = if front.is_self { pastes_core::AppInfo { bundle_id: Some(platform::SELF_BUNDLE.into()), name: Some("pastes".into()) } } else { front.app };
    }
    cap.at_ms = now_ms();
    let (settings, decision) = {
        let store = state.store();
        let settings = store.settings().unwrap_or_default();
        let mut rt = state.rt();
        let paused = rt.is_paused();
        let d = decide(&cap, &Guard { excluded_apps: &settings.excluded_apps, paused, ignore_next: rt.ignore_next });
        if d == Decision::SkipIgnoreNext {
            rt.ignore_next = false;
        }
        (settings, d)
    };
    if decision == Decision::SkipIgnoreNext {
        tray::refresh(app);
    }
    if decision != Decision::Record {
        return;
    }
    let result = state.store().record(&cap, settings.max_image_mb as usize * 1_048_576);
    match result {
        Ok(r) => {
            if r.note.is_some() {
                state.rt().last_note = r.note.clone();
            }
            let _ = app.emit("clips-changed", r.id);
            tray::refresh(app);
        }
        Err(e) => {
            state.rt().last_note = Some(format!("{e}"));
            eprintln!("[pastes] 記錄失敗：{e:#}");
        }
    }
}

/// 每小時清掉超過保留天數的紀錄；每 30 秒更新選單列（暫停倒數）。
fn start_housekeeping(app: AppHandle) {
    std::thread::spawn(move || {
        let mut ticks = 0u64;
        loop {
            if ticks.is_multiple_of(120) {
                let state = app.state::<AppState>();
                let mut store = state.store();
                let days = store.settings().map(|s| s.retention_days).unwrap_or(90);
                match store.purge(days, now_ms()) {
                    Ok(n) if n > 0 => {
                        drop(store);
                        let _ = app.emit("clips-changed", 0);
                    }
                    Err(e) => eprintln!("[pastes] 清理失敗：{e:#}"),
                    _ => {}
                }
            }
            if app.state::<AppState>().rt().paused_until.is_some() {
                tray::refresh(&app);
            }
            ticks += 1;
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}
