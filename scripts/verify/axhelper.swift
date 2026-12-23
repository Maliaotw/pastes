// pastes 驗證用的小工具：送按鍵、讀寫剪貼簿、看視窗、用輔助使用 API 按按鈕與選單。
// 只在驗證腳本（scripts/verify/verify-macos.sh）裡用，不會打包進 App。
//
//   swiftc -O scripts/verify/axhelper.swift -o build/axhelper
//   axhelper trusted                       這個程式有沒有輔助使用權限
//   axhelper key shift+cmd+v               送一個按鍵（可用 + 組合 shift cmd ctrl alt）
//   axhelper type 報表                     打一串字（Unicode，不經輸入法）
//   axhelper frontmost                     前景 App 的 bundle id
//   axhelper activate com.apple.TextEdit   把 App 切到前景
//   axhelper policy tw.maliao.pastes       App 的 activationPolicy（regular/accessory/prohibited）
//   axhelper windows pastes                列出某個 App 在目前畫面上的視窗
//   axhelper latency 10                    送 ⇧⌘V 量到 pastes 面板出現在畫面上的毫秒數
//   axhelper pbtypes | pbtext              目前剪貼簿的格式 / 純文字
//   axhelper pbset-concealed 文字          寫入標成機密的文字（模擬 1Password）
//   axhelper pbset-files 路徑...           寫入檔案（跟 Finder ⌘C 一樣是 file URL）
//   axhelper pbset-html '<b>粗</b>' 粗     寫入 HTML 與純文字
//   axhelper ax-text com.apple.TextEdit    讀前景文件的文字
//   axhelper ax-bold com.apple.TextEdit    文件裡有沒有粗體字
//   axhelper ax-press tw.maliao.pastes 現在產生      按網頁或視窗裡標題相符的按鈕
//   axhelper ax-find tw.maliao.pastes 連不到 Ollama  找畫面上有沒有包含這段字的元素
//   axhelper ax-fullscreen com.apple.TextEdit        把前景視窗切成全螢幕
//   axhelper tray tw.maliao.pastes 暫停記錄 30 分鐘   點選單列圖示，再依序點選單項目
//   axhelper tray-titles tw.maliao.pastes            列出選單列選單的所有項目

import AppKit
import ApplicationServices
import Foundation
import Vision

func die(_ msg: String) -> Never {
    FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
    exit(1)
}

let args = Array(CommandLine.arguments.dropFirst())
guard let cmd = args.first else { die("usage: axhelper <command> ...") }
let rest = Array(args.dropFirst())

// ---------- 按鍵 ----------

let keyCodes: [String: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
    "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
    "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
    "n": 45, "m": 46, "return": 36, "enter": 36, "tab": 48, "space": 49, "delete": 51, "backspace": 51,
    "esc": 53, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126,
]

func postKey(_ spec: String) {
    var flags: CGEventFlags = []
    var key = ""
    for part in spec.lowercased().split(separator: "+").map(String.init) {
        switch part {
        case "shift": flags.insert(.maskShift)
        case "cmd", "command": flags.insert(.maskCommand)
        case "ctrl", "control": flags.insert(.maskControl)
        case "alt", "opt", "option": flags.insert(.maskAlternate)
        default: key = part
        }
    }
    guard let code = keyCodes[key] else { die("不認得的按鍵：\(key)") }
    // 用私有的事件來源，每個事件都明確設定修飾鍵：共用的系統狀態會把上一次的 ⌘ 帶到下一個按鍵
    let src = CGEventSource(stateID: .privateState)
    let down = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true)!
    let up = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false)!
    down.flags = flags
    up.flags = flags
    down.post(tap: .cghidEventTap)
    usleep(15_000)
    up.post(tap: .cghidEventTap)
    usleep(40_000)
}

