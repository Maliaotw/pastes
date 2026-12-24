//! 匯出某一天或全部紀錄成 Markdown 或 JSON。
//!
//! 預設匯出遮蔽後的內容（和面板、日報看到的一樣）；`include_secrets` 為真時才匯出原文。
//! 圖片不複製，只寫原圖在 ~/.pastes/blobs/ 的路徑。

use crate::model::Kind;
use crate::store::{local_day_range, Store};
use anyhow::Result;
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ExportItem {
    pub id: i64,
    pub kind: Kind,
    pub shot: bool,
    /// 文字內容（遮蔽或原文，看匯出選項）；圖片是辨識出的文字。
    pub text: Option<String>,
    pub redacted: bool,
    pub source_app: Option<String>,
    pub first_seen: String,
    pub last_seen: String,
    pub copy_count: i64,
    pub pinned: bool,
    pub pin_group: Option<String>,
    pub files: Vec<String>,
    pub image_path: Option<String>,
    /// 範圍內每一次複製的時間
    pub copied_at: Vec<String>,
    /// 使用者寫的備註（第四期）
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Export {
    pub app: &'static str,
    pub version: i64,
    pub exported_at: String,
    /// 匯出的日期；None 表示全部
    pub date: Option<String>,
    pub include_secrets: bool,
    pub items: Vec<ExportItem>,
}

fn iso(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map(|t| t.format("%Y-%m-%dT%H:%M:%S%:z").to_string()).unwrap_or_default()
}

impl Store {
    /// 收集要匯出的紀錄。`day` 為 None 時匯出全部，依第一次複製的時間排序。
    pub fn export(&self, day: Option<NaiveDate>, include_secrets: bool) -> Result<Export> {
        let (s, e) = day.map(local_day_range).unwrap_or((i64::MIN, i64::MAX));
        let mut st = self.conn().prepare(
            "SELECT c.id, c.kind, c.shot, c.text, c.masked, c.redacted, c.ocr, c.ocr_masked, c.source_app, c.first_seen, c.last_seen,
                    c.copy_count, c.pinned, g.name,
                    (SELECT b.path FROM blobs b WHERE b.clip_id = c.id AND b.format = 'public.png' LIMIT 1),
                    (SELECT GROUP_CONCAT(at) FROM (SELECT at FROM copy_events WHERE clip_id = c.id AND at >= ?1 AND at < ?2 ORDER BY at)),
                    c.note
             FROM clips c LEFT JOIN pin_groups g ON g.id = c.pin_group
             WHERE c.id IN (SELECT clip_id FROM copy_events WHERE at >= ?1 AND at < ?2)
                OR (?3 AND c.id NOT IN (SELECT clip_id FROM copy_events))
             ORDER BY c.first_seen, c.id",
        )?;
        let all = day.is_none();
        let items = st
            .query_map(params![s, e, all], |r| {
                let kind = Kind::parse(&r.get::<_, String>(1)?).unwrap_or(Kind::Text);
                let text: Option<String> = r.get(3)?;
                let masked: Option<String> = r.get(4)?;
                let redacted: bool = r.get(5)?;
                let ocr: Option<String> = r.get(6)?;
                let ocr_masked: Option<String> = r.get(7)?;
                let (shown, red) = if kind == Kind::Image {
                    match (&ocr_masked, include_secrets) {
                        (Some(m), false) => (Some(m.clone()), true),
                        _ => (ocr.clone(), false),
                    }
                } else if redacted && !include_secrets {
                    (masked, true)
                } else {
                    (text.clone(), false)
                };
                let events: Option<String> = r.get(15)?;
                Ok(ExportItem {
                    id: r.get(0)?,
                    kind,
                    shot: r.get(2)?,
                    files: if kind == Kind::File { text.unwrap_or_default().lines().map(str::to_string).collect() } else { vec![] },
                    text: if kind == Kind::File { None } else { shown },
                    redacted: red,
                    source_app: r.get(8)?,
                    first_seen: iso(r.get(9)?),
                    last_seen: iso(r.get(10)?),
                    copy_count: r.get(11)?,
                    pinned: r.get(12)?,
                    pin_group: r.get(13)?,
                    image_path: r.get(14)?,
                    note: r.get(16)?,
                    copied_at: events.unwrap_or_default().split(',').filter_map(|x| x.parse::<i64>().ok()).map(iso).collect(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Export {
            app: "pastes",
            version: crate::store::SCHEMA_VERSION,
            exported_at: iso(crate::store::now_ms()),
            date: day.map(|d| d.to_string()),
            include_secrets,
            items,
        })
    }
}

pub fn to_json(x: &Export) -> Result<String> {
    Ok(serde_json::to_string_pretty(x)?)
}

/// 程式碼區塊的圍欄：比內容裡最長的連續反引號多一個，避免內容裡的 ``` 把區塊提早結束。
fn fence(body: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(longest.max(2) + 1)
}

/// 行內程式碼：內容有反引號時，外面用更長的反引號串包起來，並在兩側加空白（Markdown 的規定）。
fn inline_code(t: &str) -> String {
    let f = fence(t);
    let ticks = &f[..f.len() - 1];
    if t.contains('`') {
        format!("{ticks} {t} {ticks}")
    } else {
        format!("`{t}`")
    }
}

pub fn to_markdown(x: &Export) -> String {
    let mut out = String::new();
    let title = match &x.date {
        Some(d) => format!("# pastes 匯出：{d}\n\n"),
        None => "# pastes 匯出：全部紀錄\n\n".to_string(),
    };
    out.push_str(&title);
    out.push_str(&format!(
        "> {} 筆，匯出於 {}。{}\n",
        x.items.len(),
        x.exported_at.get(..16).unwrap_or(&x.exported_at).replace('T', " "),
        if x.include_secrets { "含敏感字串原文，請小心保管。" } else { "敏感字串已遮蔽。" }
    ));
    let mut current_day = String::new();
    for it in &x.items {
        // 單日匯出用那天最後一次複製的時間；全部匯出依第一次出現的日期分段
        let when = if x.date.is_some() { it.copied_at.last().unwrap_or(&it.last_seen) } else { &it.first_seen };
        let day = when.get(..10).unwrap_or("").to_string();
        if x.date.is_none() && day != current_day {
            out.push_str(&format!("\n## {day}\n"));
            current_day = day;
        }
        let time = when.get(11..16).unwrap_or("");
        let kind = if it.shot { "截圖" } else { it.kind.label() };
        let mut meta = vec![time.to_string(), kind.to_string(), it.source_app.clone().unwrap_or_else(|| "未知來源".into())];
        if it.copy_count > 1 {
            meta.push(format!("{} 次", it.copy_count));
        }
        if it.pinned {
            meta.push(match &it.pin_group {
                Some(g) => format!("釘選：{g}"),
                None => "釘選".into(),
            });
        }
        out.push_str(&format!("\n### #{} · {}\n\n", it.id, meta.join(" · ")));
        if let Some(n) = &it.note {
            out.push_str(&format!("✎ {}\n\n", n.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
        match it.kind {
            Kind::Image => {
                if let Some(p) = &it.image_path {
                    out.push_str(&format!("![{kind}](<{p}>)\n"));
                } else {
                    out.push_str("（只有縮圖，原圖超過大小上限沒有保存）\n");
                }
                if let Some(t) = &it.text {
                    out.push_str(&format!("\n圖中文字：\n\n{f}text\n{t}\n{f}\n", f = fence(t)));
                }
            }
            Kind::File => {
                for f in &it.files {
                    out.push_str(&format!("- {}\n", inline_code(f)));
                }
            }
            Kind::Code => {
                let t = it.text.as_deref().unwrap_or("");
                out.push_str(&format!("{f}\n{t}\n{f}\n", f = fence(t)));
            }
            Kind::Link | Kind::Color => out.push_str(&format!("{}\n", it.text.as_deref().unwrap_or(""))),
            Kind::Text => {
                for line in it.text.as_deref().unwrap_or("").lines() {
                    out.push_str(&format!("> {line}\n"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::fence;

    #[test]
    fn fence_longer_than_content() {
        assert_eq!(fence("abc"), "```");
        assert_eq!(fence("a ``` b"), "````");
    }
}
