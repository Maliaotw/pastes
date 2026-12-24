use crate::model::{AppInfo, Capture, ImageData, Kind};
use crate::store::{now_ms, SearchOpts, Store, SummaryRow};
use crate::Settings;

fn store() -> (tempfile::TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(d.path()).unwrap();
    (d, s)
}

fn text(t: &str, app: &str, at: i64) -> Capture {
    Capture {
        text: Some(t.into()),
        types: vec!["public.utf8-plain-text".into()],
        source: AppInfo { bundle_id: Some(format!("com.example.{}", app.to_lowercase())), name: Some(app.into()) },
        at_ms: at,
        ..Default::default()
    }
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 128]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn q(s: &Store, query: &str) -> Vec<String> {
    s.search(&SearchOpts { query: query.into(), limit: 100, ..Default::default() }).unwrap().into_iter().map(|c| c.title).collect()
}

const MB: usize = 1 << 20;

#[test]
fn dedupe_updates_time_and_count() {
    let (_d, mut s) = store();
    let t0 = now_ms() - 10_000;
    let a = s.record(&text("kubectl get pods", "iTerm2", t0), MB).unwrap();
    let b = s.record(&text("hello", "Slack", t0 + 1000), MB).unwrap();
    let a2 = s.record(&text("kubectl get pods", "Terminal", t0 + 2000), MB).unwrap();
    assert!(a.is_new && b.is_new && !a2.is_new);
    assert_eq!(a.id, a2.id);
    assert_eq!(a.kind, Kind::Code);
    let all = s.search(&SearchOpts { limit: 10, ..Default::default() }).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, a.id, "再次複製的要排到最上面");
    assert_eq!(all[0].copy_count, 2);
    assert_eq!(all[0].source_app.as_deref(), Some("Terminal"));
    assert_eq!(all[0].first_seen, t0);
    let events: i64 = s.conn().query_row("SELECT COUNT(*) FROM copy_events", [], |r| r.get(0)).unwrap();
    assert_eq!(events, 3);
}

#[test]
fn search_cjk_short_and_long_terms() {
    let (_d, mut s) = store();
    let t = now_ms();
    s.record(&text("明天 10 點跟 PM 對 RMS 報表的匯出欄位", "Slack", t), MB).unwrap();
    s.record(&text("SELECT order_id FROM rms_order;", "DataGrip", t + 1), MB).unwrap();
    s.record(&text("ValidationError: field required", "Chrome", t + 2), MB).unwrap();
    assert_eq!(q(&s, "報表"), vec!["明天 10 點跟 PM 對 RMS 報表的匯出欄位"]); // 兩個字：LIKE
    assert_eq!(q(&s, "匯出欄位"), vec!["明天 10 點跟 PM 對 RMS 報表的匯出欄位"]); // 四個字：trigram
    assert_eq!(q(&s, "rms").len(), 2); // 不分大小寫
    assert_eq!(q(&s, "rms_order"), vec!["SELECT order_id FROM rms_order;"]); // 底線照字面比對
    assert_eq!(q(&s, "field required"), vec!["ValidationError: field required"]);
    assert!(q(&s, "kubectl").is_empty());
    assert_eq!(q(&s, "app:chrome"), vec!["ValidationError: field required"]);
    assert_eq!(q(&s, "type:code"), vec!["SELECT order_id FROM rms_order;"]);
    assert_eq!(q(&s, "date:今天").len(), 3);
    assert!(q(&s, "date:2001-01-01").is_empty());
    // 搜尋特殊字元不會出錯
    assert!(q(&s, "\"").is_empty());
    assert!(q(&s, "100%").is_empty());
    assert!(q(&s, "a\"b\"c OR NOT").is_empty());
    // 來源 App 名稱也能搜
    assert_eq!(q(&s, "DataGrip").len(), 1);
}

#[test]
fn kind_filter_from_panel() {
    let (_d, mut s) = store();
    let t = now_ms();
    s.record(&text("https://v2.tauri.app/plugin/global-shortcut/", "Chrome", t), MB).unwrap();
    s.record(&text("#2563EB", "Figma", t + 1), MB).unwrap();
    s.record(&text("一般文字", "Notes", t + 2), MB).unwrap();
    let links = s.search(&SearchOpts { kind: Some(Kind::Link), limit: 10, ..Default::default() }).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].kind, Kind::Link);
    let colors = s.search(&SearchOpts { kind: Some(Kind::Color), limit: 10, ..Default::default() }).unwrap();
    assert_eq!(colors[0].title, "#2563EB");
}

