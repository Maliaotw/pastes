//! 模型服務的 API key 存在 macOS 鑰匙圈（服務名稱 tw.maliao.pastes.llm、帳號是服務種類），不放資料庫。
//! 用系統內建的 /usr/bin/security：存的時候 key 從標準輸入傳進去（`security -i`），不會出現在程序參數裡。
//! 環境變數 PASTES_KEYCHAIN 指定另一個鑰匙圈檔案（驗證用，不動使用者的登入鑰匙圈）。

#[cfg(target_os = "macos")]
const SERVICE: &str = "tw.maliao.pastes.llm";

#[cfg(target_os = "macos")]
fn keychain_arg() -> Option<String> {
    std::env::var("PASTES_KEYCHAIN").ok().filter(|s| !s.trim().is_empty())
}

/// key 只能是可見的 ASCII、不能有引號、反斜線、空白（API key 都是這樣；也讓 `security -i` 的指令列不會被拆錯）。
// 其他系統沒有鑰匙圈，只有測試用到
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 512 && key.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\' && b != b'\'')
}

#[cfg(target_os = "macos")]
pub fn get(provider: &str) -> Option<String> {
    let mut cmd = std::process::Command::new("/usr/bin/security");
    cmd.args(["find-generic-password", "-s", SERVICE, "-a", provider, "-w"]);
    if let Some(k) = keychain_arg() {
        cmd.arg(k);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let key = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!key.is_empty()).then_some(key)
}

/// 存 key；空字串表示刪掉。
#[cfg(target_os = "macos")]
pub fn set(provider: &str, key: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let kc = keychain_arg().map(|k| format!(" \"{k}\"")).unwrap_or_default();
    let key = key.trim();
    if key.is_empty() {
        let mut cmd = Command::new("/usr/bin/security");
        cmd.args(["delete-generic-password", "-s", SERVICE, "-a", provider]);
        if let Some(k) = keychain_arg() {
            cmd.arg(k);
        }
        let _ = cmd.output();
        return Ok(());
    }
    if !valid_key(key) {
        return Err("API key 只能有英文字母、數字與符號，不能有空白或引號".into());
    }
    let mut child = Command::new("/usr/bin/security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("無法執行 security：{e}"))?;
    let line = format!("add-generic-password -U -s {SERVICE} -a {provider} -l \"pastes 模型服務 {provider}\" -w \"{key}\"{kc}\n");
    child.stdin.take().ok_or("無法寫入 security")?.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&out.stderr).replace(key, "***");
    if get(provider).as_deref() == Some(key) {
        Ok(())
    } else {
        Err(format!("存進鑰匙圈失敗：{}", err.trim()))
    }
}

#[cfg(not(target_os = "macos"))]
pub fn get(_provider: &str) -> Option<String> {
    std::env::var("PASTES_LLM_API_KEY").ok().filter(|s| !s.is_empty())
}

#[cfg(not(target_os = "macos"))]
pub fn set(_provider: &str, _key: &str) -> Result<(), String> {
    Err("這個平台還不能存 API key，請用環境變數 PASTES_LLM_API_KEY".into())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn valid_keys() {
        assert!(valid_key("sk-proj-AbC_123.xyz"));
        assert!(!valid_key("has space"));
        assert!(!valid_key("quote\"x"));
        assert!(!valid_key(""));
    }

    /// 在暫存鑰匙圈裡存、讀、改、刪（不碰登入鑰匙圈）。
    #[test]
    fn roundtrip_in_temp_keychain() {
        let dir = std::env::temp_dir().join(format!("pastes-kc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kc = dir.join("test.keychain-db");
        let kc_s = kc.to_string_lossy().to_string();
        let ok = std::process::Command::new("/usr/bin/security").args(["create-keychain", "-p", "pastes-test", &kc_s]).status().unwrap();
        assert!(ok.success());
        std::process::Command::new("/usr/bin/security").args(["unlock-keychain", "-p", "pastes-test", &kc_s]).status().unwrap();
        std::env::set_var("PASTES_KEYCHAIN", &kc_s);
        assert_eq!(get("openai"), None);
        set("openai", "sk-test-111").unwrap();
        assert_eq!(get("openai").as_deref(), Some("sk-test-111"));
        set("openai", "sk-test-222").unwrap();
        assert_eq!(get("openai").as_deref(), Some("sk-test-222"));
        assert_eq!(get("anthropic"), None);
        set("openai", "").unwrap();
        assert_eq!(get("openai"), None);
        assert!(set("openai", "bad key").is_err());
        std::env::remove_var("PASTES_KEYCHAIN");
        let _ = std::process::Command::new("/usr/bin/security").args(["delete-keychain", &kc_s]).status();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
