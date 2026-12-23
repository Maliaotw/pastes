//! 敏感字串遮蔽。規則來自 `rules/secret_patterns.json`，和每晚總結腳本共用。

use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;

pub const MASK: &str = "[已遮蔽]";
pub const CARD_MASK: &str = "[已遮蔽卡號]";

const RULES_JSON: &str = include_str!("../../../rules/secret_patterns.json");

#[derive(Deserialize)]
struct RuleFile {
    patterns: Vec<RuleDef>,
    card_pattern: String,
}

#[derive(Deserialize)]
struct RuleDef {
    name: String,
    label: String,
    pattern: String,
}

pub struct Rule {
    pub name: String,
    pub label: String,
    re: Regex,
}

struct Rules {
    rules: Vec<Rule>,
    card: Regex,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let file: RuleFile = serde_json::from_str(RULES_JSON).expect("secret_patterns.json 格式錯誤");
    Rules {
        rules: file
            .patterns
            .into_iter()
            .map(|d| Rule {
                re: Regex::new(&d.pattern).unwrap_or_else(|e| panic!("規則 {} 無法編譯：{e}", d.name)),
                name: d.name,
                label: d.label,
            })
            .collect(),
        card: Regex::new(&file.card_pattern).expect("card_pattern 無法編譯"),
    }
});

/// 遮蔽結果：遮蔽後的文字、命中次數、第一個命中的規則說明（給介面顯示「這筆看起來含 API key」）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted {
    pub text: String,
    pub hits: usize,
    pub first_label: Option<String>,
}

pub fn luhn_ok(digits: &str) -> bool {
    let mut total = 0u32;
    let mut alt = false;
    for ch in digits.chars().rev() {
        let Some(mut d) = ch.to_digit(10) else { return false };
        if alt {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        total += d;
        alt = !alt;
    }
    total.is_multiple_of(10)
}

pub fn redact(input: &str) -> Redacted {
    let rules = &*RULES;
    let mut text = input.to_string();
    let mut hits = 0;
    let mut first_label = None;
    for rule in &rules.rules {
        let n = rule.re.find_iter(&text).count();
        if n > 0 {
            hits += n;
            first_label.get_or_insert_with(|| rule.label.clone());
            text = rule.re.replace_all(&text, MASK).into_owned();
        }
    }
    let mut card_hits = 0;
    let replaced = rules.card.replace_all(&text, |caps: &regex::Captures| {
        let m = caps.get(0).unwrap().as_str();
        let digits: String = m.chars().filter(|c| c.is_ascii_digit()).collect();
        if (13..=19).contains(&digits.len()) && luhn_ok(&digits) {
            card_hits += 1;
            CARD_MASK.to_string()
        } else {
            m.to_string()
        }
    });
    if card_hits > 0 {
        hits += card_hits;
        first_label.get_or_insert_with(|| "信用卡號".to_string());
        text = replaced.into_owned();
    }
    Redacted { text, hits, first_label }
}

/// 圖片辨識出的文字用這個：除了一般遮蔽，還處理被換行切開的敏感字串。
///
/// OCR 的換行來自畫面排版，不是內容：終端機或視窗太窄時，一個 token 會被折成兩行，
/// 兩半各自都不符合規則。所以把每一行的最後一個字和下一行的第一個字接起來再比一次，
/// 接起來才命中的，兩半都遮掉。
pub fn redact_wrapped(input: &str) -> Redacted {
    let base = redact(input);
    let mut lines: Vec<String> = base.text.split('\n').map(str::to_string).collect();
    let mut hits = base.hits;
    let mut first_label = base.first_label;
    for i in 0..lines.len().saturating_sub(1) {
        let (Some(tail), Some(head)) = (lines[i].split_whitespace().last().map(str::to_string), lines[i + 1].split_whitespace().next().map(str::to_string)) else {
            continue;
        };
        if tail.contains(MASK) || head.contains(MASK) {
            continue;
        }
        let joined = redact(&format!("{tail}{head}"));
        if joined.hits == 0 {
            continue;
        }
        hits += 1;
        first_label = first_label.or(joined.first_label);
        let cut = lines[i].rfind(&tail).unwrap_or(0);
        lines[i] = format!("{}{MASK}", &lines[i][..cut]);
        let start = lines[i + 1].find(&head).unwrap_or(0);
        lines[i + 1] = format!("{}{MASK}{}", &lines[i + 1][..start], &lines[i + 1][start + head.len()..]);
    }
    Redacted { text: lines.join("\n"), hits, first_label }
}

pub fn rule_names() -> Vec<String> {
    RULES.rules.iter().map(|r| r.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_common_secrets() {
        let cases = [
            "OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234",
            "token: ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ123456",
            "AKIAABCDEFGHIJKLMNOP",
            "xoxb-1234567890-abcdef",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmn",
            "password = hunter2",
            "-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----",
        ];
        for c in cases {
            let r = redact(c);
            assert!(r.hits >= 1, "沒遮到：{c}");
            assert!(r.text.contains(MASK), "{c} -> {}", r.text);
        }
    }

    #[test]
    fn masks_valid_card_only() {
        let r = redact("卡號 4111 1111 1111 1111 到期");
        assert_eq!(r.hits, 1);
        assert!(r.text.contains(CARD_MASK));
        // 不通過 Luhn 的長數字（例如訂單編號）不遮
        let r = redact("訂單 1234567890123");
        assert_eq!(r.hits, 0);
    }

    #[test]
    fn leaves_normal_text() {
        let r = redact("kubectl -n rms rollout restart deploy/rms-web");
        assert_eq!(r.hits, 0);
        assert_eq!(r.text, "kubectl -n rms rollout restart deploy/rms-web");
        assert!(r.first_label.is_none());
    }

    #[test]
    fn wrapped_tokens_in_ocr_text() {
        // 審查時用 tesseract 實際辨識出來的折行（token 為假值）
        let r = redact_wrapped("$ gh auth token\nghp_R8kQ2mZ7xW4n\nLp9Tv3Yc6Hs1Bd5Fg0Ja\n$ echo done");
        assert!(!r.text.contains("Lp9Tv3") && !r.text.contains("ghp_R8"), "{}", r.text);
        assert!(r.text.contains("$ echo done"));
        let r = redact_wrapped("$ export GITHUB_TOKEN\nghp_aB3dE5gH7jK9\nmN1pQ3sT5vW7xY9zA1cD3\nAWS key: AKIAIOSFOD\nNN7EXAMPLE");
        assert!(!r.text.contains("mN1pQ3") && !r.text.contains("NN7EXAMPLE") && !r.text.contains("AKIAIOSFOD"), "{}", r.text);
        assert!(r.text.starts_with("$ export GITHUB_TOKEN\n"));
        assert!(r.text.contains("AWS key: [已遮蔽]"), "{}", r.text);
        let r = redact_wrapped("password=\nhunter22 送出");
        assert!(!r.text.contains("hunter22") && r.text.ends_with(" 送出"), "{}", r.text);
        // 一般的兩行字不受影響
        let r = redact_wrapped("訂單編號 A-1024\nValidationError: field required");
        assert_eq!((r.hits, r.text.as_str()), (0, "訂單編號 A-1024\nValidationError: field required"));
    }

    #[test]
    fn first_label_reported() {
        let r = redact("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234");
        assert!(r.first_label.is_some());
    }
}