func typeText(_ s: String) {
    let src = CGEventSource(stateID: .privateState)
    for ch in s {
        let units = Array(String(ch).utf16)
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: down)!
            e.flags = []
            e.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            e.post(tap: .cghidEventTap)
            usleep(12_000)
        }
    }
    usleep(60_000)
}

// ---------- App 與視窗 ----------

func app(_ bundle: String) -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: bundle).first
}

func onscreenWindows(owner: String) -> [[String: Any]] {
    guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else { return [] }
    return list.filter { ($0[kCGWindowOwnerName as String] as? String) == owner }
}

/// 快速面板是 pastes 唯一 760×480 左右、沒有標題列的視窗；用大小分辨，選單列的圖示也算 pastes 的視窗。
func panelOnscreen() -> Bool {
    onscreenWindows(owner: "pastes").contains { w in
        guard let b = w[kCGWindowBounds as String] as? [String: Any], let width = b["Width"] as? Double, let height = b["Height"] as? Double else { return false }
        return width >= 600 && height >= 300 && width <= 900
    }
}

func click(_ x: Double, _ y: Double) {
    let src = CGEventSource(stateID: .privateState)
    let p = CGPoint(x: x, y: y)
    for t in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let e = CGEvent(mouseEventSource: src, mouseType: t, mouseCursorPosition: p, mouseButton: .left)!
        e.post(tap: .cghidEventTap)
        usleep(60_000)
    }
}

/// 選單列上 pastes 的圖示：pastes 擁有、在選單列高度（y < 40）、寬度小於 80 的視窗。
func statusItemCenter() -> CGPoint? {
    for w in onscreenWindows(owner: "pastes") {
        guard let b = w[kCGWindowBounds as String] as? [String: Any], let x = b["X"] as? Double, let y = b["Y"] as? Double,
              let width = b["Width"] as? Double, let height = b["Height"] as? Double else { continue }
        if y < 40 && width < 80 && height < 40 { return CGPoint(x: x + width / 2, y: y + height / 2) }
    }
    return nil
}

// ---------- 剪貼簿 ----------

let pb = NSPasteboard.general

// ---------- 輔助使用 ----------

func axApp(_ bundle: String) -> AXUIElement {
    guard let a = app(bundle) else { die("\(bundle) 沒有在執行") }
    let el = AXUIElementCreateApplication(a.processIdentifier)
    // 請 WebKit 把網頁內容放進輔助使用樹（macOS 26 上沒設時 Tauri 視窗裡的網頁是空的）
    AXUIElementSetAttributeValue(el, "AXManualAccessibility" as CFString, kCFBooleanTrue)
    return el
}

func frameCenter(_ el: AXUIElement) -> CGPoint? {
    guard let pv = attr(el, kAXPositionAttribute), let sv = attr(el, kAXSizeAttribute) else { return nil }
    var p = CGPoint.zero, s = CGSize.zero
    AXValueGetValue(pv as! AXValue, .cgPoint, &p)
    AXValueGetValue(sv as! AXValue, .cgSize, &s)
    return CGPoint(x: p.x + s.width / 2, y: p.y + s.height / 2)
}

func attr(_ el: AXUIElement, _ name: String) -> AnyObject? {
    var v: AnyObject?
    return AXUIElementCopyAttributeValue(el, name as CFString, &v) == .success ? v : nil
}

func str(_ el: AXUIElement, _ name: String) -> String {
    (attr(el, name) as? String) ?? ""
}

func children(_ el: AXUIElement) -> [AXUIElement] {
    (attr(el, kAXChildrenAttribute) as? [AXUIElement]) ?? []
}

func walk(_ el: AXUIElement, depth: Int = 0, _ visit: (AXUIElement) -> Bool) -> Bool {
    if visit(el) { return true }
    if depth > 40 { return false }
    for c in children(el) where walk(c, depth: depth + 1, visit) { return true }
    return false
}

func label(_ el: AXUIElement) -> String {
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, "AXHelp"].map { str(el, $0) }.joined(separator: " | ")
}

