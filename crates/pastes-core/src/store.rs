//! SQLite 儲存：clips、blobs、copy_events、clips_fts（FTS5 trigram）、summaries、settings。
//!
//! 圖片與富文字原檔存在 `<root>/blobs/`，資料庫只記路徑。相同內容（kind + hash）只存一份，
//! 再複製一次只更新 last_seen、copy_count，並多記一筆 copy_events，讓日報知道當天複製過。
//!
//! 第二期（資料庫版本 2）在 clips 加了 shot（截圖）、ocr、ocr_masked、ocr_status（圖片文字辨識）、
//! pin_group（釘選分組）。舊資料庫打開時自動加欄位，不會動到既有資料。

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

pub const SCHEMA_VERSION: i64 = 3;
pub const TITLE_CHARS: usize = 60;
pub const BODY_CHARS: usize = 20_000;
pub const THUMB_PX: u32 = 256;
/// 從歷史貼回時記在 copy_events 的來源名稱。
pub const PASTE_SOURCE: &str = "pastes 貼上";

/// clips 表（版本 2）。id 用 AUTOINCREMENT：刪掉的 id 不會再給新的紀錄，
/// 背景文字辨識、開著的釘圖、時間軸的連結才不會指到別的內容。
const CLIPS_COLUMNS: &str = r#"
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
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
    shot          INTEGER NOT NULL DEFAULT 0,
    ocr           TEXT,
    ocr_masked    TEXT,
    ocr_status    TEXT,
    pin_group     INTEGER,
    -- 第四期：使用者寫在這一筆上的備註、最後一次改備註的時間
    note          TEXT,
    note_at       INTEGER,
    -- 格式相容：剪貼簿原樣沒存的原因（例如超過每筆上限）
    raw_note      TEXT,
    UNIQUE(kind, hash)
"#;

const CLIPS_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS clips_last_seen ON clips(last_seen DESC);
CREATE INDEX IF NOT EXISTS clips_unpinned_recent ON clips(pinned, last_seen DESC);
CREATE INDEX IF NOT EXISTS clips_pinned ON clips(pinned, pin_sort);
CREATE INDEX IF NOT EXISTS clips_ocr_todo ON clips(kind, ocr_status);
CREATE INDEX IF NOT EXISTS clips_pin_group ON clips(pin_group);
CREATE INDEX IF NOT EXISTS clips_noted ON clips(note_at) WHERE note IS NOT NULL;
";

const SCHEMA: &str = r#"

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

/// 版本 1 的 clips 沒有的欄位，重建前先補上，才能整表複製過去。
const V2_COLUMNS: &[(&str, &str)] = &[
    ("shot", "INTEGER NOT NULL DEFAULT 0"),
    ("ocr", "TEXT"),
    ("ocr_masked", "TEXT"),
    ("ocr_status", "TEXT"),
    ("pin_group", "INTEGER"),
];

/// 版本 3（第四期）加的欄位。
const V3_COLUMNS: &[(&str, &str)] = &[("note", "TEXT"), ("note_at", "INTEGER"), ("raw_note", "TEXT")];

/// blobs 裡剪貼簿原樣的格式名：`raw:<第幾個項目>:<格式>`。用前綴和其他附件分開，
/// 既有用格式名查附件的地方（public.png、thumb、public.html…）都不會讀到它們。
const RAW_PREFIX: &str = "raw:";

fn raw_format(item: usize, ty: &str) -> String {
    format!("{RAW_PREFIX}{item}:{ty}")
}

fn parse_raw_format(f: &str) -> Option<(usize, &str)> {
    let rest = f.strip_prefix(RAW_PREFIX)?;
    let (i, ty) = rest.split_once(':')?;
    Some((i.parse().ok()?, ty))
}

