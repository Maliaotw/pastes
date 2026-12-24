//! 日報檔的區塊：模型總結、我的筆記、重點片段（第四期）。
//!
//! 日報是一個 Markdown 檔，用看不見的 HTML 註解標出哪一塊是誰寫的：
//!
//! ```text
//! # 2026-12-24 剪貼簿日報
//! > 檔頭
//! <!-- pastes:model hash=… -->  模型寫的（hash 是寫出時的雜湊，對不上就是有人改過）
//! ## 我的筆記 + <!-- pastes:notes -->  使用者寫的，重新產生時永遠不動
//! ## 重點片段（我加了備註的） + <!-- pastes:marked -->  依紀錄備註自動列出
//! ```
//!
//! 標記外面使用者自己加的內容（例如在 Obsidian 加的段落）原樣保留在最後。
//! 每晚腳本 scripts/pastes_daily.py 有同一套規則，兩邊都跑 rules/daynote_cases.json。

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

pub const NOTES_HEADING: &str = "## 我的筆記";
pub const MARKED_HEADING: &str = "## 重點片段（我加了備註的）";

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DayNote {
    /// 第一個區塊前面的內容（標題與檔頭說明）
    pub header: String,
    /// 模型總結；None 表示還沒產生
    pub model: Option<String>,
    /// 模型寫出時記下的雜湊；舊格式沒有
    pub model_hash: Option<String>,
    pub notes: String,
    pub marked: String,
    /// 標記外面使用者自己加的內容
    pub extra: String,
    /// 舊格式（沒有標記）的日報
    pub legacy: bool,
}

/// FNV-1a 64 位元，十六進位。只用來判斷內容有沒有變，不是安全用途。
pub fn fnv_hex(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.trim().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn block_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<!-- pastes:(model|notes|marked)(?: hash=([0-9a-f]+))? -->\n?(.*?)\n?<!-- /pastes:(?:model|notes|marked) -->").unwrap())
}

impl DayNote {
    pub fn parse(text: &str) -> DayNote {
        let text = text.replace("\r\n", "\n");
        let re = block_re();
        let mut d = DayNote::default();
        let mut first_start: Option<usize> = None;
        let mut rest = String::new();
        let mut last = 0;
        for c in re.captures_iter(&text) {
            let m = c.get(0).unwrap();
            first_start.get_or_insert(m.start());
            if m.start() > last {
                rest.push_str(&text[last..m.start()]);
            }
            rest.push('\n');
            last = m.end();
            let body = c.get(3).map_or("", |b| b.as_str()).trim_matches('\n').to_string();
            match &c[1] {
                "model" => {
                    d.model = Some(body);
                    d.model_hash = c.get(2).map(|h| h.as_str().to_string());
                }
                "notes" => d.notes = body,
                _ => d.marked = body,
            }
        }
        match first_start {
            None => {
                // 舊格式：開頭的標題與 > 說明是檔頭，從第一個 ## 起都是模型寫的
                d.legacy = true;
                let lines: Vec<&str> = text.lines().collect();
                let cut = lines.iter().position(|l| l.starts_with("## ")).unwrap_or(lines.len());
                d.header = lines[..cut].join("\n").trim().to_string();
                let body = lines[cut..].join("\n").trim().to_string();
                d.model = (!body.is_empty()).then_some(body);
                return d;
            }
            Some(start) => {
                rest.push_str(&text[last..]);
                d.header = text[..start].trim().to_string();
                // rest 的開頭是檔頭，前面已經取走
                let rest = rest.get(start..).unwrap_or("");
                d.extra = rest
                    .lines()
                    .filter(|l| l.trim() != NOTES_HEADING && l.trim() != MARKED_HEADING)
                    .collect::<Vec<_>>()
                    .join("\n")
                    .trim()
                    .to_string();
            }
        }
        d
    }

    /// 模型區被改過（檔案裡記的雜湊和內容對不上）。舊格式、還沒產生都算沒改過。
    pub fn model_edited(&self) -> bool {
        match (&self.model, &self.model_hash) {
            (Some(m), Some(h)) => fnv_hex(m) != *h,
            _ => false,
        }
    }