func roots(_ bundle: String) -> [AXUIElement] {
    let a = axApp(bundle)
    return (attr(a, kAXWindowsAttribute) as? [AXUIElement]) ?? [a]
}

func pressButton(_ bundle: String, _ title: String) -> Bool {
    for r in roots(bundle) {
        var found: AXUIElement?
        _ = walk(r) { el in
            let role = str(el, kAXRoleAttribute)
            if (role == kAXButtonRole as String || role == "AXLink") && label(el).contains(title) {
                found = el
                return true
            }
            return false
        }
        if let f = found { return AXUIElementPerformAction(f, kAXPressAction as CFString) == .success }
    }
    return false
}

func findText(_ bundle: String, _ needle: String) -> String? {
    for r in roots(bundle) {
        var hit: String?
        _ = walk(r) { el in
            let l = label(el)
            if l.contains(needle) { hit = l; return true }
            return false
        }
        if hit != nil { return hit }
    }
    return nil
}

func textArea(_ bundle: String) -> AXUIElement? {
    let a = axApp(bundle)
    let win = attr(a, kAXFocusedWindowAttribute).map { $0 as! AXUIElement } ?? roots(bundle).first
    guard let w = win else { return nil }
    var found: AXUIElement?
    _ = walk(w) { el in
        if str(el, kAXRoleAttribute) == kAXTextAreaRole as String { found = el; return true }
        return false
    }
    return found
}

func menuItems(_ menu: AXUIElement) -> [AXUIElement] {
    var items: [AXUIElement] = []
    _ = walk(menu) { el in
        if str(el, kAXRoleAttribute) == kAXMenuItemRole as String { items.append(el) }
        return false
    }
    return items
}

/// 選單列圖示打開的選單裡的項目。不能從整個 App 找：App 自己的主選單（蘋果選單、編輯…）也在 AX 樹裡。
/// 打開的狀態列選單掛在 AXExtrasMenuBar 底下，或是 App 底下直接的 AXMenu。
func trayMenuItems(_ a: AXUIElement) -> [AXUIElement] {
    var items: [AXUIElement] = []
    if let extras = attr(a, "AXExtrasMenuBar") { items += menuItems(extras as! AXUIElement) }
    for c in children(a) where str(c, kAXRoleAttribute) == kAXMenuRole as String { items += menuItems(c) }
    return items
}

/// 打開選單列選單。先用 AX 按圖示，打不開就用滑鼠點圖示的位置。回傳之後要在裡面找選單項目的元素。
func openTray(_ bundle: String) -> AXUIElement {
    let a = axApp(bundle)
    var item: AXUIElement = a
    var axCenter: CGPoint?
    if let extras = attr(a, "AXExtrasMenuBar"), let first = children(extras as! AXUIElement).first {
        item = first
        axCenter = frameCenter(first)
        AXUIElementPerformAction(first, kAXPressAction as CFString)
        for _ in 0..<15 {
            usleep(100_000)
            if !trayMenuItems(a).isEmpty { return a }
        }
        // AXPress 沒打開選單（macOS 26）：先收掉可能半開的狀態，改用滑鼠點
        postKey("esc")
        usleep(200_000)
    }
    guard let c = axCenter ?? statusItemCenter() else { die("找不到 \(bundle) 的選單列圖示") }
    click(Double(c.x), Double(c.y))
    item = a
    // 選單打開後項目才會出現在 AX 樹裡，等最多 3 秒
    for _ in 0..<30 {
        usleep(100_000)
        if !trayMenuItems(a).isEmpty { break }
    }
    _ = item
    return a
}

func dump(_ el: AXUIElement, _ depth: Int = 0) {
    if depth > 8 { return }
    print(String(repeating: "  ", count: depth) + "\(str(el, kAXRoleAttribute)) [\(label(el))] actions=\(actionNames(el))")
    for c in children(el) { dump(c, depth + 1) }
}

