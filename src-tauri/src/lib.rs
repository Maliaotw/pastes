//! pastes App：選單列常駐、⇧⌘V 快速面板、主視窗（日報、時間軸、釘選、設定）、釘到螢幕的圖片。

mod capture;
mod commands;
mod keychain;
mod pin;
mod platform;
mod state;
mod summary;
mod tray;
mod verify;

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
    let store = match Store::open(&root) {
        Ok(s) => s,
        Err(e) => {
            // 原本直接 panic：選單列 App 沒有視窗，使用者只看到「點了沒反應」
            let msg = format!(
                "資料夾：{}\n\n原因：{e:#}\n\npastes 沒有改動這個資料庫。可以先把 pastes.sqlite 備份起來，再回報這段訊息。",
                root.display()
            );
            eprintln!("[pastes] 無法打開資料庫：{msg}");
            platform::fatal_dialog("pastes 打不開資料庫", &msg);
            std::process::exit(1);
        }
    };
    let state = AppState { store: Mutex::new(store), rt: Mutex::new(Runtime::default()) };

    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        on_hotkey(app, shortcut);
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
            commands::tidy_options,
            commands::paste_tidied,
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
            commands::request_screen_capture,
            commands::get_settings,
            commands::save_settings,
            commands::import_legacy,
            commands::summary_get,
            commands::summary_run,
            commands::clip_set_note,
            commands::daynote_save_notes,
            commands::daynote_save_model,
            commands::llm_key_status,
            commands::llm_set_key,
            commands::llm_test,
            commands::llm_is_local,
            commands::reveal_in_finder,
            commands::set_shot,
            commands::reveal_ocr,
            commands::copy_ocr,
            commands::reset_ocr,
            commands::groups,
            commands::pinned_all,
            commands::create_group,
            commands::rename_group,
            commands::delete_group,
            commands::reorder_groups,
            commands::reorder_pins,
            commands::days,
            commands::day_clips,
            commands::export,
            commands::pin_image,
            commands::pin_clip,
            commands::pin_close,
            commands::pin_close_all,
            commands::pin_alpha,
            commands::finish_onboarding,
            commands::capture_start,
            commands::capture_info,
            commands::capture_image,
            commands::capture_show,
            commands::capture_finish,
            commands::capture_cancel,
            commands::capture_copy_text,
            verify::verify_report,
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

            for (what, hk) in hotkeys(&settings) {
                if let Err(e) = app.global_shortcut().register(hk.as_str()) {
                    eprintln!("[pastes] {what}快捷鍵 {hk} 註冊失敗：{e}");
                    state.rt().last_note = Some(format!("{what}快捷鍵 {hk} 註冊失敗：{e}。請到設定換一組。"));
                }
            }
            tray::create(&handle)?;
            pin::restore(&handle);
            // 快速面板蓋在全螢幕 App 上的設定在上面的 prepare_panel（NSPanel + MoveToActiveSpace，已在 Mac CI 驗過）。
            // 不能再呼叫 float_window：它會加回 CanJoinAllSpaces，和 MoveToActiveSpace 互斥，CI 比較過這個組合叫不出面板。
            start_watcher(handle.clone());
            start_ocr(handle.clone());
            start_housekeeping(handle.clone());
            summary::start_scheduler(handle.clone());
            verify::start(handle.clone());

            // 開發與截圖用：PASTES_DEBUG_SHOW=panel 或 main，啟動後直接顯示那個視窗
            if let Some(which) = std::env::var("PASTES_DEBUG_SHOW").ok().filter(|w| !w.is_empty()) {
                match which.as_str() {
                    "panel" => toggle_panel(&handle),
                    "main" => commands::show_main(&handle, "summary"),
                    "settings" => commands::show_main(&handle, "settings"),
                    "timeline" => commands::show_main(&handle, "timeline"),
                    "pins" => commands::show_main(&handle, "pins"),
                    "onboarding" => commands::show_main(&handle, "onboarding"),
                    _ => {}
                }
            } else if !settings.onboarded {
                // 第一次啟動：打開主視窗的引導頁（權限、快捷鍵、隱私清單）
                commands::show_main(&handle, "onboarding");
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
            WindowEvent::CloseRequested { .. } if window.label().starts_with("pin-") => {
                window.app_handle().state::<AppState>().rt().pins.remove(window.label());
            }
            WindowEvent::Destroyed if window.label().starts_with("pin-") => {
                let app = window.app_handle();
                {
                    let state = app.state::<AppState>();
                    let mut rt = state.rt();
                    rt.pins.remove(window.label());
                    rt.pin_alpha.remove(window.label());
                }
                tray::refresh(app);
                pin::save_soon(app);
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) if window.label().starts_with("pin-") => {
                pin::save_soon(window.app_handle());
            }
            WindowEvent::CloseRequested { api, .. } if capture::is_capture_window(window.label()) => {
                api.prevent_close();
                capture::close(window.app_handle(), true);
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
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                // 沒有視窗開著時不要結束；只有選單的「結束」（帶 exit code）才真的結束
                if code.is_none() {
                    api.prevent_exit();
                } else {
                    // 真的要結束：先存開著的釘圖，之後視窗關掉的事件不再覆寫
                    let state = app.state::<AppState>();
                    if !state.rt().quitting {
                        pin::save(app);
                        state.rt().quitting = true;
                    }
                }
            }
        });
}

