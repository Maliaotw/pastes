//! 第二期對抗式審查（pstack interrogate）找到並證實的問題，留下來當回歸測試。
//! 每一個測試在修正前都會失敗。

use crate::model::{AppInfo, Capture, ImageData};
use crate::store::{now_ms, SearchOpts, Store};

const MB: usize = 1 << 20;

fn store() -> (tempfile::TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(d.path()).unwrap();
    (d, s)
}
fn text(t: &str, app: &str, at: i64) -> Capture {
    Capture { text: Some(t.into()), types: vec!["public.utf8-plain-text".into()],
        source: AppInfo { bundle_id: Some(format!("com.example.{}", app.to_lowercase())), name: Some(app.into()) }, at_ms: at, ..Default::default() }
}
fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 128]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}
fn img(w: u32, at: i64) -> Capture {
    Capture { image: Some(ImageData { bytes: png(w, 40), format: "png".into() }), types: vec!["public.png".into()],
        source: AppInfo { bundle_id: Some("com.example.figma".into()), name: Some("Figma".into()) }, at_ms: at, ..Default::default() }
}
fn ids(s: &Store, q: &str) -> Vec<i64> {
    s.search(&SearchOpts { query: q.into(), limit: 100, ..Default::default() }).unwrap().into_iter().map(|c| c.id).collect()
}

/// OCR worker: ocr_pending -> (user deletes image) -> new text clip reuses rowid -> set_ocr(job.id) lands on the text clip.
#[test]
fn review_ocr_result_lands_on_reused_rowid() {
    let (_d, mut s) = store();
    let t = now_ms();
    let im = s.record(&img(60, t), MB).unwrap();
    let job = s.ocr_pending(4).unwrap().pop().unwrap();
    assert_eq!(job.id, im.id);
    s.delete(im.id).unwrap();
    let tx = s.record(&text("kubectl rollout restart deploy/web", "iTerm2", t + 1), MB).unwrap();
    println!("image id {} , new text clip id {}", im.id, tx.id);
    s.set_ocr(job.id, Some("whatever the screenshot said"), "done").unwrap();
    let v = s.get(tx.id).unwrap().unwrap();
    println!("text clip kind={:?} ocr={:?} ocr_status={:?}", v.kind, v.ocr, v.ocr_status);
    println!("search 'rollout' -> {:?}", ids(&s, "rollout"));
    println!("search 'screenshot' -> {:?}", ids(&s, "screenshot"));
    assert_eq!(ids(&s, "rollout"), vec![tx.id], "text clip must stay searchable by its own text");
    assert!(v.ocr.is_none(), "a text clip must not get OCR text");
}

/// Timeline headline keeps comma-style citations that the UI/script treat as citations.
#[test]
fn review_headline_comma_citation() {
    let md = "## 今天做了什麼\n- 重啟 web 服務 [#1, #3]\n";
    let h = crate::timeline::summary_headline(md, 60);
    println!("headline = {h:?}");
    assert_eq!(h.as_deref(), Some("重啟 web 服務"));
}

/// Markdown export: file path containing a backtick breaks the inline code span.
#[test]
fn review_export_file_backtick() {
    let (_d, mut s) = store();
    let t = now_ms();
    let c = Capture { files: vec!["/Users/me/a`b.txt".into()], source: AppInfo { bundle_id: None, name: Some("Finder".into()) }, at_ms: t, ..Default::default() };
    s.record(&c, MB).unwrap();
    let md = crate::export::to_markdown(&s.export(None, false).unwrap());
    let line = md.lines().find(|l| l.starts_with("- ")).unwrap();
    println!("file line: {line}");
    // CommonMark：內容有一個反引號時，外面用兩個反引號加空白包起來
    assert_eq!(line, "- `` /Users/me/a`b.txt ``");
}

