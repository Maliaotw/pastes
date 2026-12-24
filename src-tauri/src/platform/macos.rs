//! macOS：NSPasteboard 讀寫、前景 App、模擬 ⌘V、輔助使用權限。
//!
//! 這個檔案只能在 Mac 上真正執行。雲端環境只做 `cargo check --target aarch64-apple-darwin`
//! 確認能編譯，行為要在 Mac 上照 README 的驗收步驟測。
#![allow(unused_unsafe)]

use super::Frontmost;
use anyhow::{anyhow, Result};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, MainThreadOnly};
use objc2_app_kit::{NSApplicationActivationOptions, NSPanel, NSPasteboard, NSPasteboardItem, NSPasteboardWriting, NSResponder, NSRunningApplication, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace};
use objc2_foundation::NSObject;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNumber, NSString, NSURL};
use pastes_core::{AppInfo, Capture, ClipPayload, ImageData};
use std::ffi::c_void;

const T_STRING: &str = "public.utf8-plain-text";
const T_HTML: &str = "public.html";
const T_RTF: &str = "public.rtf";
const T_PNG: &str = "public.png";
const T_TIFF: &str = "public.tiff";
const T_FILE_URL: &str = "public.file-url";
/// nspasteboard.org 的慣例：寫入者標上自己的 bundle id，其他剪貼簿工具可以用來辨識來源。
const T_SOURCE: &str = "org.nspasteboard.source";
pub const SELF_BUNDLE: &str = "tw.maliao.pastes";

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// 平常是系統剪貼簿。驗證時設 `PASTES_PASTEBOARD=<名稱>` 改用具名的剪貼簿：
/// 測試寫入的內容不會蓋掉使用者的剪貼簿，也不會被使用者正在用的 pastes 記錄。
fn pasteboard() -> Retained<NSPasteboard> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    match NAME.get_or_init(|| std::env::var("PASTES_PASTEBOARD").ok().filter(|s| !s.is_empty())) {
        Some(name) => unsafe { NSPasteboard::pasteboardWithName(&ns(name)) },
        None => unsafe { NSPasteboard::generalPasteboard() },
    }
}

pub fn change_count() -> i64 {
    unsafe { pasteboard().changeCount() as i64 }
}

fn data_for(pb: &NSPasteboard, ty: &str) -> Option<Vec<u8>> {
    unsafe { pb.dataForType(&ns(ty)) }.map(|d| d.to_vec()).filter(|d| !d.is_empty())
}

pub fn read_capture() -> Capture {
    let pb = pasteboard();
    let mut cap = Capture::default();
    if let Some(types) = unsafe { pb.types() } {
        cap.types = types.iter().map(|t| t.to_string()).collect();
    }
    let has = |t: &str| cap.types.iter().any(|x| x == t);

    // 密碼管理器標成機密的內容：連讀都不讀，直接交給隱私判斷略過
    if cap.types.iter().any(|t| pastes_core::privacy::CONCEALED_TYPES.iter().any(|c| c.eq_ignore_ascii_case(t))) {
        return cap;
    }

    // 自己寫進去的就不再記一次（貼上時已經更新過時間）
    if has(T_SOURCE) {
        if let Some(src) = unsafe { pb.stringForType(&ns(T_SOURCE)) } {
            if src.to_string() == SELF_BUNDLE {
                cap.types.push("tw.maliao.pastes.self".into());
                return cap;
            }
        }
    }

    // 檔案：每個 pasteboard item 一個 file-url
    if has(T_FILE_URL) {
        if let Some(items) = unsafe { pb.pasteboardItems() } {
            for item in items.iter() {
                if let Some(url) = unsafe { item.stringForType(&ns(T_FILE_URL)) } {
                    if let Some(u) = unsafe { NSURL::URLWithString(&url) } {
                        if let Some(p) = unsafe { u.path() } {
                            cap.files.push(p.to_string());
                        }
                    }
                }
            }
        }
    }
    if let Some(s) = unsafe { pb.stringForType(&ns(T_STRING)) } {
        cap.text = Some(s.to_string());
    }
    if cap.files.is_empty() {
        if let Some(png) = data_for(&pb, T_PNG) {
            cap.image = Some(ImageData { bytes: png, format: "png".into() });
        } else if let Some(tiff) = data_for(&pb, T_TIFF) {
            cap.image = Some(ImageData { bytes: tiff, format: "tiff".into() });
        }
        // 文字和圖片同時存在時（例如從試算表複製儲存格）由核心決定存哪一種，所以格式都讀
        if cap.text.is_some() {
            cap.html = data_for(&pb, T_HTML);
            cap.rtf = data_for(&pb, T_RTF);
        }
    }
    cap.raw = read_raw(&pb);
    cap
}

