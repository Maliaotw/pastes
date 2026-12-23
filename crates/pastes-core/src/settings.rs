use crate::privacy::DEFAULT_EXCLUDED_APPS;
use serde::{Deserialize, Serialize};

/// 使用者設定，整份以 JSON 存在 settings 表的 "app" 這一列。
/// 新增欄位時一定要給預設值，舊資料庫讀進來才不會失敗。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// 叫出快速面板的快捷鍵，Tauri global-shortcut 格式。
    pub hotkey: String,
    /// 保留天數，0 表示永久。釘選的不受限制。
    pub retention_days: u32,
    pub excluded_apps: Vec<String>,
    /// 單張圖片原圖上限（MB），超過只留縮圖。
    pub max_image_mb: u32,
    /// 每晚自動產生日報。
    pub summary_auto: bool,
    /// 每晚產生的時間，HH:MM。
    pub summary_time: String,
    pub summary_model: String,
    /// 日報資料夾，空字串表示 ~/Documents/pastes-daily。
    pub summary_out_dir: String,
    /// python3 路徑，空字串表示自動尋找。
    pub python_path: String,
    /// 面板裡顯示的筆數。
    pub panel_limit: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hotkey: "Shift+CommandOrControl+V".into(),
            retention_days: 90,
            excluded_apps: DEFAULT_EXCLUDED_APPS.iter().map(|s| s.to_string()).collect(),
            max_image_mb: 20,
            summary_auto: true,
            summary_time: "23:50".into(),
            summary_model: "qwen2.5:7b".into(),
            summary_out_dir: String::new(),
            python_path: String::new(),
            panel_limit: 200,
        }
    }
}

impl Settings {
    /// 讀進來之後整理不合理的值。
    pub fn sanitized(mut self) -> Self {
        if self.hotkey.trim().is_empty() {
            self.hotkey = Settings::default().hotkey;
        }
        if self.max_image_mb == 0 {
            self.max_image_mb = 1;
        }
        if self.panel_limit < 20 {
            self.panel_limit = 20;
        }
        if parse_hhmm(&self.summary_time).is_none() {
            self.summary_time = "23:50".into();
        }
        self.excluded_apps.retain(|s| !s.trim().is_empty());
        self
    }
}

pub fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_json_gets_defaults() {
        let s: Settings = serde_json::from_str(r#"{"retention_days": 30}"#).unwrap();
        assert_eq!(s.retention_days, 30);
        assert_eq!(s.summary_time, "23:50");
        assert!(!s.excluded_apps.is_empty());
    }

    #[test]
    fn sanitize() {
        let s = Settings { summary_time: "25:99".into(), hotkey: " ".into(), panel_limit: 1, ..Default::default() }.sanitized();
        assert_eq!(s.summary_time, "23:50");
        assert_eq!(s.panel_limit, 20);
        assert!(!s.hotkey.trim().is_empty());
        assert_eq!(parse_hhmm("7:05"), Some((7, 5)));
    }
}