/// Two openers upgrading the same v1 database at once.
#[test]
fn review_concurrent_migration() {
    let mut failures = 0;
    for round in 0..40 {
        let d = tempfile::tempdir().unwrap();
        {
            let conn = rusqlite::Connection::open(d.path().join("pastes.sqlite")).unwrap();
            conn.execute_batch("CREATE TABLE clips (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, text TEXT, masked TEXT, redact_label TEXT, hash TEXT NOT NULL, source_app TEXT, source_bundle TEXT, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, copy_count INTEGER NOT NULL DEFAULT 1, pinned INTEGER NOT NULL DEFAULT 0, pin_sort REAL, redacted INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0, keep INTEGER NOT NULL DEFAULT 0, UNIQUE(kind, hash)); PRAGMA user_version = 1;").unwrap();
        }
        let p1 = d.path().to_path_buf();
        let p2 = p1.clone();
        let b = std::sync::Arc::new(std::sync::Barrier::new(2));
        let (b1, b2) = (b.clone(), b.clone());
        let h1 = std::thread::spawn(move || { b1.wait(); Store::open(&p1).map(|_| ()).map_err(|e| e.to_string()) });
        let h2 = std::thread::spawn(move || { b2.wait(); Store::open(&p2).map(|_| ()).map_err(|e| e.to_string()) });
        for r in [h1.join().unwrap(), h2.join().unwrap()] {
            if let Err(e) = r { failures += 1; if failures <= 3 { println!("round {round}: open failed: {e}"); } }
        }
    }
    println!("failed opens: {failures}/80");
    assert_eq!(failures, 0);
}


/// OCR text from a real tesseract run (tests/fixtures/ocr_wrapped_token.txt): a token wrapped over two lines.
#[test]
fn review_ocr_wrapped_token() {
    let ocr = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ocr_wrapped_token.txt")).unwrap();
    let (_d, mut s) = store();
    let im = s.record(&img(60, now_ms()), MB).unwrap();
    s.set_ocr(im.id, Some(&ocr), "done").unwrap();
    let v = s.get(im.id).unwrap().unwrap();
    println!("ocr_redacted={} preview ocr={:?}", v.ocr_redacted, v.ocr);
    println!("search 'Lp9Tv3Yc6Hs1Bd5Fg0Ja' -> {:?}", ids(&s, "Lp9Tv3Yc6Hs1Bd5Fg0Ja"));
    println!("search 'ghp_R8kQ2mZ7xW4n' -> {:?}", ids(&s, "ghp_R8kQ2mZ7xW4n"));
    let md = crate::export::to_markdown(&s.export(None, false).unwrap());
    println!("default export contains token tail: {}", md.contains("Lp9Tv3Yc6Hs1Bd5Fg0Ja"));
    assert!(ids(&s, "Lp9Tv3Yc6Hs1Bd5Fg0Ja").is_empty(), "token must not be searchable");
}

#[test]
fn review_pagination_consistency() {
    let (_d, mut s) = store();
    let t = now_ms() - 100_000;
    let mut all = vec![];
    for i in 0..23 { all.push(s.record(&text(&format!("item number {i} foo"), if i % 3 == 0 { "Slack" } else { "Notes" }, t + i * 10), MB).unwrap().id); }
    let g = s.create_group("G").unwrap();
    for &i in &[3usize, 7, 11, 15, 19] { s.set_pinned(all[i], true).unwrap(); }
    s.reorder_pins(Some(g), &[all[15], all[3]]).unwrap();
    for q in ["", "foo", "app:slack", "app:notes foo", "type:text"] {
        let full: Vec<i64> = s.search(&SearchOpts { query: q.into(), limit: 1000, ..Default::default() }).unwrap().iter().map(|c| c.id).collect();
        for lim in [1usize, 2, 3, 4, 7] {
            let mut pages = vec![];
            let mut off = 0;
            loop {
                let p: Vec<i64> = s.search(&SearchOpts { query: q.into(), limit: lim, offset: off, ..Default::default() }).unwrap().iter().map(|c| c.id).collect();
                if p.is_empty() { break; }
                off += p.len();
                pages.extend(p);
                if off > 100 { break; }
            }
            assert_eq!(pages, full, "q={q} lim={lim}");
        }
    }
}

/// The app's day_clips command defaults to limit 300 (commands.rs) and the UI never passes an offset.
#[test]
fn review_timeline_day_cap() {
    let (_d, mut s) = store();
    let today = chrono::Local::now().date_naive();
    let (t0, _) = crate::store::local_day_range(today);
    let first = s.record(&text("first clip of the day", "Notes", t0 + 1000), MB).unwrap().id;
    for i in 0..349 { s.record(&text(&format!("clip {i}"), "Notes", t0 + 2000 + i), MB).unwrap(); }
    let day = s.days(None, 30).unwrap().into_iter().next().unwrap();
    let shown = s.day_clips(today, usize::MAX, 0).unwrap();
    println!("days(): {} count={}  day_clips(limit 300, offset 0) -> {} entries; first clip {} shown: {}", day.date, day.count, shown.len(), first, shown.iter().any(|e| e.clip.id == first));
    assert_eq!(shown.len() as i64, day.count);
}

