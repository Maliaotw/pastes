//! 整理後貼上：JSON／SQL／XML 排版、文字清理、表格轉換、富文本轉 Markdown。
//! 規格在 docs/tidy-spec.md。只用標準函式庫、serde_json（檢查 JSON 合法）與 regex。

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

/// 超過這個大小不整理（選單開啟時每個動作都要試算一次）。
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    JsonPretty,
    JsonMinify,
    Sql,
    Markup,
    Clean,
    Join,
    Unbullet,
    TableMd,
    TableCsv,
    TableTsv,
    HtmlMd,
}

pub const ALL: [Op; 11] =
    [Op::JsonPretty, Op::JsonMinify, Op::Sql, Op::Markup, Op::Clean, Op::Join, Op::Unbullet, Op::TableMd, Op::TableCsv, Op::TableTsv, Op::HtmlMd];

impl Op {
    pub fn id(self) -> &'static str {
        match self {
            Op::JsonPretty => "json_pretty",
            Op::JsonMinify => "json_minify",
            Op::Sql => "sql",
            Op::Markup => "markup",
            Op::Clean => "clean",
            Op::Join => "join",
            Op::Unbullet => "unbullet",
            Op::TableMd => "table_md",
            Op::TableCsv => "table_csv",
            Op::TableTsv => "table_tsv",
            Op::HtmlMd => "html_md",
        }
    }
    pub fn parse(s: &str) -> Option<Op> {
        ALL.into_iter().find(|o| o.id() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            Op::JsonPretty => "整理：JSON 排版",
            Op::JsonMinify => "整理：JSON 壓成一行",
            Op::Sql => "整理：SQL 排版",
            Op::Markup => "整理：XML／HTML 排版",
            Op::Clean => "整理：去掉多餘空白與空行",
            Op::Join => "整理：合併成一行",
            Op::Unbullet => "整理：去掉行首編號或項目符號",
            Op::TableMd => "整理：轉 Markdown 表格",
            Op::TableCsv => "整理：轉 CSV",
            Op::TableTsv => "整理：轉 TSV",
            Op::HtmlMd => "整理：富文本轉 Markdown",
        }
    }
}

/// 要整理的內容：純文字與（有的話）HTML。
#[derive(Debug, Clone, Copy, Default)]
pub struct Source<'a> {
    pub text: Option<&'a str>,
    pub html: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TidyOption {
    pub id: String,
    pub label: String,
}

/// 這筆內容用得上的整理動作（結果和原內容一樣的不列）。
pub fn options(src: Source) -> Vec<TidyOption> {
    if src.text.map_or(0, str::len) + src.html.map_or(0, str::len) > MAX_BYTES {
        return Vec::new();
    }
    let text = src.text.unwrap_or("");
    // 只差結尾換行不算改變；兩個動作結果一樣時只留前面那個（例：表格的富文本轉 Markdown 就是轉 Markdown 表格）
    let bare = text.trim_end_matches(['\n', '\r']);
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for op in ALL {
        let Ok(r) = apply(op, src) else { continue };
        if r == text || r == bare || r.trim().is_empty() || seen.contains(&r) {
            continue;
        }
        seen.push(r);
        out.push(TidyOption { id: op.id().into(), label: op.label().into() });
    }
    out
}

/// 執行整理。用不上時回傳中文原因。
pub fn apply(op: Op, src: Source) -> Result<String, String> {
    if src.text.map_or(0, str::len) + src.html.map_or(0, str::len) > MAX_BYTES {
        return Err("內容超過 2 MB，不整理".into());
    }
    let text = src.text.unwrap_or("");
    match op {
        Op::JsonPretty => json_tokens(text).map(|t| json_pretty(&t)),
        Op::JsonMinify => json_tokens(text).map(|t| t.concat()),
        Op::Sql => sql_format(text),
        Op::Markup => markup_format(text),
        Op::Clean => need_text(text).map(clean),
        Op::Join => need_lines(text).map(join_lines),
        Op::Unbullet => unbullet(text),
        Op::TableMd | Op::TableCsv | Op::TableTsv => {
            let (rows, from) = find_table(src).ok_or("不是表格")?;
            let want = match op {
                Op::TableMd => TableKind::Md,
                Op::TableCsv => TableKind::Csv,
                _ => TableKind::Tsv,
            };
            if from == want {
                return Err("已經是這個格式".into());
            }
            Ok(render_table(&rows, want))
        }
        Op::HtmlMd => {
            let html = src.html.ok_or("沒有富文本")?;
            let md = html_to_md(html);
            if md.trim().is_empty() {
                return Err("富文本裡沒有文字".into());
            }
            // 轉出來只是純文字（沒有任何格式）時不算
            if collapse_ws(&md) == collapse_ws(text) {
                return Err("富文本沒有可以轉的格式".into());
            }
            Ok(md)
        }
    }
}

fn need_text(t: &str) -> Result<&str, String> {
    if t.trim().is_empty() { Err("沒有文字".into()) } else { Ok(t) }
}

fn need_lines(t: &str) -> Result<&str, String> {
    if t.trim().lines().filter(|l| !l.trim().is_empty()).count() < 2 { Err("只有一行".into()) } else { Ok(t) }
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ───────────────────────────── JSON ─────────────────────────────

/// 拆成符號（字串、數字、true 等原樣保留），字串外的空白丟掉。
fn json_tokens(text: &str) -> Result<Vec<&str>, String> {
    let t = text.trim();
    if !(t.starts_with('{') || t.starts_with('[')) {
        return Err("不是 JSON".into());
    }
    match serde_json::from_str::<serde::de::IgnoredAny>(t) {
        Ok(_) => {}
        Err(e) => return Err(format!("JSON 有錯（第 {} 行第 {} 個字）", e.line(), e.column())),
    }
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'"' {
            let s = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.push(&t[s..i.min(b.len())]);
        } else if b"{}[]:,".contains(&c) {
            out.push(&t[i..i + 1]);
            i += 1;
        } else {
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !b"{}[]:,\"".contains(&b[i]) {
                i += 1;
            }
            out.push(&t[s..i]);
        }
    }
    Ok(out)
}

