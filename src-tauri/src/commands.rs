//! 給前端呼叫的指令。錯誤一律轉成中文字串，前端直接顯示。

use crate::state::{AppState, Status, PAUSE_FOREVER};
use crate::{platform, summary, tray, MAIN, PANEL};
use pastes_core::legacy::{self, ImportStats};
use pastes_core::store::{now_ms, SummaryRow};
use pastes_core::{ClipView, Kind, SearchOpts, Settings};
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::GlobalShortcutExt;

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn search(state: State<AppState>, query: String, kind: Option<String>, limit: Option<usize>) -> Res<Vec<ClipView>> {
    let store = state.store();
    let limit = limit.unwrap_or(store.settings().map(|s| s.panel_limit as usize).unwrap_or(200));
    store
        .search(&SearchOpts { query, kind: kind.as_deref().and_then(Kind::parse), limit, offset: 0 })
        .map_err(err)
}

#[tauri::command]
pub fn get_clip(state: State<AppState>, id: i64) -> Res<Option<ClipView>> {
    state.store().get(id).map_err(err)
}

#[tauri::command]
pub fn reveal(state: State<AppState>, id: i64) -> Res<Option<String>> {
    state.store().reveal(id).map_err(err)
}

#[derive(Serialize)]
pub struct PasteResult {
    /// 已送出 ⌘V
    pub pasted: bool,
    /// 已寫入剪貼簿
    pub copied: bool,
    pub message: String,
}

/// mode：paste（貼上）、plain（貼成純文字）、copy（只複製，面板不關）。
#[tauri::command]
pub async fn paste(app: AppHandle, id: i64, mode: String) -> Res<PasteResult> {
    do_paste(&app, id, &mode)
}

#[tauri::command]
pub async fn paste_slot(app: AppHandle, slot: u8, mode: String) -> Res<PasteResult> {
    let id = app.state::<AppState>().store().pinned_slot(slot).map_err(err)?;
    match id {
        Some(id) => do_paste(&app, id, &mode),
        None => Err(format!("還沒有第 {slot} 個釘選")),
    }
}

pub fn do_paste(app: &AppHandle, id: i64, mode: &str) -> Res<PasteResult> {
    let state = app.state::<AppState>();
    let payload = state.store().payload(id).map_err(err)?;
    let plain = mode == "plain";
    let cc = platform::write(&payload, plain).map_err(err)?;
    state.rt().self_change = cc;
    state.store().touch(id).map_err(err)?;
    let _ = app.emit("clips-changed", id);
    if mode == "copy" {
        return Ok(PasteResult { pasted: false, copied: true, message: "已複製".into() });
    }
    if !platform::accessibility_trusted() {
        // 沒權限就只複製，面板由前端顯示提示後自己收起
        return Ok(PasteResult { pasted: false, copied: true, message: "已複製，按 ⌘V 貼上。給輔助使用權限後可直接貼上。".into() });
    }
    let prev = state.rt().prev_app.clone();
    let prev_pid = prev.as_ref().map(|p| p.pid);
    if let Some(panel) = app.get_webview_window(PANEL) {
        let _ = panel.hide();
    }
    let app2 = app.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        if let Some(p) = &prev {
            platform::activate(p.pid);
        }
        let _ = tx.send(());
        let _ = app2;
    });
    let _ = rx.recv_timeout(Duration::from_millis(500));
    // 等前一個 App 真的回到前景再送 ⌘V。原本固定等 90ms，CI 的 Intel Mac 上不夠：
    // ⌘V 送出時 TextEdit 還沒回到前景，結果什麼都沒貼上。改成看前景 App，最多等 800ms。
    wait_until_front(prev_pid);
    match platform::post_paste() {
        Ok(()) => Ok(PasteResult { pasted: true, copied: true, message: "已貼上".into() }),
        Err(e) => Ok(PasteResult { pasted: false, copied: true, message: format!("已複製，但自動貼上失敗：{e}") }),
    }
}