/// ⌘K "在主視窗的時間軸顯示" uses clip.last_seen's date; purge() drops old copy_events of pinned clips.
#[test]
fn review_pinned_after_purge_not_on_timeline() {
    let (_d, mut s) = store();
    let now = now_ms();
    let old = now - 40 * 86_400_000;
    let p = s.record(&text("常用回覆：收到，謝謝", "LINE", old), MB).unwrap().id;
    s.record(&text("same day other clip", "Notes", old + 1000), MB).unwrap();
    s.set_pinned(p, true).unwrap();
    let n = s.purge(30, now).unwrap();
    let v = s.get(p).unwrap().unwrap();
    let day = chrono::DateTime::from_timestamp_millis(v.last_seen).unwrap().with_timezone(&chrono::Local).date_naive();
    let entries = s.day_clips(day, usize::MAX, 0).unwrap();
    let days = s.days(None, 60).unwrap();
    println!("purged {n}; last_seen day={day}; timeline days={:?}; day_clips(that day) ids={:?}",
        days.iter().map(|d| d.date.clone()).collect::<Vec<_>>(), entries.iter().map(|e| e.clip.id).collect::<Vec<_>>());
    assert!(entries.iter().any(|e| e.clip.id == p), "pinned clip should be findable on the timeline day it jumps to");
}

/// Linux 實機驗證找到的：升級前刪掉的 id 還留在全文索引裡，升級後的第一筆新紀錄拿到同一個 id，
/// 寫索引時主鍵衝突，之後每一筆都記錄失敗。
#[test]
fn review_upgrade_skips_ids_still_referenced() {
    let d = tempfile::tempdir().unwrap();
    {
        let conn = rusqlite::Connection::open(d.path().join("pastes.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE clips (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, text TEXT, masked TEXT, redact_label TEXT, hash TEXT NOT NULL,
               source_app TEXT, source_bundle TEXT, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, copy_count INTEGER NOT NULL DEFAULT 1,
               pinned INTEGER NOT NULL DEFAULT 0, pin_sort REAL, redacted INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
               keep INTEGER NOT NULL DEFAULT 0, UNIQUE(kind, hash));
             CREATE VIRTUAL TABLE clips_fts USING fts5(body, app, tokenize = 'trigram');
             INSERT INTO clips(id, kind, text, hash, first_seen, last_seen) VALUES(1, 'text', 'a', 'h1', 1, 1), (2, 'text', 'b', 'h2', 1, 1);
             INSERT INTO clips_fts(rowid, body, app) VALUES(1, 'a', ''), (2, 'b', ''), (3, '舊版刪掉時沒清乾淨', '');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let mut s = Store::open(d.path()).unwrap();
    let c = s.record(&Capture { text: Some("升級後第一筆".into()), at_ms: now_ms(), ..Default::default() }, MB).unwrap();
    assert!(c.id > 3, "新紀錄不可以拿到還被索引記著的 id，拿到 {}", c.id);
}

/// 不靠升級：就算全文索引留著孤兒列，新紀錄照樣寫得進去，搜尋也不會撈到舊內容。
#[test]
fn review_orphan_fts_row_does_not_block_recording() {
    let (_d, mut s) = store();
    let a = s.record(&Capture { text: Some("第一筆".into()), at_ms: now_ms(), ..Default::default() }, MB).unwrap();
    s.conn().execute("INSERT INTO clips_fts(rowid, body, app) VALUES(?1, '孤兒內容', '')", [a.id + 1]).unwrap();
    s.conn().execute("UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'clips'", [a.id]).unwrap();
    let b = s.record(&Capture { text: Some("第二筆".into()), at_ms: now_ms(), ..Default::default() }, MB).unwrap();
    assert_eq!(b.id, a.id + 1);
    let hits = s.search(&crate::store::SearchOpts { query: "孤兒內容".into(), kind: None, shot: false, limit: 10, offset: 0 }).unwrap();
    assert!(hits.is_empty());
}
