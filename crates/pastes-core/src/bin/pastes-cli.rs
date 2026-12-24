//! pastes 的指令列工具：匯入舊資料、搜尋、統計、效能測試。和 App 共用同一個資料庫。
//!
//!   pastes-cli import ~/.pastes        匯入舊版資料夾
//!   pastes-cli search kubectl          搜尋（支援 app: type: date:）
//!   pastes-cli stats                   筆數與資料大小
//!   pastes-cli add "文字"              手動加一筆（測試用）
//!   pastes-cli days                    有紀錄的日子與筆數
//!   pastes-cli export [日期] [--json] [--raw]
//!                                      匯出某一天（YYYY-MM-DD）或全部，預設 Markdown、遮蔽敏感字串
//!   pastes-cli bench 100000            在暫存資料庫塞 N 筆並量搜尋時間
//!
//! 資料夾預設 ~/.pastes，可用環境變數 PASTES_HOME 或 --home 指定。

use anyhow::{bail, Result};
use pastes_core::store::{default_root, now_ms};
use pastes_core::{legacy, AppInfo, Capture, SearchOpts, Store};
use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut home = default_root();
    if let Some(i) = args.iter().position(|a| a == "--home") {
        if i + 1 >= args.len() {
            bail!("--home 後面要接資料夾");
        }
        home = PathBuf::from(args.remove(i + 1));
        args.remove(i);
    }
    let cmd = args.first().cloned().unwrap_or_default();
    let rest = args.get(1..).unwrap_or(&[]).join(" ");
    match cmd.as_str() {
        "import" => {
            let dir = if rest.is_empty() { default_root() } else { PathBuf::from(shellexpand(&rest)) };
            let mut store = Store::open(&home)?;
            let st = store.settings()?;
            let stats = legacy::import_dir(&mut store, &dir, &st.excluded_apps, st.max_image_mb as usize * 1_048_576)?;
            println!("{}", serde_json::to_string_pretty(&stats)?);
        }
        "search" => {
            let store = Store::open(&home)?;
            let t = Instant::now();
            let res = store.search(&SearchOpts { query: rest, limit: 50, ..Default::default() })?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            for c in &res {
                let when = chrono::DateTime::from_timestamp_millis(c.last_seen).unwrap().with_timezone(&chrono::Local);
                println!("#{:<6} {:<5} {} {:<14} {}", c.id, c.kind.as_str(), when.format("%m-%d %H:%M"), c.source_app.clone().unwrap_or_default(), c.title);
            }
            eprintln!("{} 筆，{ms:.1} ms", res.len());
        }
        "stats" => {
            let store = Store::open(&home)?;
            println!("{}", serde_json::to_string_pretty(&store.stats()?)?);
        }
        "add" => {
            let mut store = Store::open(&home)?;
            let cap = Capture { text: Some(rest), source: AppInfo { bundle_id: None, name: Some("pastes-cli".into()) }, at_ms: now_ms(), ..Default::default() };
            let r = store.record(&cap, 20 << 20)?;
            println!("{}", serde_json::to_string(&r)?);
        }
        "add-image" => {
            // 驗證用：把一張圖片當成剛複製的圖片記錄下來；加 --shot 等同系統截圖程式的線索
            let words: Vec<&str> = rest.split_whitespace().collect();
            let path = words.iter().find(|w| !w.starts_with("--")).ok_or_else(|| anyhow::anyhow!("用法：add-image <圖片> [--shot]"))?;
            let bytes = std::fs::read(path)?;
            let format = if path.to_lowercase().ends_with(".tiff") || path.to_lowercase().ends_with(".tif") { "tiff" } else { "png" };
            let mut store = Store::open(&home)?;
            let cap = Capture {
                image: Some(pastes_core::model::ImageData { bytes, format: format.into() }),
                screenshot_hint: words.contains(&"--shot"),
                source: AppInfo { bundle_id: None, name: Some("pastes-cli".into()) },
                at_ms: now_ms(),
                ..Default::default()
            };
            let r = store.record(&cap, 20 << 20)?;
            println!("{}", serde_json::to_string(&r)?);
        }
        "days" => {
            let store = Store::open(&home)?;
            for d in store.days(None, 60)? {
                println!("{}  {:>4} 筆  {:>4} 次  {}", d.date, d.count, d.copies, d.summary_status.unwrap_or_else(|| "-".into()));
            }
        }
        "export" => {
            let store = Store::open(&home)?;
            let words: Vec<&str> = rest.split_whitespace().collect();
            let json = words.contains(&"--json");
            let raw = words.contains(&"--raw");
            let day = match words.iter().find(|w| !w.starts_with("--")) {
                Some(d) => Some(chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| anyhow::anyhow!("日期要 YYYY-MM-DD：{d}"))?),
                None => None,
            };
            let x = store.export(day, raw)?;
            if json {
                println!("{}", pastes_core::export::to_json(&x)?);
            } else {
                print!("{}", pastes_core::export::to_markdown(&x));
            }
        }
        "bench" => bench(rest.trim().parse().unwrap_or(100_000))?,
        _ => {
            eprintln!("用法：pastes-cli [--home 資料夾] import|search|stats|add|add-image|days|export|bench ...");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn shellexpand(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = dirs::home_dir() {
            return h.join(rest).display().to_string();
        }
    }
    p.to_string()
}

