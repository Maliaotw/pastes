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
    fn first_label_reported() {
        let r = redact("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234");
        assert!(r.first_label.is_some());
    }
}