/// 設定裡的快捷鍵：（用途, 快捷鍵），空的不算。
pub fn hotkeys(s: &pastes_core::Settings) -> Vec<(&'static str, String)> {
    [("快速面板", &s.hotkey), ("框選截圖", &s.capture_hotkey), ("釘剪貼簿", &s.pin_clipboard_hotkey)]
        .into_iter()
        .filter(|(_, h)| !h.trim().is_empty())
        .map(|(w, h)| (w, h.trim().to_string()))
        .collect()
}

fn same_hotkey(a: &tauri_plugin_global_shortcut::Shortcut, b: &str) -> bool {
    b.parse::<tauri_plugin_global_shortcut::Shortcut>().is_ok_and(|b| a.id() == b.id())
}

/// 按下某組快捷鍵：看是設定裡的哪一組。
fn on_hotkey(app: &AppHandle, shortcut: &tauri_plugin_global_shortcut::Shortcut) {
    let s = app.state::<AppState>().store().settings().unwrap_or_default();
    if same_hotkey(shortcut, &s.capture_hotkey) {
        if let Err(e) = capture::start(app) {
            eprintln!("[pastes] 框選截圖：{e}");
        }
    } else if same_hotkey(shortcut, &s.pin_clipboard_hotkey) {
        if let Err(e) = pin::pin_clipboard(app) {
            eprintln!("[pastes] 釘剪貼簿：{e}");
            app.state::<AppState>().rt().last_note = Some(e);
            tray::refresh(app);
        }
    } else {
        toggle_panel(app);
    }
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
        // 讀到空的剪貼簿時，同一個 changeCount 再讀幾次：別的 App 寫入是「先清空（changeCount 加一）、再寫內容」，
        // 監看剛好落在中間會讀到空的，內容寫好後 changeCount 不會再變，不重讀這次複製就整個漏掉
        // （CI 的 macos-26 漏記過一筆 pbcopy）。
        let mut retry_until: Option<std::time::Instant> = None;
        // 截圖程式最後一次被看到在執行的時間：⌃⇧⌘4 寫完剪貼簿它就結束，讀到圖片時常常已經不在了
        let mut shot_tool_seen: Option<i64> = None;
        loop {
            std::thread::sleep(interval);
            if platform::screenshot_tool_running() {
                shot_tool_seen = Some(now_ms());
            }
            let shot_hint = pastes_core::shot::tool_recently_running(false, shot_tool_seen, now_ms());
            let cc = platform::change_count();
            if cc == last {
                match retry_until {
                    Some(t) if std::time::Instant::now() < t => {
                        if capture_once(&app, cc, shot_hint) != Captured::Empty {
                            retry_until = None;
                        }
                    }
                    Some(_) => retry_until = None,
                    None => {}
                }
                continue;
            }
            last = cc;
            retry_until = match capture_once(&app, cc, shot_hint) {
                Captured::Empty => Some(std::time::Instant::now() + EMPTY_RETRY),
                _ => None,
            };
        }
    });
}

