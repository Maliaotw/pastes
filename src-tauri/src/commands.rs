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
    // 篩選「截圖」：類型是圖片，加上截圖標記
    let shot = kind.as_deref().is_some_and(pastes_core::query::is_shot_word);
    let kind = if shot { Some(Kind::Image) } else { kind.as_deref().and_then(Kind::parse) };
    store.search(&SearchOpts { query, kind, shot, limit, offset: 0 }).map_err(err)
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

/// 這筆內容用得上的整理動作（⌘K 選單裡「整理：…」）。
#[tauri::command]
pub fn tidy_options(state: State<AppState>, id: i64) -> Res<Vec<pastes_core::tidy::TidyOption>> {
    let src = state.store().tidy_source(id).map_err(err)?;
    Ok(match &src {
        Some((text, html)) => pastes_core::tidy::options(pastes_core::tidy::Source { text: Some(text), html: html.as_deref() }),
        None => Vec::new(),
    })
}

/// 整理後貼上（mode 是 paste 或 copy）。貼出去的是純文字，不另存一筆。
#[tauri::command]
pub async fn paste_tidied(app: AppHandle, id: i64, op: String, mode: String) -> Res<PasteResult> {
    let op = pastes_core::tidy::Op::parse(&op).ok_or("沒有這個整理動作")?;
    let src = app.state::<AppState>().store().tidy_source(id).map_err(err)?.ok_or("這筆內容不能整理")?;
    let out = pastes_core::tidy::apply(op, pastes_core::tidy::Source { text: Some(&src.0), html: src.1.as_deref() })?;
    let payload = pastes_core::ClipPayload { kind: Some(Kind::Text), text: Some(out), ..Default::default() };
    let mode = if mode == "copy" { "copy" } else { "plain" };
    paste_payload(&app, id, payload, mode)
}

pub fn do_paste(app: &AppHandle, id: i64, mode: &str) -> Res<PasteResult> {
    let payload = app.state::<AppState>().store().payload(id).map_err(err)?;
    paste_payload(app, id, payload, mode)
}

