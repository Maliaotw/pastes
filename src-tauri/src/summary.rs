//! 每晚總結：呼叫 pastes_daily.py --source pastes，並把結果記到 summaries 表。
//! 腳本和 App 一起打包在 Resources 裡；開發時用 repo 的 scripts/。

use crate::state::AppState;
use pastes_core::settings::parse_hhmm;
use pastes_core::store::{now_ms, SummaryRow};
use pastes_core::{llm, Settings};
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
/// overwrite：日報的模型總結被手動改過時也照樣換新（「我的筆記」不受影響）。
pub fn run(app: AppHandle, date: String, overwrite: bool) -> Result<(), String> {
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
        let out = match cloud_refusal(&settings) {
            Some(msg) => Ok(refused_output(&msg)),
            None => llm_command(&settings, &script)
                .args(["--source", "pastes", "--status-json", "--date", &date])
                .args(["--strategy", &settings.summary_strategy])
                .args(overwrite.then_some("--overwrite-edits"))
                .arg("--db")
                .arg(&db)
                .arg("--out-dir")
                .arg(out_dir(&settings))
                .output(),
        };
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
        // 模型總結被手改過、沒有覆蓋：日報沒變，不改掉上次產生的紀錄
        if row.status != "edited" {
            let _ = state.store().put_summary(&row);
        }
        state.rt().summary_running.remove(&date);
        emit(&app2, &date, &row.status, row.message.clone());
    });
    Ok(())
}

/// 執行日報腳本的指令，帶上模型服務的設定。API key 從鑰匙圈取出、用環境變數傳，不放在參數裡。
pub fn llm_command(settings: &Settings, script: &std::path::Path) -> Command {
    let mut cmd = Command::new(python(settings));
    cmd.arg(script)
        .args(["--provider", &settings.llm_provider])
        .args(["--base-url", &llm::effective_base_url(&settings.llm_provider, &settings.llm_base_url)])
        .args(["--model", &settings.summary_model]);
    if !settings.vision_model.is_empty() {
        cmd.args(["--vision-model", &settings.vision_model]);
    }
    if settings.llm_allow_cloud {
        cmd.arg("--allow-cloud");
    }
    cmd.env_remove("PASTES_LLM_API_KEY");
    if settings.llm_provider != "ollama" {
        if let Some(key) = crate::keychain::get(&settings.llm_provider) {
            cmd.env("PASTES_LLM_API_KEY", key);
        }
    }
    cmd
}

/// 雲端網址、又沒允許送到雲端時，不執行腳本，回傳原因。腳本自己也會擋，這裡先擋是為了連程序都不開。
pub fn cloud_refusal(settings: &Settings) -> Option<String> {
    let url = llm::effective_base_url(&settings.llm_provider, &settings.llm_base_url);
    (!settings.llm_allow_cloud && !llm::is_local(&url))
        .then(|| format!("{url} 是雲端服務，設定頁「允許把剪貼簿內容送到雲端模型」沒有打開，沒有送出。"))
}

/// 被擋下時假裝成腳本的輸出，讓後面的處理照常記成錯誤。
fn refused_output(msg: &str) -> std::process::Output {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    std::process::Output {
        #[cfg(unix)]
        status: std::process::ExitStatus::from_raw(1 << 8),
        #[cfg(not(unix))]
        status: Command::new("cmd").args(["/C", "exit 1"]).status().expect("exit status"),
        stdout: Vec::new(),
        stderr: msg.as_bytes().to_vec(),
    }
}

/// 測試連線：送一句話給設定的模型服務（用畫面上還沒存的設定），回傳結果文字。
pub fn test_connection(app: &AppHandle, settings: &Settings) -> Result<String, String> {
    if let Some(msg) = cloud_refusal(settings) {
        return Err(msg);
    }
    let script = script_path(app).ok_or("找不到 pastes_daily.py")?;
    let out = llm_command(settings, &script).args(["--test-connection", "--status-json"]).output()
        .map_err(|e| format!("無法執行 python3：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed = stdout.lines().rev().find_map(|l| serde_json::from_str::<ScriptResult>(l.trim()).ok());
    match parsed {
        Some(r) if out.status.success() => Ok(r.message.unwrap_or_else(|| "可以用".into())),
        Some(r) => Err(r.message.unwrap_or_else(|| "連線失敗".into())),
        None => Err(last_lines(&String::from_utf8_lossy(&out.stderr), 4).unwrap_or_else(|| "連線失敗".into())),
    }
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
        let _ = run(app.clone(), key, false);
    }
    Ok(())
}