func actionNames(_ el: AXUIElement) -> [String] {
    var names: CFArray?
    AXUIElementCopyActionNames(el, &names)
    return (names as? [String]) ?? []
}

// ---------- 看畫面上的字（Vision OCR）：網頁裡的元素輔助使用樹抓不到時用 ----------

struct OCRHit { let text: String; let center: CGPoint }

func ocrScreen() -> [OCRHit] {
    let path = "/tmp/axhelper-ocr.png"
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-m", path]
    try? p.run()
    p.waitUntilExit()
    guard let img = NSImage(contentsOfFile: path), let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return [] }
    let req = VNRecognizeTextRequest()
    req.recognitionLevel = .accurate
    req.recognitionLanguages = ["zh-Hant", "en-US"]
    req.usesLanguageCorrection = false
    try? VNImageRequestHandler(cgImage: cg).perform([req])
    // 螢幕座標（點）：截圖是像素，Vision 的框是 0–1、原點在左下
    let screen = NSScreen.main?.frame.size ?? CGSize(width: cg.width, height: cg.height)
    return (req.results ?? []).compactMap { o in
        guard let t = o.topCandidates(1).first?.string else { return nil }
        let b = o.boundingBox
        return OCRHit(text: t, center: CGPoint(x: b.midX * screen.width, y: (1 - b.midY) * screen.height))
    }
}

func squash(_ s: String) -> String { s.replacingOccurrences(of: " ", with: "") }

func ocrFind(_ needle: String) -> OCRHit? {
    let n = squash(needle)
    return ocrScreen().first { squash($0.text).contains(n) }
}

/// 輔助使用的查詢：WebKit 的樹是第一次被問才開始建，所以前幾次可能是空的，重試幾次。
func retry<T>(times: Int = 10, _ f: () -> T?) -> T? {
    for i in 0..<times {
        if let v = f() { return v }
        if i < times - 1 { usleep(400_000) }
    }
    return nil
}

// ---------- 指令 ----------