fn paste_payload(app: &AppHandle, id: i64, payload: pastes_core::ClipPayload, mode: &str) -> Res<PasteResult> {
    // PASTES_DEBUG_PANEL=1 時記下每一段的時間（CI 的 Intel Mac 上 ↵ 到貼上慢了約 2 秒，要知道慢在哪）
    let t0 = std::time::Instant::now();
    let debug = std::env::var_os("PASTES_DEBUG_PANEL").is_some();
    let mark = |what: &str| {
        if debug {
            eprintln!("[pastes] 貼上 #{id} {what}：{} ms（時間 {}）", t0.elapsed().as_millis(), chrono::Local::now().format("%H:%M:%S%.3f"));
        }
    };
    mark("收到");
    let state = app.state::<AppState>();
    let plain = mode == "plain";
    let cc = platform::write(&payload, plain).map_err(err)?;
    state.rt().self_change = cc;
    mark("寫入剪貼簿");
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
    mark("切回原本的 App");
    // 等前一個 App 真的回到前景再送 ⌘V。原本固定等 90ms，CI 的 Intel Mac 上不夠：
    // ⌘V 送出時 TextEdit 還沒回到前景，結果什麼都沒貼上。改成看前景 App，最多等 800ms。
    wait_until_front(prev_pid);
    mark("原本的 App 在前景");
    let posted = platform::post_paste();
    mark("送出 ⌘V");
    match posted {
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
    let mut store = state.store();
    // 有備註的紀錄刪掉時，那天日報的重點片段也拿掉它
    let noted = store.note_at(id).map_err(err)?;
    store.delete(id).map_err(err)?;
    if let Some(day) = noted.and_then(local_day) {
        refresh_days(&store, [day]);
        let _ = app.emit("daynote-changed", ());
    }
    drop(store);
    let _ = app.emit("clips-changed", id);
    tray::refresh(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_recent(app: AppHandle, state: State<AppState>, minutes: i64) -> Res<usize> {
    let mut store = state.store();
    let n = store.delete_recent(minutes).map_err(err)?;
    // 刪掉的可能有今天寫了備註的
    refresh_days(&store, [chrono::Local::now().date_naive()]);
    drop(store);
    let _ = app.emit("clips-changed", 0);
    tray::refresh(&app);
    Ok(n)
}

pub fn build_status(state: &AppState) -> Res<Status> {
    let store = state.store();
    let stats = store.stats().map_err(err)?;
    let settings = store.settings().map_err(err)?;
    let hotkey = settings.hotkey.clone();
    let ocr_backlog = store.ocr_backlog().unwrap_or(0);
    drop(store);
    let mut rt = state.rt();
    let paused = rt.is_paused();
    Ok(Status {
        recording: !paused,
        paused_until: rt.paused_until,
        paused_forever: rt.paused_until == Some(PAUSE_FOREVER),
        ignore_next: rt.ignore_next,
        accessibility: platform::accessibility_trusted(),
        screen_capture: platform::screen_capture_allowed(),
        hotkey,
        today: stats.today,
        total: stats.total,
        db_path: stats.db_path,
        blob_dir: stats.blob_dir,
        db_bytes: stats.db_bytes,
        blob_bytes: stats.blob_bytes,
        platform: std::env::consts::OS,
        last_note: rt.last_note.clone(),
        ocr_engine: platform::ocr_engine(),
        ocr_enabled: settings.ocr_enabled,
        ocr_backlog,
        pins_open: rt.pins.len(),
        onboarded: settings.onboarded,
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
pub fn request_screen_capture() -> Res<bool> {
    platform::request_screen_capture();
    Ok(platform::screen_capture_allowed())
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
    let settings = settings.sanitized();
    let (old_hk, new_hk) = (crate::hotkeys(&old), crate::hotkeys(&settings));
    if old_hk != new_hk {
        let mut seen = std::collections::HashSet::new();
        for (what, hk) in &new_hk {
            let id = hk.parse::<tauri_plugin_global_shortcut::Shortcut>().map(|s| s.id()).map_err(|e| format!("{what}快捷鍵 {hk} 看不懂：{e}"))?;
            if !seen.insert(id) {
                return Err(format!("{what}快捷鍵 {hk} 和另一組重複了"));
            }
        }
        let gs = app.global_shortcut();
        for (_, hk) in &old_hk {
            let _ = gs.unregister(hk.as_str());
        }
        for (what, hk) in &new_hk {
            if let Err(e) = gs.register(hk.as_str()) {
                for (_, h) in &new_hk {
                    let _ = gs.unregister(h.as_str());
                }
                for (_, h) in &old_hk {
                    let _ = gs.register(h.as_str());
                }
                return Err(format!("{what}快捷鍵 {hk} 無法使用：{e}"));
            }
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
    /// 日報檔的各區塊（第四期）；沒有檔案時是 None
    pub note: Option<DayNoteView>,
}

use pastes_core::daynote::{self, DayNoteView};

/// 這天日報檔的位置：產生過就用當時記下的路徑，否則用設定的資料夾。
fn day_path(store: &pastes_core::Store, settings: &Settings, date: &str) -> Res<std::path::PathBuf> {
    let row = store.summary(date).map_err(err)?;
    Ok(row.and_then(|r| r.path).map(std::path::PathBuf::from).unwrap_or_else(|| summary::markdown_path(settings, date)))
}

fn parse_day(date: &str) -> Res<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| format!("日期格式不對：{date}"))
}

fn local_day(ms: i64) -> Option<chrono::NaiveDate> {
    chrono::DateTime::from_timestamp_millis(ms).map(|t| t.with_timezone(&chrono::Local).date_naive())
}

/// 重列這些日子日報的「重點片段」（失敗只記 log，不擋住使用者的動作）。
fn refresh_days(store: &pastes_core::Store, days: impl IntoIterator<Item = chrono::NaiveDate>) {
    let Ok(settings) = store.settings() else { return };
    let mut days: Vec<_> = days.into_iter().collect();
    days.sort();
    days.dedup();
    for d in days {
        let date = d.format("%Y-%m-%d").to_string();
        let r = day_path(store, &settings, &date).and_then(|p| daynote::refresh_marked(store, &p, d).map_err(err));
        if let Err(e) = r {
            eprintln!("[pastes] 更新 {date} 的重點片段失敗：{e}");
        }
    }
}

/// 寫或改一筆的備註（空白＝刪掉）。重點片段跟著改：從上次寫備註那天移到今天。
#[tauri::command]
pub fn clip_set_note(app: AppHandle, state: State<AppState>, id: i64, note: String) -> Res<()> {
    let store = state.store();
    let Some(old_at) = store.set_note(id, &note, pastes_core::store::now_ms()).map_err(err)? else {
        return Err("這筆紀錄已經不在了".into());
    };
    let days = [old_at.and_then(local_day), Some(chrono::Local::now().date_naive())];
    refresh_days(&store, days.into_iter().flatten());
    drop(store);
    changed(&app, id);
    let _ = app.emit("daynote-changed", ());
    Ok(())
}

/// 存「我的筆記」。還沒有日報檔也可以寫，會建立檔案。
#[tauri::command]
/// base 是畫面上次從檔案讀到的筆記：檔案裡的筆記跟它不一樣，表示在別處（例如 Obsidian）改過，
/// 不蓋掉，回傳以「conflict:」開頭的錯誤讓畫面問使用者。force 表示使用者確定要蓋掉。
pub fn daynote_save_notes(state: State<AppState>, date: String, notes: String, base: Option<String>, force: Option<bool>) -> Res<DayNoteView> {
    parse_day(&date)?;
    let store = state.store();
    let settings = store.settings().map_err(err)?;
    let path = day_path(&store, &settings, &date)?;
    let notes = notes.trim_end().to_string();
    if !force.unwrap_or(false) {
        if let (Some(base), Some(cur)) = (base, daynote::read_file(&path)) {
            if cur.notes.trim() != base.trim() && cur.notes.trim() != notes.trim() {
                return Err("conflict:日報檔裡的「我的筆記」在別處改過了".into());
            }
        }
    }
    let d = daynote::update_file(&path, &date, |d| d.notes = notes).map_err(err)?;
    Ok(DayNoteView::from(&d))
}

/// 使用者改了模型總結那一段。
#[tauri::command]
pub fn daynote_save_model(state: State<AppState>, date: String, model: String) -> Res<DayNoteView> {
    parse_day(&date)?;
    if state.rt().summary_running.contains(&date) {
        return Err("這天的總結正在產生，等它跑完再改".into());
    }
    let store = state.store();
    let settings = store.settings().map_err(err)?;
    let path = day_path(&store, &settings, &date)?;
    if !path.exists() {
        return Err("這天還沒有日報".into());
    }
    let d = daynote::update_file(&path, &date, |d| d.set_model_by_user(&model)).map_err(err)?;
    Ok(DayNoteView::from(&d))
}

#[tauri::command]
pub fn summary_get(state: State<AppState>, date: String) -> Res<SummaryInfo> {
    let day = parse_day(&date)?;
    let store = state.store();
    let settings = store.settings().map_err(err)?;
    let row = store.summary(&date).map_err(err)?;
    let path = day_path(&store, &settings, &date)?;
    let note = daynote::read_file(&path);
    let info = SummaryInfo {
        date: date.clone(),
        // 給畫面顯示與複製的是沒有標記的版本；只有筆記、還沒有模型總結時是 None
        markdown: note.as_ref().filter(|n| n.model.is_some()).map(|n| n.plain()),
        note: note.as_ref().map(DayNoteView::from),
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

/// 這種模型服務的 API key 有沒有存在鑰匙圈（不回傳 key 本身）。
#[tauri::command]
pub fn llm_key_status(provider: String) -> Res<bool> {
    Ok(crate::keychain::get(&provider).is_some())
}

/// 存 API key 到鑰匙圈；空字串表示刪掉。
#[tauri::command]
pub fn llm_set_key(provider: String, key: String) -> Res<()> {
    if !pastes_core::llm::PROVIDERS.contains(&provider.as_str()) || provider == "ollama" {
        return Err("這種服務不用 API key".into());
    }
    crate::keychain::set(&provider, &key)
}

/// 用畫面上的設定（還沒存也可以）測試模型服務。
#[tauri::command]
pub async fn llm_test(app: AppHandle, settings: Settings) -> Res<String> {
    let settings = settings.sanitized();
    tauri::async_runtime::spawn_blocking(move || summary::test_connection(&app, &settings))
        .await
        .map_err(err)?
}

/// 這個網址算不算本機或內網（設定頁用來提示「這是雲端」）。
#[tauri::command]
pub fn llm_is_local(provider: String, base_url: String) -> Res<bool> {
    Ok(pastes_core::llm::is_local(&pastes_core::llm::effective_base_url(&provider, &base_url)))
}

#[tauri::command]
pub fn summary_run(app: AppHandle, date: String, overwrite: Option<bool>) -> Res<()> {
    summary::run(app, date, overwrite.unwrap_or(false))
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

// ---------- 第二期 ----------

use pastes_core::store::PinGroup;
use pastes_core::timeline::{summary_headline, DayEntry, DayInfo};

fn changed(app: &AppHandle, id: i64) {
    let _ = app.emit("clips-changed", id);
}

#[tauri::command]
pub fn set_shot(app: AppHandle, state: State<AppState>, id: i64, shot: bool) -> Res<()> {
    state.store().set_shot(id, shot).map_err(err)?;
    changed(&app, id);
    Ok(())
}

#[tauri::command]
pub fn reveal_ocr(state: State<AppState>, id: i64) -> Res<Option<String>> {
    state.store().reveal_ocr(id).map_err(err)
}

/// 把圖中辨識出的文字（原文）放到剪貼簿。
#[tauri::command]
pub fn copy_ocr(app: AppHandle, id: i64) -> Res<String> {
    let state = app.state::<AppState>();
    let text = state.store().reveal_ocr(id).map_err(err)?.filter(|t| !t.trim().is_empty()).ok_or("這張圖還沒有辨識出文字")?;
    let payload = pastes_core::ClipPayload { kind: Some(Kind::Text), text: Some(text.clone()), ..Default::default() };
    // 寫入後監看執行緒會把它當成新的一筆文字記下來（來源是 pastes），之後也搜得到
    platform::write(&payload, true).map_err(err)?;
    Ok(format!("已複製圖中文字（{} 字）", text.chars().count()))
}

#[tauri::command]
pub fn reset_ocr(app: AppHandle, state: State<AppState>, only_failed: bool) -> Res<usize> {
    let n = state.store().reset_ocr(only_failed).map_err(err)?;
    state.rt().ocr_wake = true;
    changed(&app, 0);
    Ok(n)
}

// 釘選分組

#[tauri::command]
pub fn groups(state: State<AppState>) -> Res<Vec<PinGroup>> {
    state.store().groups().map_err(err)
}

#[tauri::command]
pub fn pinned_all(state: State<AppState>) -> Res<Vec<ClipView>> {
    state.store().pinned_all().map_err(err)
}

#[tauri::command]
pub fn create_group(app: AppHandle, state: State<AppState>, name: String) -> Res<i64> {
    let id = state.store().create_group(&name).map_err(err)?;
    changed(&app, 0);
    Ok(id)
}

#[tauri::command]
pub fn rename_group(app: AppHandle, state: State<AppState>, id: i64, name: String) -> Res<()> {
    state.store().rename_group(id, &name).map_err(err)?;
    changed(&app, 0);
    Ok(())
}

#[tauri::command]
pub fn delete_group(app: AppHandle, state: State<AppState>, id: i64) -> Res<()> {
    state.store().delete_group(id).map_err(err)?;
    changed(&app, 0);
    Ok(())
}

#[tauri::command]
pub fn reorder_groups(app: AppHandle, state: State<AppState>, ids: Vec<i64>) -> Res<()> {
    state.store().reorder_groups(&ids).map_err(err)?;
    changed(&app, 0);
    Ok(())
}

#[tauri::command]
pub fn reorder_pins(app: AppHandle, state: State<AppState>, group: Option<i64>, ids: Vec<i64>) -> Res<()> {
    state.store().reorder_pins(group, &ids).map_err(err)?;
    changed(&app, 0);
    tray::refresh(&app);
    Ok(())
}

// 時間軸

fn read_headline(path: Option<&str>, settings: &Settings, date: &str) -> Option<String> {
    let p = path.map(std::path::PathBuf::from).unwrap_or_else(|| summary::markdown_path(settings, date));
    let md = std::fs::read_to_string(p).ok()?;
    // 只看模型總結那一段；我的筆記不算總結
    summary_headline(&daynote::DayNote::parse(&md).model?, 60)
}

/// 有紀錄的日子；before 是 YYYY-MM-DD（不含），翻頁用。
#[tauri::command]
pub fn days(state: State<AppState>, before: Option<String>, limit: Option<usize>) -> Res<Vec<DayInfo>> {
    let before = match before {
        Some(b) => Some(chrono::NaiveDate::parse_from_str(&b, "%Y-%m-%d").map_err(|_| format!("日期格式不對：{b}"))?),
        None => None,
    };
    let store = state.store();
    let settings = store.settings().map_err(err)?;
    let mut days = store.days(before, limit.unwrap_or(30)).map_err(err)?;
    drop(store);
    for d in &mut days {
        d.headline = read_headline(d.summary_path.as_deref(), &settings, &d.date);
    }
    Ok(days)
}

#[tauri::command]
pub fn day_clips(state: State<AppState>, date: String, limit: Option<usize>, offset: Option<usize>) -> Res<Vec<DayEntry>> {
    let day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| format!("日期格式不對：{date}"))?;
    state.store().day_clips(day, limit.unwrap_or(usize::MAX), offset.unwrap_or(0)).map_err(err)
}

// 匯出

#[derive(Serialize)]
pub struct ExportResult {
    pub path: String,
    pub count: usize,
}

/// 匯出到 ~/Documents/pastes-export/。date 為 None 時匯出全部；format 是 md 或 json。
#[tauri::command]
pub async fn export(app: AppHandle, date: Option<String>, format: String, include_secrets: bool) -> Res<ExportResult> {
    let day = match &date {
        Some(d) => Some(chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| format!("日期格式不對：{d}"))?),
        None => None,
    };
    let x = app.state::<AppState>().store().export(day, include_secrets).map_err(err)?;
    let (body, ext) = match format.as_str() {
        "json" => (pastes_core::export::to_json(&x).map_err(err)?, "json"),
        _ => (pastes_core::export::to_markdown(&x), "md"),
    };
    let dir = dirs_documents().join("pastes-export");
    std::fs::create_dir_all(&dir).map_err(|e| format!("無法建立資料夾 {}：{e}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = match &date {
        Some(d) => format!("pastes-{d}.{ext}"),
        None => format!("pastes-all-{stamp}.{ext}"),
    };
    let path = dir.join(name);
    std::fs::write(&path, body).map_err(|e| format!("無法寫入 {}：{e}", path.display()))?;
    Ok(ExportResult { path: path.display().to_string(), count: x.items.len() })
}

fn dirs_documents() -> std::path::PathBuf {
    let home = std::env::var("HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::PathBuf::from("."));
    home.join("Documents")
}

// 釘到螢幕

#[tauri::command]
pub async fn pin_image(app: AppHandle, id: i64) -> Res<String> {
    // 面板收起並把焦點還給原本的 App；釘圖視窗不搶焦點
    crate::hide_panel(&app, true);
    crate::pin::open(&app, id)
}

/// 釘圖頁面問自己要顯示哪一筆。
#[tauri::command]
pub fn pin_clip(window: tauri::WebviewWindow, state: State<AppState>) -> Res<Option<ClipView>> {
    let id = state.rt().pins.get(window.label()).copied();
    match id {
        Some(id) => state.store().get(id).map_err(err),
        None => Ok(None),
    }
}

#[tauri::command]
pub fn pin_close(app: AppHandle, window: tauri::WebviewWindow) -> Res<()> {
    {
        let state = app.state::<AppState>();
        let mut rt = state.rt();
        rt.pins.remove(window.label());
        rt.pin_alpha.remove(window.label());
    }
    let _ = window.destroy();
    crate::pin::save_soon(&app);
    tray::refresh(&app);
    Ok(())
}

/// ⌥＋滾輪調透明度；回傳新的透明度。
#[tauri::command]
pub fn pin_alpha(app: AppHandle, window: tauri::WebviewWindow, delta: f64) -> Res<f64> {
    crate::pin::change_alpha(&app, window.label(), delta)
}

#[tauri::command]
pub fn pin_close_all(app: AppHandle) -> Res<()> {
    crate::pin::close_all(&app);
    Ok(())
}

// 第三期：框選截圖

#[tauri::command]
pub fn capture_start(app: AppHandle) -> Res<()> {
    crate::capture::start(&app)
}

/// 框選層問自己是哪個螢幕。
#[tauri::command]
pub fn capture_info(window: tauri::WebviewWindow, state: State<AppState>) -> Res<crate::capture::Screen> {
    state.rt().capture.get(window.label()).cloned().ok_or_else(|| "框選已經結束".into())
}

/// 這個螢幕的截圖（PNG 原始位元組，不轉 base64）。
#[tauri::command]
pub fn capture_image(window: tauri::WebviewWindow, state: State<AppState>) -> Res<tauri::ipc::Response> {
    let file = state.rt().capture.get(window.label()).map(|s| s.file.clone()).ok_or("框選已經結束")?;
    std::fs::read(&file).map(tauri::ipc::Response::new).map_err(err)
}

#[tauri::command]
pub fn capture_show(app: AppHandle, window: tauri::WebviewWindow) -> Res<()> {
    crate::capture::show(&app, window.label());
    Ok(())
}

/// 框好的圖片：請求內容是 PNG 原始位元組，標頭 x-action 是 copy、pin 或 save。
#[tauri::command]
pub fn capture_finish(app: AppHandle, request: tauri::ipc::Request<'_>) -> Res<String> {
    let action = request.headers().get("x-action").and_then(|v| v.to_str().ok()).unwrap_or("copy").to_string();
    let tauri::ipc::InvokeBody::Raw(png) = request.body() else { return Err("沒有收到圖片".into()) };
    crate::capture::finish(&app, &action, png.clone())
}

#[tauri::command]
pub fn capture_cancel(app: AppHandle) -> Res<()> {
    crate::capture::close(&app, true);
    Ok(())
}

/// 框選層按 C：複製游標下的色碼並結束框選（色碼照常記成一筆「顏色」）。
#[tauri::command]
pub fn capture_copy_text(app: AppHandle, text: String) -> Res<()> {
    crate::capture::copy_text(&app, &text)
}

// 首次啟動引導

#[tauri::command]
pub fn finish_onboarding(state: State<AppState>) -> Res<Settings> {
    let store = state.store();
    let mut s = store.settings().map_err(err)?;
    s.onboarded = true;
    store.save_settings(&s).map_err(err)
}
