//! SQLite 儲存：clips、blobs、copy_events、clips_fts（FTS5 trigram）、summaries、settings。
//!
//! 圖片與富文字原檔存在 `<root>/blobs/`，資料庫只記路徑。相同內容（kind + hash）只存一份，
//! 再複製一次只更新 last_seen、copy_count，並多記一筆 copy_events，讓日報知道當天複製過。

use crate::classify::{classify_text, title_of};
use crate::model::{Capture, ClipPayload, ClipView, ImageView, Kind};
use crate::query::{self, Query};
use crate::redact::redact;
use crate::settings::Settings;
use anyhow::{bail, Context, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, ToSql};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: i64 = 1;
pub const TITLE_CHARS: usize = 60;
pub const BODY_CHARS: usize = 20_000;
pub const THUMB_PX: u32 = 256;
/// 從歷史貼回時記在 copy_events 的來源名稱。
pub const PASTE_SOURCE: &str = "pastes 貼上";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS clips (
    id            INTEGER PRIMARY KEY,
    kind          TEXT NOT NULL,
    text          TEXT,
    masked        TEXT,
    redact_label  TEXT,
    hash          TEXT NOT NULL,
    source_app    TEXT,
    source_bundle TEXT,
    first_seen    INTEGER NOT NULL,
    last_seen     INTEGER NOT NULL,
    copy_count    INTEGER NOT NULL DEFAULT 1,
    pinned        INTEGER NOT NULL DEFAULT 0,
    pin_sort      REAL,
    redacted      INTEGER NOT NULL DEFAULT 0,
    bytes         INTEGER NOT NULL DEFAULT 0,
    -- 匯入的舊資料：不受保留天數限制，否則幾年前的紀錄一匯入就被清掉
    keep          INTEGER NOT NULL DEFAULT 0,
    UNIQUE(kind, hash)
);
CREATE INDEX IF NOT EXISTS clips_last_seen ON clips(last_seen DESC);
CREATE INDEX IF NOT EXISTS clips_unpinned_recent ON clips(pinned, last_seen DESC);
CREATE INDEX IF NOT EXISTS clips_pinned ON clips(pinned, pin_sort);

CREATE TABLE IF NOT EXISTS blobs (
    id      INTEGER PRIMARY KEY,
    clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    format  TEXT NOT NULL,
    path    TEXT NOT NULL,
    width   INTEGER,
    height  INTEGER,
    bytes   INTEGER
);
CREATE INDEX IF NOT EXISTS blobs_clip ON blobs(clip_id);

CREATE TABLE IF NOT EXISTS copy_events (
    id         INTEGER PRIMARY KEY,
    clip_id    INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    source_app TEXT
);
CREATE INDEX IF NOT EXISTS copy_events_at ON copy_events(at);
CREATE INDEX IF NOT EXISTS copy_events_clip ON copy_events(clip_id);

CREATE VIRTUAL TABLE IF NOT EXISTS clips_fts USING fts5(body, app, tokenize = 'trigram');