/// 剪貼簿原樣：每個項目的每種格式。Excel 一次複製很大的範圍時，讀所有格式會逼它當場產生，
/// 可能要好幾秒，所以量時間，超過 1 秒記在 log。
fn read_raw(pb: &NSPasteboard) -> Vec<Vec<(String, Vec<u8>)>> {
    let t0 = std::time::Instant::now();
    let mut out = Vec::new();
    let Some(items) = (unsafe { pb.pasteboardItems() }) else { return out };
    for item in items.iter() {
        let mut formats = Vec::new();
        for ty in unsafe { item.types() }.iter() {
            let name = ty.to_string();
            if !pastes_core::model::keep_raw_type(&name) {
                continue;
            }
            if let Some(d) = unsafe { item.dataForType(&ty) } {
                formats.push((name, d.to_vec()));
            }
        }
        out.push(formats);
    }
    let ms = t0.elapsed().as_millis();
    if ms > 1000 {
        let total: usize = out.iter().flatten().map(|(_, d)| d.len()).sum();
        eprintln!("[pastes] 讀剪貼簿原樣花了 {ms} ms（{} 個項目、{:.1} MB）", out.len(), total as f64 / 1_048_576.0);
    }
    out
}

pub fn frontmost() -> Option<Frontmost> {
    let app = unsafe { NSWorkspace::sharedWorkspace().frontmostApplication() }?;
    let pid = unsafe { app.processIdentifier() };
    let bundle_id = unsafe { app.bundleIdentifier() }.map(|s| s.to_string());
    let name = unsafe { app.localizedName() }.map(|s| s.to_string());
    let is_self = pid as u32 == std::process::id() || bundle_id.as_deref() == Some(SELF_BUNDLE);
    Some(Frontmost { app: AppInfo { bundle_id, name }, pid, is_self })
}

fn png_to_tiff(png: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(png).ok()?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Tiff).ok()?;
    Some(out.into_inner())
}