#[test]
fn pins_come_first_with_slots() {
    let (_d, mut s) = store();
    let t = now_ms();
    let a = s.record(&text("第一筆", "A", t), MB).unwrap().id;
    let b = s.record(&text("第二筆", "A", t + 1), MB).unwrap().id;
    let c = s.record(&text("第三筆", "A", t + 2), MB).unwrap().id;
    s.set_pinned(a, true).unwrap();
    s.set_pinned(b, true).unwrap();
    s.set_pinned(a, true).unwrap(); // 重複釘選不改順序
    let all = s.search(&SearchOpts { limit: 10, ..Default::default() }).unwrap();
    assert_eq!(all.iter().map(|v| v.id).collect::<Vec<_>>(), vec![a, b, c]);
    assert_eq!(all[0].pin_slot, Some(1));
    assert_eq!(all[1].pin_slot, Some(2));
    assert_eq!(all[2].pin_slot, None);
    assert_eq!(s.pinned_slot(2).unwrap(), Some(b));
    assert_eq!(s.pinned_slot(3).unwrap(), None);
    s.set_pinned(a, false).unwrap();
    assert_eq!(s.pinned_slot(1).unwrap(), Some(b));
}

#[test]
fn redacted_is_masked_until_revealed() {
    let (_d, mut s) = store();
    let r = s.record(&text("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234", "VS Code", now_ms()), MB).unwrap();
    let v = s.get(r.id).unwrap().unwrap();
    assert!(v.redacted);
    assert!(v.title.contains("[已遮蔽]"));
    assert!(!v.body.contains("sk-proj"));
    assert!(v.redact_label.is_some());
    assert!(q(&s, "sk-proj").is_empty(), "搜尋不會比對到原文");
    assert_eq!(s.reveal(r.id).unwrap().unwrap(), "OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234");
    // 寫回剪貼簿用原文
    assert!(s.payload(r.id).unwrap().text.unwrap().contains("sk-proj"));
}

#[test]
fn images_store_original_and_thumb() {
    let (_d, mut s) = store();
    let cap = Capture { image: Some(ImageData { bytes: png(800, 400), format: "png".into() }), at_ms: now_ms(), ..Default::default() };
    let r = s.record(&cap, MB).unwrap();
    assert_eq!(r.kind, Kind::Image);
    let v = s.get(r.id).unwrap().unwrap();
    let img = v.image.unwrap();
    assert_eq!((img.width, img.height), (800, 400));
    assert!(img.path.is_some());
    assert!(std::path::Path::new(&img.thumb).exists());
    assert!(s.payload(r.id).unwrap().png.unwrap().starts_with(b"\x89PNG"));
    // 同一張圖再複製一次只算一筆
    assert!(!s.record(&cap, MB).unwrap().is_new);

    // 超過上限只留縮圖
    let big = Capture { image: Some(ImageData { bytes: png(1200, 900), format: "png".into() }), at_ms: now_ms(), ..Default::default() };
    let r = s.record(&big, 1000).unwrap();
    assert!(r.note.unwrap().contains("只留縮圖"));
    let v = s.get(r.id).unwrap().unwrap();
    assert!(v.image.as_ref().unwrap().path.is_none());

    // 壞掉的圖片
    let bad = Capture { image: Some(ImageData { bytes: b"not an image".to_vec(), format: "png".into() }), at_ms: now_ms(), ..Default::default() };
    assert!(s.record(&bad, MB).is_err());
    // 刪除時連檔案一起刪
    let thumb = s.get(r.id).unwrap().unwrap().image.unwrap().thumb;
    s.delete(r.id).unwrap();
    assert!(!std::path::Path::new(&thumb).exists());
}