fn json_pretty(tokens: &[&str]) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let nl = |out: &mut String, d: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(d));
    };
    for (i, tk) in tokens.iter().enumerate() {
        match *tk {
            "{" | "[" => {
                out.push_str(tk);
                let close = if *tk == "{" { "}" } else { "]" };
                if tokens.get(i + 1) != Some(&close) {
                    depth += 1;
                    nl(&mut out, depth);
                }
            }
            "}" | "]" => {
                let open = if *tk == "}" { "{" } else { "[" };
                if i == 0 || tokens[i - 1] != open {
                    depth = depth.saturating_sub(1);
                    nl(&mut out, depth);
                }
                out.push_str(tk);
            }
            "," => {
                out.push(',');
                nl(&mut out, depth);
            }
            ":" => out.push_str(": "),
            _ => out.push_str(tk),
        }
    }
    out
}

// ───────────────────────────── SQL ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum St {
    Word(String),
    Str(String),
    Punct(String),
    LineComment(String),
    BlockComment(String),
}

fn sql_tokens(t: &str) -> Result<Vec<St>, String> {
    let cs: Vec<char> = t.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let take_until = |i: &mut usize, end: char, esc_double: bool| -> Result<String, String> {
        let s = *i;
        *i += 1;
        loop {
            if *i >= cs.len() {
                return Err("SQL 的引號沒有結束".to_string());
            }
            if cs[*i] == end {
                if esc_double && cs.get(*i + 1) == Some(&end) {
                    *i += 2;
                    continue;
                }
                *i += 1;
                return Ok(cs[s..*i].iter().collect());
            }
            if cs[*i] == '\\' && end == '\'' {
                *i += 1;
            }
            *i += 1;
        }
    };
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '-' && cs.get(i + 1) == Some(&'-') || c == '#' {
            let s = i;
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            out.push(St::LineComment(cs[s..i].iter().collect::<String>().trim_end().to_string()));
        } else if c == '/' && cs.get(i + 1) == Some(&'*') {
            let s = i;
            i += 2;
            while i < cs.len() && !(cs[i] == '*' && cs.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            if i >= cs.len() {
                return Err("SQL 的註解沒有結束".into());
            }
            i += 2;
            out.push(St::BlockComment(cs[s..i].iter().collect()));
        } else if c == '\'' {
            out.push(St::Str(take_until(&mut i, '\'', true)?));
        } else if c == '"' || c == '`' {
            out.push(St::Word(take_until(&mut i, c, true)?));
        } else if c == '[' {
            out.push(St::Word(take_until(&mut i, ']', false)?));
        } else if c.is_alphanumeric() || c == '_' || c == '$' || c == '@' || c == ':' && cs.get(i + 1).is_some_and(|n| n.is_alphabetic()) {
            let s = i;
            i += 1;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '$' || cs[i] == '.' && cs.get(i + 1).is_some_and(|n| n.is_ascii_digit()) && cs[s].is_ascii_digit()) {
                i += 1;
            }
            out.push(St::Word(cs[s..i].iter().collect()));
        } else {
            // 兩個字元的運算子
            let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
            if ["<=", ">=", "<>", "!=", "::", "||", "->", "=>"].contains(&two.as_str()) {
                // ->> 也算一個
                if two == "->" && cs.get(i + 2) == Some(&'>') {
                    out.push(St::Punct("->>".into()));
                    i += 3;
                } else {
                    out.push(St::Punct(two));
                    i += 2;
                }
            } else {
                out.push(St::Punct(c.to_string()));
                i += 1;
            }
        }
    }
    Ok(out)
}

const SQL_START: &[&str] = &["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "CREATE", "ALTER", "DROP", "EXPLAIN", "MERGE", "REPLACE", "UPSERT"];

const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "AND", "OR", "NOT", "IN", "IS", "NULL", "AS", "ON", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL", "CROSS",
    "GROUP", "BY", "ORDER", "HAVING", "LIMIT", "OFFSET", "UNION", "ALL", "DISTINCT", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE",
    "CREATE", "TABLE", "INDEX", "VIEW", "ALTER", "DROP", "ADD", "COLUMN", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "DEFAULT", "UNIQUE",
    "CASE", "WHEN", "THEN", "ELSE", "END", "WITH", "RECURSIVE", "EXISTS", "BETWEEN", "LIKE", "ILIKE", "ASC", "DESC", "RETURNING", "OVER",
    "PARTITION", "WINDOW", "USING", "NATURAL", "INTERSECT", "EXCEPT", "TRUE", "FALSE", "IF", "CONFLICT", "DO", "NOTHING", "FETCH", "FIRST",
    "NEXT", "ROWS", "ROW", "ONLY", "TOP", "EXPLAIN", "ANALYZE", "MERGE", "MATCHED", "INTERVAL", "CAST", "NULLS", "LAST", "FILTER", "WITHIN",
    "LATERAL", "REPLACE", "TEMPORARY", "TEMP", "CONSTRAINT", "CHECK", "COUNT", "SUM", "AVG", "MIN", "MAX", "COALESCE",
];

/// 換到新的一行、與所在層同縮排的子句開頭（多字的用第一個字判斷後面接什麼）。
const SQL_CLAUSE: &[&[&str]] = &[
    &["SELECT"], &["FROM"], &["WHERE"], &["GROUP", "BY"], &["ORDER", "BY"], &["HAVING"], &["LIMIT"], &["OFFSET"], &["FETCH"],
    &["UNION", "ALL"], &["UNION"], &["INTERSECT"], &["EXCEPT"], &["INSERT", "INTO"], &["VALUES"], &["UPDATE"], &["SET"],
    &["DELETE", "FROM"], &["RETURNING"], &["WITH", "RECURSIVE"], &["WITH"], &["WINDOW"], &["ON", "CONFLICT"],
    &["LEFT", "OUTER", "JOIN"], &["RIGHT", "OUTER", "JOIN"], &["FULL", "OUTER", "JOIN"], &["LEFT", "JOIN"], &["RIGHT", "JOIN"],
    &["FULL", "JOIN"], &["INNER", "JOIN"], &["CROSS", "JOIN"], &["NATURAL", "JOIN"], &["JOIN"],
];