/// 把一筆紀錄寫回剪貼簿。`plain` 只寫純文字。回傳寫入後的 changeCount。
pub fn write(p: &ClipPayload, plain: bool) -> Result<i64> {
    let pb = pasteboard();
    unsafe { pb.clearContents() };
    let ok = if !p.raw.is_empty() && !plain {
        // 照原樣放回每個項目的每種格式（格式相容）；來源標記放在第一個項目
        let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = p
            .raw
            .iter()
            .enumerate()
            .map(|(i, formats)| {
                let item = unsafe { NSPasteboardItem::new() };
                for (ty, data) in formats {
                    unsafe { item.setData_forType(&NSData::with_bytes(data), &ns(ty)) };
                }
                if i == 0 {
                    unsafe { item.setString_forType(&ns(SELF_BUNDLE), &ns(T_SOURCE)) };
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        let arr = NSArray::from_retained_slice(&items);
        unsafe { pb.writeObjects(&arr) }
    } else if !p.files.is_empty() && !plain {
        let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = p
            .files
            .iter()
            .map(|path| {
                let item = unsafe { NSPasteboardItem::new() };
                let url = unsafe { NSURL::fileURLWithPath(&ns(path)) };
                if let Some(abs) = unsafe { url.absoluteString() } {
                    unsafe { item.setString_forType(&abs, &ns(T_FILE_URL)) };
                }
                unsafe { item.setString_forType(&ns(path), &ns(T_STRING)) };
                unsafe { item.setString_forType(&ns(SELF_BUNDLE), &ns(T_SOURCE)) };
                ProtocolObject::from_retained(item)
            })
            .collect();
        let arr = NSArray::from_retained_slice(&items);
        unsafe { pb.writeObjects(&arr) }
    } else if let (Some(png), false) = (&p.png, plain) {
        let mut ok = unsafe { pb.setData_forType(Some(&NSData::with_bytes(png)), &ns(T_PNG)) };
        if let Some(tiff) = png_to_tiff(png) {
            ok |= unsafe { pb.setData_forType(Some(&NSData::with_bytes(&tiff)), &ns(T_TIFF)) };
        }
        ok
    } else {
        // 純文字也用原樣裡的那份（結尾換行、CRLF 都跟原本一樣）
        let raw_text = p.raw.first().and_then(|f| f.iter().find(|(t, _)| t == T_STRING)).and_then(|(_, d)| String::from_utf8(d.clone()).ok());
        let text = raw_text.or_else(|| p.text.clone()).unwrap_or_default();
        let ok = unsafe { pb.setString_forType(&ns(&text), &ns(T_STRING)) };
        if !plain {
            if let Some(html) = &p.html {
                unsafe { pb.setData_forType(Some(&NSData::with_bytes(html)), &ns(T_HTML)) };
            }
            if let Some(rtf) = &p.rtf {
                unsafe { pb.setData_forType(Some(&NSData::with_bytes(rtf)), &ns(T_RTF)) };
            }
        }
        ok
    };
    if (p.files.is_empty() || plain) && (p.raw.is_empty() || plain) {
        unsafe { pb.setString_forType(&ns(SELF_BUNDLE), &ns(T_SOURCE)) };
    }
    if !ok {
        return Err(anyhow!("寫入剪貼簿失敗"));
    }
    Ok(change_count())
}

pub fn activate(pid: i32) {
    if let Some(app) = unsafe { NSRunningApplication::runningApplicationWithProcessIdentifier(pid) } {
        #[allow(deprecated)]
        unsafe {
            app.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps)
        };
    }
}

/// 讓快速面板也能出現在全螢幕 App 的畫面上。
///
/// 全螢幕 App 佔自己的 Space。Tauri 的 `visibleOnAllWorkspaces` 只設 CanJoinAllSpaces，加上
/// FullScreenAuxiliary 後 CI 量到面板 visible、也成了 key window，但 isOnActiveSpace 仍是 false
/// （被放在別的 Space，tauri-apps/tauri#9557）。alwaysOnTop 給的 NSFloatingWindowLevel 也比全螢幕內容低。
///
/// `PASTES_PANEL_MODE` 可選做法（驗證腳本用來比較）：
/// - `join`：CanJoinAllSpaces + FullScreenAuxiliary
/// - `move`：MoveToActiveSpace + FullScreenAuxiliary（叫出時移到目前的 Space）
/// - `panel`（預設）：`move` 再把視窗換成 non-activating NSPanel，Spotlight、Raycast、Maccy 都是這種視窗
///
/// 層級一律設成 kCGScreenSaverWindowLevel（1000）。面板失焦就收起，不會一直蓋住別的東西。
/// 必須在主執行緒呼叫（Tauri 的 setup 就是）。
pub fn prepare_panel(win: &tauri::WebviewWindow) {
    let ptr = match win.ns_window() {
        Ok(p) if !p.is_null() => p,
        Ok(_) => return eprintln!("[pastes] 面板沒有 NSWindow，全螢幕 App 上可能叫不出來"),
        Err(e) => return eprintln!("[pastes] 取不到面板的 NSWindow（{e}），全螢幕 App 上可能叫不出來"),
    };
    let mut mode = std::env::var("PASTES_PANEL_MODE").unwrap_or_else(|_| "panel".into());
    if mode == "panel" {
        // 換 class 只改物件的 isa，記憶體不動：新 class 的實例不能比原本大，否則 NSPanel 自己的欄位
        // 會蓋到 tao 的 WindowState 或寫出範圍。不成立就退回 move。
        // 換掉後 tao 的 TaoWindow 覆寫（sendEvent 拖曳、setStyleMask 縮放鍵、依 focusable 決定能否成為
        // key window）不再生效；面板無邊框、不拖曳、不用 set_focusable，所以沒有影響。
        let panel_cls = PastesPanel::class();
        let cur = unsafe { object_getClass(ptr) };
        let (new_size, cur_size) = unsafe { (class_getInstanceSize((panel_cls as *const objc2::runtime::AnyClass).cast()), class_getInstanceSize(cur)) };
        if new_size <= cur_size {
            unsafe { object_setClass(ptr, (panel_cls as *const objc2::runtime::AnyClass).cast()) };
        } else {
            eprintln!("[pastes] NSPanel 實例比原本的視窗大（{new_size} > {cur_size}），不換成 NSPanel，改用 move");
            mode = "move".into();
        }
    }
    let ns: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
    let base = unsafe { ns.collectionBehavior() } & !(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::MoveToActiveSpace);
    let space = if mode == "join" { NSWindowCollectionBehavior::CanJoinAllSpaces } else { NSWindowCollectionBehavior::MoveToActiveSpace };
    unsafe {
        ns.setCollectionBehavior(base | space | NSWindowCollectionBehavior::FullScreenAuxiliary);
        ns.setLevel(K_CG_SCREEN_SAVER_WINDOW_LEVEL);
        if mode == "panel" {
            ns.setStyleMask(ns.styleMask() | NSWindowStyleMask::NonactivatingPanel);
            // NSPanel 預設 App 一失去 active 就自動藏起來；收起只交給我們自己的失焦處理
            let panel: &NSPanel = &*(ptr.cast::<NSPanel>());
            panel.setHidesOnDeactivate(false);
        }
    }
    eprintln!("[pastes] 面板模式 {mode}");
}

objc2::define_class!(
    // SAFETY：只覆寫兩個不碰實例變數的方法，沒有 Drop。
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PastesPanel"]
    struct PastesPanel;

    impl PastesPanel {
        /// 沒有標題列的 NSPanel 預設不能成為 key window，那樣打不了字。
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

#[link(name = "objc", kind = "dylib")]
extern "C" {
    fn object_setClass(obj: *mut c_void, cls: *const c_void) -> *const c_void;
    fn object_getClass(obj: *const c_void) -> *const c_void;
    fn class_getInstanceSize(cls: *const c_void) -> usize;
}

/// 面板現在是不是 non-activating NSPanel（叫出時不用啟動整個 App）。
pub fn panel_is_nonactivating(win: &tauri::WebviewWindow) -> bool {
    let Ok(ptr) = win.ns_window() else { return false };
    if ptr.is_null() {
        return false;
    }
    let ns: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
    unsafe { ns.styleMask() }.contains(NSWindowStyleMask::NonactivatingPanel)
}

/// 讓面板成為 key window 並放到最前面，不啟動整個 App（Spotlight 的做法）。
pub fn make_key_without_activating(win: &tauri::WebviewWindow) {
    let Ok(ptr) = win.ns_window() else { return };
    if ptr.is_null() {
        return;
    }
    let ns: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
    unsafe { ns.makeKeyAndOrderFront(None) };
}

const K_CG_SCREEN_SAVER_WINDOW_LEVEL: isize = 1000;

/// 診斷用：面板視窗目前的狀態（看得到嗎、在目前的 Space 嗎、是不是 key window、層級）。
pub fn panel_state(win: &tauri::WebviewWindow) -> String {
    let Ok(ptr) = win.ns_window() else { return "沒有 NSWindow".into() };
    if ptr.is_null() {
        return "沒有 NSWindow".into();
    }
    let ns: &NSWindow = unsafe { &*(ptr.cast::<NSWindow>()) };
    unsafe {
        format!(
            "visible={} onActiveSpace={} key={} level={} behavior={:#x} alpha={:.2} ignoresMouse={}",
            ns.isVisible(),
            ns.isOnActiveSpace(),
            ns.isKeyWindow(),
            ns.level(),
            ns.collectionBehavior().0,
            ns.alphaValue(),
            ns.ignoresMouseEvents()
        )
    }
}

// ---------- CoreGraphics / Accessibility FFI ----------

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, keycode: u16, key_down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

const K_CG_EVENT_SOURCE_STATE_COMBINED: i32 = 0;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
/// kVK_ANSI_V。用的是實體按鍵位置；Dvorak 等配置在第一期還沒處理（見 README 已知限制）。
const KEY_V: u16 = 9;

/// 送出 ⌘V 給目前的前景 App。需要輔助使用權限。
pub fn post_paste() -> Result<()> {
    if !accessibility_trusted() {
        return Err(anyhow!("沒有輔助使用權限"));
    }
    unsafe {
        let src = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_COMBINED);
        let down = CGEventCreateKeyboardEvent(src, KEY_V, true);
        let up = CGEventCreateKeyboardEvent(src, KEY_V, false);
        if down.is_null() || up.is_null() {
            return Err(anyhow!("無法建立按鍵事件"));
        }
        CGEventSetFlags(down, K_CG_EVENT_FLAG_MASK_COMMAND);
        CGEventSetFlags(up, K_CG_EVENT_FLAG_MASK_COMMAND);
        CGEventPost(K_CG_HID_EVENT_TAP, down);
        CGEventPost(K_CG_HID_EVENT_TAP, up);
        CFRelease(down);
        CFRelease(up);
        if !src.is_null() {
            CFRelease(src);
        }
    }
    Ok(())
}

/// 啟動就失敗時（例如資料庫打不開）用系統對話框說明原因。選單列 App 沒有視窗，不說的話使用者
/// 只會看到「點了沒反應」。在主執行緒、Tauri 啟動之前呼叫。
pub fn fatal_dialog(title: &str, message: &str) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSApplication};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns(title));
    alert.setInformativeText(&ns(message));
    alert.runModal();
}

pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// 跳出系統的「允許輔助使用」提示，並把 App 加進清單（使用者仍要自己打勾）。
pub fn request_accessibility() {
    let key = ns("AXTrustedCheckOptionPrompt");
    let value = NSNumber::new_bool(true);
    let dict: Retained<NSDictionary<NSString, NSNumber>> = NSDictionary::from_retained_objects(&[&*key], &[value]);
    unsafe {
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&dict) as *const c_void);
    }
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

// ---------- 第二期：截圖線索、圖片文字辨識、置頂視窗 ----------

/// 系統截圖程式（⌃⇧⌘4、⇧⌘5 的介面）是不是正在執行。截圖放進剪貼簿時它通常還開著，
/// 用來分辨「截圖」和「從網頁複製的圖片」。要在 Mac 上確認這個線索可靠，不可靠時可以手動改標記。
///
/// 驗證時可用 `PASTES_SCREENSHOT_BUNDLES=<bundle id,…>` 多加幾個當成截圖程式（verify-local.sh 用一個
/// 短暫執行的測試 App 模擬「截圖程式寫完剪貼簿就結束」）。
pub fn screenshot_tool_running() -> bool {
    static EXTRA: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let extra = EXTRA.get_or_init(|| {
        std::env::var("PASTES_SCREENSHOT_BUNDLES").map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
    });
    pastes_core::shot::SCREENSHOT_BUNDLES.iter().copied().chain(extra.iter().map(String::as_str)).any(|b| {
        let apps = unsafe { NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(b)) };
        apps.count() > 0
    })
}

