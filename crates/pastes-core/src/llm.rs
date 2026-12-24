//! 日報要送去的模型服務：哪幾種、預設網址、網址算不算本機或內網。
//! 和 scripts/pastes_daily.py 的 is_local_url 一致，兩邊都用 rules/llm_local_cases.json 測。

use std::net::IpAddr;

pub const PROVIDERS: [&str; 3] = ["ollama", "openai", "anthropic"];

/// 沒填網址時用的預設值。
pub fn default_base_url(provider: &str) -> &'static str {
    match provider {
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com",
        _ => "http://localhost:11434",
    }
}

/// 實際要連的網址：有填用填的，沒填用預設值。
pub fn effective_base_url(provider: &str, base_url: &str) -> String {
    let u = base_url.trim().trim_end_matches('/');
    if u.is_empty() { default_base_url(provider).to_string() } else { u.to_string() }
}

/// 本機或內網（localhost、私有網段、Tailscale 的 100.64/10、*.local、沒有點的主機名稱）回 true，其他都算雲端。
pub fn is_local(url: &str) -> bool {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("").to_string()
    } else {
        authority.split(':').next().unwrap_or("").to_string()
    };
    let host = host.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return false;
    }
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            let o = ip.octets();
            ip.is_private() || ip.is_loopback() || ip.is_link_local() || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        Ok(IpAddr::V6(ip)) => {
            let s = ip.segments();
            ip.is_loopback() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
        }
        Err(_) => !host.contains('.'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cases() {
        let raw = include_str!("../../../rules/llm_local_cases.json");
        let v: serde_json::Value = serde_json::from_str(raw).unwrap();
        for c in v["cases"].as_array().unwrap() {
            let url = c[0].as_str().unwrap();
            assert_eq!(is_local(url), c[1].as_bool().unwrap(), "{url}");
        }
    }

    #[test]
    fn effective_url() {
        assert_eq!(effective_base_url("openai", " "), "https://api.openai.com/v1");
        assert_eq!(effective_base_url("openai", "http://127.0.0.1:8099/v1/"), "http://127.0.0.1:8099/v1");
        assert_eq!(effective_base_url("ollama", ""), "http://localhost:11434");
    }
}