fn upper_kw(w: &str) -> String {
    let u = w.to_ascii_uppercase();
    if SQL_KEYWORDS.contains(&u.as_str()) { u } else { w.to_string() }
}

fn word_is(t: Option<&St>, w: &str) -> bool {
    matches!(t, Some(St::Word(x)) if x.eq_ignore_ascii_case(w))
}

fn sql_format(text: &str) -> Result<String, String> {
    let toks = sql_tokens(text)?;
    let first = toks.iter().find(|t| !matches!(t, St::LineComment(_) | St::BlockComment(_)));
    match first {
        Some(St::Word(w)) if SQL_START.contains(&w.to_ascii_uppercase().as_str()) => {}
        _ => return Err("不是 SQL".into()),
    }
    if toks.len() < 3 {
        return Err("太短".into());
    }
    // 每層括號：是不是子查詢（子查詢裡照樣換行），以及這層的縮排
    struct Frame {
        sub: bool,
        indent: usize,
        clause: String,
    }
    let mut frames = vec![Frame { sub: true, indent: 0, clause: String::new() }];
    let mut out = String::new();
    let mut i = 0;
    let mut prev: Option<St> = None;
    let mut case_depth = 0usize;
    fn newline(out: &mut String, indent: usize) {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&"  ".repeat(indent));
    }
    let at_line_start = |out: &str| out.is_empty() || out.ends_with('\n') || out.ends_with("  ") && out.trim_end_matches(' ').ends_with('\n');
    while i < toks.len() {
        let tk = toks[i].clone();
        let f = frames.last().unwrap();
        let layout = f.sub;
        let base = f.indent;
        // 子句開頭
        if let St::Word(w) = &tk {
            let up = w.to_ascii_uppercase();
            if layout {
                if let Some(cl) = SQL_CLAUSE.iter().find(|cl| cl.iter().enumerate().all(|(k, kw)| word_is(toks.get(i + k), kw))) {
                    let words: Vec<String> = cl.iter().map(|s| s.to_string()).collect();
                    newline(&mut out, base);
                    out.push_str(&words.join(" "));
                    let clause = words.join(" ");
                    i += cl.len();
                    let fl = frames.last_mut().unwrap();
                    fl.clause = clause.clone();
                    // SELECT 之後欄位一行一個
                    if ["SELECT", "GROUP BY", "ORDER BY", "SET", "RETURNING"].contains(&clause.as_str()) {
                        // SELECT DISTINCT 留同一行
                        if clause == "SELECT" && (word_is(toks.get(i), "DISTINCT") || word_is(toks.get(i), "ALL")) {
                            out.push(' ');
                            out.push_str(&upper_kw(match &toks[i] {
                                St::Word(x) => x,
                                _ => unreachable!(),
                            }));
                            i += 1;
                        }
                        newline(&mut out, base + 1);
                    } else {
                        out.push(' ');
                    }
                    prev = Some(St::Word(clause));
                    continue;
                }
                if (up == "AND" || up == "OR") && case_depth == 0 && !matches!(&prev, Some(St::Word(p)) if p.eq_ignore_ascii_case("BETWEEN") ) && !between_pending(&toks, i) {
                    newline(&mut out, base + 1);
                    out.push_str(&up);
                    out.push(' ');
                    prev = Some(tk);
                    i += 1;
                    continue;
                }
                if up == "ON" && frames.last().unwrap().clause.ends_with("JOIN") {
                    newline(&mut out, base + 1);
                    out.push_str("ON ");
                    prev = Some(tk);
                    i += 1;
                    continue;
                }
            }
            if up == "CASE" {
                case_depth += 1;
            } else if up == "END" && case_depth > 0 {
                case_depth -= 1;
            }
        }
        match &tk {
            St::Punct(p) if p == "(" => {
                let sub = word_is(toks.get(i + 1), "SELECT") || word_is(toks.get(i + 1), "WITH");
                // 函式名稱後面不空格
                let after_name = i >= 2 && ["INTO", "TABLE", "EXISTS", "VIEW", "INDEX", "ON"].iter().any(|k| word_is(toks.get(i - 2), k));
                let tight = !after_name && matches!(&prev, Some(St::Word(w)) if !SQL_KEYWORDS.contains(&w.to_ascii_uppercase().as_str()) || ["COUNT","SUM","AVG","MIN","MAX","COALESCE","CAST","REPLACE","FILTER","OVER","IF"].contains(&w.to_ascii_uppercase().as_str()));
                if tight || out.ends_with('(') {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                } else if !(at_line_start(&out) || out.ends_with(' ')) {
                    out.push(' ');
                }
                out.push('(');
                // 子查詢比這一行多縮一層
                let cur = out.rsplit('\n').next().unwrap_or("");
                let cur_indent = (cur.len() - cur.trim_start_matches(' ').len()) / 2;
                frames.push(Frame { sub, indent: cur_indent + 1, clause: String::new() });
            }
            St::Punct(p) if p == ")" => {
                let f = if frames.len() > 1 { frames.pop().unwrap() } else { Frame { sub: false, indent: 0, clause: String::new() } };
                if f.sub {
                    newline(&mut out, f.indent - 1);
                } else {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                }
                out.push(')');
            }
            St::Punct(p) if p == "," => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(',');
                let cl = frames.last().unwrap().clause.as_str();
                if layout && case_depth == 0 && ["SELECT", "GROUP BY", "ORDER BY", "SET", "RETURNING", "FROM", "WITH", "WITH RECURSIVE"].contains(&cl) {
                    newline(&mut out, if cl.starts_with("WITH") || cl == "FROM" { base } else { base + 1 });
                } else {
                    out.push(' ');
                }
            }
            St::Punct(p) if p == ";" => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(';');
                if i + 1 < toks.len() {
                    out.push('\n');
                }
                frames.truncate(1);
                frames[0].clause.clear();
                case_depth = 0;
            }
            St::Punct(p) if p == "." || p == "::" => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push_str(p);
            }
            St::LineComment(c) => {
                if !at_line_start(&out) {
                    out.push(' ');
                }
                out.push_str(c);
                newline(&mut out, base + usize::from(!frames.last().unwrap().clause.is_empty()));
            }
            _ => {
                let s = match &tk {
                    St::Word(w) => upper_kw(w),
                    St::Str(s) | St::Punct(s) | St::BlockComment(s) => s.clone(),
                    St::LineComment(_) => unreachable!(),
                };
                let glue = out.ends_with('(') || out.ends_with('.') || out.ends_with("::") || at_line_start(&out) || out.ends_with(' ');
                if !glue {
                    out.push(' ');
                }
                out.push_str(&s);
                out.push(' ');
            }
        }
        prev = Some(tk);
        i += 1;
    }
    let lines: Vec<&str> = out.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    Ok(lines.join("\n"))
}

