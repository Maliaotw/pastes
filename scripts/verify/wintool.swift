// 本機驗證用：看某個程序在目前畫面上的視窗，或開一個會自己切成全螢幕的測試 App。不需要任何權限。
// 只在 scripts/verify/verify-local.sh 裡用，不會打包進 App。
//
//   swiftc -O scripts/verify/wintool.swift -o <暫存資料夾>/wintool
//   wintool onscreen <pid>        目前 Space 上這個程序的視窗：「層級 寬x高」一行一個
//   wintool fullscreen-on         目前畫面上有沒有測試用的全螢幕 App（yes/no）
//   wintool policy <pid>          activationPolicy：regular / accessory / prohibited
//   wintool fullscreen-app <秒>   開一個視窗並切成全螢幕，幾秒後結束（要放在 .app 裡用 open 打開才能到前景）
//   wintool linger <秒>           什麼都不做、幾秒後結束的選單列 App（放在另一個 bundle id 的 .app 裡，模擬截圖程式）

import AppKit

let args = Array(CommandLine.arguments.dropFirst())
let cmd = args.first ?? ""
let testTitle = "pastes-verify-fullscreen"

func windows() -> [[String: Any]] {
    (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]]) ?? []
}

switch cmd {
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
