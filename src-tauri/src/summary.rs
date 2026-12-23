//! 每晚總結：呼叫 pastes_daily.py --source pastes，並把結果記到 summaries 表。
//! 腳本和 App 一起打包在 Resources 裡；開發時用 repo 的 scripts/。

use crate::state::AppState;
use pastes_core::settings::parse_hhmm;
use pastes_core::store::{now_ms, SummaryRow};
use pastes_core::Settings;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, Clone)]
pub struct SummaryEvent {
    pub date: String,
    pub status: String,
    pub message: Option<String>,
}

#[derive(Deserialize)]
struct ScriptResult {
    status: String,
    path: Option<String>,
    clip_count: Option<i64>,
    model: Option<String>,
    message: Option<String>,
}

pub fn script_path(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(dir) = app.path().resource_dir() {
        let p = dir.join("pastes_daily.py");
        if p.exists() {
            return Some(p);
        }
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../scripts/pastes_daily.py");
    dev.exists().then_some(dev)
}

pub fn python(settings: &Settings) -> PathBuf {
    if !settings.python_path.trim().is_empty() {
        return PathBuf::from(settings.python_path.trim());
    }
    for p in ["/usr/bin/python3", "/opt/homebrew/bin/python3", "/usr/local/bin/python3"] {
        if std::path::Path::new(p).exists() {
            return PathBuf::from(p);
        }
    }
    PathBuf::from("python3")
}

pub fn out_dir(settings: &Settings) -> PathBuf {
    let s = settings.summary_out_dir.trim();
    if s.is_empty() {
        return dirs_home().join("Documents/pastes-daily");
    }
    if let Some(rest) = s.strip_prefix("~/") {
        return dirs_home().join(rest);
    }
    PathBuf::from(s)
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn markdown_path(settings: &Settings, date: &str) -> PathBuf {
    out_dir(settings).join(format!("{date}.md"))
}

fn emit(app: &AppHandle, date: &str, status: &str, message: Option<String>) {
    let _ = app.emit("summary-status", SummaryEvent { date: date.into(), status: status.into(), message });
}

/// 在背景執行一次總結。同一天已經在跑就不重複。
pub fn run(app: AppHandle, date: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut rt = state.rt();
        if rt.summary_running.contains(&date) {
            return Err("這天的總結正在產生".into());
        }
        rt.summary_running.insert(date.clone());
        rt.summary_attempted.insert(date.clone());
    }
    let (settings, db) = {
        let store = state.store();
        (store.settings().map_err(|e| e.to_string())?, store.db_path())
    };
    let Some(script) = script_path(&app) else {
        state.rt().summary_running.remove(&date);
        return Err("找不到 pastes_daily.py".into());
    };
    emit(&app, &date, "running", None);
    let app2 = app.clone();
    std::thread::spawn(move || {
        let out = Command::new(python(&settings))
            .arg(&script)
            .args(["--source", "pastes", "--status-json", "--date", &date, "--model", &settings.summary_model])
            .args(["--strategy", &settings.summary_strategy])
            .arg("--db")
            .arg(&db)
            .arg("--out-dir")
            .arg(out_dir(&settings))
            .output();
        let state = app2.state::<AppState>();
        let row = match out {
            Err(e) => SummaryRow { date: date.clone(), model: Some(settings.summary_model.clone()), path: None, created_at: Some(now_ms()), clip_count: None, status: "error".into(), message: Some(format!("無法執行 python3：{e}")) },
            Ok(o) => {
                let stdout = String::from_utf8_lossy(&o.stdout);
                let stderr = String::from_utf8_lossy(&o.stderr);
                let parsed = stdout.lines().rev().find_map(|l| serde_json::from_str::<ScriptResult>(l.trim()).ok());
                match parsed {
                    Some(r) if o.status.success() => SummaryRow {
                        date: date.clone(),
                        model: r.model.or(Some(settings.summary_model.clone())),
                        path: r.path,
                        created_at: Some(now_ms()),
                        clip_count: r.clip_count,
                        status: r.status,
                        message: r.message,
                    },
                    _ => SummaryRow {
                        date: date.clone(),
                        model: Some(settings.summary_model.clone()),
                        path: None,
                        created_at: Some(now_ms()),
                        clip_count: None,
                        status: "error".into(),
                        message: Some(last_lines(&stderr, 6).unwrap_or_else(|| format!("腳本結束代碼 {:?}", o.status.code()))),
                    },
                }
            }
        };
        let _ = state.store().put_summary(&row);
        state.rt().summary_running.remove(&date);
        emit(&app2, &date, &row.status, row.message.clone());
    });
    Ok(())
}

fn last_lines(s: &str, n: usize) -> Option<String> {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines[lines.len().saturating_sub(n)..].join("\n"))
}

/// 每分鐘檢查一次：到了設定時間、今天有紀錄、還沒產生過，就自動產生。
/// 啟動時也補做昨天的（Mac 在 23:50 睡著的情況）。
pub fn start_scheduler(app: AppHandle) {
    std::thread::spawn(move || {
        let mut first = true;
        loop {
            if let Err(e) = tick(&app, first) {
                eprintln!("[pastes] 排程檢查失敗：{e}");
            }
            first = false;
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    });
}

fn tick(app: &AppHandle, startup: bool) -> anyhow::Result<()> {
    let state = app.state::<AppState>();
    let (settings, candidates) = {
        let store = state.store();
        let settings = store.settings()?;
        if !settings.summary_auto {
            return Ok(());
        }
        let now = chrono::Local::now();
        let today = now.date_naive();
        let mut c = Vec::new();
        if startup {
            let y = today - chrono::Duration::days(1);
            c.push(y);
        }
        if let Some((h, m)) = parse_hhmm(&settings.summary_time) {
            if now.format("%H:%M").to_string() >= format!("{h:02}:{m:02}") {
                c.push(today);
            }
        }
        let mut due = Vec::new();
        for d in c {
            let key = d.format("%Y-%m-%d").to_string();
            let done = matches!(store.summary(&key)?, Some(r) if r.status == "ok" || r.status == "empty");
            if !done && store.day_count(d)? > 0 {
                due.push(key);
            }
        }
        (settings, due)
    };
    let _ = settings;
    for key in candidates {
        if state.rt().summary_attempted.contains(&key) {
            continue;
        }
        let _ = run(app.clone(), key);
    }
    Ok(())
}