/// 這個 AND 是不是 BETWEEN x AND y 的那個（往前看到上一個 BETWEEN 之間沒有別的 AND／OR）。
fn between_pending(toks: &[St], i: usize) -> bool {
    for t in toks[..i].iter().rev() {
        if let St::Word(w) = t {
            let u = w.to_ascii_uppercase();
            if u == "BETWEEN" {
                return true;
            }
            if u == "AND" || u == "OR" || SQL_CLAUSE.iter().any(|c| c[0] == u) {
                return false;
            }
        }
    }
    false
}

// ───────────────────────────── 標籤（XML／HTML） ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// 名稱（小寫）、屬性、自己結束（`/>`）、原文
    Open(String, Vec<(String, String)>, bool, String),
    Close(String, String),
    Text(String),
    /// 註解、<!DOCTYPE>、<?xml?>、CDATA
    Other(String),
}

const RAW_TAGS: &[&str] = &["script", "style", "pre", "textarea"];
const VOID_TAGS: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "param"];

fn tag_tokens(s: &str, raw_tags: &[&str]) -> Vec<Tok> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    let flush = |out: &mut Vec<Tok>, from: usize, to: usize| {
        if to > from {
            out.push(Tok::Text(s[from..to].to_string()));
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &s[i..];
        let (end, tok) = if rest.starts_with("<!--") {
            let e = rest.find("-->").map_or(rest.len(), |p| p + 3);
            (e, Tok::Other(rest[..e].to_string()))
        } else if rest.starts_with("<![CDATA[") {
            let e = rest.find("]]>").map_or(rest.len(), |p| p + 3);
            (e, Tok::Other(rest[..e].to_string()))
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            let e = rest.find('>').map_or(rest.len(), |p| p + 1);
            (e, Tok::Other(rest[..e].to_string()))
        } else if rest.starts_with("</") {
            let e = rest.find('>').map_or(rest.len(), |p| p + 1);
            let name = rest[2..e].trim_end_matches('>').trim().to_ascii_lowercase();
            (e, Tok::Close(name, rest[..e].to_string()))
        } else if rest.len() > 1 && (rest.as_bytes()[1].is_ascii_alphabetic()) {
            // 找標籤結尾（屬性值裡的 > 不算）
            let rb = rest.as_bytes();
            let mut j = 1;
            let mut q = 0u8;
            while j < rb.len() {
                let c = rb[j];
                if q != 0 {
                    if c == q {
                        q = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    q = c;
                } else if c == b'>' {
                    break;
                }
                j += 1;
            }
            let e = (j + 1).min(rest.len());
            let raw = &rest[..e];
            let inner = raw.trim_start_matches('<').trim_end_matches('>');
            let self_close = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
            let name = inner[..name_end].to_ascii_lowercase();
            (e, Tok::Open(name, parse_attrs(&inner[name_end..]), self_close, raw.to_string()))
        } else {
            i += 1;
            continue;
        };
        flush(&mut out, text_start, i);
        i += end;
        // script、style 等：內容原樣當文字，直到結束標籤
        if let Tok::Open(name, _, false, _) = &tok {
            if raw_tags.contains(&name.as_str()) {
                let close = format!("</{name}");
                let lower = s[i..].to_ascii_lowercase();
                let stop = lower.find(&close).map_or(s.len(), |p| i + p);
                out.push(tok);
                if stop > i {
                    out.push(Tok::Text(s[i..stop].to_string()));
                }
                i = stop;
                text_start = i;
                continue;
            }
        }
        out.push(tok);
        text_start = i;
    }
    flush(&mut out, text_start, s.len());
    out
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?"#).unwrap());
    re.captures_iter(s)
        .map(|c| {
            let v = c.get(2).or(c.get(3)).or(c.get(4)).map_or("", |m| m.as_str());
            (c[1].to_ascii_lowercase(), decode_entities(v))
        })
        .collect()
}

fn markup_format(text: &str) -> Result<String, String> {
    let t = text.trim();
    if !(t.starts_with('<') && t.ends_with('>')) || !(t.contains("</") || t.contains("/>")) {
        return Err("不是 XML 或 HTML".into());
    }
    let toks = tag_tokens(t, RAW_TAGS);
    // 文件裡有沒有寫結束標籤：沒寫的 HTML 空元素（br、img…）不縮排
    let closed: std::collections::HashSet<&str> = toks.iter().filter_map(|k| if let Tok::Close(n, _) = k { Some(n.as_str()) } else { None }).collect();
    let is_void = |n: &str| VOID_TAGS.contains(&n) && !closed.contains(n);
    let mut out = String::new();
    let mut depth = 0usize;
    let line = |out: &mut String, d: usize, s: &str| {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&"  ".repeat(d));
        out.push_str(s);
    };
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open(name, _, self_close, raw) => {
                if *self_close || is_void(name) {
                    line(&mut out, depth, raw);
                    i += 1;
                    continue;
                }
                // <a>短文字</a> 留同一行；script 等原樣內容也是
                let text_next = match toks.get(i + 1) {
                    Some(Tok::Text(x)) => Some(x.as_str()),
                    _ => None,
                };
                let close_at = if text_next.is_some() { i + 2 } else { i + 1 };
                if let Some(Tok::Close(cn, craw)) = toks.get(close_at) {
                    if cn == name {
                        let inner = text_next.unwrap_or("");
                        let raw_tag = RAW_TAGS.contains(&name.as_str());
                        if raw_tag || (!inner.contains('\n') && inner.trim().chars().count() <= 80) {
                            let inner = if raw_tag { inner.to_string() } else { collapse_ws(inner) };
                            line(&mut out, depth, &format!("{raw}{inner}{craw}"));
                            i = close_at + 1;
                            continue;
                        }
                    }
                }
                line(&mut out, depth, raw);
                if RAW_TAGS.contains(&name.as_str()) {
                    if let Some(Tok::Text(x)) = toks.get(i + 1) {
                        out.push_str(x);
                        i += 1;
                    }
                }
                depth += 1;
            }
            Tok::Close(_, raw) => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth, raw);
            }
            Tok::Text(x) => {
                let c = collapse_ws(x);
                if !c.is_empty() {
                    line(&mut out, depth, &c);
                }
            }
            Tok::Other(x) => line(&mut out, depth, x.trim()),
        }
        i += 1;
    }
    Ok(out)
}