/// 建立或升級 clips 表。在 open 的寫入交易裡執行，兩個程序同時打開也只會升級一次。
fn migrate(conn: &Connection) -> Result<()> {
    let existing: Option<String> =
        conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'clips'", [], |r| r.get(0)).optional()?;
    match existing {
        None => conn.execute_batch(&format!("CREATE TABLE clips ({CLIPS_COLUMNS});"))?,
        Some(sql) if !sql.contains("AUTOINCREMENT") => {
            // 第一期的表：id 沒有 AUTOINCREMENT，刪掉最新一筆後 id 會被下一筆重複使用。
            // SQLite 不能直接改，照官方的做法建新表、整表複製、換名字（呼叫前已關掉外鍵檢查，
            // 否則刪舊表會連帶刪掉 blobs 與 copy_events）。
            let mut st = conn.prepare("PRAGMA table_info(clips)")?;
            let have: Vec<String> = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
            drop(st);
            for (name, def) in V2_COLUMNS {
                if !have.iter().any(|h| h == name) {
                    conn.execute_batch(&format!("ALTER TABLE clips ADD COLUMN {name} {def}"))?;
                }
            }
            let cols = "id, kind, text, masked, redact_label, hash, source_app, source_bundle, first_seen, last_seen, copy_count, \
                        pinned, pin_sort, redacted, bytes, keep, shot, ocr, ocr_masked, ocr_status, pin_group";
            conn.execute_batch(&format!(
                "CREATE TABLE clips_v2 ({CLIPS_COLUMNS});
                 INSERT INTO clips_v2 ({cols}) SELECT {cols} FROM clips;
                 DROP TABLE clips;
                 ALTER TABLE clips_v2 RENAME TO clips;"
            ))?;
            // 舊表已經重用過、或刪掉後還被別處記著的 id（全文索引、複製紀錄、圖片），新紀錄都不要再拿到
            let mut top: i64 = conn.query_row("SELECT COALESCE(MAX(id), 0) FROM clips", [], |r| r.get(0))?;
            for (table, col) in [("clips_fts", "rowid"), ("copy_events", "clip_id"), ("blobs", "clip_id")] {
                let exists: bool = conn.query_row(
                    "SELECT COUNT(*) > 0 FROM sqlite_master WHERE name = ?1", [table], |r| r.get(0))?;
                if exists {
                    top = top.max(conn.query_row(&format!("SELECT COALESCE(MAX({col}), 0) FROM {table}"), [], |r| r.get(0))?);
                }
            }
            conn.execute("DELETE FROM sqlite_sequence WHERE name = 'clips'", [])?;
            conn.execute("INSERT INTO sqlite_sequence(name, seq) VALUES('clips', ?1)", [top])?;
        }
        Some(_) => {}
    }
    // 版本 3：只加欄位，不用重建表
    let have: Vec<String> = {
        let mut st = conn.prepare("PRAGMA table_info(clips)")?;
        let v = st.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    for (name, def) in V3_COLUMNS {
        if !have.iter().any(|h| h == name) {
            conn.execute_batch(&format!("ALTER TABLE clips ADD COLUMN {name} {def}"))?;
        }
    }
    conn.execute_batch(CLIPS_INDEXES)?;
    Ok(())
}

/// blobs 表的一列：格式、路徑、寬、高、位元組數。
type BlobRow = (String, PathBuf, Option<u32>, Option<u32>, i64);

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
    /// 面板上的「截圖」篩選（kind 也要是 Image）。
    pub shot: bool,
    pub limit: usize,
    pub offset: usize,
}

/// 釘選分組。
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PinGroup {
    pub id: i64,
    pub name: String,
    pub sort: f64,
    pub count: i64,
}