CREATE TABLE IF NOT EXISTS pin_groups (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    sort REAL NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS summaries (
    date       TEXT PRIMARY KEY,
    model      TEXT,
    path       TEXT,
    created_at INTEGER,
    clip_count INTEGER,
    status     TEXT NOT NULL,
    message    TEXT
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

pub struct Store {
    conn: Connection,
    root: PathBuf,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecordResult {
    pub id: i64,
    pub is_new: bool,
    pub kind: Kind,
    /// 圖片太大只存縮圖、或圖片讀不到時的說明。
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SearchOpts {
    pub query: String,
    /// 面板上的類型篩選；和 query 裡的 type: 同時出現時以 query 為準。
    pub kind: Option<Kind>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub total: i64,
    pub today: i64,
    pub pinned: i64,
    pub db_bytes: u64,
    pub blob_bytes: u64,
    pub db_path: String,
    pub blob_dir: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SummaryRow {
    pub date: String,
    pub model: Option<String>,
    pub path: Option<String>,
    pub created_at: Option<i64>,
    pub clip_count: Option<i64>,
    pub status: String,
    pub message: Option<String>,
}

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    hex::encode(h.finalize())
}

fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('%');
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn fts_phrase(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Store {
    /// 打開（或建立）`<root>/pastes.sqlite`。
    pub fn open(root: impl AsRef<Path>) -> Result<Store> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(root.join("blobs")).with_context(|| format!("無法建立資料夾 {}", root.display()))?;
        let conn = Connection::open(root.join("pastes.sqlite"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            bail!("資料庫版本 {version} 比這個 App 新（{SCHEMA_VERSION}），請更新 App");
        }
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Store { conn, root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn db_path(&self) -> PathBuf {
        self.root.join("pastes.sqlite")
    }
    pub fn blob_dir(&self) -> PathBuf {
        self.root.join("blobs")
    }
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    // ---------- 設定 ----------

    pub fn settings(&self) -> Result<Settings> {
        let raw: Option<String> =
            self.conn.query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0)).optional()?;
        Ok(match raw {
            Some(s) => serde_json::from_str::<Settings>(&s).unwrap_or_default().sanitized(),
            None => Settings::default(),
        })
    }

    pub fn save_settings(&self, s: &Settings) -> Result<Settings> {
        let s = s.clone().sanitized();
        self.conn.execute(
            "INSERT INTO settings(key, value) VALUES('app', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [serde_json::to_string(&s)?],
        )?;
        Ok(s)
    }

    // ---------- 寫入 ----------

    /// 存一次剪貼簿變化。呼叫前請先用 privacy::decide 判斷要不要記錄。
    pub fn record(&mut self, cap: &Capture, max_image_bytes: usize) -> Result<RecordResult> {
        self.record_inner(cap, max_image_bytes, false)
    }

    /// 匯入用：同一筆內容在同一個時間點已經有紀錄就略過，重複匯入不會多算次數。
    pub fn record_import(&mut self, cap: &Capture, max_image_bytes: usize) -> Result<RecordResult> {
        self.record_inner(cap, max_image_bytes, true)
    }

    fn record_inner(&mut self, cap: &Capture, max_image_bytes: usize, skip_same_event: bool) -> Result<RecordResult> {
        let at = if cap.at_ms > 0 { cap.at_ms } else { now_ms() };
        let app_name = cap.source.name.clone().or_else(|| cap.source.bundle_id.clone());

        // 決定類型與 hash
        let text = cap.text.as_deref().map(|t| t.trim_end_matches(['\r', '\n'])).filter(|t| !t.trim().is_empty());
        let (kind, hash, bytes) = if !cap.files.is_empty() {
            let joined = cap.files.join("\n");
            (Kind::File, sha256_hex(&[b"file", joined.as_bytes()]), joined.len())
        } else if let Some(img) = &cap.image {
            (Kind::Image, sha256_hex(&[b"image", &img.bytes]), img.bytes.len())
        } else if let Some(t) = text {
            (classify_text(t), sha256_hex(&[b"text", t.as_bytes()]), t.len())
        } else {
            bail!("空白內容不記錄");
        };

        // 已經存過：更新時間與次數
        let existing: Option<(i64, i64, i64)> = self
            .conn
            .query_row("SELECT id, first_seen, last_seen FROM clips WHERE kind = ?1 AND hash = ?2", params![kind.as_str(), hash], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        if let Some((id, first, last)) = existing {
            if skip_same_event {
                let dup: bool = self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM copy_events WHERE clip_id = ?1 AND at = ?2)",
                    params![id, at],
                    |r| r.get(0),
                )?;
                if dup {
                    return Ok(RecordResult { id, is_new: false, kind, note: Some("已匯入過".into()) });
                }
            }
            let tx = self.conn.transaction()?;
            tx.execute(
                "UPDATE clips SET first_seen = ?2, last_seen = ?3, copy_count = copy_count + 1,
                        source_app = CASE WHEN ?3 >= last_seen THEN COALESCE(?4, source_app) ELSE source_app END,
                        source_bundle = CASE WHEN ?3 >= last_seen THEN COALESCE(?5, source_bundle) ELSE source_bundle END
                 WHERE id = ?1",
                params![id, first.min(at), last.max(at), app_name, cap.source.bundle_id],
            )?;
            tx.execute("INSERT INTO copy_events(clip_id, at, source_app) VALUES(?1, ?2, ?3)", params![id, at, app_name])?;
            tx.commit()?;
            return Ok(RecordResult { id, is_new: false, kind, note: None });
        }

        // 新的一筆：先處理圖片（可能失敗），再寫資料庫
        let mut note = None;
        let mut blob_rows: Vec<(String, PathBuf, Option<u32>, Option<u32>, i64)> = Vec::new();
        let short = &hash[..20];
        if kind == Kind::Image {
            let img = cap.image.as_ref().unwrap();
            match self.store_image(short, img, max_image_bytes) {
                Ok((rows, n)) => {
                    blob_rows = rows;
                    note = n;
                }
                Err(e) => bail!("圖片讀不到：{e}"),
            }
        }
        if let Some(html) = cap.html.as_ref().filter(|h| !h.is_empty() && kind != Kind::Image) {
            let p = self.blob_dir().join(format!("{short}.html"));
            fs::write(&p, html)?;
            blob_rows.push(("public.html".into(), p, None, None, html.len() as i64));
        }
        if let Some(rtf) = cap.rtf.as_ref().filter(|h| !h.is_empty() && kind != Kind::Image) {
            let p = self.blob_dir().join(format!("{short}.rtf"));
            fs::write(&p, rtf)?;
            blob_rows.push(("public.rtf".into(), p, None, None, rtf.len() as i64));
        }

        let stored_text: Option<String> = match kind {
            Kind::File => Some(cap.files.join("\n")),
            Kind::Image => text.map(str::to_string),
            _ => text.map(str::to_string),
        };
        let (masked, redact_label, redacted) = match (&stored_text, kind) {
            (Some(t), k) if k != Kind::File => {
                let r = redact(t);
                if r.hits > 0 {
                    (Some(r.text), r.first_label, true)
                } else {
                    (None, None, false)
                }
            }
            _ => (None, None, false),
        };
        let search_body = match kind {
            Kind::Image => String::new(), // 第二期加 OCR 文字
            _ => masked.clone().or_else(|| stored_text.clone()).unwrap_or_default(),
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO clips(kind, text, masked, redact_label, hash, source_app, source_bundle, first_seen, last_seen, redacted, bytes, keep)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11)",
            params![kind.as_str(), stored_text, masked, redact_label, hash, app_name, cap.source.bundle_id, at, redacted, bytes as i64, skip_same_event],
        )?;
        let id = tx.last_insert_rowid();
        for (format, path, w, h, b) in &blob_rows {
            tx.execute(
                "INSERT INTO blobs(clip_id, format, path, width, height, bytes) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, format, path.to_string_lossy(), w, h, b],
            )?;
        }
        tx.execute("INSERT INTO clips_fts(rowid, body, app) VALUES(?1, ?2, ?3)", params![id, search_body, app_name.unwrap_or_default()])?;
        tx.execute("INSERT INTO copy_events(clip_id, at, source_app) VALUES(?1, ?2, ?3)", params![id, at, cap.source.name.clone().or(cap.source.bundle_id.clone())])?;
        tx.commit()?;
        Ok(RecordResult { id, is_new: true, kind, note })
    }

    #[allow(clippy::type_complexity)]
    fn store_image(
        &self,
        short: &str,
        img: &crate::model::ImageData,
        max_bytes: usize,
    ) -> Result<(Vec<(String, PathBuf, Option<u32>, Option<u32>, i64)>, Option<String>)> {
        let decoded = image::load_from_memory(&img.bytes).context("無法解碼")?;
        let (w, h) = (decoded.width(), decoded.height());
        let mut rows = Vec::new();
        let mut note = None;
        let thumb = decoded.thumbnail(THUMB_PX, THUMB_PX);
        let thumb_path = self.blob_dir().join(format!("{short}_thumb.png"));
        thumb.save_with_format(&thumb_path, image::ImageFormat::Png)?;
        let thumb_bytes = fs::metadata(&thumb_path).map(|m| m.len() as i64).unwrap_or(0);
        if img.bytes.len() <= max_bytes {
            let path = self.blob_dir().join(format!("{short}.png"));
            let is_png = img.bytes.starts_with(b"\x89PNG");
            if is_png {
                fs::write(&path, &img.bytes)?;
            } else {
                decoded.save_with_format(&path, image::ImageFormat::Png)?;
            }
            let b = fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0);
            rows.push(("public.png".into(), path, Some(w), Some(h), b));
        } else {
            note = Some(format!(
                "圖片 {:.1} MB 超過上限 {:.0} MB，未保存原圖，只留縮圖",
                img.bytes.len() as f64 / 1_048_576.0,
                max_bytes as f64 / 1_048_576.0
            ));
        }
        rows.push(("thumb".into(), thumb_path, Some(thumb.width()), Some(thumb.height()), thumb_bytes));
        Ok((rows, note))
    }

    /// 從歷史貼回時呼叫：移到最上面，並記一筆複製紀錄。
    pub fn touch(&mut self, id: i64) -> Result<()> {
        let at = now_ms();
        let tx = self.conn.transaction()?;
        let n = tx.execute("UPDATE clips SET last_seen = ?2 WHERE id = ?1", params![id, at])?;
        if n == 0 {
            bail!("找不到第 {id} 筆");
        }
        tx.execute("INSERT INTO copy_events(clip_id, at, source_app) VALUES(?1, ?2, ?3)", params![id, at, PASTE_SOURCE])?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) -> Result<()> {
        let n = if pinned {
            self.conn.execute(
                "UPDATE clips SET pinned = 1, pin_sort = COALESCE((SELECT MAX(pin_sort) FROM clips WHERE pinned = 1), 0) + 1 WHERE id = ?1 AND pinned = 0",
                [id],
            )?
        } else {
            self.conn.execute("UPDATE clips SET pinned = 0, pin_sort = NULL WHERE id = ?1", [id])?
        };
        let _ = n;
        Ok(())
    }

    fn blob_paths(&self, where_sql: &str, args: &[&dyn ToSql]) -> Result<Vec<String>> {
        let sql = format!("SELECT b.path FROM blobs b JOIN clips c ON c.id = b.clip_id WHERE {where_sql}");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(args, |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    fn delete_where(&mut self, where_sql: &str, args: &[&dyn ToSql]) -> Result<usize> {
        let paths = self.blob_paths(where_sql, args)?;
        let tx = self.conn.transaction()?;
        tx.execute(&format!("DELETE FROM clips_fts WHERE rowid IN (SELECT c.id FROM clips c WHERE {where_sql})"), args)?;
        let n = tx.execute(&format!("DELETE FROM clips WHERE id IN (SELECT c.id FROM clips c WHERE {where_sql})"), args)?;
        tx.commit()?;
        let blob_dir = self.blob_dir();
        for p in paths {
            // 只刪 blobs 資料夾裡的檔案
            let p = PathBuf::from(p);
            if p.starts_with(&blob_dir) {
                let _ = fs::remove_file(p);
            }
        }
        Ok(n)
    }

    pub fn delete(&mut self, id: i64) -> Result<usize> {
        self.delete_where("c.id = ?1", &[&id])
    }

    /// 刪除最近 N 分鐘內複製的（含再次複製的舊內容）。釘選的保留。
    pub fn delete_recent(&mut self, minutes: i64) -> Result<usize> {
        let cutoff = now_ms() - minutes * 60_000;
        self.delete_where("c.pinned = 0 AND c.last_seen >= ?1", &[&cutoff])
    }

    /// 刪除超過保留天數的紀錄；釘選的與匯入的舊資料不刪。回傳刪除筆數。
    pub fn purge(&mut self, retention_days: u32, now: i64) -> Result<usize> {
        if retention_days == 0 {
            return Ok(0);
        }
        let cutoff = now - retention_days as i64 * 86_400_000;
        let n = self.delete_where("c.pinned = 0 AND c.keep = 0 AND c.last_seen < ?1", &[&cutoff])?;
        self.conn.execute("DELETE FROM copy_events WHERE at < ?1 AND clip_id IN (SELECT id FROM clips WHERE keep = 0)", [cutoff])?;
        Ok(n)
    }

    // ---------- 讀取 ----------

    const COLS: &'static str = "c.id, c.kind, c.text, c.masked, c.redact_label, c.source_app, c.source_bundle, c.first_seen, c.last_seen, c.copy_count, c.pinned, c.redacted";

    fn pin_slots(&self) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare_cached("SELECT id FROM clips WHERE pinned = 1 ORDER BY pin_sort LIMIT 9")?;
        let ids = st.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        Ok(ids)
    }

    fn view_from_row(&self, r: &Row, slots: &[i64]) -> rusqlite::Result<ClipView> {
        let id: i64 = r.get(0)?;
        let kind = Kind::parse(&r.get::<_, String>(1)?).unwrap_or(Kind::Text);
        let text: Option<String> = r.get(2)?;
        let masked: Option<String> = r.get(3)?;
        let redacted: bool = r.get(11)?;
        let shown = if redacted { masked.clone() } else { text.clone() }.unwrap_or_default();
        let char_count = text.as_deref().map(|t| t.chars().count()).unwrap_or(0);
        let body_truncated = shown.chars().count() > BODY_CHARS;
        let body: String = if body_truncated { shown.chars().take(BODY_CHARS).collect() } else { shown.clone() };
        let files = if kind == Kind::File { text.clone().unwrap_or_default().lines().map(str::to_string).collect() } else { vec![] };
        let pinned: bool = r.get(10)?;
        Ok(ClipView {
            id,
            kind,
            title: match kind {
                Kind::Image => String::new(),
                Kind::File => files.iter().map(|f| f.rsplit('/').next().unwrap_or(f)).collect::<Vec<_>>().join("、"),
                _ => title_of(&shown, TITLE_CHARS),
            },
            body,
            body_truncated,
            char_count,
            redacted,
            redact_label: r.get(4)?,
            source_app: r.get(5)?,
            source_bundle: r.get(6)?,
            first_seen: r.get(7)?,
            last_seen: r.get(8)?,
            copy_count: r.get(9)?,
            pinned,
            pin_slot: if pinned { slots.iter().position(|&x| x == id).map(|i| i as u8 + 1) } else { None },
            image: None,
            files,
            has_rich: false,
        })
    }

    fn attach_blobs(&self, views: &mut [ClipView]) -> Result<()> {
        if views.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = views.iter().map(|v| v.id).collect();
        let marks = vec!["?"; ids.len()].join(",");
        let mut st = self.conn.prepare(&format!("SELECT clip_id, format, path, width, height, bytes FROM blobs WHERE clip_id IN ({marks})"))?;
        let rows = st.query_map(params_from_iter(ids.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<u32>>(3)?, r.get::<_, Option<u32>>(4)?, r.get::<_, Option<i64>>(5)?))
        })?;
        for row in rows {
            let (cid, format, path, w, h, b) = row?;
            let Some(v) = views.iter_mut().find(|v| v.id == cid) else { continue };
            match format.as_str() {
                "public.html" | "public.rtf" => v.has_rich = true,
                "thumb" => {
                    let iv = v.image.get_or_insert(ImageView { path: None, thumb: String::new(), width: 0, height: 0, bytes: 0 });
                    iv.thumb = path;
                    if iv.width == 0 {
                        iv.width = w.unwrap_or(0);
                        iv.height = h.unwrap_or(0);
                    }
                }
                "public.png" => {
                    let iv = v.image.get_or_insert(ImageView { path: None, thumb: String::new(), width: 0, height: 0, bytes: 0 });
                    iv.path = Some(path);
                    iv.width = w.unwrap_or(0);
                    iv.height = h.unwrap_or(0);
                    iv.bytes = b.unwrap_or(0);
                }
                _ => {}
            }
        }
        // 只有縮圖時，用 clips.bytes 當原始大小
        Ok(())
    }

    pub fn get(&self, id: i64) -> Result<Option<ClipView>> {
        let slots = self.pin_slots()?;
        let v = self
            .conn
            .query_row(&format!("SELECT {} FROM clips c WHERE c.id = ?1", Self::COLS), [id], |r| self.view_from_row(r, &slots))
            .optional()?;
        let Some(v) = v else { return Ok(None) };
        let mut vs = [v];
        self.attach_blobs(&mut vs)?;
        let [v] = vs;
        Ok(Some(v))
    }

    pub fn search(&self, opts: &SearchOpts) -> Result<Vec<ClipView>> {
        self.search_parsed(&query::parse(&opts.query), opts)
    }

    pub fn search_parsed(&self, q: &Query, opts: &SearchOpts) -> Result<Vec<ClipView>> {
        let mut sql = format!("SELECT {} FROM clips c WHERE 1 = 1", Self::COLS);
        let mut args: Vec<Box<dyn ToSql>> = Vec::new();

        let long: Vec<&String> = q.terms.iter().filter(|t| t.chars().count() >= 3).collect();
        let short: Vec<&String> = q.terms.iter().filter(|t| t.chars().count() < 3).collect();
        if !long.is_empty() {
            sql.push_str(" AND c.id IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?)");
            args.push(Box::new(long.iter().map(|t| fts_phrase(t)).collect::<Vec<_>>().join(" AND ")));
        }
        for t in short {
            // trigram 索引至少要三個字，一兩個字（常見的中文詞）改用 LIKE 掃描
            sql.push_str(" AND c.id IN (SELECT rowid FROM clips_fts WHERE body LIKE ? ESCAPE '\\' OR app LIKE ? ESCAPE '\\')");
            args.push(Box::new(like_escape(t)));
            args.push(Box::new(like_escape(t)));
        }
        if let Some(k) = q.kind.or(opts.kind) {
            sql.push_str(" AND c.kind = ?");
            args.push(Box::new(k.as_str()));
        }
        if let Some(app) = &q.app {
            sql.push_str(" AND (c.source_app LIKE ? ESCAPE '\\' OR c.source_bundle LIKE ? ESCAPE '\\')");
            args.push(Box::new(like_escape(app)));
            args.push(Box::new(like_escape(app)));
        }
        if let Some((s, e)) = q.range {
            sql.push_str(" AND c.id IN (SELECT clip_id FROM copy_events WHERE at >= ? AND at < ?)");
            args.push(Box::new(s));
            args.push(Box::new(e));
        }
        // 釘選的先排（通常很少），其餘照 last_seen 用索引排序，十萬筆也不用整表排序
        let limit = if opts.limit == 0 { 50 } else { opts.limit };
        let slots = self.pin_slots()?;
        let refs: Vec<&dyn ToSql> = args.iter().map(|b| b.as_ref()).collect();
        let pinned_sql = format!("{sql} AND c.pinned = 1 ORDER BY c.pin_sort ASC");
        let mut st = self.conn.prepare(&pinned_sql)?;
        let pinned = st.query_map(refs.as_slice(), |r| self.view_from_row(r, &slots))?.collect::<Result<Vec<_>, _>>()?;
        let mut views: Vec<ClipView> = pinned.into_iter().skip(opts.offset).take(limit).collect();
        let pinned_total = self.conn.prepare(&format!("SELECT COUNT(*) FROM ({sql} AND c.pinned = 1)"))?.query_row(refs.as_slice(), |r| r.get::<_, i64>(0))? as usize;
        if views.len() < limit {
            let rest_offset = opts.offset.saturating_sub(pinned_total);
            let rest_sql = format!("{sql} AND c.pinned = 0 ORDER BY c.last_seen DESC LIMIT {} OFFSET {}", limit - views.len(), rest_offset);
            let mut st = self.conn.prepare(&rest_sql)?;
            let rest = st.query_map(refs.as_slice(), |r| self.view_from_row(r, &slots))?.collect::<Result<Vec<_>, _>>()?;
            views.extend(rest);
        }
        self.attach_blobs(&mut views)?;
        Ok(views)
    }

    /// 第 n 個釘選（1 到 9）。
    pub fn pinned_slot(&self, slot: u8) -> Result<Option<i64>> {
        Ok(self.pin_slots()?.get(slot.saturating_sub(1) as usize).copied())
    }

    /// 敏感內容的原文，使用者在預覽按「顯示」時才呼叫。
    pub fn reveal(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT text FROM clips WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten())
    }

    /// 寫回剪貼簿需要的完整資料。
    pub fn payload(&self, id: i64) -> Result<ClipPayload> {
        let (kind, text): (String, Option<String>) =
            self.conn.query_row("SELECT kind, text FROM clips WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.context("找不到這筆紀錄")?;
        let kind = Kind::parse(&kind).unwrap_or(Kind::Text);
        let mut p = ClipPayload { kind: Some(kind), ..Default::default() };
        if kind == Kind::File {
            p.files = text.clone().unwrap_or_default().lines().map(str::to_string).collect();
        }
        p.text = text;
        let mut st = self.conn.prepare("SELECT format, path FROM blobs WHERE clip_id = ?1")?;
        for row in st.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (format, path) = row?;
            let read = || fs::read(&path).ok();
            match format.as_str() {
                "public.html" => p.html = read(),
                "public.rtf" => p.rtf = read(),
                "public.png" => p.png = read(),
                "thumb" if p.png.is_none() => p.png = read(),
                _ => {}
            }
        }
        Ok(p)
    }

    pub fn stats(&self) -> Result<Stats> {
        let total: i64 = self.conn.query_row("SELECT COUNT(*) FROM clips", [], |r| r.get(0))?;
        let pinned: i64 = self.conn.query_row("SELECT COUNT(*) FROM clips WHERE pinned = 1", [], |r| r.get(0))?;
        let (s, _) = local_day_range(chrono::Local::now().date_naive());
        let today: i64 = self.conn.query_row("SELECT COUNT(DISTINCT clip_id) FROM copy_events WHERE at >= ?1", [s], |r| r.get(0))?;
        let db_bytes = ["", "-wal"].iter().filter_map(|sfx| fs::metadata(format!("{}{}", self.db_path().display(), sfx)).ok()).map(|m| m.len()).sum();
        let blob_bytes = fs::read_dir(self.blob_dir()).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
        Ok(Stats {
            total,
            today,
            pinned,
            db_bytes,
            blob_bytes,
            db_path: self.db_path().display().to_string(),
            blob_dir: self.blob_dir().display().to_string(),
        })
    }

    /// 某一天每小時的複製次數（24 格），給主視窗的長條圖。
    pub fn hourly(&self, day: chrono::NaiveDate) -> Result<Vec<i64>> {
        let (s, e) = local_day_range(day);
        let mut out = vec![0i64; 24];
        let mut st = self.conn.prepare("SELECT at FROM copy_events WHERE at >= ?1 AND at < ?2")?;
        for at in st.query_map([s, e], |r| r.get::<_, i64>(0))? {
            let at = at?;
            if let Some(t) = chrono::DateTime::from_timestamp_millis(at) {
                let h = t.with_timezone(&chrono::Local).format("%H").to_string().parse::<usize>().unwrap_or(0);
                out[h.min(23)] += 1;
            }
        }
        Ok(out)
    }

    /// 某一天複製過的紀錄數。
    pub fn day_count(&self, day: chrono::NaiveDate) -> Result<i64> {
        let (s, e) = local_day_range(day);
        Ok(self.conn.query_row("SELECT COUNT(DISTINCT clip_id) FROM copy_events WHERE at >= ?1 AND at < ?2", [s, e], |r| r.get(0))?)
    }

    // ---------- 日報索引 ----------

    pub fn summary(&self, date: &str) -> Result<Option<SummaryRow>> {
        Ok(self
            .conn
            .query_row("SELECT date, model, path, created_at, clip_count, status, message FROM summaries WHERE date = ?1", [date], |r| {
                Ok(SummaryRow { date: r.get(0)?, model: r.get(1)?, path: r.get(2)?, created_at: r.get(3)?, clip_count: r.get(4)?, status: r.get(5)?, message: r.get(6)? })
            })
            .optional()?)
    }

    pub fn put_summary(&self, row: &SummaryRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO summaries(date, model, path, created_at, clip_count, status, message) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(date) DO UPDATE SET model = excluded.model, path = excluded.path, created_at = excluded.created_at,
               clip_count = excluded.clip_count, status = excluded.status, message = excluded.message",
            params![row.date, row.model, row.path, row.created_at, row.clip_count, row.status, row.message],
        )?;
        Ok(())
    }
}

pub fn local_day_range(day: chrono::NaiveDate) -> (i64, i64) {
    use chrono::TimeZone;
    let s = chrono::Local.from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap();
    let e = chrono::Local.from_local_datetime(&(day + chrono::Duration::days(1)).and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap();
    (s.timestamp_millis(), e.timestamp_millis())
}

/// 預設資料夾：環境變數 PASTES_HOME，否則 ~/.pastes。
pub fn default_root() -> PathBuf {
    if let Ok(p) = std::env::var("PASTES_HOME") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".pastes")
}