/// 讀到空剪貼簿後重讀的時間。
const EMPTY_RETRY: Duration = Duration::from_secs(2);

#[derive(PartialEq, Eq, Debug)]
enum Captured {
    /// 處理完（記錄、或依隱私規則略過、或是自己寫的）
    Done,
    /// 剪貼簿是空的（可能是別的 App 清空後還沒寫入），之後再讀一次
    Empty,
}

/// `shot_hint`：截圖程式最近幾秒內在執行（見 pastes_core::shot::HINT_WINDOW_MS）。
fn capture_once(app: &AppHandle, cc: i64, shot_hint: bool) -> Captured {
    let state = app.state::<AppState>();
    if state.rt().self_change == cc {
        return Captured::Done;
    }
    let mut cap = platform::read_capture();
    if cap.types.iter().any(|t| t == "tw.maliao.pastes.self") {
        return Captured::Done;
    }
    // 機密格式不讀內容，cap 看起來是空的，但要交給隱私判斷，不算「空」
    let concealed = cap.types.iter().any(|t| pastes_core::privacy::CONCEALED_TYPES.iter().any(|c| c.eq_ignore_ascii_case(t)));
    if cap.is_empty() && !concealed {
        return Captured::Empty;
    }
    if let Some(front) = platform::frontmost() {
        cap.source = if front.is_self { pastes_core::AppInfo { bundle_id: Some(platform::SELF_BUNDLE.into()), name: Some("pastes".into()) } } else { front.app };
    }
    cap.at_ms = now_ms();
    // 截圖線索：只有圖片時才需要（看系統截圖程式是不是正在執行）
    if pastes_core::shot::image_only(&cap) {
        cap.screenshot_hint = shot_hint || platform::screenshot_tool_running();
    }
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
        return Captured::Done;
    }
    let result = state.store().record(&cap, settings.max_image_mb as usize * 1_048_576);
    match result {
        Ok(r) => {
            if r.note.is_some() {
                state.rt().last_note = r.note.clone();
            }
            if r.is_new && r.kind == pastes_core::Kind::Image {
                state.rt().ocr_wake = true;
            }
            let _ = app.emit("clips-changed", r.id);
            tray::refresh(app);
        }
        Err(e) => {
            state.rt().last_note = Some(format!("{e}"));
            eprintln!("[pastes] 記錄失敗：{e:#}");
        }
    }
    Captured::Done
}

/// 圖片文字辨識的背景工作：一次做幾張，新的先做；沒事時每 10 秒看一次（有新圖片會立刻醒來）。
/// 辨識時不鎖資料庫，面板照常可用。
fn start_ocr(app: AppHandle) {
    let Some(engine) = platform::ocr_engine() else {
        eprintln!("[pastes] 這台電腦沒有可用的文字辨識，圖片不會辨識文字");
        return;
    };
    eprintln!("[pastes] 文字辨識：{engine}");
    std::thread::spawn(move || loop {
        let state = app.state::<AppState>();
        let enabled = state.store().settings().map(|s| s.ocr_enabled).unwrap_or(true);
        let jobs = if enabled { state.store().ocr_pending(4).unwrap_or_default() } else { Vec::new() };
        if jobs.is_empty() {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(500));
                if std::mem::take(&mut state.rt().ocr_wake) {
                    break;
                }
            }
            continue;
        }
        for job in jobs {
            let t = std::time::Instant::now();
            let (text, status) = match platform::ocr(&job.path) {
                Ok(t) => (Some(t), "done"),
                Err(e) => {
                    eprintln!("[pastes] 第 {} 筆文字辨識失敗：{e:#}", job.id);
                    (None, "failed")
                }
            };
            if let Err(e) = state.store().set_ocr(job.id, text.as_deref(), status) {
                eprintln!("[pastes] 存文字辨識結果失敗：{e:#}");
            }
            eprintln!("[pastes] 第 {} 筆文字辨識 {status}，{} ms", job.id, t.elapsed().as_millis());
            let _ = app.emit("clips-changed", job.id);
            std::thread::sleep(Duration::from_millis(150));
        }
    });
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