pub fn ocr_engine() -> Option<&'static str> {
    Some("macOS Vision")
}

/// 用 macOS 內建的 Vision 辨識圖片裡的文字（繁中、簡中、英文），不需要網路。
/// 每一行一個結果，依 Vision 回傳的順序（大致由上到下）用換行接起來。
pub fn ocr(path: &std::path::Path) -> Result<String> {
    use objc2::AllocAnyThread;
    use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};
    let bytes = std::fs::read(path)?;
    objc2::rc::autoreleasepool(|_| {
        let data = NSData::with_bytes(&bytes);
        let opts: Retained<NSDictionary<NSString, objc2::runtime::AnyObject>> = NSDictionary::new();
        let handler = VNImageRequestHandler::initWithData_options(VNImageRequestHandler::alloc(), &data, &opts);
        let req = VNRecognizeTextRequest::new();
        req.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        req.setUsesLanguageCorrection(true);
        // 只設這台 Mac 支援的語言，設了不支援的語言整個請求會失敗
        let wanted = ["zh-Hant", "zh-Hans", "en-US"];
        if let Ok(supported) = unsafe { req.supportedRecognitionLanguagesAndReturnError() } {
            let sup: Vec<String> = supported.iter().map(|s| s.to_string()).collect();
            let langs: Vec<Retained<NSString>> = wanted.iter().filter(|w| sup.iter().any(|s| s == *w)).map(|w| ns(w)).collect();
            if !langs.is_empty() {
                req.setRecognitionLanguages(&NSArray::from_retained_slice(&langs));
            }
        }
        let base: Retained<VNRequest> = Retained::into_super(Retained::into_super(req.clone()));
        let reqs = NSArray::from_retained_slice(&[base]);
        handler.performRequests_error(&reqs).map_err(|e| anyhow!("文字辨識失敗：{}", e.localizedDescription()))?;
        let mut lines = Vec::new();
        if let Some(results) = req.results() {
            for obs in results.iter() {
                let cands = obs.topCandidates(1);
                if let Some(t) = cands.firstObject() {
                    lines.push(t.string().to_string());
                }
            }
        }
        Ok(lines.join("\n"))
    })
}

