// 本機驗證用：看某個程序在目前畫面上的視窗，或開一個會自己切成全螢幕的測試 App。不需要任何權限。
// 只在 scripts/verify/verify-local.sh 裡用，不會打包進 App。
//
//   swiftc -O scripts/verify/wintool.swift -o <暫存資料夾>/wintool
//   wintool onscreen <pid>        目前 Space 上這個程序的視窗：「層級 寬x高」一行一個
//   wintool fullscreen-on         目前畫面上有沒有測試用的全螢幕 App（yes/no）
//   wintool policy <pid>          activationPolicy：regular / accessory / prohibited
//   wintool fullscreen-app <秒>   開一個視窗並切成全螢幕，幾秒後結束（要放在 .app 裡用 open 打開才能到前景）
//   wintool linger <秒>           什麼都不做、幾秒後結束的選單列 App（放在另一個 bundle id 的 .app 裡，模擬截圖程式）
//   wintool screens               每個螢幕：「x y 寬 高 縮放」（全域邏輯座標，左上角原點）
//   wintool testimage <寬> <高> <輸出.png> <x> <y> <w> <h> [棋盤 x y w h]   灰底、指定範圍是紅色（與黑白棋盤格）的測試截圖（像素）
//   wintool pngstat <檔案>        「寬 高 紅色比例 左上角色碼 中心色碼」
//   wintool pngcount <檔案> <色碼> 接近這個顏色（每個分量差 40 以內）的像素有幾個

import AppKit

let args = Array(CommandLine.arguments.dropFirst())
let cmd = args.first ?? ""
let testTitle = "pastes-verify-fullscreen"

func windows() -> [[String: Any]] {
    (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]]) ?? []
}

func px(_ rep: NSBitmapImageRep, _ x: Int, _ y: Int) -> (Int, Int, Int) {
    var p = [Int](repeating: 0, count: 4)
    rep.getPixel(&p, atX: x, y: y)
    return (p[0], p[1], p[2])
}
func hexOf(_ c: (Int, Int, Int)) -> String { String(format: "#%02X%02X%02X", c.0, c.1, c.2) }

switch cmd {
case "screens":
    let mainH = NSScreen.screens.first.map { Double($0.frame.height) } ?? 0
    for s in NSScreen.screens {
        let f = s.frame
        print("\(Int(f.minX)) \(Int(mainH - f.maxY)) \(Int(f.width)) \(Int(f.height)) \(s.backingScaleFactor)")
    }
case "testimage":
    let (w, h) = (Int(args[1])!, Int(args[2])!)
    let (rx, ry, rw, rh) = (Int(args[4])!, Int(args[5])!, Int(args[6])!, Int(args[7])!)
    // 選填：棋盤格區域（黑白 4px 方格，驗證馬賽克用）
    let ck = args.count >= 12 ? (Int(args[8])!, Int(args[9])!, Int(args[10])!, Int(args[11])!) : (0, 0, 0, 0)
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8, samplesPerPixel: 3,
                               hasAlpha: false, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: w * 3, bitsPerPixel: 24)!
    let buf = rep.bitmapData!
    for y in 0..<h {
        for x in 0..<w {
            let i = (y * w + x) * 3
            let red = x >= rx && x < rx + rw && y >= ry && y < ry + rh
            if x >= ck.0 && x < ck.0 + ck.2 && y >= ck.1 && y < ck.1 + ck.3 {
                let v: UInt8 = ((x / 4 + y / 4) % 2 == 0) ? 0 : 255
                buf[i] = v; buf[i + 1] = v; buf[i + 2] = v
                continue
            }
            buf[i] = red ? 255 : 128; buf[i + 1] = red ? 0 : 128; buf[i + 2] = red ? 0 : 128
        }
    }
    try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: args[3]))