/// 等待文字辨識的一張圖片。
#[derive(Debug, Clone)]
pub struct OcrJob {
    pub id: i64,
    pub path: PathBuf,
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

/// 只在 SQLite 回「忙碌／鎖住」時重試，最多約 10 秒；其他錯誤直接回傳。
fn retry_busy<T>(mut f: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match f() {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

impl Store {
    /// 打開（或建立）`<root>/pastes.sqlite`。
    pub fn open(root: impl AsRef<Path>) -> Result<Store> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(root.join("blobs")).with_context(|| format!("無法建立資料夾 {}", root.display()))?;
        let conn = Connection::open(root.join("pastes.sqlite"))?;
        // 先設等待時間：App 與 pastes-cli 同時打開時，後到的等前一個做完，不要直接失敗
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        // 切換到 WAL 要拿排他鎖，SQLite 遇到別人正在切換時不會走等待時間、直接回「locked」，
        // 所以這一步自己重試
        retry_busy(|| conn.pragma_update(None, "journal_mode", "WAL"))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // 升級要重建 clips 表，外鍵檢查必須在交易外關掉
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        conn.execute_batch("BEGIN IMMEDIATE")?;
        let setup = (|| -> Result<()> {
            let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
            if version > SCHEMA_VERSION {
                bail!("資料庫版本 {version} 比這個 App 新（{SCHEMA_VERSION}），請更新 App");
            }
            migrate(&conn)?;
            conn.execute_batch(SCHEMA)?;
            // 指向不存在紀錄的事件與圖片列：App 自己刪除時外鍵會連帶刪掉，只有直接改資料庫才會留下。
            // 它們沒有意義，清掉再做外鍵檢查；不清的話一列就讓整個資料庫打不開。
            conn.execute_batch(
                "DELETE FROM copy_events WHERE clip_id NOT IN (SELECT id FROM clips);
                 DELETE FROM blobs WHERE clip_id NOT IN (SELECT id FROM clips);",
            )?;
            let broken: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
            if broken > 0 {
                bail!("資料庫升級後有 {broken} 筆關聯對不上，已取消升級");
            }
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            Ok(())
        })();
        match setup {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        conn.pragma_update(None, "foreign_keys", "ON")?;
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

    /// settings 表裡 app 以外的值（例如開著的釘圖 open_pins），JSON 字串。
    pub fn value(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_value(&self, key: &str, value: &str) -> Result<()> {
        anyhow::ensure!(key != "app", "app 是使用者設定，請用 save_settings");
        self.conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    // ---------- 備註（第四期） ----------

    /// 寫或改這一筆的備註；空白＝刪掉備註。回傳 None 表示沒有這筆，否則是改之前的 note_at
    /// （那天日報的重點片段要跟著重列）。
    pub fn set_note(&self, id: i64, note: &str, at: i64) -> Result<Option<Option<i64>>> {
        let Some(old) = self.conn.query_row("SELECT note_at FROM clips WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0)).optional()? else {
            return Ok(None);
        };
        let note = note.trim();
        if note.is_empty() {
            self.conn.execute("UPDATE clips SET note = NULL, note_at = NULL WHERE id = ?1", [id])?;
        } else {
            self.conn.execute("UPDATE clips SET note = ?2, note_at = ?3 WHERE id = ?1", params![id, note, at])?;
        }
        Ok(Some(old))
    }

    /// 這一筆最後一次寫備註的時間；沒有這筆或沒有備註是 None。
    pub fn note_at(&self, id: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row("SELECT note_at FROM clips WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten())
    }

    /// 某一天的重點片段：那天寫（或最後一次改）的備註，依時間排序。
    /// 只看寫備註的日子、不看複製的日子：常用的釘選寫了說明，不該天天出現在重點片段。
    pub fn noted_on(&self, day: chrono::NaiveDate) -> Result<Vec<ClipView>> {
        let (s, e) = local_day_range(day);
        let sql = format!(
            "SELECT {} FROM {} WHERE c.note IS NOT NULL AND c.note_at >= ?1 AND c.note_at < ?2 ORDER BY c.note_at, c.id",
            Self::COLS,
            Self::FROM
        );
        let slots = self.pin_slots()?;
        let mut st = self.conn.prepare(&sql)?;
        let mut v = st.query_map([s, e], |r| self.view_from_row(r, &slots))?.collect::<rusqlite::Result<Vec<_>>>()?;
        drop(st);
        self.attach_blobs(&mut v)?;
        Ok(v)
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
        // 存原樣的文字；判斷「是不是同一筆」時才忽略結尾換行（`ls` 和 `ls\n` 算同一筆）
        let exact = cap.text.as_deref().filter(|t| !t.trim().is_empty());
        let text = exact.map(|t| t.trim_end_matches(['\r', '\n']));
        let (kind, hash, bytes) = if !cap.files.is_empty() {
            let joined = cap.files.join("\n");
            (Kind::File, sha256_hex(&[b"file", joined.as_bytes()]), joined.len())
        } else if let (Some(img), true) = (&cap.image, cap.prefers_image()) {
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
            if kind == Kind::Image && crate::shot::is_screenshot(cap) {
                tx.execute("UPDATE clips SET shot = 1 WHERE id = ?1", [id])?;
            }
            tx.commit()?;
            // 格式換成最近這一次的（同一段文字，這次可能是從別的 App 複製、帶不同格式）
            if !skip_same_event {
                self.replace_raw(id, &hash[..20], cap, max_image_bytes)?;
            }
            return Ok(RecordResult { id, is_new: false, kind, note: None });
        }

        // 新的一筆：先處理圖片（可能失敗），再寫資料庫
        let mut note = None;
        let mut blob_rows: Vec<BlobRow> = Vec::new();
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
            _ => exact.map(str::to_string),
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
            Kind::Image => String::new(), // 文字辨識完成後由 set_ocr 補上
            _ => masked.clone().or_else(|| stored_text.clone()).unwrap_or_default(),
        };
        let shot = kind == Kind::Image && crate::shot::is_screenshot(cap);

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO clips(kind, text, masked, redact_label, hash, source_app, source_bundle, first_seen, last_seen, redacted, bytes, keep, shot)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11, ?12)",
            params![kind.as_str(), stored_text, masked, redact_label, hash, app_name, cap.source.bundle_id, at, redacted, bytes as i64, skip_same_event, shot],
        )?;
        let id = tx.last_insert_rowid();
        for (format, path, w, h, b) in &blob_rows {
            tx.execute(
                "INSERT INTO blobs(clip_id, format, path, width, height, bytes) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, format, path.to_string_lossy(), w, h, b],
            )?;
        }
        // 全文索引和 clips 不是同一張表：新 id 若還留著舊的索引列（舊版刪除沒清乾淨），先清掉，
        // 否則這一筆和之後每一筆都會記錄失敗
        tx.execute("DELETE FROM clips_fts WHERE rowid = ?1", [id])?;
        tx.execute("INSERT INTO clips_fts(rowid, body, app) VALUES(?1, ?2, ?3)", params![id, search_body, app_name.unwrap_or_default()])?;
        tx.execute("INSERT INTO copy_events(clip_id, at, source_app) VALUES(?1, ?2, ?3)", params![id, at, cap.source.name.clone().or(cap.source.bundle_id.clone())])?;
        tx.commit()?;
        self.replace_raw(id, short, cap, max_image_bytes)?;
        Ok(RecordResult { id, is_new: true, kind, note })
    }

    /// 存（或換掉）這一筆的剪貼簿原樣。總大小超過每筆上限時不存，記下原因；貼上時改用基本格式。
    fn replace_raw(&mut self, id: i64, short: &str, cap: &Capture, max_bytes: usize) -> Result<()> {
        let total: usize = cap.raw.iter().flatten().map(|(_, d)| d.len()).sum();
        let old: Vec<(i64, String)> = {
            let mut st = self.conn.prepare("SELECT id, path FROM blobs WHERE clip_id = ?1 AND format LIKE 'raw:%'")?;
            let v = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            v
        };
        if cap.raw.is_empty() && old.is_empty() {
            return Ok(());
        }
        let mut rows: Vec<(String, PathBuf, i64)> = Vec::new();
        let mut note = None;
        if total > max_bytes {
            note = Some(format!(
                "剪貼簿格式共 {:.1} MB，超過每筆上限 {:.0} MB，只留基本格式（文字、HTML、RTF、圖片）",
                total as f64 / 1_048_576.0,
                max_bytes as f64 / 1_048_576.0
            ));
        } else {
            // 檔名帶時間與序號：同一筆再複製時換新檔，舊檔在資料庫更新後才刪
            // （只用毫秒的話，同一毫秒內寫兩次會同名，刪舊檔時把新檔也刪掉）
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let gen = format!("{}-{}", now_ms(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            for (i, item) in cap.raw.iter().enumerate() {
                for (j, (ty, data)) in item.iter().enumerate() {
                    let p = self.blob_dir().join(format!("{short}_{gen}_r{i}_{j}.bin"));
                    fs::write(&p, data)?;
                    rows.push((raw_format(i, ty), p, data.len() as i64));
                }
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM blobs WHERE clip_id = ?1 AND format LIKE 'raw:%'", [id])?;
        for (f, p, b) in &rows {
            tx.execute("INSERT INTO blobs(clip_id, format, path, bytes) VALUES(?1, ?2, ?3, ?4)", params![id, f, p.to_string_lossy(), b])?;
        }
        tx.execute("UPDATE clips SET raw_note = ?2 WHERE id = ?1", params![id, note])?;
        tx.commit()?;
        let blob_dir = self.blob_dir();
        for (_, p) in old {
            let p = PathBuf::from(p);
            if p.starts_with(&blob_dir) && !rows.iter().any(|(_, n, _)| *n == p) {
                let _ = fs::remove_file(p);
            }
        }
        Ok(())
    }

    fn store_image(&self, short: &str, img: &crate::model::ImageData, max_bytes: usize) -> Result<(Vec<BlobRow>, Option<String>)> {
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
            // 新釘選的放在「未分組」的最後
            self.conn.execute(
                "UPDATE clips SET pinned = 1, pin_group = NULL,
                        pin_sort = COALESCE((SELECT MAX(pin_sort) FROM clips WHERE pinned = 1 AND pin_group IS NULL), 0) + 1
                 WHERE id = ?1 AND pinned = 0",
                [id],
            )?
        } else {
            self.conn.execute("UPDATE clips SET pinned = 0, pin_sort = NULL, pin_group = NULL WHERE id = ?1", [id])?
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

    /// 刪除超過保留天數的紀錄；釘選的、匯入的舊資料、寫了備註的都不刪。回傳刪除筆數。
    pub fn purge(&mut self, retention_days: u32, now: i64) -> Result<usize> {
        if retention_days == 0 {
            return Ok(0);
        }
        let cutoff = now - retention_days as i64 * 86_400_000;
        let n = self.delete_where("c.pinned = 0 AND c.keep = 0 AND c.note IS NULL AND c.last_seen < ?1", &[&cutoff])?;
        // 釘選的和匯入的不受保留天數限制，它們的複製紀錄也留著，時間軸才找得到它們
        self.conn.execute("DELETE FROM copy_events WHERE at < ?1 AND clip_id IN (SELECT id FROM clips WHERE keep = 0 AND pinned = 0 AND note IS NULL)", [cutoff])?;
        Ok(n)
    }

    // ---------- 讀取 ----------

    pub(crate) const COLS: &'static str = "c.id, c.kind, c.text, c.masked, c.redact_label, c.source_app, c.source_bundle, c.first_seen, c.last_seen, c.copy_count, c.pinned, c.redacted, \
                                c.shot, c.ocr, c.ocr_masked, c.ocr_status, c.pin_group, g.name, c.note, c.note_at, c.raw_note";
    /// 所有讀取都從這裡選：LEFT JOIN 分組才拿得到分組名稱與排序。
    pub(crate) const FROM: &'static str = "clips c LEFT JOIN pin_groups g ON g.id = c.pin_group";
    /// 釘選的排序：未分組在最前面，再來依分組排序，同一組內依 pin_sort。⌘1–⌘9 也照這個順序。
    const PIN_ORDER: &'static str = "CASE WHEN c.pin_group IS NULL THEN 0 ELSE 1 END, g.sort, g.id, c.pin_sort, c.id";

    pub(crate) fn pin_slots(&self) -> Result<Vec<i64>> {
        let sql = format!("SELECT c.id FROM {} WHERE c.pinned = 1 ORDER BY {} LIMIT 9", Self::FROM, Self::PIN_ORDER);
        let mut st = self.conn.prepare_cached(&sql)?;
        let ids = st.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        Ok(ids)
    }

    pub(crate) fn view_from_row(&self, r: &Row, slots: &[i64]) -> rusqlite::Result<ClipView> {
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
        let ocr_raw: Option<String> = r.get(13)?;
        let ocr_masked: Option<String> = r.get(14)?;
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
            shot: r.get(12)?,
            ocr_redacted: ocr_masked.is_some(),
            ocr: ocr_masked.or(ocr_raw).filter(|t| !t.trim().is_empty()),
            ocr_status: r.get(15)?,
            pin_group: if pinned { r.get(16)? } else { None },
            pin_group_name: if pinned { r.get(17)? } else { None },
            note: r.get(18)?,
            note_at: r.get(19)?,
            item_count: 0,
            raw_note: r.get(20)?,
        })
    }

    pub(crate) fn attach_blobs(&self, views: &mut [ClipView]) -> Result<()> {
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
            if let Some((item, _)) = parse_raw_format(&format) {
                v.item_count = v.item_count.max(item as i64 + 1);
                continue;
            }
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
            .query_row(&format!("SELECT {} FROM {} WHERE c.id = ?1", Self::COLS, Self::FROM), [id], |r| self.view_from_row(r, &slots))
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
        let mut sql = format!("SELECT {} FROM {} WHERE 1 = 1", Self::COLS, Self::FROM);
        let mut args: Vec<Box<dyn ToSql>> = Vec::new();

        let long: Vec<&String> = q.terms.iter().filter(|t| t.chars().count() >= 3).collect();
        let short: Vec<&String> = q.terms.iter().filter(|t| t.chars().count() < 3).collect();
        // 每個字要出現在內容、來源 App，或使用者寫的備註裡
        for t in long {
            sql.push_str(" AND (c.id IN (SELECT rowid FROM clips_fts WHERE clips_fts MATCH ?) OR c.id IN (SELECT id FROM clips WHERE note IS NOT NULL AND note LIKE ? ESCAPE '\\'))");
            args.push(Box::new(fts_phrase(t)));
            args.push(Box::new(like_escape(t)));
        }
        for t in short {
            // trigram 索引至少要三個字，一兩個字（常見的中文詞）改用 LIKE 掃描
            sql.push_str(" AND (c.id IN (SELECT rowid FROM clips_fts WHERE body LIKE ? ESCAPE '\\' OR app LIKE ? ESCAPE '\\') OR c.id IN (SELECT id FROM clips WHERE note IS NOT NULL AND note LIKE ? ESCAPE '\\'))");
            args.push(Box::new(like_escape(t)));
            args.push(Box::new(like_escape(t)));
            args.push(Box::new(like_escape(t)));
        }
        // query 裡寫了 type: 就以 query 為準，否則用面板上的篩選
        let (kind, shot) = if q.kind.is_some() { (q.kind, q.shot) } else { (opts.kind, opts.shot) };
        if let Some(k) = kind {
            sql.push_str(" AND c.kind = ?");
            args.push(Box::new(k.as_str()));
        }
        if shot {
            sql.push_str(" AND c.shot = 1");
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
        let pinned_sql = format!("{sql} AND c.pinned = 1 ORDER BY {}", Self::PIN_ORDER);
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

    // ---------- 截圖標記 ----------

    /// 手動改「截圖」標記。只對圖片有效。
    pub fn set_shot(&self, id: i64, shot: bool) -> Result<()> {
        let n = self.conn.execute("UPDATE clips SET shot = ?2 WHERE id = ?1 AND kind = 'image'", params![id, shot])?;
        if n == 0 {
            bail!("第 {id} 筆不是圖片");
        }
        Ok(())
    }

    // ---------- 圖片文字辨識 ----------

    /// 還沒辨識的圖片，新的先做。沒有原圖（超過大小上限只留縮圖）的直接標成 skipped，縮圖太小辨識不準。
    pub fn ocr_pending(&self, limit: usize) -> Result<Vec<OcrJob>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, (SELECT b.path FROM blobs b WHERE b.clip_id = c.id AND b.format = 'public.png' LIMIT 1)
             FROM clips c WHERE c.kind = 'image' AND c.ocr_status IS NULL ORDER BY c.last_seen DESC LIMIT ?1",
        )?;
        let rows: Vec<(i64, Option<String>)> = st.query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        let mut jobs = Vec::new();
        for (id, path) in rows {
            match path.map(PathBuf::from).filter(|p| p.exists()) {
                Some(path) => jobs.push(OcrJob { id, path }),
                None => self.set_ocr(id, None, "skipped")?,
            }
        }
        Ok(jobs)
    }

    /// 還沒辨識的圖片數。
    pub fn ocr_backlog(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM clips WHERE kind = 'image' AND ocr_status IS NULL", [], |r| r.get(0))?)
    }

    /// 存辨識結果並更新搜尋索引。辨識出的文字一樣套用遮蔽規則：敏感字串不進索引、不送模型。
    pub fn set_ocr(&self, id: i64, text: Option<&str>, status: &str) -> Result<()> {
        let text = text.map(str::trim).filter(|t| !t.is_empty());
        let status = if status == "done" && text.is_none() { "empty" } else { status };
        let (masked, label) = match text {
            Some(t) => {
                let r = crate::redact::redact_wrapped(t);
                if r.hits > 0 {
                    (Some(r.text), r.first_label)
                } else {
                    (None, None)
                }
            }
            None => (None, None),
        };
        let _ = label;
        // 只寫回還在的那張圖片：辨識期間這筆可能被刪掉了（id 不會重複使用，見 migrate）
        let n = self.conn.execute(
            "UPDATE clips SET ocr = ?2, ocr_masked = ?3, ocr_status = ?4 WHERE id = ?1 AND kind = 'image'",
            params![id, text, masked, status],
        )?;
        if n == 1 {
            let body = masked.as_deref().or(text).unwrap_or("");
            self.conn.execute("UPDATE clips_fts SET body = ?2 WHERE rowid = ?1", params![id, body])?;
        }
        Ok(())
    }

    /// 清掉辨識結果，讓背景工作重新辨識（例如之前關閉過文字辨識）。回傳筆數。
    pub fn reset_ocr(&self, only_skipped: bool) -> Result<usize> {
        let ids: Vec<i64> = {
            let sql = if only_skipped {
                "SELECT id FROM clips WHERE kind = 'image' AND ocr_status IN ('skipped', 'failed')"
            } else {
                "SELECT id FROM clips WHERE kind = 'image' AND ocr_status IS NOT NULL"
            };
            let mut st = self.conn.prepare(sql)?;
            let v = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            v
        };
        for id in &ids {
            self.conn.execute("UPDATE clips SET ocr = NULL, ocr_masked = NULL, ocr_status = NULL WHERE id = ?1", [id])?;
            self.conn.execute("UPDATE clips_fts SET body = '' WHERE rowid = ?1", [id])?;
        }
        Ok(ids.len())
    }

    /// 圖中文字的原文（「複製圖中文字」與「顯示原文」用）。
    pub fn reveal_ocr(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT ocr FROM clips WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten())
    }

    // ---------- 釘選分組 ----------

    pub fn groups(&self) -> Result<Vec<PinGroup>> {
        let mut st = self.conn.prepare(
            "SELECT g.id, g.name, g.sort, (SELECT COUNT(*) FROM clips c WHERE c.pinned = 1 AND c.pin_group = g.id)
             FROM pin_groups g ORDER BY g.sort, g.id",
        )?;
        let v = st.query_map([], |r| Ok(PinGroup { id: r.get(0)?, name: r.get(1)?, sort: r.get(2)?, count: r.get(3)? }))?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    fn clean_group_name(&self, name: &str, except: Option<i64>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("分組名稱不能是空白");
        }
        if name.chars().count() > 40 {
            bail!("分組名稱最多 40 個字");
        }
        let dup: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pin_groups WHERE name = ?1 AND id != ?2)",
            params![name, except.unwrap_or(-1)],
            |r| r.get(0),
        )?;
        if dup {
            bail!("已經有叫「{name}」的分組");
        }
        Ok(name.to_string())
    }

    /// 新增分組，放在最後。回傳 id。
    pub fn create_group(&self, name: &str) -> Result<i64> {
        let name = self.clean_group_name(name, None)?;
        self.conn.execute("INSERT INTO pin_groups(name, sort) VALUES(?1, COALESCE((SELECT MAX(sort) FROM pin_groups), 0) + 1)", [name])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_group(&self, id: i64, name: &str) -> Result<()> {
        let name = self.clean_group_name(name, Some(id))?;
        if self.conn.execute("UPDATE pin_groups SET name = ?2 WHERE id = ?1", params![id, name])? == 0 {
            bail!("找不到這個分組");
        }
        Ok(())
    }

    /// 刪除分組：裡面的釘選不會取消，移到「未分組」的最後。
    pub fn delete_group(&mut self, id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let base: f64 = tx.query_row("SELECT COALESCE(MAX(pin_sort), 0) FROM clips WHERE pinned = 1 AND pin_group IS NULL", [], |r| r.get(0))?;
        tx.execute("UPDATE clips SET pin_group = NULL, pin_sort = ?2 + COALESCE(pin_sort, 0) + 1 WHERE pin_group = ?1", params![id, base])?;
        tx.execute("DELETE FROM pin_groups WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// 依 ids 的順序重排分組。
    pub fn reorder_groups(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute("UPDATE pin_groups SET sort = ?2 WHERE id = ?1", params![id, i as f64 + 1.0])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 把一個分組（None 是未分組）的釘選排成 ids 的順序。ids 裡別組的、或還沒釘選的項目會移進這一組，
    /// 拖曳到另一組就是用這個。
    pub fn reorder_pins(&mut self, group: Option<i64>, ids: &[i64]) -> Result<()> {
        if let Some(g) = group {
            let ok: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM pin_groups WHERE id = ?1)", [g], |r| r.get(0))?;
            if !ok {
                bail!("找不到這個分組");
            }
        }
        let tx = self.conn.transaction()?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute("UPDATE clips SET pinned = 1, pin_group = ?2, pin_sort = ?3 WHERE id = ?1", params![id, group, i as f64 + 1.0])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 全部釘選，依顯示順序（同 ⌘1–⌘9）。
    pub fn pinned_all(&self) -> Result<Vec<ClipView>> {
        let slots = self.pin_slots()?;
        let sql = format!("SELECT {} FROM {} WHERE c.pinned = 1 ORDER BY {}", Self::COLS, Self::FROM, Self::PIN_ORDER);
        let mut st = self.conn.prepare(&sql)?;
        let mut v = st.query_map([], |r| self.view_from_row(r, &slots))?.collect::<Result<Vec<_>, _>>()?;
        self.attach_blobs(&mut v)?;
        Ok(v)
    }

    /// 敏感內容的原文，使用者在預覽按「顯示」時才呼叫。
    pub fn reveal(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT text FROM clips WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten())
    }

    /// 寫回剪貼簿需要的完整資料。
    /// 整理用的內容：純文字與 HTML。圖片、檔案、遮蔽中的機密回傳 None（不提供整理）。
    pub fn tidy_source(&self, id: i64) -> Result<Option<(String, Option<String>)>> {
        let row: Option<(String, Option<String>, bool)> = self
            .conn
            .query_row("SELECT kind, text, redacted FROM clips WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let (kind, text, redacted) = row.context("找不到這筆紀錄")?;
        let kind = Kind::parse(&kind).unwrap_or(Kind::Text);
        let Some(text) = text.filter(|_| !redacted && !matches!(kind, Kind::Image | Kind::File)) else {
            return Ok(None);
        };
        let path: Option<String> =
            self.conn.query_row("SELECT path FROM blobs WHERE clip_id = ?1 AND format = 'public.html' ORDER BY id DESC LIMIT 1", [id], |r| r.get(0)).optional()?;
        let html = path.and_then(|p| fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        Ok(Some((text, html)))
    }

    pub fn payload(&self, id: i64) -> Result<ClipPayload> {
        let (kind, text): (String, Option<String>) =
            self.conn.query_row("SELECT kind, text FROM clips WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.context("找不到這筆紀錄")?;
        let kind = Kind::parse(&kind).unwrap_or(Kind::Text);
        let mut p = ClipPayload { kind: Some(kind), ..Default::default() };
        if kind == Kind::File {
            p.files = text.clone().unwrap_or_default().lines().map(str::to_string).collect();
        }
        p.text = text;
        let mut st = self.conn.prepare("SELECT format, path FROM blobs WHERE clip_id = ?1 ORDER BY id")?;
        let mut raw_ok = true;
        for row in st.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (format, path) = row?;
            let read = || fs::read(&path).ok();
            if let Some((item, ty)) = parse_raw_format(&format) {
                match read() {
                    Some(d) => {
                        while p.raw.len() <= item {
                            p.raw.push(Vec::new());
                        }
                        p.raw[item].push((ty.to_string(), d));
                    }
                    None => raw_ok = false,
                }
                continue;
            }
            match format.as_str() {
                "public.html" => p.html = read(),
                "public.rtf" => p.rtf = read(),
                "public.png" => p.png = read(),
                "thumb" if p.png.is_none() => p.png = read(),
                _ => {}
            }
        }
        // 原樣缺了任何一個檔案就整份不用，免得貼出半套格式
        if !raw_ok || p.raw.iter().any(|i| i.is_empty()) {
            p.raw.clear();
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
