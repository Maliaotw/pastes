// 本機驗證用：寫入具名的剪貼簿（App 用 PASTES_PASTEBOARD 指到同一個名稱），不動使用者的系統剪貼簿。
// 只在 scripts/verify/verify-local.sh 裡用，不會打包進 App。
//
//   swiftc -O scripts/verify/pbtool.swift -o <暫存資料夾>/pbtool
//   pbtool <名稱> text 文字                 純文字
//   pbtool <名稱> html '<b>粗</b>' 粗       HTML 與純文字（像從 Safari 複製）
//   pbtool <名稱> image 圖片.png            PNG 圖片（像截圖到剪貼簿）
//   pbtool <名稱> image-url 圖片.png 網址   圖片加網址文字（像瀏覽器「拷貝影像」）
//   pbtool <名稱> files 路徑...             檔案（像 Finder ⌘C）
//   pbtool <名稱> concealed 文字            標成機密的文字（像 1Password）
//   pbtool <名稱> slow 毫秒 文字            先清空，隔一段時間才寫入（重現「清空後、寫入前」被讀到）
//   pbtool <名稱> clear                     只清空
//   pbtool <名稱> count                     changeCount
//   pbtool <名稱> load 內容.json            照 JSON 寫入任意多個項目與格式（模擬 Excel、Word、VS Code…）
//                                          [{"格式": {"text": "…"} | {"file": "路徑"} | {"b64": "…"}}, …] 一個物件一個項目
//   pbtool <名稱> dump                      印出所有項目的格式、大小、雜湊（JSON），用來比對貼回去有沒有走樣

import AppKit

func die(_ msg: String) -> Never {
    FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
    exit(1)
}

let args = Array(CommandLine.arguments.dropFirst())
guard args.count >= 2 else { die("用法：pbtool <名稱> <指令> ...") }
let pb = NSPasteboard(name: NSPasteboard.Name(args[0]))
let rest = Array(args.dropFirst(2))

switch args[1] {
case "text":
    pb.clearContents()
    pb.setString(rest.joined(separator: " "), forType: .string)
case "html":
    guard rest.count >= 2 else { die("html <html> <純文字>") }
    pb.clearContents()
    pb.setData(rest[0].data(using: .utf8)!, forType: .html)
    pb.setString(rest[1], forType: .string)
case "image", "image-url":
    guard let path = rest.first, let data = FileManager.default.contents(atPath: path) else { die("讀不到圖片") }
    pb.clearContents()
    pb.setData(data, forType: .png)
    if args[1] == "image-url", rest.count >= 2 { pb.setString(rest[1], forType: .string) }
case "files":
    pb.clearContents()
    pb.writeObjects(rest.map { URL(fileURLWithPath: $0) as NSURL })
case "concealed":
    pb.clearContents()
    pb.setString(rest.joined(separator: " "), forType: .string)
    pb.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType"))
case "slow":
    guard rest.count >= 2, let ms = Double(rest[0]) else { die("slow <毫秒> <文字>") }
    pb.clearContents()
    Thread.sleep(forTimeInterval: ms / 1000)
    pb.setString(rest.dropFirst().joined(separator: " "), forType: .string)
case "load":
    guard let path = rest.first, let raw = FileManager.default.contents(atPath: path),
          let arr = try? JSONSerialization.jsonObject(with: raw) as? [[String: [String: String]]] else { die("load <內容.json>") }
    pb.clearContents()
    var items: [NSPasteboardItem] = []
    for obj in arr {
        let item = NSPasteboardItem()
        for (ty, v) in obj {
            var data: Data?
            if let t = v["text"] { data = t.data(using: .utf8) }
            else if let f = v["file"] { data = FileManager.default.contents(atPath: f) }
            else if let b = v["b64"] { data = Data(base64Encoded: b) }
            guard let d = data else { die("讀不到 \(ty)") }
            item.setData(d, forType: NSPasteboard.PasteboardType(ty))
        }
        items.append(item)
    }
    if !pb.writeObjects(items) { die("寫入失敗") }
case "dump":
    var out: [[String: Any]] = []
    for item in pb.pasteboardItems ?? [] {
        var types: [String: Any] = [:]
        for ty in item.types {
            let d = item.data(forType: ty) ?? Data()
            // 只要能比對內容有沒有變：FNV-1a 64 位元
            var f: UInt64 = 0xcbf29ce484222325
            for b in d { f ^= UInt64(b); f = f &* 0x100000001b3 }
            types[ty.rawValue] = ["size": d.count, "hash": String(format: "%016llx", f)]
        }
        out.append(types)
    }
    let j = try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys])
    print(String(data: j, encoding: .utf8)!)
case "get":
    print(pb.string(forType: .string) ?? "", terminator: "")
case "clear":
    pb.clearContents()
case "count":
    print(pb.changeCount)
default:
    die("不認得的指令 \(args[1])")
}
