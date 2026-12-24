---
name: verify-pastes
description: 驗證 pastes 在 macOS 上真的能用。改了 src-tauri、ui、crates/pastes-core 或 scripts/pastes_daily.py 之後、說「做完了」之前用。跑真的 App、真的剪貼簿與鍵盤，查真的資料庫，不是只看編譯或單元測試。
---

# verify-pastes

照 pstack 的「Prove It Works」：驗證要碰到使用者會碰到的東西。編譯通過、單元測試通過都不算驗完。

## 怎麼跑

驗證腳本會改系統的輔助使用權限資料庫、清掉 `~/.pastes`，所以**只在 GitHub Actions 的 macOS 機器上跑**，不要在使用者自己的 Mac 上跑。

1. 2026-12-23 起不再自動執行（穩定期改在實機驗收）。要跑時到 GitHub 的 Actions 頁面，對 workflow `verify-macos` 按 Run workflow，會在 macos-15、macos-26、macos-15-intel 各跑一次。arm64 機器常排不到，一輪要等很久。
2. 等跑完，用 `gh api repos/Maliaotw/pastes/actions/runs?branch=<分支>` 找到這次執行，看每台機器的 Summary 表格。
3. 下載 artifact `verify-<機器>`：`results.tsv`（逐項結果）、`shots/`（截圖）、`verify.log`、`app.err`、`pastes.sqlite`。
4. 每個 fail 先看截圖和 `verify.log` 確定是 App 的問題還是驗證腳本的問題，再修。修 App 的 bug 要找到最早出錯的地方（Fix Root Causes），不要改腳本把它變成 pass。

## 腳本做什麼

`scripts/verify/verify-macos.sh <pastes.app> <輸出資料夾>`，對應 README「第一期驗收步驟」的編號：

| 範圍 | 怎麼操作 | 怎麼判斷 |
| --- | --- | --- |
| 安裝 #1–2 | `open` 打開 .app；寫入 TCC 前後各叫一次面板 | activationPolicy、選單列選單項目、面板提示文字、TextEdit 內容 |
| 擷取 #3–8 | Terminal 前景時 pbcopy、Safari ⌘A⌘C、`screencapture -c`、Finder ⌘C、重複複製 | 查 `clips`、`blobs` 表的 kind、source_app、copy_count、圖檔是否存在 |
| 面板 #9–17 | CGEvent 送 ⇧⌘V、↓、↵、打字、⌘P、⌘1、⇧↵、⌘↵、⌘⌫、Esc；TextEdit 全螢幕 | 用輔助使用 API 讀 TextEdit 的文字和字型；CGWindowList 看面板有沒有在畫面上；量延遲 |
| 隱私 #18–22 | 寫入 ConcealedType、鑰匙圈存取在前景時複製、`password=`、選單列暫停/忽略/刪除 | 資料庫沒有那筆、遮蔽欄位、搜尋 0 筆、面板提示 |
| 總結 #23–25 | Ollama + qwen2.5:0.5b，主視窗按「現在產生」、關 Ollama 再按、把排程時間改成下一分鐘重開 App | summaries 表、日報檔、畫面文字 |
| 資料 #26–27 | 設定頁「匯入」兩次；`pastes-cli bench 100000` | 匯入筆數不變；最慢搜尋 < 100 ms |
| #28 | 一週自用 | 只能人驗 |

`axhelper.swift` 是腳本用的小工具（送鍵、讀寫剪貼簿、看視窗、AX 按按鈕與選單列），`axhelper` 不帶參數會列出用法。

## 新功能要加驗證

加一個功能，就在 `verify-macos.sh` 加一段：用使用者的操作方式觸發（按鍵、選單、剪貼簿），用使用者看得到的結果判斷（資料庫內容、貼出來的文字、畫面上的字）。編號沿用 README 驗收清單，README 也要加同一項。
