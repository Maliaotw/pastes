//! 本機驗證用的操作通道：環境變數 `PASTES_VERIFY_CMDS=<檔案>` 有值時，App 每 100 毫秒讀這個檔案，
//! 依序執行新加的每一行，結果寫到 stderr：`[verify] <行號> <指令> → <結果>`。
//!
//! 給沒有輔助使用權限的驗證環境用（送不了按鍵，也點不了選單列）：用和按鍵、選單相同的程式路徑
//! 叫出面板、釘圖、暫停記錄，再印出視窗狀態，外面的腳本（scripts/verify/verify-local.sh）據此判斷。
//! 沒設這個變數時完全不做事。
//!
//! 指令：
//! - `panel`：等同按 ⇧⌘V（記下前景 App、叫出面板）
//! - `hide`：等同按 Esc 收起面板
//! - `pin <編號>`：等同在面板按 ⌘T（收起面板、焦點還給原本的 App、釘圖）
//! - `menu <項目>`：等同點選單列選單，例如 `menu ignore`、`menu pause:30`、`menu resume`、`menu delete15`
//! - `state`：印出選單列圖示與每個視窗的狀態（`[verify] state <視窗> visible=… onActiveSpace=…`）
//! - `js <視窗> <程式碼>`：在那個視窗（`panel`、`main`）的網頁裡執行一段 async 函式的內容，
//!   回傳值稍後印成 `[verify] js-result <編號> ok <值>`（出錯是 `err <訊息>`）。用來操作介面：
//!   點按鈕、填欄位、送按鍵給網頁，走的是和使用者操作同一套前端程式
//! - `quit`：結束 App

use std::io::{BufRead, Seek};
use tauri::{AppHandle, Manager};

static JS_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn enabled() -> bool {
    std::env::var_os("PASTES_VERIFY_CMDS").is_some_and(|s| !s.is_empty())
}

/// `js` 指令的回傳值。沒開驗證通道時什麼都不做。
#[tauri::command]
pub fn verify_report(id: u64, ok: bool, text: String) {
    if enabled() {
        let text = text.replace('\n', "\\n");
        eprintln!("[verify] js-result {id} {} {text}", if ok { "ok" } else { "err" });
    }
}

pub fn start(app: AppHandle) {
    if !enabled() {
        return;
    }
    let Some(path) = std::env::var_os("PASTES_VERIFY_CMDS") else { return };
    std::thread::spawn(move || {
        let mut done = 0usize;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Ok(mut f) = std::fs::File::open(&path) else { continue };
            let _ = f.rewind();
            let lines: Vec<String> = std::io::BufReader::new(f).lines().map_while(Result::ok).collect();
            // 只執行寫完整的行（最後一行還沒換行時先不跑）
            let complete = std::fs::read(&path).map(|b| b.ends_with(b"\n")).unwrap_or(false);
            let n = if complete { lines.len() } else { lines.len().saturating_sub(1) };
            while done < n {
                let cmd = lines[done].trim().to_string();
                done += 1;
                if cmd.is_empty() {
                    continue;
                }
                let app2 = app.clone();
                let c2 = cmd.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = app.run_on_main_thread(move || {
                    let _ = tx.send(run(&app2, &c2));
                });
                let out = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or_else(|_| "逾時".into());
                eprintln!("[verify] {done} {cmd} → {out}");
            }
        }
    });
}

fn run(app: &AppHandle, cmd: &str) -> String {
    let (name, arg) = cmd.split_once(' ').map_or((cmd, ""), |(a, b)| (a, b.trim()));
    match name {
        "panel" => {
            crate::toggle_panel(app);
            "ok".into()
        }
        "hide" => {
            crate::hide_panel(app, true);
            "ok".into()
        }
        "menu" => {
            crate::tray::on_menu(app, arg);
            "ok".into()
        }
        "pin" => {
            let Ok(id) = arg.parse::<i64>() else { return "pin 要給紀錄編號".into() };
            crate::hide_panel(app, true);
            match crate::pin::open(app, id) {
                Ok(label) => format!("ok {label}"),
                Err(e) => format!("失敗：{e}"),
            }
        }
        "state" => {
            // 選單列圖示：有沒有建立、在螢幕上的位置（macOS 26 的選單列圖示不在 App 自己的視窗清單裡，外面看不到）
            match app.tray_by_id(crate::tray::TRAY_ID) {
                Some(t) => eprintln!("[verify] state tray present rect={:?}", t.rect().ok().flatten().map(|r| (r.position, r.size))),
                None => eprintln!("[verify] state tray missing"),
            }
            let mut labels: Vec<String> = app.webview_windows().keys().cloned().collect();
            labels.sort();
            for l in labels {
                if let Some(w) = app.get_webview_window(&l) {
                    eprintln!("[verify] state {l} {}", crate::platform::panel_state(&w));
                }
            }
            "ok".into()
        }
        "js" => {
            let Some((label, code)) = arg.split_once(' ') else { return "js 要給視窗與程式碼".into() };
            let Some(w) = app.get_webview_window(label) else { return format!("沒有視窗 {label}") };
            let id = JS_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let wrapped = format!(
                "(async () => {{ const rep = (ok, v) => window.__TAURI_INTERNALS__.invoke('verify_report', {{ id: {id}, ok, text: String(v) }}); \
                 try {{ const v = await (async () => {{ {code} }})(); await rep(true, v); }} catch (e) {{ await rep(false, e && e.stack || e); }} }})()"
            );
            match w.eval(&wrapped) {
                Ok(()) => format!("sent {id}"),
                Err(e) => format!("失敗：{e}"),
            }
        }
        // 開著的釘圖（位置、大小、透明度）與資料庫裡存的那份
        "pins" => {
            let now = serde_json::to_string(&crate::pin::snapshot(app)).unwrap_or_default();
            let saved = app.state::<crate::state::AppState>().store().value("open_pins").ok().flatten().unwrap_or_default();
            format!("now={now} saved={saved}")
        }
        "alpha" => {
            let Some((label, d)) = arg.split_once(' ') else { return "alpha 要給視窗與變化量".into() };
            match crate::pin::change_alpha(app, label, d.parse().unwrap_or(0.0)) {
                Ok(a) => format!("ok {a}"),
                Err(e) => format!("失敗：{e}"),
            }
        }
        "quit" => {
            app.exit(0);
            "ok".into()
        }
        _ => format!("不認得的指令「{cmd}」"),
    }
}
