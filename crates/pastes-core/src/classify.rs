//! 判斷一筆剪貼簿內容的類型：文字、程式碼、連結、顏色（圖片與檔案由擷取端直接決定）。

use crate::model::Kind;
use regex::Regex;
use std::sync::LazyLock;

static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:https?|ftp)://[^\s]+$|^mailto:[^\s@]+@[^\s]+$").unwrap());
static COLOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})|(?:rgb|rgba|hsl|hsla)\(\s*[\d.%\s,/]+\))$")
        .unwrap()
});
static CMD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:\$\s+|❯\s+|>\s+)?(?:sudo\s+)?(?:kubectl|k9s|helm|git|docker|docker-compose|podman|npm|npx|pnpm|yarn|bun|pip|pip3|uv|python|python3|cargo|rustup|go|make|cd|ls|ll|cat|less|tail|head|grep|rg|find|curl|wget|ssh|scp|rsync|brew|apt|apt-get|systemctl|journalctl|chmod|chown|mkdir|rm|cp|mv|tar|aws|gcloud|gh|terraform|ansible|psql|mysql|redis-cli|export|echo|source|ollama|launchctl|open|code|vim|nvim|node|deno|java|mvn|gradle|dotnet|ps|kill|top|htop|df|du|ping|nc|openssl|jq|sed|awk|xargs|tmux|poetry|pytest|django-admin)\b",
    )
    .unwrap()
});
static CODE_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        ^\s*(?:def|class|fn|pub\s+fn|impl|struct|enum|import|from\s+\S+\s+import|export|const|let|var|function|async\s+def|return|if\s*\(|for\s*\(|while\s*\(|\#include|package|using|interface|type\s+\w+\s*=)\b
        | ^\s*(?:SELECT|INSERT\s+INTO|UPDATE|DELETE\s+FROM|CREATE\s+(?:TABLE|INDEX|VIEW)|ALTER\s+TABLE|WITH)\b
        | [;{}]\s*$
        | =>|->|::|\)\s*\{|</?[a-zA-Z][\w-]*[^>]*>
        | ^\s*@\w+
        | ^\s*\#\s*!",
    )
    .unwrap()
});

/// 依文字內容判斷類型。
pub fn classify_text(text: &str) -> Kind {
    let t = text.trim();
    if t.is_empty() {
        return Kind::Text;
    }
    let single_line = !t.contains('\n');
    if single_line && COLOR_RE.is_match(t) {
        return Kind::Color;
    }
    if single_line && URL_RE.is_match(t) {
        return Kind::Link;
    }
    if looks_like_code(t) {
        return Kind::Code;
    }
    Kind::Text
}

fn looks_like_code(t: &str) -> bool {
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return false;
    }
    // 單行指令：kubectl ...、git ...、$ npm ...
    if lines.len() == 1 {
        let l = lines[0].trim();
        if CMD_RE.is_match(l) && !has_cjk_prose(l) {
            return true;
        }
        return CODE_LINE_RE.is_match(l) && !has_cjk_prose(l) && l.len() < 400 && code_punct_ratio(l) > 0.04;
    }
    let hits = lines.iter().filter(|l| CODE_LINE_RE.is_match(l) || CMD_RE.is_match(l.trim())).count();
    let indented = lines.iter().filter(|l| l.starts_with("    ") || l.starts_with('\t')).count();
    let score = hits * 2 + indented;
    // 多行：至少四分之一行像程式碼，或縮排很多
    score * 4 >= lines.len() * 2 && (hits >= 1 || indented * 2 >= lines.len())
}

/// 含大段中文敘述的不當作程式碼（例如「git 的用法說明」這種句子）。
fn has_cjk_prose(l: &str) -> bool {
    let cjk = l.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count();
    cjk >= 6
}

fn code_punct_ratio(l: &str) -> f32 {
    let n = l.chars().count().max(1) as f32;
    let p = l.chars().filter(|c| "{}()[];=<>:._/\\|&$#@*+-\"'`".contains(*c)).count() as f32;
    p / n
}

/// 列表顯示用的首行摘要：第一個非空白行，最多 `max` 個字。
pub fn title_of(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut out: String = line.chars().take(max).collect();
    if line.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_colors() {
        assert_eq!(classify_text("https://htmx.org/attributes/hx-swap/"), Kind::Link);
        assert_eq!(classify_text("  https://example.com/a?b=1  "), Kind::Link);
        assert_eq!(classify_text("看這個 https://example.com"), Kind::Text);
        assert_eq!(classify_text("#2563EB"), Kind::Color);
        assert_eq!(classify_text("rgb(37, 99, 235)"), Kind::Color);
        assert_eq!(classify_text("#123 號房"), Kind::Text);
    }

    #[test]
    fn commands_are_code() {
        assert_eq!(classify_text("kubectl -n rms rollout restart deploy/rms-web"), Kind::Code);
        assert_eq!(classify_text("$ docker compose -f docker-compose.dev.yml up -d"), Kind::Code);
        assert_eq!(classify_text("git 的分支要怎麼整理比較好，我們明天再討論"), Kind::Text);
    }

    #[test]
    fn multiline_code() {
        let sql = "SELECT order_id, status\nFROM rms_order\nWHERE created_at >= '2026-12-16'\nORDER BY updated_at DESC;";
        assert_eq!(classify_text(sql), Kind::Code);
        let py = "def build_digest(items):\n    return '\\n'.join(i.text for i in items)";
        assert_eq!(classify_text(py), Kind::Code);
        let rs = "fn main() {\n    println!(\"hi\");\n}";
        assert_eq!(classify_text(rs), Kind::Code);
    }

    #[test]
    fn prose_is_text() {
        assert_eq!(classify_text("明天 10 點跟 PM 對 RMS 報表的匯出欄位"), Kind::Text);
        assert_eq!(classify_text("收到，我這邊確認後再回覆你。"), Kind::Text);
        let para = "This is a normal paragraph.\nIt has two lines and no code at all.";
        assert_eq!(classify_text(para), Kind::Text);
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("\n\n  hello world  \nsecond", 60), "hello world");
        assert_eq!(title_of("一二三四五", 3), "一二三…");
    }
}
