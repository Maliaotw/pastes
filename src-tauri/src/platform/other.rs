//! macOS 以外（目前只用來在 Linux 上開發與測試）：用 arboard 輪詢剪貼簿。
//! 第一期只支援 macOS；Windows 與 Linux 的正式支援在第三期。

use super::Frontmost;
use anyhow::{anyhow, Result};
use pastes_core::{AppInfo, Capture, ClipPayload, ImageData};
use std::sync::Mutex;

static STATE: Mutex<(u64, i64)> = Mutex::new((0, 0));

fn fingerprint(c: &Capture) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    c.text.hash(&mut h);
    if let Some(i) = &c.image {
        i.bytes.len().hash(&mut h);
        i.bytes.iter().step_by(997).for_each(|b| b.hash(&mut h));
    }
    h.finish()
}

fn read_raw() -> Capture {
    let mut cap = Capture { types: vec!["text/plain".into()], ..Default::default() };
    if let Ok(mut cb) = arboard::Clipboard::new() {
        cap.text = cb.get_text().ok();
        if cap.text.is_none() {
            if let Ok(img) = cb.get_image() {
                let w = img.width as u32;
                let h = img.height as u32;
                if let Some(buf) = image::RgbaImage::from_raw(w, h, img.bytes.into_owned()) {
                    let mut out = std::io::Cursor::new(Vec::new());
                    if buf.write_to(&mut out, image::ImageFormat::Png).is_ok() {
                        cap.image = Some(ImageData { bytes: out.into_inner(), format: "png".into() });
                    }
                }
            }
        }
    }
    cap
}

/// 內容一變就加一，模擬 macOS 的 changeCount。
pub fn change_count() -> i64 {
    let fp = fingerprint(&read_raw());
    let mut st = STATE.lock().unwrap();
    if st.0 != fp {
        st.0 = fp;
        st.1 += 1;
    }
    st.1
}

pub fn read_capture() -> Capture {
    read_raw()
}

pub fn frontmost() -> Option<Frontmost> {
    Some(Frontmost { app: AppInfo { bundle_id: None, name: Some("unknown".into()) }, pid: 0, is_self: false })
}

pub fn write(p: &ClipPayload, _plain: bool) -> Result<i64> {
    let mut cb = arboard::Clipboard::new().map_err(|e| anyhow!("{e}"))?;
    if let (Some(png), true) = (&p.png, p.text.is_none()) {
        let img = image::load_from_memory(png)?.to_rgba8();
        cb.set_image(arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: img.into_raw().into() })
            .map_err(|e| anyhow!("{e}"))?;
    } else {
        cb.set_text(p.text.clone().unwrap_or_default()).map_err(|e| anyhow!("{e}"))?;
    }
    Ok(change_count())
}

pub fn activate(_pid: i32) {}

pub fn post_paste() -> Result<()> {
    Err(anyhow!("這個平台還不支援自動貼上"))
}

pub fn fatal_dialog(title: &str, message: &str) {
    eprintln!("[pastes] {title}：{message}");
}

pub fn accessibility_trusted() -> bool {
    false
}

pub fn request_accessibility() {}

pub const SELF_BUNDLE: &str = "tw.maliao.pastes";

// ---------- 第二期 ----------

pub fn screenshot_tool_running() -> bool {
    false
}

/// 開發用：有安裝 tesseract 指令時用它辨識（雲端測試流程用），正式支援只有 macOS 的 Vision。
pub fn ocr_engine() -> Option<&'static str> {
    which("tesseract").map(|_| "tesseract")
}

fn which(cmd: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|p| p.join(cmd)).find(|p| p.is_file()))
}

pub fn ocr(path: &std::path::Path) -> Result<String> {
    let bin = which("tesseract").ok_or_else(|| anyhow!("沒有可用的文字辨識"))?;
    let langs = std::process::Command::new(&bin).arg("--list-langs").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let wanted: Vec<&str> = ["chi_tra", "chi_sim", "eng"].into_iter().filter(|l| langs.lines().any(|x| x.trim() == *l)).collect();
    let mut cmd = std::process::Command::new(&bin);
    cmd.arg(path).arg("stdout");
    if !wanted.is_empty() {
        cmd.arg("-l").arg(wanted.join("+"));
    }
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(anyhow!("tesseract 失敗：{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    // tesseract 會在中文字之間插空白，去掉讓搜尋比較準
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    Ok(squeeze_cjk_spaces(&text))
}

fn squeeze_cjk_spaces(s: &str) -> String {
    let is_cjk = |c: char| ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{ff00}'..='\u{ffef}').contains(&c) || ('\u{3000}'..='\u{303f}').contains(&c);
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' && i > 0 && i + 1 < chars.len() && is_cjk(chars[i - 1]) && is_cjk(chars[i + 1]) {
            continue;
        }
        out.push(c);
    }
    out.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

pub const LEVEL_PIN: isize = 3;

/// 只有 macOS 需要額外設定面板視窗。
pub fn prepare_panel(_win: &tauri::WebviewWindow) {}

pub fn panel_state(_win: &tauri::WebviewWindow) -> String {
    String::new()
}

pub fn panel_is_nonactivating(_win: &tauri::WebviewWindow) -> bool {
    false
}

pub fn make_key_without_activating(_win: &tauri::WebviewWindow) {}

pub fn screen_capture_allowed() -> bool {
    false
}

pub fn request_screen_capture() {}

pub fn window_rects() -> Vec<(f64, f64, f64, f64)> {
    Vec::new()
}
