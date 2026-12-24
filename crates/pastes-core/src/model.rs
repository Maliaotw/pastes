use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Code,
    Link,
    Image,
    File,
    Color,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Code => "code",
            Kind::Link => "link",
            Kind::Image => "image",
            Kind::File => "file",
            Kind::Color => "color",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "text" => Kind::Text,
            "code" => Kind::Code,
            "link" => Kind::Link,
            "image" => Kind::Image,
            "file" => Kind::File,
            "color" => Kind::Color,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => "文字",
            Kind::Code => "程式碼",
            Kind::Link => "連結",
            Kind::Image => "圖片",
            Kind::File => "檔案",
            Kind::Color => "顏色",
        }
    }
}

/// 複製當下的前景 App。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct AppInfo {
    pub bundle_id: Option<String>,
    pub name: Option<String>,
}

/// 圖片原始資料，`format` 是 png、tiff、jpeg 等。
#[derive(Clone, Debug)]
pub struct ImageData {
    pub bytes: Vec<u8>,
    pub format: String,
}

/// 擷取端讀到的一次剪貼簿變化。和平台無關：macOS 端把 NSPasteboard 轉成這個結構。
#[derive(Clone, Debug, Default)]
pub struct Capture {
    /// 剪貼簿上的所有格式（UTI），用來判斷機密格式。
    pub types: Vec<String>,
    pub text: Option<String>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub image: Option<ImageData>,
    /// 檔案的絕對路徑。
    pub files: Vec<String>,
    pub source: AppInfo,
    /// 毫秒時間戳（UTC）。
    pub at_ms: i64,
    /// 擷取端判斷「這時候系統截圖程式正在執行」，例如 macOS 的 screencaptureui。
    /// 只是線索，最後由 shot::is_screenshot 決定。
    pub screenshot_hint: bool,
}

impl Capture {
    /// 同時有文字與圖片時，要當成圖片還是文字。
    ///
    /// 試算表、簡報、文件複製時常會附一張預覽圖，使用者要的是文字；
    /// 瀏覽器「複製圖片」常附上圖片網址，使用者要的是圖片。
    /// 規則：有檔案就是檔案；沒有文字就是圖片；文字只有一行且像網址或路徑（沒有空白）時是圖片；其他是文字。
    pub fn prefers_image(&self) -> bool {
        if self.image.is_none() || !self.files.is_empty() {
            return false;
        }
        let Some(t) = self.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { return true };
        !t.contains('\n') && !t.contains(char::is_whitespace) && (t.contains("://") || t.starts_with('/'))
    }

    pub fn is_empty(&self) -> bool {
        self.text.as_deref().map(str::trim).unwrap_or("").is_empty() && self.image.is_none() && self.files.is_empty()
    }
}

/// 給介面用的一筆紀錄。敏感內容已經遮蔽過，原文要另外呼叫 reveal。
#[derive(Serialize, Clone, Debug)]
pub struct ClipView {
    pub id: i64,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub body_truncated: bool,
    pub char_count: usize,
    pub redacted: bool,
    pub redact_label: Option<String>,
    pub source_app: Option<String>,
    pub source_bundle: Option<String>,
    pub first_seen: i64,
    pub last_seen: i64,
    pub copy_count: i64,
    pub pinned: bool,
    /// 釘選的第幾筆（1 到 9），可用 ⌘1 到 ⌘9 貼上。
    pub pin_slot: Option<u8>,
    pub image: Option<ImageView>,
    pub files: Vec<String>,
    pub has_rich: bool,
    /// 系統截圖（圖片的一種）。可以手動改標記。
    pub shot: bool,
    /// 圖片辨識出的文字；含敏感字串時已遮蔽，原文用 reveal_ocr 拿。
    pub ocr: Option<String>,
    pub ocr_redacted: bool,
    /// 圖片文字辨識的狀態：None 表示還沒辨識，done、empty（沒有字）、failed、skipped（沒有原圖或關閉了）。
    pub ocr_status: Option<String>,
    /// 釘選分組；None 表示未分組。
    pub pin_group: Option<i64>,
    pub pin_group_name: Option<String>,
    /// 使用者寫在這一筆上的備註（第四期）。
    pub note: Option<String>,
    pub note_at: Option<i64>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ImageView {
    /// 原圖路徑；超過大小上限時為 None，只留縮圖。
    pub path: Option<String>,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    pub bytes: i64,
}

/// 一筆紀錄的完整資料，用來寫回剪貼簿。
#[derive(Clone, Debug, Default)]
pub struct ClipPayload {
    pub kind: Option<Kind>,
    pub text: Option<String>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub png: Option<Vec<u8>>,
    pub files: Vec<String>,
}
