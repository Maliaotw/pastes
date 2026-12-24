//! 主視窗「時間軸」用的查詢：依天列出筆數，以及某一天複製過的紀錄。
//!
//! 天數用 copy_events 算（每一次複製都有一筆），所以同一段指令昨天、今天都複製過，兩天都看得到。

use crate::model::ClipView;
use crate::store::{local_day_range, Store};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DayInfo {
    /// YYYY-MM-DD（本地時間）
    pub date: String,
    /// 這天複製過的不同紀錄數
    pub count: i64,
    /// 這天的複製次數（含重複）
    pub copies: i64,
    /// 日報的狀態（ok、empty、error），沒有日報時為 None
    pub summary_status: Option<String>,
    pub summary_path: Option<String>,
    /// 日報的第一句，由 App 讀檔後填入
    pub headline: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayEntry {
    pub clip: ClipView,
    /// 這天最後一次複製的時間
    pub at: i64,
    /// 這天複製了幾次
    pub times: i64,
}

impl Store {
    /// 有紀錄的日子，新的在前。`before` 是不含的上限（翻頁用），`limit` 是天數。
    pub fn days(&self, before: Option<NaiveDate>, limit: usize) -> Result<Vec<DayInfo>> {
        let upper = match before {
            Some(d) => local_day_range(d).0,
            None => i64::MAX,
        };
        let mut st = self.conn().prepare(
            "SELECT d, COUNT(DISTINCT clip_id), COUNT(*) FROM (
                 SELECT date(at / 1000, 'unixepoch', 'localtime') AS d, clip_id FROM copy_events WHERE at < ?1
             ) GROUP BY d ORDER BY d DESC LIMIT ?2",
        )?;
        let mut days: Vec<DayInfo> = st
            .query_map(params![upper, limit as i64], |r| {
                Ok(DayInfo { date: r.get(0)?, count: r.get(1)?, copies: r.get(2)?, summary_status: None, summary_path: None, headline: None })
            })?
            .collect::<Result<_, _>>()?;
        for d in &mut days {
            if let Some(row) = self.summary(&d.date)? {
                d.summary_status = Some(row.status);
                d.summary_path = row.path;
            }
        }
        Ok(days)
    }

    /// 某一天複製過的紀錄，依這天最後一次複製的時間由新到舊。
    pub fn day_clips(&self, day: NaiveDate, limit: usize, offset: usize) -> Result<Vec<DayEntry>> {
        let (s, e) = local_day_range(day);
        let sql = format!(
            "SELECT {cols}, ev.at, ev.times FROM (
                 SELECT clip_id, MAX(at) AS at, COUNT(*) AS times FROM copy_events WHERE at >= ?1 AND at < ?2 GROUP BY clip_id
             ) ev JOIN clips c ON c.id = ev.clip_id LEFT JOIN pin_groups g ON g.id = c.pin_group
             ORDER BY ev.at DESC LIMIT ?3 OFFSET ?4",
            cols = Store::COLS,
        );
        let slots = self.pin_slots()?;
        let mut st = self.conn().prepare(&sql)?;
        // usize::MAX 之類放不進 i64 的值當成「全部」（SQLite 的 LIMIT -1）
        let limit = i64::try_from(limit).unwrap_or(-1);
        let ncols = Store::COLS.split(',').count();
        let rows = st.query_map(params![s, e, limit, offset as i64], |r| {
            let clip = self.view_from_row(r, &slots)?;
            Ok((clip, r.get::<_, i64>(ncols)?, r.get::<_, i64>(ncols + 1)?))
        })?;
        let mut clips = Vec::new();
        let mut meta = Vec::new();
        for row in rows {
            let (c, at, times) = row?;
            clips.push(c);
            meta.push((at, times));
        }
        self.attach_blobs(&mut clips)?;
        Ok(clips.into_iter().zip(meta).map(|(clip, (at, times))| DayEntry { clip, at, times }).collect())
    }
}

/// 日報的第一句：「今天做了什麼」底下的第一點，去掉 [#編號] 與【推測】，最多 `max` 個字。
/// 找不到那一節時，用第一個條列項目或第一段文字。
pub fn summary_headline(md: &str, max: usize) -> Option<String> {
    let mut in_section = false;
    let mut first_bullet: Option<&str> = None;
    let mut first_para: Option<&str> = None;
    for line in md.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix("## ") {
            in_section = h.contains("今天做了什麼");
            continue;
        }
        if t.is_empty() || t.starts_with('#') || t.starts_with('>') || t.starts_with("<!--") {
            continue;
        }
        let bullet = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| {
            let (n, rest) = t.split_once(". ")?;
            n.chars().all(|c| c.is_ascii_digit()).then_some(rest)
        });
        if let Some(b) = bullet {
            if in_section {
                return Some(clean_line(b, max));
            }
            first_bullet.get_or_insert(b);
        } else {
            first_para.get_or_insert(t);
        }
    }
    first_bullet.or(first_para).map(|t| clean_line(t, max)).filter(|t| !t.is_empty())
}

fn clean_line(t: &str, max: usize) -> String {
    // 和日報頁的來源編號同一種寫法：[#1]、[#1, #3]、[#1、#3]
    let re = regex::Regex::new(r"\s*\[#\d+(?:\s*[,，、]\s*#\d+)*\]").unwrap();
    let t = re.replace_all(t, "");
    let t = t.replace("【推測】", "").replace("**", "");
    let t = t.trim();
    if t.chars().count() > max {
        format!("{}…", t.chars().take(max).collect::<String>())
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headline() {
        let md = "# 2026-12-23 剪貼簿日報\n\n> 42 筆\n\n## 今天做了什麼\n- 重啟 demo 環境的 web 服務 [#1][#3]\n- 查訂單\n";
        assert_eq!(summary_headline(md, 60).as_deref(), Some("重啟 demo 環境的 web 服務"));
        assert_eq!(summary_headline("這天沒有剪貼簿紀錄。", 60).as_deref(), Some("這天沒有剪貼簿紀錄。"));
        assert_eq!(summary_headline("## 重要片段\n- 【推測】很長很長的一句話", 4).as_deref(), Some("很長很長…"));
        assert_eq!(summary_headline("# 標題\n", 60), None);
        assert_eq!(summary_headline("## 今天做了什麼\n1. 第一點 [#2]\n", 60).as_deref(), Some("第一點"));
        assert_eq!(summary_headline("## 今天做了什麼\n- 重啟 web 服務 [#1, #3]\n", 60).as_deref(), Some("重啟 web 服務"));
    }
}