/// 塞 N 筆擬真的資料（指令、SQL、中英文句子、網址），再量常見搜尋的時間。
fn bench(n: usize) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("pastes-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = Store::open(&dir)?;
    let words = ["報表", "部署", "訂單", "客戶", "會議", "錯誤", "設定", "匯出", "權限", "測試", "資料庫", "排程"];
    let cmds = ["kubectl -n rms get pods", "git checkout -b feature", "docker compose up -d", "SELECT * FROM rms_order WHERE id =", "curl -s https://api.example.com/v1/items?page="];
    let apps = ["iTerm2", "Slack", "Chrome", "VS Code", "DataGrip", "LINE", "Notes"];
    let t = Instant::now();
    let start = now_ms() - 90 * 86_400_000;
    for i in 0..n {
        let s = match i % 4 {
            0 => format!("{} {}", cmds[i % cmds.len()], i),
            1 => format!("明天跟 PM 討論{}的{}，編號 {}", words[i % words.len()], words[(i / 7) % words.len()], i),
            2 => format!("https://example.com/docs/{}/{}", words[i % words.len()].len(), i),
            _ => format!("Lorem ipsum note {} about {} and {}", i, apps[i % apps.len()], words[(i / 3) % words.len()]),
        };
        let cap = Capture { text: Some(s), source: AppInfo { bundle_id: None, name: Some(apps[i % apps.len()].into()) }, at_ms: start + i as i64 * 60_000, ..Default::default() };
        store.record(&cap, 1 << 20)?;
    }
    println!("寫入 {n} 筆：{:.1} 秒", t.elapsed().as_secs_f64());
    for query in ["", "kubectl", "報表", "資料庫", "rms_order", "app:slack 會議", "type:link docs", "zzz找不到"] {
        let mut best = f64::MAX;
        let mut count = 0;
        for _ in 0..5 {
            let t = Instant::now();
            count = store.search(&SearchOpts { query: query.into(), limit: 200, ..Default::default() })?.len();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("搜尋 {:<16} {:>4} 筆  {:>7.2} ms", format!("「{query}」"), count, best);
    }
    // 第二期：釘選分組（面板的釘選要 JOIN 分組排序）、時間軸
    let g = store.create_group("RMS")?;
    let pins: Vec<i64> = store.search(&SearchOpts { query: "kubectl".into(), limit: 20, ..Default::default() })?.iter().map(|c| c.id).collect();
    store.reorder_pins(Some(g), &pins)?;
    type Probe = Box<dyn Fn(&Store) -> Result<usize>>;
    let probes: Vec<(&str, Probe)> = vec![
        ("面板（20 筆釘選）", Box::new(|s: &Store| Ok(s.search(&SearchOpts { limit: 200, ..Default::default() })?.len()))),
        ("時間軸 90 天", Box::new(|s: &Store| Ok(s.days(None, 90)?.len()))),
        ("時間軸某一天", Box::new(|s: &Store| Ok(s.day_clips(chrono::Local::now().date_naive() - chrono::Duration::days(45), 500, 0)?.len()))),
    ];
    for (label, f) in probes {
        let mut best = f64::MAX;
        let mut count = 0;
        for _ in 0..5 {
            let t = Instant::now();
            count = f(&store)?;
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{:<18} {:>4} 筆  {:>7.2} ms", label, count, best);
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
