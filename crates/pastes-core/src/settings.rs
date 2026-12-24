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
    /// 日報用的模型服務：ollama（本機，預設）、openai（OpenAI 相容 API）、anthropic（Claude）。
    pub llm_provider: String,
    /// 服務網址，空字串表示用這種服務的預設網址（見 llm::default_base_url）。
    pub llm_base_url: String,
    /// 允許把剪貼簿內容送到雲端模型（不是本機或內網的網址）。預設關。
    pub llm_allow_cloud: bool,
    /// 看圖模型（描述圖片與截圖），和日報用同一個服務；空字串表示不描述。
    pub vision_model: String,
    /// 日報資料夾，空字串表示 ~/Documents/pastes-daily。
    pub summary_out_dir: String,
    /// python3 路徑，空字串表示自動尋找。
    pub python_path: String,
    /// 面板裡顯示的筆數。
    pub panel_limit: u32,
    /// 記錄但不總結的 App：照常記錄、可以搜尋，但不寫進日報。比對規則和 excluded_apps 相同。
    pub no_summary_apps: Vec<String>,
    /// 圖片文字辨識（macOS 用內建的 Vision，不需要網路）。
    pub ocr_enabled: bool,
    /// 每日總結的做法：auto（先直接總結，要點帶來源編號的比例低於八成時改用 cluster）、direct、cluster（先分群再總結）。
    pub summary_strategy: String,
    /// 框選截圖的快捷鍵（第三期），空字串表示不用快捷鍵。
    pub capture_hotkey: String,
    /// 把剪貼簿現在的內容釘到螢幕的快捷鍵（第三期），空字串表示不用。
    pub pin_clipboard_hotkey: String,
    /// 截圖按 ⌘S 存檔的資料夾，空字串表示桌面。
    pub capture_save_dir: String,
    /// 已經走完首次啟動引導。
    pub onboarded: bool,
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
            llm_provider: "ollama".into(),
            llm_base_url: String::new(),
            llm_allow_cloud: false,
            vision_model: String::new(),
            summary_out_dir: String::new(),
            python_path: String::new(),
            panel_limit: 200,
            no_summary_apps: Vec::new(),
            ocr_enabled: true,
            summary_strategy: "auto".into(),
            capture_hotkey: "Control+Shift+CommandOrControl+A".into(),
            pin_clipboard_hotkey: "F3".into(),
            capture_save_dir: String::new(),
            onboarded: false,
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
        self.no_summary_apps.retain(|s| !s.trim().is_empty());
        if !crate::llm::PROVIDERS.contains(&self.llm_provider.as_str()) {
            self.llm_provider = "ollama".into();
        }
        self.llm_base_url = self.llm_base_url.trim().to_string();
        self.vision_model = self.vision_model.trim().to_string();
        self.capture_hotkey = self.capture_hotkey.trim().to_string();
        self.pin_clipboard_hotkey = self.pin_clipboard_hotkey.trim().to_string();
        if !matches!(self.summary_strategy.as_str(), "auto" | "direct" | "cluster") {
            self.summary_strategy = "auto".into();
        }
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
        assert!(s.ocr_enabled && !s.onboarded && s.no_summary_apps.is_empty());
        assert_eq!(s.summary_strategy, "auto");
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