// ───────────────────────────── 文字清理 ─────────────────────────────

fn clean(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"[ \t\u{00A0}]{2,}").unwrap());
    let mut lines: Vec<String> = Vec::new();
    for l in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let l = l.replace('\u{00A0}', " ");
        let l = l.trim_end();
        let indent_len = l.len() - l.trim_start_matches([' ', '\t']).len();
        let (indent, body) = l.split_at(indent_len);
        let body = re.replace_all(body, " ");
        let s = format!("{indent}{body}");
        if s.is_empty() && lines.last().is_some_and(String::is_empty) {
            continue;
        }
        lines.push(s);
    }
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

/// 中日韓文字與全形標點：前後不加空白。
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3040..=0x30FF | 0x3100..=0x312F | 0x31A0..=0x31FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// 全形標點：前後一律不加空白。
fn is_cjk_punct(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0xFE30..=0xFE4F | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65)
}

fn join_lines(text: &str) -> String {
    let mut out = String::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if out.is_empty() {
            out.push_str(l);
            continue;
        }
        let last = out.chars().last().unwrap();
        let first = l.chars().next().unwrap();
        let before_hyphen = out.chars().rev().nth(1);
        if last == '-' && before_hyphen.is_some_and(|c| c.is_ascii_alphabetic()) && first.is_ascii_lowercase() {
            out.pop();
            out.push_str(l);
        } else if is_cjk_punct(last) || is_cjk_punct(first) || is_cjk(last) && is_cjk(first) {
            out.push_str(l);
        } else {
            out.push(' ');
            out.push_str(l);
        }
    }
    out
}

fn bullet_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^[ \t\u{3000}]*(?:(?:[-*+•·●○▪▫◦‣⁃–—■□◆◇►▶✓✔☐☑]|\d{1,3}[.)]|[(（]\d{1,3}[)）]|[A-Za-z][.)])(?:[ \t]+\[[ xX]\])?[ \t\u{3000}]+|(?:\d{1,3}|[一二三四五六七八九十]{1,3})、[ \t\u{3000}]*|[①-⑳][ \t\u{3000}]*)",
        )
        .unwrap()
    })
}

fn unbullet(text: &str) -> Result<String, String> {
    let re = bullet_re();
    if !text.lines().any(|l| re.is_match(l)) {
        return Err("沒有行首編號或項目符號".into());
    }
    Ok(text.lines().map(|l| re.replace(l, "").into_owned()).collect::<Vec<_>>().join("\n"))
}

// ───────────────────────────── 表格 ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableKind {
    Tsv,
    Csv,
    Md,
    Html,
}

type Rows = Vec<Vec<String>>;