switch cmd {
case "trusted":
    print(AXIsProcessTrusted() ? "yes" : "no")
case "key":
    for k in rest { postKey(k) }
case "type":
    typeText(rest.joined(separator: " "))
case "frontmost":
    print(NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "")
case "activate":
    guard let a = app(rest.first ?? "") else { die("沒有在執行：\(rest.first ?? "")") }
    a.activate(options: [.activateAllWindows])
    usleep(400_000)
case "policy":
    guard let a = app(rest.first ?? "") else { die("沒有在執行：\(rest.first ?? "")") }
    switch a.activationPolicy {
    case .regular: print("regular")
    case .accessory: print("accessory")
    case .prohibited: print("prohibited")
    @unknown default: print("unknown")
    }
case "windows":
    for w in onscreenWindows(owner: rest.first ?? "pastes") {
        let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
        print("layer=\(w[kCGWindowLayer as String] ?? "?") bounds=\(b)")
    }
case "panel":
    print(panelOnscreen() ? "shown" : "hidden")
case "latency":
    // 每次：確定面板收著 → 送 ⇧⌘V → 每 2 毫秒看一次畫面上的視窗 → 記錄出現的時間 → Esc 收起
    let n = Int(rest.first ?? "10") ?? 10
    var results: [Double] = []
    for _ in 0..<n {
        if panelOnscreen() { postKey("esc"); usleep(300_000) }
        let start = DispatchTime.now()
        postKey("shift+cmd+v")
        var ms = -1.0
        while true {
            let el = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e6
            if panelOnscreen() { ms = el; break }
            if el > 3000 { break }
            usleep(2000)
        }
        results.append(ms)
        usleep(500_000)
        postKey("esc")
        usleep(600_000)
    }
    print(results.map { String(format: "%.0f", $0) }.joined(separator: " "))
case "pbtypes":
    print((pb.types ?? []).map { $0.rawValue }.joined(separator: "\n"))
case "pbtext":
    print(pb.string(forType: .string) ?? "")
case "pbset-concealed":
    pb.clearContents()
    pb.setString(rest.joined(separator: " "), forType: .string)
    pb.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
case "pbset-files":
    pb.clearContents()
    pb.writeObjects(rest.map { URL(fileURLWithPath: $0) as NSURL })
case "pbset-html":
    pb.clearContents()
    pb.setString(rest.first ?? "", forType: .html)
    pb.setString(rest.dropFirst().joined(separator: " "), forType: .string)
case "ax-text":
    guard let t = textArea(rest.first ?? "com.apple.TextEdit") else { die("找不到文字區") }
    print(str(t, kAXValueAttribute))
case "ax-bold":
    guard let t = textArea(rest.first ?? "com.apple.TextEdit") else { die("找不到文字區") }
    let len = (attr(t, "AXNumberOfCharacters") as? Int) ?? 0
    var range = CFRange(location: 0, length: len)
    let rv = AXValueCreate(.cfRange, &range)!
    var out: AnyObject?
    AXUIElementCopyParameterizedAttributeValue(t, "AXAttributedStringForRange" as CFString, rv, &out)
    guard let a = out as? NSAttributedString else { die("讀不到文字格式") }
    var fonts = Set<String>()
    a.enumerateAttributes(in: NSRange(location: 0, length: a.length)) { attrs, _, _ in
        for (k, v) in attrs where k.rawValue == "AXFont" {
            if let d = v as? [String: Any], let name = d["AXFontName"] as? String { fonts.insert(name) }
        }
    }
    print(fonts.sorted().joined(separator: ","))
    exit(fonts.contains { $0.localizedCaseInsensitiveContains("bold") } ? 0 : 3)
case "ax-press":
    // 先用輔助使用 API 按；網頁按鈕抓不到時，用 OCR 找到畫面上的字再用滑鼠點
    let want = rest.dropFirst().joined(separator: " ")
    if retry({ () -> Bool? in pressButton(rest[0], want) ? true : nil }) != nil { exit(0) }
    if let h = ocrFind(want) { click(Double(h.center.x), Double(h.center.y)); print("（用 OCR 點了「\(h.text)」）"); exit(0) }
    exit(4)
case "ax-find":
    let want = rest.dropFirst().joined(separator: " ")
    if let h = retry({ () -> String? in findText(rest[0], want) }) { print(h); exit(0) }
    if let h = ocrFind(want) { print("（OCR）\(h.text)"); exit(0) }
    exit(5)
case "ocr":
    for h in ocrScreen() { print("\(Int(h.center.x)),\(Int(h.center.y))\t\(h.text)") }
case "ax-dump":
    for r in roots(rest.first ?? "tw.maliao.pastes") {
        _ = walk(r) { el in
            let l = label(el)
            if l.replacingOccurrences(of: " | ", with: "").trimmingCharacters(in: .whitespaces).isEmpty == false {
                print("\(str(el, kAXRoleAttribute)): \(l.prefix(120))")
            }
            return false
        }
    }
case "is-fullscreen":
    let a = axApp(rest.first ?? "com.apple.TextEdit")
    guard let w = attr(a, kAXFocusedWindowAttribute) else { die("沒有前景視窗") }
    print(((attr(w as! AXUIElement, "AXFullScreen") as? Bool) ?? false) ? "yes" : "no")
case "ax-fullscreen":
    let a = axApp(rest.first ?? "com.apple.TextEdit")
    guard let w = attr(a, kAXFocusedWindowAttribute) else { die("沒有前景視窗") }
    // swiftlint:disable:next force_cast
    let r = AXUIElementSetAttributeValue(w as! AXUIElement, "AXFullScreen" as CFString, kCFBooleanTrue)
    exit(r == .success ? 0 : 6)
case "tray-dump":
    let a = axApp(rest.first ?? "tw.maliao.pastes")
    print("attributes: \({ () -> [String] in var n: CFArray?; AXUIElementCopyAttributeNames(a, &n); return (n as? [String]) ?? [] }())")
    if let extras = attr(a, "AXExtrasMenuBar") {
        let bar = extras as! AXUIElement
        dump(bar)
        if let item = children(bar).first {
            AXUIElementPerformAction(item, kAXPressAction as CFString)
            usleep(1_500_000)
            print("--- 按下之後 ---")
            dump(bar)
            postKey("esc")
        }
    } else {
        print("沒有 AXExtrasMenuBar")
    }
case "tray-keys":
    // tray-keys <bundle> up up return：打開選單後用鍵盤選（AX 找不到選單項目時用）
    _ = openTray(rest[0])
    usleep(300_000)
    for k in rest.dropFirst() { postKey(k); usleep(150_000) }
    usleep(300_000)
case "status-item":
    let a = axApp(rest.first ?? "tw.maliao.pastes")
    if let extras = attr(a, "AXExtrasMenuBar"), let first = children(extras as! AXUIElement).first, let c = frameCenter(first) {
        print("\(c.x),\(c.y)")
    } else if let c = statusItemCenter() { print("\(c.x),\(c.y)") } else { exit(8) }
case "ax-focused":
    let a = axApp(rest.first ?? "tw.maliao.pastes")
    if let f = attr(a, kAXFocusedUIElementAttribute) { print(str(f as! AXUIElement, kAXValueAttribute)) }
case "dismiss-prompts":
    // 系統權限提示（例如「允許 Python 尋找區域網路上的裝置」）會擋在畫面中間：按「不允許」
    var n = 0
    for ra in NSWorkspace.shared.runningApplications {
        let el = AXUIElementCreateApplication(ra.processIdentifier)
        AXUIElementSetMessagingTimeout(el, 0.5)
        for w in (attr(el, kAXWindowsAttribute) as? [AXUIElement]) ?? [] {
            _ = walk(w) { b in
                let t = str(b, kAXTitleAttribute)
                if str(b, kAXRoleAttribute) == kAXButtonRole as String && (t == "Don’t Allow" || t == "Don't Allow") {
                    AXUIElementPerformAction(b, kAXPressAction as CFString)
                    print("按了 \(ra.localizedName ?? "?") 的「\(t)」")
                    n += 1
                    return true
                }
                return false
            }
        }
    }
    print("\(n)")
case "tray-titles":
    let item = openTray(rest.first ?? "tw.maliao.pastes")
    for m in trayMenuItems(item) { print(str(m, kAXTitleAttribute)) }
    postKey("esc")
case "tray":
    // tray <bundle> <第一層標題> [<子選單標題>]；標題用「包含」比對
    let item = openTray(rest[0])
    var scope: AXUIElement = item
    if rest.count > 1 && trayMenuItems(item).isEmpty { postKey("esc"); exit(7) }
    for (i, want) in rest.dropFirst().enumerated() {
        let pool = i == 0 ? trayMenuItems(scope) : menuItems(scope)
        guard let m = pool.first(where: { str($0, kAXTitleAttribute).contains(want) }) else {
            postKey("esc")
            FileHandle.standardError.write("選單裡找不到「\(want)」，有：\(pool.map { str($0, kAXTitleAttribute) })\n".data(using: .utf8)!)
            exit(7)
        }
        let isLast = i == rest.count - 2
        if isLast {
            AXUIElementPerformAction(m, kAXPressAction as CFString)
        } else {
            // 子選單：先把它打開
            AXUIElementPerformAction(m, kAXPressAction as CFString)
            usleep(400_000)
            scope = m
        }
    }
    usleep(300_000)
default:
    die("不認得的指令：\(cmd)")
}
