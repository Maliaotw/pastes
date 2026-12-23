//! 搜尋字串解析：一般關鍵字加上前綴 app:、type:、date:。

use crate::model::Kind;
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Query {
    pub terms: Vec<String>,
    pub app: Option<String>,
    pub kind: Option<Kind>,
    /// type:shot，只看截圖（kind 同時是 Image）。
    pub shot: bool,
    /// [start, end) 毫秒時間戳
    pub range: Option<(i64, i64)>,
}

pub fn parse_kind(s: &str) -> Option<Kind> {
    Some(match s.to_lowercase().as_str() {
        "text" | "txt" | "文字" => Kind::Text,
        "code" | "程式碼" | "碼" => Kind::Code,
        "link" | "url" | "連結" => Kind::Link,
        "img" | "image" | "pic" | "圖片" | "圖" => Kind::Image,
        "file" | "檔案" => Kind::File,
        "color" | "顏色" => Kind::Color,
        _ => return None,
    })
}

/// type:shot 的各種寫法。
pub fn is_shot_word(s: &str) -> bool {
    matches!(s.to_lowercase().as_str(), "shot" | "screenshot" | "截圖")
}

fn day_range(d: NaiveDate) -> Option<(i64, i64)> {
    let start = Local.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest()?;
    let end = Local.from_local_datetime(&(d + Duration::days(1)).and_hms_opt(0, 0, 0)?).earliest()?;
    Some((start.timestamp_millis(), end.timestamp_millis()))
}

/// 解析 date: 的值：今天、昨天、前天、12-20、12/20、2026-12-20。`today` 用來測試。
pub fn parse_date(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    match s {
        "今天" | "today" => return Some(today),
        "昨天" | "yesterday" => return Some(today - Duration::days(1)),
        "前天" => return Some(today - Duration::days(2)),
        _ => {}
    }
    let parts: Vec<&str> = s.split(['-', '/', '.']).collect();
    match parts.as_slice() {
        [y, m, d] => NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?),
        [m, d] => {
            let (m, d): (u32, u32) = (m.parse().ok()?, d.parse().ok()?);
            // 沒寫年份：取今天以前最近的那一天
            let this_year = NaiveDate::from_ymd_opt(today.year(), m, d)?;
            if this_year > today {
                NaiveDate::from_ymd_opt(today.year() - 1, m, d)
            } else {
                Some(this_year)
            }
        }
        _ => None,
    }
}

pub fn parse(input: &str) -> Query {
    parse_at(input, Local::now().date_naive())
}

pub fn parse_at(input: &str, today: NaiveDate) -> Query {
    let mut q = Query::default();
    for tok in input.split_whitespace() {
        let lower = tok.to_lowercase();
        if let Some(v) = lower.strip_prefix("app:") {
            if !v.is_empty() {
                q.app = Some(v.to_string());
                continue;
            }
        } else if let Some(v) = lower.strip_prefix("type:") {
            if is_shot_word(v) {
                q.kind = Some(Kind::Image);
                q.shot = true;
                continue;
            }
            if let Some(k) = parse_kind(v) {
                q.kind = Some(k);
                continue;
            }
        } else if let Some(v) = tok.strip_prefix("date:") {
            if let Some(r) = parse_date(v, today).and_then(day_range) {
                q.range = Some(r);
                continue;
            }
        }
        q.terms.push(tok.to_string());
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
    }

    #[test]
    fn prefixes() {
        let q = parse_at("app:Chrome type:img 錯誤 field", today());
        assert_eq!(q.app.as_deref(), Some("chrome"));
        assert_eq!(q.kind, Some(Kind::Image));
        assert_eq!(q.terms, vec!["錯誤", "field"]);
        assert!(q.range.is_none());
        assert!(!q.shot);
        let q = parse_at("type:shot 錯誤", today());
        assert_eq!(q.kind, Some(Kind::Image));
        assert!(q.shot);
        assert!(parse_at("type:截圖", today()).shot);
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("昨天", today()), NaiveDate::from_ymd_opt(2026, 12, 22));
        assert_eq!(parse_date("12-20", today()), NaiveDate::from_ymd_opt(2026, 12, 20));
        assert_eq!(parse_date("12/30", today()), NaiveDate::from_ymd_opt(2025, 12, 30));
        assert_eq!(parse_date("2026-01-02", today()), NaiveDate::from_ymd_opt(2026, 1, 2));
        assert_eq!(parse_date("abc", today()), None);
        let q = parse_at("date:今天", today());
        let (s, e) = q.range.unwrap();
        assert!(e - s >= 23 * 3600 * 1000);
    }

    #[test]
    fn unknown_prefix_is_term() {
        let q = parse_at("type:nope date:xx app:", today());
        assert_eq!(q.terms, vec!["type:nope", "date:xx", "app:"]);
    }
}
