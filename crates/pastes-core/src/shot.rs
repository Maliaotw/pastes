//! 判斷一筆圖片是不是系統截圖。
//!
//! macOS 的 ⌃⇧⌘3、⌃⇧⌘4（或 ⇧⌘5 選「剪貼簿」）把截圖放到剪貼簿時，剪貼簿上只有圖片，
//! 沒有文字也沒有檔案；前景 App 多半還是原本的 App，所以要靠擷取端提供的線索
//! （截圖程式 screencaptureui 正在執行），或來源本身就是截圖程式。
//! 判斷錯了可以在面板用 ⌘K 手動改標記。

use crate::model::Capture;

/// 系統截圖相關程式的 bundle id。
pub const SCREENSHOT_BUNDLES: &[&str] = &[
    "com.apple.screencaptureui",
    "com.apple.screenshot.launcher",
    "com.apple.Screenshot",
    "com.apple.screencapture",
];

/// 截圖程式最後一次被看到在執行之後多久內，剪貼簿出現的純圖片仍算截圖（毫秒）。
///
/// ⌃⇧⌘4 框選時 screencaptureui 一直開著，放開滑鼠、圖片寫進剪貼簿後它馬上結束；
/// 監看每 250ms 才讀一次剪貼簿，讀的時候它常常已經不在了。所以監看每次都記下「最後看到它的時間」，
/// 圖片在這段時間內出現就算截圖。
pub const HINT_WINDOW_MS: i64 = 3000;

/// 截圖線索：截圖程式現在正在執行，或在 `HINT_WINDOW_MS` 內執行過。
pub fn tool_recently_running(running_now: bool, last_seen_ms: Option<i64>, now_ms: i64) -> bool {
    running_now || last_seen_ms.is_some_and(|t| now_ms >= t && now_ms - t <= HINT_WINDOW_MS)
}

pub fn is_screenshot_source(bundle: Option<&str>) -> bool {
    bundle.is_some_and(|b| SCREENSHOT_BUNDLES.iter().any(|s| s.eq_ignore_ascii_case(b)))
}

/// 只有圖片：有圖、沒有檔案、沒有文字（或只有空白）。
pub fn image_only(cap: &Capture) -> bool {
    cap.image.is_some() && cap.files.is_empty() && cap.text.as_deref().map(str::trim).unwrap_or("").is_empty()
}

pub fn is_screenshot(cap: &Capture) -> bool {
    image_only(cap) && (cap.screenshot_hint || is_screenshot_source(cap.source.bundle_id.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AppInfo, ImageData};

    fn img() -> Option<ImageData> {
        Some(ImageData { bytes: vec![1, 2, 3], format: "png".into() })
    }

    #[test]
    fn tool_seen_a_moment_ago_still_counts() {
        assert!(tool_recently_running(true, None, 10_000), "正在執行");
        assert!(tool_recently_running(false, Some(9_800), 10_000), "放開滑鼠後截圖程式已結束，0.2 秒前還在");
        assert!(tool_recently_running(false, Some(7_000), 10_000), "剛好 3 秒");
        assert!(!tool_recently_running(false, Some(6_999), 10_000), "超過 3 秒不算");
        assert!(!tool_recently_running(false, None, 10_000), "從沒看到過");
        assert!(!tool_recently_running(false, Some(11_000), 10_000), "時間倒退（改系統時間）不算");
    }

    #[test]
    fn needs_image_only_and_a_hint() {
        let mut c = Capture { image: img(), ..Default::default() };
        assert!(!is_screenshot(&c), "沒有線索的純圖片不算截圖（可能是瀏覽器複製圖片）");
        c.screenshot_hint = true;
        assert!(is_screenshot(&c));
        c.text = Some("https://example.com/a.png".into());
        assert!(!is_screenshot(&c), "附了網址的是複製圖片，不是截圖");
        let c = Capture { image: img(), source: AppInfo { bundle_id: Some("com.apple.screencaptureui".into()), name: None }, ..Default::default() };
        assert!(is_screenshot(&c));
        let c = Capture { image: img(), files: vec!["/tmp/a.png".into()], screenshot_hint: true, ..Default::default() };
        assert!(!is_screenshot(&c), "Finder 複製的檔案不算");
    }
}