/// 依分隔字元拆欄位；欄位開頭是引號時照 CSV 規則讀到結束引號（Excel 的 TSV 也這樣處理換行）。
fn parse_delimited(text: &str, sep: char) -> Option<Rows> {
    let t = text.trim_end_matches(['\n', '\r']);
    let cs: Vec<char> = t.chars().collect();
    let mut rows: Rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut i = 0;
    let mut at_start = true;
    while i < cs.len() {
        let c = cs[i];
        if at_start && c == '"' {
            i += 1;
            loop {
                if i >= cs.len() {
                    return None;
                }
                if cs[i] == '"' {
                    if cs.get(i + 1) == Some(&'"') {
                        cell.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                cell.push(cs[i]);
                i += 1;
            }
            at_start = false;
            // 結束引號後面只能是分隔字元或換行
            if i < cs.len() && cs[i] != sep && cs[i] != '\n' && cs[i] != '\r' {
                return None;
            }
            continue;
        }
        at_start = false;
        if c == sep {
            row.push(std::mem::take(&mut cell));
            at_start = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && cs.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
            at_start = true;
        } else {
            cell.push(c);
        }
        i += 1;
    }
    row.push(cell);
    rows.push(row);
    Some(rows)
}

fn rectangular(rows: &Rows) -> bool {
    rows.len() >= 2 && rows[0].len() >= 2 && rows.iter().all(|r| r.len() == rows[0].len())
}

fn parse_md_table(text: &str) -> Option<Rows> {
    let lines: Vec<&str> = text.trim().lines().map(str::trim).collect();
    if lines.len() < 2 || !lines.iter().all(|l| l.starts_with('|')) {
        return None;
    }
    let sep = Regex::new(r"^\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?$").unwrap();
    if !sep.is_match(lines[1]) {
        return None;
    }
    let split = |l: &str| -> Vec<String> {
        let inner = l.trim_start_matches('|');
        let inner = inner.strip_suffix('|').filter(|s| !s.ends_with('\\')).unwrap_or(inner);
        let mut cells = Vec::new();
        let mut cur = String::new();
        let mut it = inner.chars().peekable();
        while let Some(c) = it.next() {
            if c == '\\' && it.peek() == Some(&'|') {
                cur.push('|');
                it.next();
            } else if c == '|' {
                cells.push(std::mem::take(&mut cur).trim().replace("<br>", "\n"));
            } else {
                cur.push(c);
            }
        }
        cells.push(cur.trim().replace("<br>", "\n"));
        cells
    };
    let mut rows = vec![split(lines[0])];
    rows.extend(lines[2..].iter().map(|l| split(l)));
    let n = rows[0].len();
    for r in &mut rows {
        r.resize(n, String::new());
    }
    (n >= 1).then_some(rows)
}

fn html_table(html: &str) -> Option<Rows> {
    let root = build_tree(html);
    let table = find_elem(&root, "table")?;
    let mut rows = Vec::new();
    collect_rows(table, &mut rows);
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || n == 0 || rows.len() * n < 2 {
        return None;
    }
    for r in &mut rows {
        r.resize(n, String::new());
    }
    Some(rows)
}

fn collect_rows(n: &Node, rows: &mut Rows) {
    if let Node::Elem { name, children, .. } = n {
        if name == "tr" {
            let cells: Vec<String> = children
                .iter()
                .filter_map(|c| match c {
                    Node::Elem { name, .. } if name == "td" || name == "th" => {
                        Some(md_render(c, &mut Ctx::default()).trim().lines().map(str::trim).collect::<Vec<_>>().join("\n"))
                    }
                    _ => None,
                })
                .collect();
            if !cells.is_empty() {
                rows.push(cells);
            }
            return;
        }
        if name == "table" && !rows.is_empty() {
            return; // 不讀巢狀表格
        }
        for c in children {
            collect_rows(c, rows);
        }
    }
}

fn find_table(src: Source) -> Option<(Rows, TableKind)> {
    let text = src.text.unwrap_or("");
    if text.contains('\t') {
        if let Some(r) = parse_delimited(text, '\t').filter(rectangular) {
            return Some((r, TableKind::Tsv));
        }
    }
    if let Some(h) = src.html {
        if h.to_ascii_lowercase().contains("<table") {
            if let Some(r) = html_table(h) {
                return Some((r, TableKind::Html));
            }
        }
    }
    if let Some(r) = parse_md_table(text) {
        return Some((r, TableKind::Md));
    }
    if text.contains(',') {
        if let Some(r) = parse_delimited(text, ',').filter(rectangular) {
            return Some((r, TableKind::Csv));
        }
    }
    None
}

fn render_table(rows: &Rows, kind: TableKind) -> String {
    match kind {
        TableKind::Md => {
            let esc = |c: &str| c.trim().replace('|', "\\|").replace("\r\n", "\n").replace('\n', "<br>");
            let line = |r: &Vec<String>| format!("| {} |", r.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | "));
            let mut out = vec![line(&rows[0])];
            out.push(format!("|{}|", vec![" --- "; rows[0].len()].join("|")));
            out.extend(rows[1..].iter().map(line));
            out.join("\n")
        }
        TableKind::Csv => rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| if c.contains([',', '"', '\n', '\r']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() })
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => rows
            .iter()
            .map(|r| r.iter().map(|c| c.replace(['\t', '\n'], " ").replace('\r', "")).collect::<Vec<_>>().join("\t"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

// ───────────────────────────── HTML → Markdown ─────────────────────────────

#[derive(Debug, Clone)]
enum Node {
    Text(String),
    Elem { name: String, attrs: Vec<(String, String)>, children: Vec<Node> },
}

impl Node {
    fn attr(&self, k: &str) -> Option<&str> {
        match self {
            Node::Elem { attrs, .. } => attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
}

fn find_elem<'a>(n: &'a Node, want: &str) -> Option<&'a Node> {
    match n {
        Node::Elem { name, children, .. } => {
            if name == want {
                return Some(n);
            }
            children.iter().find_map(|c| find_elem(c, want))
        }
        _ => None,
    }
}

/// 寬鬆地把 HTML 建成樹：省略的結束標籤（p、li、td…）自動補上，對不上的結束標籤略過。
fn build_tree(html: &str) -> Node {
    // 剪貼簿 HTML 常帶 <!--StartFragment-->…<!--EndFragment-->，只取中間
    let html = match (html.find("<!--StartFragment-->"), html.find("<!--EndFragment-->")) {
        (Some(a), Some(b)) if b > a => &html[a + 20..b],
        _ => html,
    };
    let mut stack: Vec<Node> = vec![Node::Elem { name: "#root".into(), attrs: vec![], children: vec![] }];
    fn close_to(stack: &mut Vec<Node>, idx: usize) {
        while stack.len() > idx {
            let n = stack.pop().unwrap();
            if let Some(Node::Elem { children, .. }) = stack.last_mut() {
                children.push(n);
            }
        }
    }
    fn names(stack: &[Node]) -> Vec<&str> {
        stack.iter().map(|n| if let Node::Elem { name, .. } = n { name.as_str() } else { "" }).collect()
    }
    // 開新的 name 時，要先關掉的同類元素（只在 stop 以內找）
    fn implied(stack: &mut Vec<Node>, name: &str) {
        let (targets, stops): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "tr" => (&["tr", "td", "th"], &["table", "thead", "tbody", "tfoot"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "thead" | "tbody" | "tfoot" => (&["thead", "tbody", "tfoot", "tr", "td", "th"], &["table"]),
            "p" | "div" | "ul" | "ol" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "blockquote" | "hr" => (&["p"], &["div", "li", "td", "th", "blockquote", "body", "#root"]),
            _ => return,
        };
        let ns = names(stack);
        for (i, n) in ns.iter().enumerate().rev() {
            if stops.contains(n) {
                return;
            }
            if targets.contains(n) {
                close_to(stack, i);
                return;
            }
        }
    }
    let mut skip_depth: Option<(String, usize)> = None;
    for tk in tag_tokens(html, &["script", "style", "textarea"]) {
        if let Some((sn, _)) = &skip_depth {
            if let Tok::Close(n, _) = &tk {
                if n == sn {
                    skip_depth = None;
                }
            }
            continue;
        }
        match tk {
            Tok::Text(t) => {
                if let Some(Node::Elem { children, .. }) = stack.last_mut() {
                    children.push(Node::Text(decode_entities(&t)));
                }
            }
            Tok::Open(name, attrs, self_close, _) => {
                if ["script", "style", "head", "title", "template", "noscript", "xml"].contains(&name.as_str()) && !self_close {
                    skip_depth = Some((name, 0));
                    continue;
                }
                implied(&mut stack, &name);
                let node = Node::Elem { name: name.clone(), attrs, children: vec![] };
                if self_close || VOID_TAGS.contains(&name.as_str()) {
                    if let Some(Node::Elem { children, .. }) = stack.last_mut() {
                        children.push(node);
                    }
                } else {
                    stack.push(node);
                }
            }
            Tok::Close(name, _) => {
                let ns = names(&stack);
                if let Some(i) = ns.iter().rposition(|n| *n == name) {
                    if i > 0 {
                        close_to(&mut stack, i);
                    }
                }
            }
            Tok::Other(_) => {}
        }
    }
    close_to(&mut stack, 1);
    stack.pop().unwrap()
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let end = rest[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace()).map(|e| e + 1);
        if let Some(e) = end.filter(|&e| rest.as_bytes()[e] == b';' && e <= 12) {
            let name = &rest[1..e];
            let ch = if let Some(num) = name.strip_prefix('#') {
                let n = if let Some(h) = num.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { num.parse().ok() };
                n.and_then(char::from_u32)
            } else {
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{00A0}'),
                    "mdash" => Some('—'),
                    "ndash" => Some('–'),
                    "hellip" => Some('…'),
                    "copy" => Some('©'),
                    "reg" => Some('®'),
                    "trade" => Some('™'),
                    "laquo" => Some('«'),
                    "raquo" => Some('»'),
                    "lsquo" => Some('‘'),
                    "rsquo" => Some('’'),
                    "ldquo" => Some('“'),
                    "rdquo" => Some('”'),
                    "middot" => Some('·'),
                    "bull" => Some('•'),
                    "times" => Some('×'),
                    "emsp" | "ensp" | "thinsp" => Some(' '),
                    _ => None,
                }
            };
            if let Some(c) = ch {
                out.push(c);
                rest = &rest[e + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// 程式碼區塊裡的換行與空白先換成私用字元，最後整理空行時才不會被動到。
const PRE_NL: char = '\u{E000}';
const PRE_SP: char = '\u{E001}';

#[derive(Default)]
struct Ctx {
    pre: bool,
}

const BLOCKS: &[&str] = &[
    "p", "div", "section", "article", "header", "footer", "main", "aside", "nav", "figure", "figcaption", "address", "dl", "dt", "dd", "form",
    "fieldset", "center", "body", "html",
];

fn style_has(n: &Node, prop: &str, vals: &[&str]) -> bool {
    n.attr("style").is_some_and(|s| {
        s.split(';').any(|d| {
            let mut kv = d.splitn(2, ':');
            let k = kv.next().unwrap_or("").trim().to_ascii_lowercase();
            let v = kv.next().unwrap_or("").trim().to_ascii_lowercase();
            k == prop && vals.iter().any(|x| v == *x)
        })
    })
}

fn children_md(children: &[Node], ctx: &mut Ctx) -> String {
    children.iter().map(|c| md_render(c, ctx)).collect()
}

/// 把行內符號包在文字外面，前後空白留在符號外（`** x**` 不是粗體）。
fn wrap(inner: &str, mark: &str) -> String {
    let t = inner.trim();
    if t.is_empty() {
        return inner.to_string();
    }
    let lead = &inner[..inner.len() - inner.trim_start().len()];
    let trail = &inner[inner.trim_end().len()..];
    format!("{lead}{mark}{t}{mark}{trail}")
}

fn pre_text(n: &Node) -> String {
    match n {
        Node::Text(t) => t.clone(),
        Node::Elem { name, children, .. } => {
            if name == "br" {
                "\n".into()
            } else {
                children.iter().map(pre_text).collect()
            }
        }
    }
}

fn md_render(n: &Node, ctx: &mut Ctx) -> String {
    let (name, children) = match n {
        Node::Text(t) => {
            if ctx.pre {
                return t.replace('\n', &PRE_NL.to_string()).replace(' ', &PRE_SP.to_string());
            }
            let t = t.replace('\u{00A0}', " ");
            let mut s = String::new();
            let mut ws = false;
            for c in t.chars() {
                if c.is_whitespace() {
                    ws = true;
                } else {
                    if ws {
                        s.push(' ');
                    }
                    ws = false;
                    s.push(c);
                }
            }
            if ws {
                s.push(' ');
            }
            return s;
        }
        Node::Elem { name, children, .. } => (name.as_str(), children),
    };
    match name {
        "br" => "\n".into(),
        "hr" => "\n\n---\n\n".into(),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let lvl = name[1..].parse::<usize>().unwrap_or(1);
            let inner = collapse_ws(&children_md(children, ctx));
            if inner.is_empty() { String::new() } else { format!("\n\n{} {}\n\n", "#".repeat(lvl), inner.trim_start_matches('#').trim()) }
        }
        "strong" | "b" => {
            let inner = children_md(children, ctx);
            // Google 文件整段包在 <b style="font-weight:normal">
            if style_has(n, "font-weight", &["normal", "400"]) || inner.contains("\n\n") { inner } else { wrap(&inner, "**") }
        }
        "em" | "i" => {
            let inner = children_md(children, ctx);
            if inner.contains("\n\n") { inner } else { wrap(&inner, "*") }
        }
        "s" | "del" | "strike" => wrap(&children_md(children, ctx), "~~"),
        "span" | "font" | "u" | "mark" | "small" | "sub" | "sup" | "label" | "abbr" | "cite" | "q" | "time" => {
            let mut inner = children_md(children, ctx);
            if !inner.contains("\n\n") {
                if style_has(n, "font-weight", &["bold", "bolder", "600", "700", "800", "900"]) {
                    inner = wrap(&inner, "**");
                }
                if style_has(n, "font-style", &["italic"]) {
                    inner = wrap(&inner, "*");
                }
            }
            inner
        }
        "code" | "kbd" | "samp" | "tt" => {
            if ctx.pre {
                return children_md(children, ctx);
            }
            let inner = collapse_ws(&children.iter().map(pre_text).collect::<String>());
            if inner.is_empty() {
                return String::new();
            }
            let fence = if inner.contains('`') { "``" } else { "`" };
            format!("{fence}{inner}{fence}")
        }
        "pre" => {
            let was = ctx.pre;
            ctx.pre = true;
            let body = children_md(children, ctx);
            ctx.pre = was;
            let lang = find_elem(n, "code").and_then(|c| c.attr("class")).and_then(|cl| {
                cl.split_whitespace().find_map(|x| x.strip_prefix("language-").or(x.strip_prefix("lang-"))).map(str::to_string)
            });
            let body = body.trim_end_matches(PRE_NL).to_string();
            let nl = PRE_NL.to_string();
            format!("\n\n```{}{nl}{body}{nl}```\n\n", lang.unwrap_or_default())
        }
        "a" => {
            let inner = children_md(children, ctx);
            let href = n.attr("href").unwrap_or("").trim();
            let t = inner.trim();
            if t.is_empty() || href.is_empty() || href.starts_with('#') || href.to_ascii_lowercase().starts_with("javascript:") || inner.contains("\n\n") {
                inner
            } else if t == href {
                let lead = &inner[..inner.len() - inner.trim_start().len()];
                format!("{lead}<{href}>")
            } else {
                let lead = &inner[..inner.len() - inner.trim_start().len()];
                let trail = &inner[inner.trim_end().len()..];
                format!("{lead}[{t}]({}){trail}", href.replace(' ', "%20").replace(')', "%29"))
            }
        }
        "img" => {
            let alt = n.attr("alt").unwrap_or("").trim().to_string();
            let src = n.attr("src").unwrap_or("").trim();
            if src.is_empty() || src.starts_with("data:") || src.starts_with("file:") || src.starts_with("cid:") {
                if alt.is_empty() { String::new() } else { format!("[圖片：{alt}]") }
            } else {
                format!("![{alt}]({})", src.replace(' ', "%20"))
            }
        }
        "ul" | "ol" => {
            let ordered = name == "ol";
            let mut k: usize = n.attr("start").and_then(|s| s.parse().ok()).unwrap_or(1);
            let mut items = Vec::new();
            for c in children {
                let is_li = matches!(c, Node::Elem { name, .. } if name == "li");
                let body = md_render(c, ctx);
                let body = squeeze_newlines(body.trim());
                if body.is_empty() {
                    continue;
                }
                if !is_li {
                    // 清單裡直接放了別的東西（巢狀清單沒包 li 很常見）：接在上一項底下
                    if let Some(last) = items.last_mut() {
                        let last: &mut String = last;
                        for l in body.lines() {
                            last.push('\n');
                            last.push_str("  ");
                            last.push_str(l);
                        }
                        continue;
                    }
                }
                let marker = if ordered { format!("{k}. ") } else { "- ".to_string() };
                k += 1;
                let pad = " ".repeat(marker.chars().count());
                let mut s = String::new();
                for (j, l) in body.lines().enumerate() {
                    if j == 0 {
                        s.push_str(&marker);
                        s.push_str(l.trim_start());
                    } else {
                        s.push('\n');
                        if !l.trim().is_empty() {
                            s.push_str(&pad);
                        }
                        s.push_str(l);
                    }
                }
                items.push(s);
            }
            format!("\n\n{}\n\n", items.join("\n"))
        }
        "li" => {
            let inner = children_md(children, ctx);
            inner.lines().map(|l| if l.trim_start().starts_with(['-', '1', '2', '3', '4', '5', '6', '7', '8', '9']) { l.trim_end().to_string() } else { l.trim().to_string() }).collect::<Vec<_>>().join("\n")
        }
        "blockquote" => {
            let inner = children_md(children, ctx);
            let inner = squeeze_newlines(inner.trim());
            let q: Vec<String> = inner.lines().map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {}", l.trim()) }).collect();
            format!("\n\n{}\n\n", q.join("\n"))
        }
        "table" => {
            let mut rows = Vec::new();
            collect_rows(n, &mut rows);
            let w = rows.iter().map(Vec::len).max().unwrap_or(0);
            if rows.is_empty() || w == 0 {
                return String::new();
            }
            for r in &mut rows {
                r.resize(w, String::new());
            }
            if w == 1 && rows.len() == 1 {
                return format!("\n\n{}\n\n", rows[0][0]);
            }
            format!("\n\n{}\n\n", render_table(&rows, TableKind::Md))
        }
        _ if BLOCKS.contains(&name) => {
            let inner = children_md(children, ctx);
            let lines: Vec<&str> = inner.split('\n').map(|l| if l.starts_with(' ') && !l.trim_start().starts_with(['-', '>']) { l.trim() } else { l.trim_end() }).collect();
            format!("\n\n{}\n\n", lines.join("\n").trim_matches(' '))
        }
        _ => children_md(children, ctx),
    }
}

fn squeeze_newlines(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\n\s*\n").unwrap());
    re.replace_all(s, "\n").into_owned()
}

fn html_to_md(html: &str) -> String {
    let root = build_tree(html);
    let md = md_render(&root, &mut Ctx::default());
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\n{3,}").unwrap());
    let lines: Vec<String> = md.split('\n').map(|l| l.trim_end().to_string()).collect();
    // 段落開頭因為行內空白多出來的前導空格拿掉（清單縮排與程式碼不受影響：程式碼的空白還是私用字元）
    let lines: Vec<String> = lines.into_iter().map(|l| if l.starts_with(' ') && !l.trim_start().starts_with(['-', '>']) && !l.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit()) { l.trim_start().to_string() } else { l }).collect();
    let joined = lines.join("\n");
    let joined = re.replace_all(&joined, "\n\n");
    joined.trim().replace(PRE_NL, "\n").replace(PRE_SP, " ")
}

#[cfg(test)]
#[path = "tidy_tests.rs"]
mod tests;