    /// 寫回檔案的內容（帶標記）。空的筆記與重點片段不寫出區塊。
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(self.header.trim());
        out.push_str("\n\n");
        if let Some(m) = &self.model {
            let hash = self.model_hash.clone().unwrap_or_else(|| fnv_hex(m));
            out.push_str(&format!("<!-- pastes:model hash={hash} -->\n{}\n<!-- /pastes:model -->\n\n", m.trim()));
        }
        if !self.notes.trim().is_empty() {
            out.push_str(&format!("{NOTES_HEADING}\n<!-- pastes:notes -->\n{}\n<!-- /pastes:notes -->\n\n", self.notes.trim()));
        }
        if !self.marked.trim().is_empty() {
            out.push_str(&format!("{MARKED_HEADING}\n<!-- pastes:marked -->\n{}\n<!-- /pastes:marked -->\n\n", self.marked.trim()));
        }
        if !self.extra.trim().is_empty() {
            out.push_str(self.extra.trim());
            out.push('\n');
        }
        out.trim_end().to_string() + "\n"
    }

    /// 給人看的 Markdown（複製用）：沒有標記。
    pub fn plain(&self) -> String {
        let mut parts = vec![self.header.trim().to_string()];
        if let Some(m) = &self.model {
            parts.push(m.trim().to_string());
        }
        if !self.notes.trim().is_empty() {
            parts.push(format!("{NOTES_HEADING}\n\n{}", self.notes.trim()));
        }
        if !self.marked.trim().is_empty() {
            parts.push(format!("{MARKED_HEADING}\n\n{}", self.marked.trim()));
        }
        if !self.extra.trim().is_empty() {
            parts.push(self.extra.trim().to_string());
        }
        parts.retain(|p| !p.is_empty());
        parts.join("\n\n") + "\n"
    }

    /// 使用者改了模型區：記下新內容，雜湊不變（之後就判斷成改過）。
    pub fn set_model_by_user(&mut self, text: &str) {
        let h = self.model_hash.clone().or_else(|| self.model.as_deref().map(fnv_hex));
        self.model = Some(text.trim().to_string());
        self.model_hash = h;
        self.legacy = false;
    }

    /// 模型寫了新的總結：換掉模型區並記下新的雜湊。
    pub fn set_model_generated(&mut self, text: &str) {
        self.model = Some(text.trim().to_string());
        self.model_hash = Some(fnv_hex(text));
        self.legacy = false;
    }
}

/// 給畫面用的日報各區塊。
#[derive(Debug, Clone, Serialize)]
pub struct DayNoteView {
    pub header: String,
    pub model: Option<String>,
    pub model_edited: bool,
    pub notes: String,
    pub marked: String,
    pub extra: String,
    pub legacy: bool,
    /// 複製用的 Markdown（沒有標記）
    pub plain: String,
}

impl From<&DayNote> for DayNoteView {
    fn from(d: &DayNote) -> Self {
        DayNoteView {
            header: d.header.clone(),
            model: d.model.clone(),
            model_edited: d.model_edited(),
            notes: d.notes.clone(),
            marked: d.marked.clone(),
            extra: d.extra.clone(),
            legacy: d.legacy,
            plain: d.plain(),
        }
    }
}

/// 讀日報檔；沒有檔案回傳 None。
pub fn read_file(path: &std::path::Path) -> Option<DayNote> {
    std::fs::read_to_string(path).ok().map(|t| DayNote::parse(&t))
}

/// 讀出日報檔（沒有就用空白檔頭），讓 f 改，內容有變才寫回。先寫暫存檔再換名字，
/// 寫到一半當掉也不會留下半個檔案。
pub fn update_file(path: &std::path::Path, date: &str, f: impl FnOnce(&mut DayNote)) -> std::io::Result<DayNote> {
    let old = std::fs::read_to_string(path).ok();
    let mut d = old.as_deref().map(DayNote::parse).unwrap_or_else(|| DayNote { header: skeleton_header(date), ..Default::default() });
    f(&mut d);
    let text = d.render();
    if old.as_deref() != Some(text.as_str()) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("md.tmp");
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, path)?;
    }
    Ok(d)
}

