//! 匯入舊版 pastes 的資料夾：`~/.pastes/YYYYMMDD/HHMMSS`（純文字，沒有副檔名），
//! 也認得每晚總結腳本封存的 `HHMMSS_<n>.txt` 與 `HHMMSS_<n>_<i>.png` 等圖片。
//! 重複匯入不會產生重複資料（同內容只存一份）。

use crate::model::{AppInfo, Capture, ImageData};
use crate::privacy::{decide, Decision, Guard};
use crate::store::Store;
use anyhow::Result;
use chrono::{Local, NaiveDate, NaiveTime, TimeZone};
use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Default, Serialize, Clone, PartialEq, Eq)]
pub struct ImportStats {
    pub days: usize,
    pub files: usize,
    pub new_clips: usize,
    pub merged: usize,
    pub skipped: usize,
    /// 之前已經匯入過的檔案。
    pub already: usize,
    pub errors: Vec<String>,
}

pub const LEGACY_APP: &str = "舊版 pastes";

fn parse_day(name: &str) -> Option<NaiveDate> {
    if name.len() != 8 || !name.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveDate::parse_from_str(name, "%Y%m%d").ok()
}

fn parse_time(stem: &str) -> Option<NaiveTime> {
    let digits: String = stem.chars().take(6).collect();
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveTime::parse_from_str(&digits, "%H%M%S").ok()
}

pub fn import_dir(store: &mut Store, root: &Path, excluded_apps: &[String], max_image_bytes: usize) -> Result<ImportStats> {
    let mut stats = ImportStats::default();
    let mut days: Vec<_> = fs::read_dir(root)?.flatten().filter(|e| e.path().is_dir()).collect();
    days.sort_by_key(|e| e.file_name());
    for day_entry in days {
        let Some(day) = parse_day(&day_entry.file_name().to_string_lossy()) else { continue };
        stats.days += 1;
        let mut files: Vec<_> = fs::read_dir(day_entry.path())?.flatten().filter(|e| e.path().is_file()).collect();
        files.sort_by_key(|e| e.file_name());
        for f in files {
            let path = f.path();
            let name = f.file_name().to_string_lossy().to_string();
            let Some(time) = parse_time(&name) else {
                stats.skipped += 1;
                continue;
            };
            stats.files += 1;
            let at = Local.from_local_datetime(&day.and_time(time)).earliest().map(|d| d.timestamp_millis()).unwrap_or(0);
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let mut cap = Capture { at_ms: at, source: AppInfo { bundle_id: None, name: Some(LEGACY_APP.into()) }, ..Default::default() };
            let data = match fs::read(&path) {
                Ok(d) => d,
                Err(e) => {
                    stats.errors.push(format!("{}：{e}", path.display()));
                    continue;
                }
            };
            match ext.as_str() {
                "png" | "jpg" | "jpeg" | "tiff" | "tif" | "gif" | "bmp" => cap.image = Some(ImageData { bytes: data, format: ext.clone() }),
                "" | "txt" => cap.text = Some(String::from_utf8_lossy(&data).into_owned()),
                _ => {
                    stats.skipped += 1;
                    continue;
                }
            }
            let guard = Guard { excluded_apps, paused: false, ignore_next: false };
            match decide(&cap, &guard) {
                Decision::Record => {}
                _ => {
                    stats.skipped += 1;
                    continue;
                }
            }
            match store.record_import(&cap, max_image_bytes) {
                Ok(r) if r.is_new => stats.new_clips += 1,
                Ok(r) if r.note.as_deref() == Some("已匯入過") => stats.already += 1,
                Ok(_) => stats.merged += 1,
                Err(e) => stats.errors.push(format!("{}：{e}", path.display())),
            }
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_old_layout_idempotently() {
        let data = tempfile::tempdir().unwrap();
        let old = tempfile::tempdir().unwrap();
        let d = old.path().join("20201005");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("093015"), "git status").unwrap();
        fs::write(d.join("101500"), "第二筆").unwrap();
        fs::write(d.join("101501"), "git status").unwrap(); // 同內容合併
        fs::write(d.join("readme.md"), "不是剪貼簿").unwrap();
        fs::create_dir_all(old.path().join("blobs")).unwrap();
        let mut store = Store::open(data.path()).unwrap();
        let s = import_dir(&mut store, old.path(), &[], 1 << 20).unwrap();
        assert_eq!(s.days, 1);
        assert_eq!(s.new_clips, 2);
        assert_eq!(s.merged, 1);
        assert_eq!(s.skipped, 1);
        let s2 = import_dir(&mut store, old.path(), &[], 1 << 20).unwrap();
        assert_eq!(s2.new_clips, 0);
        assert_eq!(s2.already, 3);
        // 匯入的舊資料不會被保留天數清掉
        assert_eq!(store.purge(90, crate::store::now_ms()).unwrap(), 0);
        let all = store.search(&crate::store::SearchOpts { limit: 50, ..Default::default() }).unwrap();
        assert_eq!(all.len(), 2);
        let git = all.iter().find(|c| c.title == "git status").unwrap();
        assert_eq!(git.source_app.as_deref(), Some(LEGACY_APP));
        // 時間來自資料夾與檔名
        let first = chrono::DateTime::from_timestamp_millis(git.first_seen).unwrap().with_timezone(&Local);
        assert_eq!(first.format("%Y%m%d %H%M%S").to_string(), "20201005 093015");
    }
}