/// 等到前景 App 的 pid 是 `pid`（最多 800ms），再多等一點讓它的視窗拿到焦點。沒有 pid 就固定等 90ms。
fn wait_until_front(pid: Option<i32>) {
    let Some(pid) = pid else {
        std::thread::sleep(Duration::from_millis(90));
        return;
    };
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_millis(800) {
        if platform::frontmost().is_some_and(|f| f.pid == pid) {
            std::thread::sleep(Duration::from_millis(40));
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    eprintln!("[pastes] 等不到原本的 App 回到前景，照樣送出 ⌘V");
}

#[tauri::command]
pub fn set_pinned(app: AppHandle, state: State<AppState>, id: i64, pinned: bool) -> Res<()> {
    state.store().set_pinned(id, pinned).map_err(err)?;
    let _ = app.emit("clips-changed", id);
    Ok(())
}

#[tauri::command]
pub fn delete_clip(app: AppHandle, state: State<AppState>, id: i64) -> Res<()> {
    state.store().delete(id).map_err(err)?;
    let _ = app.emit("clips-changed", id);
    tray::refresh(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_recent(app: AppHandle, state: State<AppState>, minutes: i64) -> Res<usize> {
    let n = state.store().delete_recent(minutes).map_err(err)?;
    let _ = app.emit("clips-changed", 0);
    tray::refresh(&app);
    Ok(n)
}

pub fn build_status(state: &AppState) -> Res<Status> {
    let store = state.store();
    let stats = store.stats().map_err(err)?;
    let hotkey = store.settings().map_err(err)?.hotkey;
    drop(store);
    let mut rt = state.rt();
    let paused = rt.is_paused();
    Ok(Status {
        recording: !paused,
        paused_until: rt.paused_until,
        paused_forever: rt.paused_until == Some(PAUSE_FOREVER),
        ignore_next: rt.ignore_next,
        accessibility: platform::accessibility_trusted(),
        hotkey,
        today: stats.today,
        total: stats.total,
        db_path: stats.db_path,
        blob_dir: stats.blob_dir,
        db_bytes: stats.db_bytes,
        blob_bytes: stats.blob_bytes,
        platform: std::env::consts::OS,
        last_note: rt.last_note.clone(),
    })
}

#[tauri::command]
pub fn status(state: State<AppState>) -> Res<Status> {
    build_status(&state)
}

/// minutes：正數暫停幾分鐘，-1 暫停到手動恢復，-2 暫停到明天早上，0 恢復。
pub fn apply_pause(app: &AppHandle, minutes: i64) {
    let state = app.state::<AppState>();
    let until = match minutes {
        0 => None,
        -1 => Some(PAUSE_FOREVER),
        -2 => {
            let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(1);
            let (start, _) = pastes_core::store::local_day_range(tomorrow);
            Some(start)
        }
        m => Some(now_ms() + m * 60_000),
    };
    state.rt().paused_until = until;
    tray::refresh(app);
    let _ = app.emit("status-changed", ());
}

#[tauri::command]
pub fn set_pause(app: AppHandle, minutes: i64) -> Res<()> {
    apply_pause(&app, minutes);
    Ok(())
}

#[tauri::command]
pub fn ignore_next(app: AppHandle, state: State<AppState>) -> Res<()> {
    state.rt().ignore_next = true;
    tray::refresh(&app);
    let _ = app.emit("status-changed", ());
    Ok(())
}

#[tauri::command]
pub fn hide_panel(app: AppHandle) -> Res<()> {
    crate::hide_panel(&app, true);
    Ok(())
}

pub fn show_main(app: &AppHandle, page: &str) {
    app.state::<AppState>().rt().nav_page = Some(page.to_string());
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        let _ = app.emit_to(MAIN, "navigate", page.to_string());
    }
}

#[tauri::command]
pub fn open_main(app: AppHandle, page: Option<String>) -> Res<()> {
    crate::hide_panel(&app, false);
    show_main(&app, page.as_deref().unwrap_or("summary"));
    Ok(())
}

#[tauri::command]
pub fn take_page(state: State<AppState>) -> Res<Option<String>> {
    Ok(state.rt().nav_page.take())
}

#[tauri::command]
pub fn request_accessibility() -> Res<bool> {
    platform::request_accessibility();
    Ok(platform::accessibility_trusted())
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Res<Settings> {
    state.store().settings().map_err(err)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<AppState>, settings: Settings) -> Res<Settings> {
    let old = state.store().settings().map_err(err)?;
    if old.hotkey != settings.hotkey {
        let gs = app.global_shortcut();
        let _ = gs.unregister(old.hotkey.as_str());
        if let Err(e) = gs.register(settings.hotkey.as_str()) {
            let _ = gs.register(old.hotkey.as_str());
            return Err(format!("快捷鍵 {} 無法使用：{e}", settings.hotkey));
        }
    }
    let saved = state.store().save_settings(&settings).map_err(err)?;
    tray::refresh(&app);
    Ok(saved)
}

#[tauri::command]
pub async fn import_legacy(app: AppHandle, path: Option<String>) -> Res<ImportStats> {
    let state = app.state::<AppState>();
    let dir = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => std::path::PathBuf::from(p.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1)),
        None => state.store().root().to_path_buf(),
    };
    if !dir.is_dir() {
        return Err(format!("找不到資料夾 {}", dir.display()));
    }
    let mut store = state.store();
    let settings = store.settings().map_err(err)?;
    let stats = legacy::import_dir(&mut store, &dir, &settings.excluded_apps, settings.max_image_mb as usize * 1_048_576).map_err(err)?;
    drop(store);
    let _ = app.emit("clips-changed", 0);
    Ok(stats)
}

#[derive(Serialize)]
pub struct SummaryInfo {
    pub date: String,
    pub markdown: Option<String>,
    pub path: String,
    pub row: Option<SummaryRow>,
    pub running: bool,
    pub clip_count: i64,
    pub hourly: Vec<i64>,
    pub auto: bool,
    pub time: String,
    pub model: String,
}

#[tauri::command]
pub fn summary_get(state: State<AppState>, date: String) -> Res<SummaryInfo> {
    let day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| format!("日期格式不對：{date}"))?;
    let store = state.store();
    let settings = store.settings().map_err(err)?;
    let row = store.summary(&date).map_err(err)?;
    let path = row.as_ref().and_then(|r| r.path.clone()).map(std::path::PathBuf::from).unwrap_or_else(|| summary::markdown_path(&settings, &date));
    let markdown = std::fs::read_to_string(&path).ok();
    let info = SummaryInfo {
        date: date.clone(),
        markdown,
        path: path.display().to_string(),
        row,
        running: state.rt().summary_running.contains(&date),
        clip_count: store.day_count(day).map_err(err)?,
        hourly: store.hourly(day).map_err(err)?,
        auto: settings.summary_auto,
        time: settings.summary_time.clone(),
        model: settings.summary_model.clone(),
    };
    Ok(info)
}

#[tauri::command]
pub fn summary_run(app: AppHandle, date: String) -> Res<()> {
    summary::run(app, date)
}

#[tauri::command]
pub fn reveal_in_finder(path: String) -> Res<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg("-R").arg(&path).spawn().map_err(err)?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
    }
    Ok(())
}
