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