#[test]
fn tiff_is_converted_to_png() {
    let (_d, mut s) = store();
    let img = image::RgbImage::from_pixel(10, 10, image::Rgb([1, 2, 3]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Tiff).unwrap();
    let r = s.record(&Capture { image: Some(ImageData { bytes: out.into_inner(), format: "tiff".into() }), at_ms: now_ms(), ..Default::default() }, MB).unwrap();
    assert!(s.payload(r.id).unwrap().png.unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn files_and_rich_text() {
    let (_d, mut s) = store();
    let f = Capture { files: vec!["/Users/m/Downloads/rms-report-1222.xlsx".into()], text: Some("rms-report-1222.xlsx".into()), at_ms: now_ms(), ..Default::default() };
    let r = s.record(&f, MB).unwrap();
    assert_eq!(r.kind, Kind::File);
    let v = s.get(r.id).unwrap().unwrap();
    assert_eq!(v.title, "rms-report-1222.xlsx");
    assert_eq!(s.payload(r.id).unwrap().files, vec!["/Users/m/Downloads/rms-report-1222.xlsx"]);
    assert_eq!(q(&s, "report"), vec!["rms-report-1222.xlsx"]);

    let mut rich = text("粗體字", "Safari", now_ms());
    rich.html = Some(b"<b>\xe7\xb2\x97\xe9\xab\x94\xe5\xad\x97</b>".to_vec());
    let r = s.record(&rich, MB).unwrap();
    assert!(s.get(r.id).unwrap().unwrap().has_rich);
    let p = s.payload(r.id).unwrap();
    assert!(p.html.is_some() && p.rtf.is_none());
}

#[test]
fn delete_recent_and_purge_keep_pins() {
    let (_d, mut s) = store();
    let now = now_ms();
    let old = s.record(&text("很久以前", "A", now - 100 * 86_400_000), MB).unwrap().id;
    let old_pin = s.record(&text("很久以前但釘選", "A", now - 100 * 86_400_000), MB).unwrap().id;
    s.set_pinned(old_pin, true).unwrap();
    let mid = s.record(&text("一小時前", "A", now - 3_600_000), MB).unwrap().id;
    let recent = s.record(&text("剛剛", "A", now - 60_000), MB).unwrap().id;
    assert_eq!(s.delete_recent(15).unwrap(), 1);
    assert!(s.get(recent).unwrap().is_none());
    assert!(s.get(mid).unwrap().is_some());
    assert_eq!(s.purge(90, now).unwrap(), 1);
    assert!(s.get(old).unwrap().is_none());
    assert!(s.get(old_pin).unwrap().is_some());
    assert_eq!(s.purge(0, now).unwrap(), 0, "0 表示永久保留");
    // fts 也清乾淨
    let fts: i64 = s.conn().query_row("SELECT COUNT(*) FROM clips_fts", [], |r| r.get(0)).unwrap();
    assert_eq!(fts, 2);
}

#[test]
fn touch_moves_to_top_and_logs_event() {
    let (_d, mut s) = store();
    let t = now_ms() - 60_000;
    let a = s.record(&text("舊的", "A", t), MB).unwrap().id;
    s.record(&text("新的", "A", t + 1000), MB).unwrap();
    s.touch(a).unwrap();
    let all = s.search(&SearchOpts { limit: 10, ..Default::default() }).unwrap();
    assert_eq!(all[0].id, a);
    assert!(s.touch(9999).is_err());
}

#[test]
fn settings_and_summaries_roundtrip() {
    let (d, s) = store();
    assert_eq!(s.settings().unwrap(), Settings::default());
    let saved = s.save_settings(&Settings { retention_days: 30, excluded_apps: vec!["Teams".into(), " ".into()], ..Default::default() }).unwrap();
    assert_eq!(saved.excluded_apps, vec!["Teams"]);
    drop(s);
    let s = Store::open(d.path()).unwrap();
    assert_eq!(s.settings().unwrap().retention_days, 30);
    let row = SummaryRow { date: "2026-12-23".into(), model: Some("qwen2.5:7b".into()), path: Some("/x.md".into()), created_at: Some(1), clip_count: Some(3), status: "ok".into(), message: None };
    s.put_summary(&row).unwrap();
    s.put_summary(&SummaryRow { status: "error".into(), message: Some("連不到 Ollama".into()), ..row.clone() }).unwrap();
    assert_eq!(s.summary("2026-12-23").unwrap().unwrap().status, "error");
    assert!(s.summary("2026-12-24").unwrap().is_none());
}

#[test]
fn hourly_counts() {
    let (_d, mut s) = store();
    let day = chrono::Local::now().date_naive();
    let (start, _) = crate::store::local_day_range(day);
    s.record(&text("a", "A", start + 9 * 3_600_000 + 5), MB).unwrap();
    s.record(&text("b", "A", start + 9 * 3_600_000 + 50), MB).unwrap();
    s.record(&text("a", "A", start + 14 * 3_600_000), MB).unwrap();
    let h = s.hourly(day).unwrap();
    assert_eq!(h[9], 2);
    assert_eq!(h[14], 1);
    assert_eq!(s.day_count(day).unwrap(), 2);
}

#[test]
fn text_with_preview_image_is_text_but_copied_image_with_url_is_image() {
    let (_d, mut s) = store();
    // 試算表：文字 + 預覽圖 → 文字，並保留 HTML
    let mut sheet = text("訂單\t狀態\n1842\t已出貨", "Numbers", now_ms());
    sheet.image = Some(ImageData { bytes: png(40, 20), format: "png".into() });
    sheet.html = Some(b"<table><tr><td>1842</td></tr></table>".to_vec());
    let r = s.record(&sheet, MB).unwrap();
    assert_eq!(r.kind, Kind::Text);
    assert!(s.get(r.id).unwrap().unwrap().has_rich);
    // 瀏覽器複製圖片：圖片 + 網址 → 圖片
    let mut web = text("https://example.com/cat.png", "Safari", now_ms());
    web.image = Some(ImageData { bytes: png(30, 30), format: "png".into() });
    assert_eq!(s.record(&web, MB).unwrap().kind, Kind::Image);
    // 截圖：只有圖片
    let shot = Capture { image: Some(ImageData { bytes: png(50, 30), format: "png".into() }), at_ms: now_ms(), ..Default::default() };
    assert_eq!(s.record(&shot, MB).unwrap().kind, Kind::Image);
}

// ---------- 第二期 ----------

fn shot_cap(w: u32, at: i64) -> Capture {
    Capture {
        image: Some(ImageData { bytes: png(w, 40), format: "png".into() }),
        types: vec!["public.png".into()],
        source: AppInfo { bundle_id: Some("com.example.figma".into()), name: Some("Figma".into()) },
        at_ms: at,
        screenshot_hint: true,
        ..Default::default()
    }
}

#[test]
fn migrates_v1_database() {
    let d = tempfile::tempdir().unwrap();
    {
        // 模擬第一期的資料庫：沒有第二期的欄位，版本 1
        let conn = rusqlite::Connection::open(d.path().join("pastes.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE clips (id INTEGER PRIMARY KEY, kind TEXT NOT NULL, text TEXT, masked TEXT, redact_label TEXT, hash TEXT NOT NULL,
               source_app TEXT, source_bundle TEXT, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, copy_count INTEGER NOT NULL DEFAULT 1,
               pinned INTEGER NOT NULL DEFAULT 0, pin_sort REAL, redacted INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
               keep INTEGER NOT NULL DEFAULT 0, UNIQUE(kind, hash));
             INSERT INTO clips(kind, text, hash, first_seen, last_seen, pinned, pin_sort) VALUES('text', '舊的釘選', 'h1', 1, 1, 1, 1);
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let s = Store::open(d.path()).unwrap();
    let v: i64 = s.conn().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v, 3);
    let pins = s.pinned_all().unwrap();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].pin_slot, Some(1));
    assert_eq!(pins[0].pin_group, None);
    assert!(!pins[0].shot);
    // 再開一次不會出錯（欄位已經存在）
    drop(s);
    Store::open(d.path()).unwrap();
}

#[test]
fn screenshot_flag_and_filter() {
    let (_d, mut s) = store();
    let t = now_ms();
    let a = s.record(&shot_cap(60, t), MB).unwrap();
    let mut plain = shot_cap(70, t + 1);
    plain.screenshot_hint = false;
    let b = s.record(&plain, MB).unwrap();
    s.record(&text("一段文字", "Notes", t + 2), MB).unwrap();
    let shots = |s: &Store, q: &str, shot: bool| -> Vec<i64> {
        s.search(&SearchOpts { query: q.into(), kind: shot.then_some(Kind::Image), shot, limit: 50, offset: 0 }).unwrap().iter().map(|c| c.id).collect()
    };
    assert_eq!(shots(&s, "", true), vec![a.id]);
    assert_eq!(shots(&s, "type:shot", false), vec![a.id]);
    assert_eq!(shots(&s, "type:img", false).len(), 2);
    assert!(s.get(a.id).unwrap().unwrap().shot);
    // 手動改標記
    s.set_shot(b.id, true).unwrap();
    assert_eq!(shots(&s, "", true).len(), 2);
    s.set_shot(a.id, false).unwrap();
    assert_eq!(shots(&s, "", true), vec![b.id]);
    let txt = s.search(&SearchOpts { query: "一段".into(), limit: 5, ..Default::default() }).unwrap();
    assert!(s.set_shot(txt[0].id, true).is_err(), "文字不能標成截圖");
}

#[test]
fn ocr_queue_search_and_redaction() {
    let (_d, mut s) = store();
    let t = now_ms();
    let a = s.record(&shot_cap(60, t), MB).unwrap();
    let b = s.record(&shot_cap(80, t + 1), MB).unwrap();
    // 只留縮圖（超過大小上限）的圖片不辨識
    let c = s.record(&shot_cap(90, t + 2), 10).unwrap();
    assert!(c.note.is_some());
    assert_eq!(s.ocr_backlog().unwrap(), 3);
    let jobs = s.ocr_pending(10).unwrap();
    assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![b.id, a.id], "新的先做，沒有原圖的跳過");
    assert_eq!(s.get(c.id).unwrap().unwrap().ocr_status.as_deref(), Some("skipped"));
    s.set_ocr(a.id, Some("ValidationError: field required\npassword=hunter22"), "done").unwrap();
    s.set_ocr(b.id, Some("   "), "done").unwrap();
    assert_eq!(s.ocr_backlog().unwrap(), 0);
    let va = s.get(a.id).unwrap().unwrap();
    assert_eq!(va.ocr_status.as_deref(), Some("done"));
    assert!(va.ocr_redacted);
    assert!(va.ocr.as_deref().unwrap().contains("ValidationError"));
    assert!(!va.ocr.as_deref().unwrap().contains("hunter22"), "預覽顯示遮蔽後的文字");
    assert_eq!(s.get(b.id).unwrap().unwrap().ocr_status.as_deref(), Some("empty"));
    // 圖中的字搜得到，敏感字串搜不到
    assert_eq!(s.search(&SearchOpts { query: "ValidationError".into(), limit: 5, ..Default::default() }).unwrap().len(), 1);
    assert_eq!(s.search(&SearchOpts { query: "欄位 field".into(), limit: 5, ..Default::default() }).unwrap().len(), 0);
    assert_eq!(s.search(&SearchOpts { query: "field".into(), limit: 5, ..Default::default() }).unwrap().len(), 1);
    assert!(s.search(&SearchOpts { query: "hunter22".into(), limit: 5, ..Default::default() }).unwrap().is_empty());
    assert!(s.reveal_ocr(a.id).unwrap().unwrap().contains("hunter22"));
    // 重新辨識
    assert_eq!(s.reset_ocr(true).unwrap(), 1, "只重設 skipped/failed");
    assert_eq!(s.reset_ocr(false).unwrap(), 2, "c 已經重設過，剩 a、b");
    assert!(s.search(&SearchOpts { query: "ValidationError".into(), limit: 5, ..Default::default() }).unwrap().is_empty());
}

#[test]
fn pin_groups_order_slots() {
    let (_d, mut s) = store();
    let t = now_ms();
    let ids: Vec<i64> = (0..5).map(|i| s.record(&text(&format!("片段 {i}"), "Notes", t + i), MB).unwrap().id).collect();
    for id in &ids {
        s.set_pinned(*id, true).unwrap();
    }
    let rms = s.create_group("RMS").unwrap();
    let reply = s.create_group("常用回覆").unwrap();
    assert!(s.create_group("RMS").is_err(), "名稱不能重複");
    assert!(s.create_group("  ").is_err());
    // 片段 3、片段 1 進 RMS；片段 4 進常用回覆
    s.reorder_pins(Some(rms), &[ids[3], ids[1]]).unwrap();
    s.reorder_pins(Some(reply), &[ids[4]]).unwrap();
    let order = |s: &Store| s.pinned_all().unwrap().iter().map(|c| (c.title.clone(), c.pin_slot)).collect::<Vec<_>>();
    assert_eq!(
        order(&s),
        vec![("片段 0".into(), Some(1)), ("片段 2".into(), Some(2)), ("片段 3".into(), Some(3)), ("片段 1".into(), Some(4)), ("片段 4".into(), Some(5))]
    );
    assert_eq!(s.pinned_slot(3).unwrap(), Some(ids[3]));
    // 分組排序對調：常用回覆移到 RMS 前面
    s.reorder_groups(&[reply, rms]).unwrap();
    assert_eq!(order(&s)[2].0, "片段 4");
    assert_eq!(s.pinned_slot(3).unwrap(), Some(ids[4]));
    let groups = s.groups().unwrap();
    assert_eq!(groups.iter().map(|g| (g.name.as_str(), g.count)).collect::<Vec<_>>(), vec![("常用回覆", 1), ("RMS", 2)]);
    // 面板搜尋：釘選的照同一個順序排在最前面，帶分組名稱
    let all = s.search(&SearchOpts { limit: 50, ..Default::default() }).unwrap();
    assert_eq!(all[2].pin_group_name.as_deref(), Some("常用回覆"));
    s.rename_group(rms, "RMS 指令").unwrap();
    assert!(s.rename_group(rms, "常用回覆").is_err());
    // 刪除分組：釘選保留，移到未分組的最後
    s.delete_group(reply).unwrap();
    let after = order(&s);
    assert_eq!(after.len(), 5);
    assert_eq!(after[2].0, "片段 4");
    assert_eq!(s.get(ids[4]).unwrap().unwrap().pin_group, None);
    // 取消釘選會離開分組；再釘選回到未分組
    s.set_pinned(ids[3], false).unwrap();
    s.set_pinned(ids[3], true).unwrap();
    assert_eq!(s.get(ids[3]).unwrap().unwrap().pin_group, None);
    assert!(s.reorder_pins(Some(9999), &[ids[0]]).is_err());
}

#[test]
fn timeline_days_and_entries() {
    let (_d, mut s) = store();
    let today = chrono::Local::now().date_naive();
    let (t0, _) = crate::store::local_day_range(today);
    let (y0, _) = crate::store::local_day_range(today - chrono::Duration::days(1));
    let (old, _) = crate::store::local_day_range(today - chrono::Duration::days(30));
    s.record(&text("三十天前的", "Notes", old + 3_600_000), MB).unwrap();
    s.record(&text("昨天的指令 kubectl", "iTerm2", y0 + 3_600_000), MB).unwrap();
    s.record(&text("昨天的指令 kubectl", "iTerm2", t0 + 3_600_000), MB).unwrap();
    s.record(&text("昨天的指令 kubectl", "iTerm2", t0 + 7_200_000), MB).unwrap();
    s.record(&text("今天的", "Slack", t0 + 5_000_000), MB).unwrap();
    s.put_summary(&SummaryRow { date: today.to_string(), model: None, path: Some("/tmp/x.md".into()), created_at: None, clip_count: Some(2), status: "ok".into(), message: None }).unwrap();
    let days = s.days(None, 10).unwrap();
    assert_eq!(days.iter().map(|d| (d.date.clone(), d.count, d.copies)).collect::<Vec<_>>(), vec![
        (today.to_string(), 2, 3),
        ((today - chrono::Duration::days(1)).to_string(), 1, 1),
        ((today - chrono::Duration::days(30)).to_string(), 1, 1),
    ]);
    assert_eq!(days[0].summary_status.as_deref(), Some("ok"));
    // 翻頁：從昨天往前
    let older = s.days(Some(today - chrono::Duration::days(1)), 10).unwrap();
    assert_eq!(older.len(), 1);
    let entries = s.day_clips(today, 50, 0).unwrap();
    assert_eq!(entries.iter().map(|e| (e.clip.title.clone(), e.times)).collect::<Vec<_>>(), vec![("昨天的指令 kubectl".into(), 2), ("今天的".into(), 1)]);
    assert_eq!(entries[0].at, t0 + 7_200_000);
    assert_eq!(s.day_clips(today - chrono::Duration::days(30), 50, 0).unwrap().len(), 1);
}

#[test]
fn export_markdown_and_json() {
    let (_d, mut s) = store();
    let today = chrono::Local::now().date_naive();
    let (t0, _) = crate::store::local_day_range(today);
    s.record(&text("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234", "VS Code", t0 + 1000), MB).unwrap();
    s.record(&text("SELECT 1;\n-- ``` 內容有反引號", "DataGrip", t0 + 2000), MB).unwrap();
    let img = s.record(&shot_cap(60, t0 + 3000), MB).unwrap();
    s.set_ocr(img.id, Some("畫面上的錯誤訊息"), "done").unwrap();
    s.set_note(img.id, "上線後\n第一次出現", t0 + 4000).unwrap();
    s.record(&text("前天的", "Notes", t0 - 2 * 86_400_000), MB).unwrap();
    let x = s.export(Some(today), false).unwrap();
    assert_eq!(x.items.iter().find(|i| i.id == img.id).unwrap().note.as_deref(), Some("上線後\n第一次出現"));
    assert!(crate::export::to_markdown(&x).contains("✎ 上線後 第一次出現"), "匯出帶備註");
    assert_eq!(x.items.len(), 3);
    let md = crate::export::to_markdown(&x);
    assert!(md.contains("# pastes 匯出："));
    assert!(!md.contains("abcdefghijklmnop1234"), "預設遮蔽：{md}");
    assert!(md.contains("````"), "內容有 ``` 時圍欄要更長");
    assert!(md.contains("截圖") && md.contains("畫面上的錯誤訊息"));
    let raw = s.export(Some(today), true).unwrap();
    assert!(crate::export::to_json(&raw).unwrap().contains("abcdefghijklmnop1234"));
    let all = s.export(None, false).unwrap();
    assert_eq!(all.items.len(), 4);
    assert!(crate::export::to_markdown(&all).matches("\n## ").count() >= 2, "全部匯出依日期分段");
    let v: serde_json::Value = serde_json::from_str(&crate::export::to_json(&all).unwrap()).unwrap();
    assert_eq!(v["items"].as_array().unwrap().len(), 4);
}

#[test]
fn settings_roundtrip_phase2_fields() {
    let (_d, s) = store();
    let mut st = s.settings().unwrap();
    st.no_summary_apps = vec!["LINE".into(), " ".into()];
    st.summary_strategy = "nope".into();
    st.onboarded = true;
    let saved = s.save_settings(&st).unwrap();
    assert_eq!(saved.no_summary_apps, vec!["LINE".to_string()]);
    assert_eq!(saved.summary_strategy, "auto");
    assert!(s.settings().unwrap().onboarded);
    let _ = Settings::default();
}

/// 穩定期：資料庫裡有指向不存在紀錄的事件或圖片列（只有直接改資料庫才會出現，App 自己刪除會連帶刪掉）。
/// 原本每次打開都做外鍵檢查，有一列就整個打不開、App 無聲結束；這種列沒有意義，打開時清掉，真的資料不動。
#[test]
fn orphan_rows_are_cleaned_instead_of_blocking_open() {
    let d = tempfile::tempdir().unwrap();
    let keep_id = {
        let mut s = Store::open(d.path()).unwrap();
        let a = s.record(&text("留著的紀錄", "Terminal", now_ms()), 1 << 20).unwrap();
        s.conn().execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        s.conn().execute("INSERT INTO copy_events(clip_id, at, source_app) VALUES(9999, 1, 'x')", []).unwrap();
        s.conn().execute("INSERT INTO blobs(clip_id, format, path) VALUES(9999, 'public.png', '/nonexistent.png')", []).unwrap();
        a.id
    };
    let s = Store::open(d.path()).expect("有孤兒列也要打得開");
    let orphans: i64 = s
        .conn()
        .query_row("SELECT (SELECT COUNT(*) FROM copy_events WHERE clip_id = 9999) + (SELECT COUNT(*) FROM blobs WHERE clip_id = 9999)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(orphans, 0);
    assert!(s.get(keep_id).unwrap().is_some(), "真的紀錄還在");
    let events: i64 = s.conn().query_row("SELECT COUNT(*) FROM copy_events WHERE clip_id = ?1", [keep_id], |r| r.get(0)).unwrap();
    assert_eq!(events, 1, "真的紀錄的複製事件還在");
}

#[test]
fn key_values_do_not_touch_user_settings() {
    let (d, s) = store();
    assert_eq!(s.value("open_pins").unwrap(), None);
    s.set_value("open_pins", "[1]").unwrap();
    s.set_value("open_pins", "[2]").unwrap();
    assert!(s.set_value("app", "{}").is_err(), "使用者設定只能經過 save_settings");
    drop(s);
    let s = Store::open(d.path()).unwrap();
    assert_eq!(s.value("open_pins").unwrap().as_deref(), Some("[2]"));
    assert_eq!(s.settings().unwrap(), Settings::default());
}

#[test]
fn clip_notes_search_retention_and_day() {
    let (_d, mut s) = store();
    let now = now_ms();
    let old = now - 100 * 86_400_000;
    let a = s.record(&text("kubectl rollout restart deploy/api", "iTerm2", old), MB).unwrap().id;
    let b = s.record(&text("另一筆很久以前", "iTerm2", old), MB).unwrap().id;
    assert_eq!(s.set_note(a, "  修好 api 卡住的方法  ", old + 1000).unwrap(), Some(None), "第一次寫：之前沒有備註");
    assert_eq!(s.set_note(99_999, "沒有這筆", now).unwrap(), None);
    let v = s.get(a).unwrap().unwrap();
    assert_eq!(v.note.as_deref(), Some("修好 api 卡住的方法"));
    assert_eq!(v.note_at, Some(old + 1000));
    // 搜尋會找到備註裡的字：長字（trigram）與一兩個字
    assert_eq!(q(&s, "卡住的方法"), vec![v.title.clone()]);
    assert_eq!(q(&s, "api 修好"), vec![v.title.clone()]);
    assert_eq!(q(&s, "rollout 方法"), vec![v.title.clone()], "內容與備註各中一個字也算");
    // 那天的重點片段
    let day = chrono::DateTime::from_timestamp_millis(old).unwrap().with_timezone(&chrono::Local).date_naive();
    let noted = s.noted_on(day).unwrap();
    assert_eq!(noted.iter().map(|c| c.id).collect::<Vec<_>>(), vec![a]);
    assert!(s.noted_on(day + chrono::Duration::days(1)).unwrap().is_empty());
    // 今天又複製了這一筆：備註不是今天寫的，不列進今天的重點片段（常用的釘選不該天天出現）
    s.record(&text("kubectl rollout restart deploy/api", "iTerm2", now - 1000), MB).unwrap();
    let today = chrono::Local::now().date_naive();
    assert!(s.noted_on(today).unwrap().is_empty());
    assert_eq!(s.note_at(a).unwrap(), Some(old + 1000));
    // 寫了備註的不會被保留天數刪掉，複製紀錄也留著
    assert_eq!(s.purge(90, now).unwrap(), 1);
    assert!(s.get(b).unwrap().is_none());
    assert!(s.get(a).unwrap().is_some());
    let ev: i64 = s.conn().query_row("SELECT COUNT(*) FROM copy_events WHERE clip_id = ?1", [a], |r| r.get(0)).unwrap();
    assert_eq!(ev, 2, "很久以前那次和今天這次");
    // 清掉備註＝空白
    assert_eq!(s.set_note(a, "   ", now).unwrap(), Some(Some(old + 1000)), "回傳改之前寫備註的時間");
    let v = s.get(a).unwrap().unwrap();
    assert!(v.note.is_none() && v.note_at.is_none());
    assert!(q(&s, "卡住的方法").is_empty());
    assert!(s.noted_on(day).unwrap().is_empty());
}

#[test]
fn migrates_v2_database_adds_note_columns() {
    let d = tempfile::tempdir().unwrap();
    {
        let s = Store::open(d.path()).unwrap();
        s.conn().execute_batch("DROP INDEX clips_noted; ALTER TABLE clips DROP COLUMN note; ALTER TABLE clips DROP COLUMN note_at; PRAGMA user_version = 2;").unwrap();
    }
    let mut s = Store::open(d.path()).unwrap();
    let v: i64 = s.conn().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    assert_eq!(v, 3);
    let id = s.record(&text("升級後寫備註", "A", now_ms()), MB).unwrap().id;
    assert!(s.set_note(id, "可以", now_ms()).unwrap().is_some());
    drop(s);
    Store::open(d.path()).unwrap();
}

fn raw_cap(text: &str, extra: &[(&str, &[u8])], at: i64) -> Capture {
    let mut c = text_cap_raw(text, at);
    c.raw[0].extend(extra.iter().map(|(t, d)| (t.to_string(), d.to_vec())));
    c
}

fn text_cap_raw(text: &str, at: i64) -> Capture {
    let mut c = self::text(text, "Excel", at);
    c.raw = vec![vec![("public.utf8-plain-text".into(), text.as_bytes().to_vec())]];
    c
}

#[test]
fn raw_formats_roundtrip_and_latest_wins() {
    let (d, mut s) = store();
    let t0 = now_ms() - 10_000;
    // 結尾帶換行與 CRLF 的表格：文字照原樣存，原生格式一起存
    let tsv = "品項\t數量\r\n咖啡\t3\r\n";
    let id = s.record(&raw_cap(tsv, &[("com.microsoft.Biff12", &[1, 2, 3]), ("public.html", b"<table></table>")], t0), MB).unwrap().id;
    let p = s.payload(id).unwrap();
    assert_eq!(p.text.as_deref(), Some(tsv), "文字原樣，不砍結尾換行");
    assert_eq!(p.raw.len(), 1);
    assert_eq!(p.raw[0].iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["public.utf8-plain-text", "com.microsoft.Biff12", "public.html"]);
    assert_eq!(p.raw[0][1].1, vec![1, 2, 3]);
    let v = s.get(id).unwrap().unwrap();
    assert_eq!((v.item_count, v.raw_note.clone()), (1, None));
    assert_eq!(v.title, "品項\t數量", "列表標題照舊");
    assert!(v.image.is_none() && !v.has_rich, "原樣不會被當成圖片或基本富文本");
    // 同一段文字（只差結尾換行）從 Numbers 再複製：還是同一筆，格式換成這一次的，舊檔刪掉
    let old_files: Vec<String> = s.conn().prepare("SELECT path FROM blobs WHERE clip_id = ?1 AND format LIKE 'raw:%'").unwrap()
        .query_map([id], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect();
    let again = s.record(&raw_cap("品項\t數量\r\n咖啡\t3", &[("com.apple.iWork.TSPNativeData", &[9; 10])], t0 + 1000), MB).unwrap();
    assert_eq!((again.id, again.is_new), (id, false));
    let p = s.payload(id).unwrap();
    assert_eq!(p.raw[0].iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["public.utf8-plain-text", "com.apple.iWork.TSPNativeData"]);
    assert!(old_files.iter().all(|f| !std::path::Path::new(f).exists()), "舊的原樣檔案刪掉了");
    // 刪除紀錄：原樣檔案一起刪
    let files: Vec<String> = s.conn().prepare("SELECT path FROM blobs WHERE clip_id = ?1").unwrap()
        .query_map([id], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect();
    s.delete(id).unwrap();
    assert!(files.iter().all(|f| !std::path::Path::new(f).exists()));
    drop(d);
}

#[test]
fn raw_multiple_items_and_size_limit() {
    let (_d, mut s) = store();
    let t0 = now_ms() - 10_000;
    // 兩張圖片（多選）：都存，項目數 2
    let mut c = Capture { image: Some(ImageData { bytes: png(20, 20), format: "png".into() }), types: vec!["public.png".into()], at_ms: t0, ..Default::default() };
    c.raw = vec![vec![("public.png".into(), png(20, 20))], vec![("com.compuserve.gif".into(), b"GIF89a....".to_vec())]];
    let id = s.record(&c, MB).unwrap().id;
    let p = s.payload(id).unwrap();
    assert_eq!(p.raw.len(), 2);
    assert_eq!(p.raw[1][0].0, "com.compuserve.gif");
    assert_eq!(s.get(id).unwrap().unwrap().item_count, 2);
    assert!(p.png.is_some(), "基本格式照樣有，預覽與文字辨識用");
    // 超過每筆上限：不存原樣，記下原因，貼上用基本格式
    let big = vec![7u8; 2 * MB];
    let id2 = s.record(&raw_cap("大表格", &[("com.microsoft.Biff12", &big)], t0 + 1000), MB).unwrap().id;
    let v = s.get(id2).unwrap().unwrap();
    assert_eq!(v.item_count, 0);
    assert!(v.raw_note.as_deref().unwrap().contains("超過每筆上限"), "{:?}", v.raw_note);
    let p = s.payload(id2).unwrap();
    assert!(p.raw.is_empty());
    assert_eq!(p.text.as_deref(), Some("大表格"));
    // 原樣檔案被刪掉（例如手動清資料夾）：整份不用，改用基本格式
    let f: String = s.conn().query_row("SELECT path FROM blobs WHERE clip_id = ?1 AND format LIKE 'raw:1:%'", [id], |r| r.get(0)).unwrap();
    std::fs::remove_file(f).unwrap();
    assert!(s.payload(id).unwrap().raw.is_empty());
}

#[test]
fn raw_type_filter() {
    use crate::model::keep_raw_type;
    for t in ["public.utf8-plain-text", "com.microsoft.Biff12", "com.apple.flat-rtfd", "dyn.ah62d4rv4gu8yc6durvwwaznwmuuha2pxsvw0e55bsmwca7d3sbwu"] {
        assert!(keep_raw_type(t), "{t}");
    }
    for t in ["org.nspasteboard.source", "org.nspasteboard.TransientType", "public.utf16-external-plain-text", "com.apple.pasteboard.promised-file-url", "com.apple.NSFilePromiseItemMetaData"] {
        assert!(!keep_raw_type(t), "{t}");
    }
}

#[test]
fn tidy_source_text_html_and_exclusions() {
    let (_d, mut s) = store();
    let t0 = now_ms();
    let mut c = text("粗體 一般", "Chrome", t0);
    c.html = Some("<b>粗體</b> 一般".as_bytes().to_vec());
    let id = s.record(&c, MB).unwrap().id;
    let (t, h) = s.tidy_source(id).unwrap().unwrap();
    assert_eq!((t.as_str(), h.as_deref()), ("粗體 一般", Some("<b>粗體</b> 一般")));
    let opts = crate::tidy::options(crate::tidy::Source { text: Some(&t), html: h.as_deref() });
    assert!(opts.iter().any(|o| o.id == "html_md"), "{opts:?}");
    // 機密與圖片不整理
    let sec = s.record(&text("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234", "VS Code", t0 + 1), MB).unwrap().id;
    assert!(s.tidy_source(sec).unwrap().is_none());
    assert!(s.tidy_source(99_999).is_err());
}