case "pngstat":
    let rep = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: args[1])))!
    let (w, h) = (rep.pixelsWide, rep.pixelsHigh)
    var red = 0, total = 0
    for y in stride(from: 0, to: h, by: max(1, h / 60)) {
        for x in stride(from: 0, to: w, by: max(1, w / 60)) {
            let c = px(rep, x, y); total += 1
            if c.0 > 200 && c.1 < 60 && c.2 < 60 { red += 1 }
        }
    }
    print("\(w) \(h) \(String(format: "%.2f", Double(red) / Double(max(1, total)))) \(hexOf(px(rep, 0, 0))) \(hexOf(px(rep, w / 2, h / 2)))")
case "pngcount":
    let rep = NSBitmapImageRep(data: try! Data(contentsOf: URL(fileURLWithPath: args[1])))!
    let h = args[2].dropFirst()
    let t = [0, 2, 4].map { Int(h.dropFirst($0).prefix(2), radix: 16)! }
    var n = 0
    for y in 0..<rep.pixelsHigh {
        for x in 0..<rep.pixelsWide {
            let c = px(rep, x, y)
            if abs(c.0 - t[0]) < 40 && abs(c.1 - t[1]) < 40 && abs(c.2 - t[2]) < 40 { n += 1 }
        }
    }
    print(n)
case "onscreen":
    let pid = Int32(args[1]) ?? 0
    for w in windows() where (w[kCGWindowOwnerPID as String] as? Int32) == pid {
        let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
        print("\(w[kCGWindowLayer as String] ?? -1) \(b["Width"] ?? 0)x\(b["Height"] ?? 0)")
    }
case "fullscreen-on":
    // 全螢幕視窗：測試 App 的視窗貼齊螢幕頂端（Y=0）且和主螢幕一樣寬
    let screenW = NSScreen.main.map { Double($0.frame.width) } ?? 0
    let on = windows().contains { w in
        guard (w[kCGWindowOwnerName as String] as? String) == "wintool" else { return false }
        let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
        return (b["Y"] as? Double) == 0 && (b["Width"] as? Double) == screenW
    }
    print(on ? "yes" : "no")
case "policy":
    let pid = Int32(args[1]) ?? 0
    let p = NSRunningApplication(processIdentifier: pid)?.activationPolicy
    print(p == .regular ? "regular" : p == .accessory ? "accessory" : p == .prohibited ? "prohibited" : "unknown")
case "fullscreen-app":
    let secs = Double(args.dropFirst().first ?? "10") ?? 10
    final class D: NSObject, NSApplicationDelegate {
        var w: NSWindow!
        let secs: Double
        init(_ s: Double) { secs = s }
        func applicationDidFinishLaunching(_ n: Notification) {
            w = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 500, height: 300), styleMask: [.titled, .resizable, .closable], backing: .buffered, defer: false)
            w.title = testTitle
            w.collectionBehavior = [.fullScreenPrimary]
            w.makeKeyAndOrderFront(nil)
            // macOS 14 起是「合作式啟動」：使用者正在用別的 App 時，舊的 activate(ignoringOtherApps:) 會被忽略。
            // 用新的 activate()，等真的到前景再切全螢幕；不在前景時切全螢幕不會生效。
            if #available(macOS 14.0, *) { NSApp.activate() } else { NSApp.activate(ignoringOtherApps: true) }
            func goFullscreen(_ tries: Int) {
                if NSApp.isActive || tries == 0 {
                    w.toggleFullScreen(nil)
                } else {
                    if #available(macOS 14.0, *) { NSApp.activate() }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { goFullscreen(tries - 1) }
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { goFullscreen(15) }
            DispatchQueue.main.asyncAfter(deadline: .now() + secs) { NSApp.terminate(nil) }
        }
    }
    let app = NSApplication.shared
    let d = D(secs)
    app.delegate = d
    app.setActivationPolicy(.regular)
    app.run()
case "linger":
    let secs = Double(args.dropFirst().first ?? "1") ?? 1
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    DispatchQueue.main.asyncAfter(deadline: .now() + secs) { exit(0) }
    app.run()
default:
    FileHandle.standardError.write("用法：wintool onscreen <pid> | fullscreen-on | policy <pid> | fullscreen-app <秒> | linger <秒>\n".data(using: .utf8)!)
    exit(1)
}