/// 某一天日報「重點片段」該有的內容（每筆一行）。
pub fn marked_for(store: &crate::Store, day: chrono::NaiveDate) -> anyhow::Result<String> {
    Ok(store
        .noted_on(day)?
        .iter()
        .map(|c| marked_line(c.id, c.kind.as_str(), &c.title, c.shot, c.note.as_deref().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// 依資料庫重列這天日報的重點片段。沒有日報檔、也沒有重點片段時不建立檔案。
pub fn refresh_marked(store: &crate::Store, path: &std::path::Path, day: chrono::NaiveDate) -> anyhow::Result<()> {
    let marked = marked_for(store, day)?;
    if marked.is_empty() && !path.exists() {
        return Ok(());
    }
    update_file(path, &day.format("%Y-%m-%d").to_string(), |d| d.marked = marked)?;
    Ok(())
}

/// 還沒有日報檔時的檔頭。
pub fn skeleton_header(date: &str) -> String {
    format!("# {date} 剪貼簿日報\n\n> 還沒產生總結。")
}

/// 重點片段的一行：內容摘要 — 備註 [#編號]。
pub fn marked_line(id: i64, kind: &str, title: &str, shot: bool, note: &str) -> String {
    let what = match kind {
        "image" => if shot { "［截圖］".to_string() } else { "［圖片］".to_string() },
        _ => {
            let t: String = title.lines().next().unwrap_or("").chars().take(80).collect();
            format!("`{}`", t.replace('`', "'"))
        }
    };
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("- {what} — {note} [#{id}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        input: String,
        model: Option<String>,
        notes: String,
        marked: String,
        extra: String,
        legacy: bool,
        edited: bool,
        #[serde(default)]
        hash_of: Option<String>,
        #[serde(default)]
        hash: Option<String>,
    }

    #[test]
    fn shared_cases() {
        let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../rules/daynote_cases.json")).unwrap();
        let cases: Vec<Case> = serde_json::from_str(&raw).unwrap();
        assert!(cases.len() >= 5);
        for c in cases {
            if let (Some(t), Some(h)) = (&c.hash_of, &c.hash) {
                assert_eq!(&fnv_hex(t), h, "{}：雜湊", c.name);
                continue;
            }
            let d = DayNote::parse(&c.input);
            assert_eq!(d.model, c.model, "{}：模型區", c.name);
            assert_eq!(d.notes, c.notes, "{}：我的筆記", c.name);
            assert_eq!(d.marked, c.marked, "{}：重點片段", c.name);
            assert_eq!(d.extra, c.extra, "{}：標記外的內容", c.name);
            assert_eq!(d.legacy, c.legacy, "{}：舊格式", c.name);
            assert_eq!(d.model_edited(), c.edited, "{}：模型區改過", c.name);
            // 寫回再讀一次，內容不變
            let again = DayNote::parse(&d.render());
            assert_eq!((again.model, again.notes, again.marked, again.extra), (d.model.clone(), d.notes.clone(), d.marked.clone(), d.extra.clone()), "{}：寫回再讀", c.name);
        }
    }

    #[test]
    fn regenerate_keeps_notes() {
        let mut d = DayNote::parse("# 2026-12-24 剪貼簿日報\n\n> 還沒產生總結。");
        d.notes = "結論：權限問題".into();
        d.set_model_generated("## 今天做了什麼\n1. 部署 [#1]");
        let text = d.render();
        let mut d2 = DayNote::parse(&text);
        assert!(!d2.model_edited());
        d2.set_model_by_user("## 今天做了什麼\n1. 部署 RMS（我改的） [#1]");
        let d3 = DayNote::parse(&d2.render());
        assert!(d3.model_edited(), "使用者改過模型區");
        assert_eq!(d3.notes, "結論：權限問題");
        assert!(!d3.plain().contains("<!--"), "複製用的內容沒有標記");
    }

    #[test]
    fn update_file_creates_and_keeps_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/2026-12-24.md");
        let d = update_file(&p, "2026-12-24", |d| d.notes = "先寫筆記".into()).unwrap();
        assert!(d.model.is_none());
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# 2026-12-24 剪貼簿日報"));
        assert!(text.contains("<!-- pastes:notes -->\n先寫筆記\n"));
        // 再改重點片段，筆記還在；暫存檔不留下
        update_file(&p, "2026-12-24", |d| d.marked = "- `x` — y [#1]".into()).unwrap();
        let d = read_file(&p).unwrap();
        assert_eq!((d.notes.as_str(), d.marked.as_str()), ("先寫筆記", "- `x` — y [#1]"));
        assert!(!dir.path().join("sub/2026-12-24.md.tmp").exists());
    }

    #[test]
    fn marked_lines() {
        assert_eq!(marked_line(3, "code", "kubectl get pods\nmore", false, "看  狀態\n用"), "- `kubectl get pods` — 看 狀態 用 [#3]");
        assert_eq!(marked_line(4, "image", "", true, "成功畫面"), "- ［截圖］ — 成功畫面 [#4]");
    }
}