/// 讓視窗出現在所有桌面、也蓋在全螢幕 App 上面（快速面板與釘圖都用）。
///
/// Tauri 的 alwaysOnTop 在 macOS 上蓋不住全螢幕 App（tauri #9557）。這裡直接設 NSWindow 的
/// collectionBehavior（CanJoinAllSpaces + FullScreenAuxiliary）與視窗層級。pastes 是選單列 App
/// （Accessory），這個組合理論上可以出現在全螢幕 App 上，但要在 Mac 上驗證；不行就要改用 NSPanel。
/// 必須在主執行緒呼叫。
pub fn float_over_fullscreen(ns_window: *mut c_void, level: isize) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    if ns_window.is_null() {
        return;
    }
    let win: &NSWindow = unsafe { &*(ns_window as *const NSWindow) };
    let behavior = win.collectionBehavior()
        | NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary;
    win.setCollectionBehavior(behavior);
    win.setLevel(level);
    // 選單列 App 失去焦點時視窗預設不會收起，這裡明確設定，釘圖切到別的 App 時要留著
    win.setHidesOnDeactivate(false);
}

// ---------- 第三期：框選截圖 ----------

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
}

/// 有沒有「螢幕與系統錄音」權限（不會跳出詢問）。
pub fn screen_capture_allowed() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// 請系統詢問螢幕錄製權限（第一次會跳出對話框；之後要到系統設定打開）。
pub fn request_screen_capture() {
    unsafe {
        CGRequestScreenCaptureAccess();
    }
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        .spawn();
}

/// 螢幕上看得到的一般視窗（層級 0、不是 pastes 自己的），由前到後。座標是全域的邏輯像素（左上角原點）。
/// 讀視窗位置不需要權限。
pub fn window_rects() -> Vec<(f64, f64, f64, f64)> {
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    const ON_SCREEN_ONLY: u32 = 1 << 0;
    const EXCLUDE_DESKTOP: u32 = 1 << 4;
    let me = std::process::id() as i64;
    let raw = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0) };
    if raw.is_null() {
        return Vec::new();
    }
    // CFArray 與 NSArray 可以互換（toll-free bridged）；Retained::from_raw 接手 Copy 回傳的所有權
    let arr: Retained<NSArray<NSDictionary<NSString, objc2::runtime::AnyObject>>> =
        unsafe { Retained::from_raw(raw as *mut _).expect("CGWindowList") };
    let num = |d: &NSDictionary<NSString, objc2::runtime::AnyObject>, k: &str| -> Option<f64> {
        let v = d.objectForKey(&NSString::from_str(k))?;
        let n: &NSNumber = v.downcast_ref()?;
        Some(n.as_f64())
    };
    let mut out = Vec::new();
    for d in arr.iter() {
        if num(&d, "kCGWindowLayer") != Some(0.0) || num(&d, "kCGWindowOwnerPID").map(|p| p as i64) == Some(me) {
            continue;
        }
        let Some(b) = d.objectForKey(&NSString::from_str("kCGWindowBounds")) else { continue };
        let Some(b) = b.downcast_ref::<NSDictionary>() else { continue };
        let b: &NSDictionary<NSString, objc2::runtime::AnyObject> = unsafe { &*(b as *const NSDictionary as *const _) };
        let (Some(x), Some(y), Some(w), Some(h)) = (num(b, "X"), num(b, "Y"), num(b, "Width"), num(b, "Height")) else { continue };
        if w >= 40.0 && h >= 40.0 {
            out.push((x, y, w, h));
        }
    }
    out
}

/// 一般置頂（釘圖）與快速面板的視窗層級。
pub const LEVEL_PIN: isize = 3; // NSFloatingWindowLevel

#[cfg(test)]
mod tests {
    /// 在真的 Mac（CI 的 macos-15）上跑 Vision：辨識一張終端機截圖，再走和 App 一樣的遮蔽。
    #[test]
    fn vision_reads_fixture_and_redaction_masks_wrapped_token() {
        let png = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/verify/fixtures/wrapped_token.png");
        let text = super::ocr(&png).expect("Vision 應該能辨識");
        println!("Vision 辨識結果：{text:?}");
        assert!(text.contains("gh auth token"), "{text}");
        assert!(text.contains("echo done"), "{text}");
        let masked = pastes_core::redact::redact_wrapped(&text).text;
        assert!(!masked.contains("ghp_") && !masked.contains("Lp9Tv3"), "{masked}");
    }
}
