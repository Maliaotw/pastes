# pastes

> 舊版 wxPython 1.0 保留在 tag [`v1.0`](https://github.com/Maliaotw/pastes/tree/v1.0) 和分支 [`v1-legacy`](https://github.com/Maliaotw/pastes/tree/v1-legacy)。

鍵盤叫出的剪貼簿紀錄，晚上用本機模型整理成日報。舊版 [pastes](https://github.com/Maliaotw/pastes)（wxPython、每秒 pbpaste、只存文字）的重寫版。

- **快速面板**：在任何 App 按 ⇧⌘V，打字就搜尋，↵ 直接貼回原本的 App。
- **什麼都存**：文字、程式碼、連結、顏色、圖片、檔案路徑；同內容只存一份。
- **隱私預設開啟**：密碼管理器不記錄、API key 等敏感字串遮蔽顯示、可暫停、可刪最近幾分鐘。
- **每日總結**：用本機 Ollama 寫日報，每一點都能點回原始片段。資料不離開這台電腦。

技術：Tauri 2（Rust）+ Svelte 5 + SQLite（FTS5 trigram 全文搜尋）+ Python 每晚總結腳本。

> 目前是**第一期**：每天能用的 macOS 版。設計規格與分期見「pastes 新版設計規格」；第一期做了什麼、測了什麼、還沒測什麼，見 [docs/phase1.md](docs/phase1.md)。

| 快速面板 | 每日總結 |
| --- | --- |
| ![快速面板](docs/screenshots/panel-linux.png) | ![每日總結](docs/screenshots/summary-linux.png) |

截圖是在 Linux 上用示範資料執行的畫面（字型與 macOS 不同），macOS 上的實際樣子還沒截圖。

---

## 在 Mac 上建置與執行

### 需要先有

| 工具 | 安裝方式 | 用途 |
| --- | --- | --- |
| Xcode Command Line Tools | `xcode-select --install` | 編譯器、`python3` |
| Rust | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh` | 後端 |
| Node.js 20 以上 | `brew install node` | 前端建置 |
| Ollama（選用） | `brew install ollama`，再 `ollama pull qwen2.5:7b` | 每日總結 |

macOS 12 以上。Apple Silicon 與 Intel 都可以。

### 開發模式（改程式碼時用）

```sh
cd pastes-v2
npm install
npm run tauri dev
```

第一次會編譯幾分鐘。啟動後選單列會出現剪貼簿圖示，Dock 不會有圖示。

### 建置成 App（平常使用）

```sh
npm run tauri build
```

產物在 `target/release/bundle/macos/pastes.app` 和 `target/release/bundle/dmg/`。把 `pastes.app` 拖到「應用程式」資料夾再打開。自己建置的 App 沒有經過 Apple 公證，但因為是在本機建置的，macOS 不會擋；如果把 .dmg 傳到別台 Mac，第一次要右鍵 →「打開」。

想開機自動啟動：系統設定 → 一般 → 登入項目 → 加入 pastes。

### 授權：輔助使用

↵ 直接貼回原本的 App，需要送出 ⌘V，macOS 要求「輔助使用」權限。**不給也能用**：↵ 會變成只複製，再自己按 ⌘V。

1. 第一次叫出面板時，上方會顯示「還沒有輔助使用權限」，按「給權限」。
2. macOS 會跳出提示並打開「系統設定 → 隱私權與安全性 → 輔助使用」，把 **pastes** 打開。
3. 回到面板再按一次 ↵ 就會直接貼上。

注意：

- 權限是綁在 App 的執行檔上。**每次重新建置後**（尤其是 `npm run tauri dev` 的開發版），macOS 可能認不得新的執行檔，權限開著卻沒有效果。這時在輔助使用清單裡把 pastes 移除（−）再重新加入，或重新啟動 App。平常使用建議用 `tauri build` 的版本，放在「應用程式」資料夾，權限比較穩定。
- 讀剪貼簿本身目前不需要權限。較新版本的 macOS 可能會在 App 讀取剪貼簿時跳出提示，選「允許」才能記錄。

### 資料放在哪裡

| 內容 | 位置 |
| --- | --- |
| 資料庫 | `~/.pastes/pastes.sqlite` |
| 圖片、富文字原檔 | `~/.pastes/blobs/` |
| 日報 | `~/Documents/pastes-daily/YYYY-MM-DD.md` |

設定環境變數 `PASTES_HOME` 可以換資料夾（測試時很方便）。舊版 pastes 的 `~/.pastes/YYYYMMDD/` 資料夾會留著不動，可以在設定頁匯入。

---

## 使用

### 快速面板

| 按鍵 | 動作 |
| --- | --- |
| ⇧⌘V | 叫出或收起（可在設定改） |
| 直接打字 | 搜尋，命中的字會標亮 |
| ↑ ↓、⌃N ⌃P | 移動選取 |
| ↵ | 貼到原本的 App |
| ⇧↵ | 貼成純文字（去掉網頁或文件的格式） |
| ⌘↵ | 只複製，面板不關 |
| ⌘1 到 ⌘9 | 直接貼第 n 個釘選 |
| Tab / ⇧Tab | 切換類型：全部、文字、程式碼、連結、圖片、檔案 |
| ⌘P | 釘選或取消釘選 |
| ⌘⌫ | 刪除這一筆 |
| ⌘O | 打開主視窗 |
| Esc | 先清空搜尋，再按一次收起並回到原本的 App |

搜尋框也接受前綴：`app:chrome`、`type:img`（text、code、link、img、file、color）、`date:今天`、`date:昨天`、`date:12-20`、`date:2026-12-20`。中文一兩個字也搜得到。

### 選單列

最近 5 筆（點了直接貼上）、打開快速面板、暫停記錄（30 分鐘、1 小時、到明天、直到手動恢復）、忽略下一次複製、刪除最近 15 分鐘、今日總結、設定、結束。暫停時圖示會加一條斜線。

### 主視窗

第一期只有兩頁：**每日總結**（←→ 換日期、重新產生、複製 Markdown、點「n 筆」看來源片段、每小時複製量）和**設定與隱私**。時間軸、釘選分組在第二期。

---

## 每日總結

App 開著時，每天 23:50（可在設定改）自動整理當天複製過的內容，寫成 `~/Documents/pastes-daily/YYYY-MM-DD.md`，主視窗直接顯示。Mac 在那個時間睡著或 App 沒開，下次開 App 會補做前一天。也可以隨時在主視窗按「現在產生」。

需要：

```sh
brew install ollama
ollama serve            # 或打開 Ollama App，讓它常駐
ollama pull qwen2.5:7b  # 約 4.7 GB；記憶體 16 GB 以上可改 qwen2.5:14b，在設定頁換模型名稱
```

送給模型前會再遮蔽一次敏感字串。日報每一點後面的 `[#123]` 是剪貼簿紀錄的編號，主視窗會顯示成可以點的「n 筆」；7B 模型不一定每次都照格式寫，缺編號的點照常顯示。

### 也可以單獨跑腳本

腳本在 `scripts/pastes_daily.py`（App 裡也打包了一份），只用 Python 標準庫：

```sh
python3 scripts/pastes_daily.py --dry-run              # 看要送給模型的內容（已遮蔽）
python3 scripts/pastes_daily.py --date 2026-12-22      # 產生某一天
python3 scripts/pastes_daily.py --source maccy         # 還是可以讀 Maccy 的資料庫
```

`--source pastes` 是預設（有 `~/.pastes/pastes.sqlite` 時）。這個來源預設不再把原文封存到 `~/.pastes/YYYYMMDD/`，因為新版自己有資料庫和保留天數；要封存加 `--archive`。

### 從第一版（Maccy + pastes-daily）換過來

如果之前裝了第一版的 launchd 排程，先停掉，避免同一天跑兩次：

```sh
launchctl unload ~/Library/LaunchAgents/local.pastes-daily.plist
```

想在 App 沒開時也產生日報，可以改用 `scripts/local.pastes-daily.plist`（已加 `--source pastes`），並在 App 設定關掉「每天自動產生」。用完新版一週確定不需要 Maccy 再移除它。

---

## 隱私

三層：

1. **不記錄**：剪貼簿標成機密或暫時的格式（`org.nspasteboard.ConcealedType` 等，1Password、Bitwarden 都會標）連內容都不讀；排除清單裡的 App（預設 1Password、Bitwarden、鑰匙圈、密碼、LastPass、KeePassXC、Dashlane、Enpass）複製的不記錄；暫停期間、「忽略下一次複製」都不記錄。
2. **遮蔽顯示**：API key、GitHub/AWS/Slack token、JWT、私鑰、`password=` 類字串、通過檢查碼的信用卡號，在列表、預覽、搜尋索引裡都換成「[已遮蔽]」，要按「顯示原文」才看得到。規則在 `rules/secret_patterns.json`，App 與每晚腳本共用。
3. **不送模型**：總結前再遮蔽一次。

限制：規則比對抓不到每一種敏感內容；資料庫裡仍存原文（貼上時要用），只在這台電腦。保留天數預設 90 天，釘選的與匯入的舊資料不受限。

---

## 第一期驗收步驟

在 Mac 上照順序做，每項打勾。詳細的驗收標準與我在雲端測過的項目見 [docs/phase1.md](docs/phase1.md)。

**安裝**
- [ ] `npm install && npm run tauri build` 成功，打開 `pastes.app` 後選單列出現圖示，Dock 沒有圖示。
- [ ] 第一次叫出面板，按「給權限」，在系統設定打開 pastes 後，↵ 可以直接貼上。

**擷取**（每項複製後按 ⇧⌘V 看）
- [ ] 在終端機複製 `kubectl get pods` → 類型是「程式碼」，來源是終端機的名稱。
- [ ] 在 Safari 複製一段有粗體的文字 → 類型「文字」，預覽上方顯示「含格式」。
- [ ] 複製一個網址 → 類型「連結」；複製 `#2563EB` → 類型「顏色」。
- [ ] ⌃⇧⌘4 截圖到剪貼簿 → 類型「圖片」，預覽看得到圖。
- [ ] 在 Finder 選一個檔案按 ⌘C → 類型「檔案」，顯示路徑。
- [ ] 同一段文字複製兩次 → 只有一筆，顯示「2 次」，排到最上面。

**快速面板**（設計規格的情境 1 到 4）
- [ ] 情境 1：⇧⌘V、↓、↵ 三步貼回剛才複製的東西，貼到原本游標所在的 App。
- [ ] 情境 2：⇧⌘V、打關鍵字、↵。中文兩個字（例如「報表」）也搜得到。
- [ ] 情境 3：⇧⌘V、輸入 `type:img`（或按 Tab 到「圖片」）、↵，截圖貼進備忘錄。
- [ ] 情境 4：選一筆按 ⌘P 釘選，下次 ⇧⌘V、⌘1 兩步貼上。
- [ ] ⇧↵ 把剛才 Safari 的粗體文字貼進備忘錄，沒有格式；↵ 則保留粗體。
- [ ] ⌘↵ 只複製，面板不關。⌘⌫ 刪除一筆。
- [ ] Esc 先清空搜尋，再按一次收起，焦點回到原本的 App。
- [ ] 在全螢幕的 App 裡按 ⇧⌘V，面板出現在同一個畫面上。
- [ ] 主觀感受：按下快捷鍵到面板出現沒有明顯延遲（規格目標 150 毫秒以內）。

**隱私**
- [ ] 從 1Password（或鑰匙圈存取）複製密碼 → 面板裡沒有。
- [ ] 複製 `password=abc12345` → 列表顯示「[已遮蔽]」；搜尋 `abc12345` 找不到；按「顯示原文」才看得到。
- [ ] 選單列「暫停記錄 → 30 分鐘」，複製東西 → 沒有記錄，面板上方顯示剩餘時間；按「立即恢復」後恢復。
- [ ] 選單列「忽略下一次複製」→ 下一次複製沒記錄，再下一次有。
- [ ] 選單列「刪除最近 15 分鐘」→ 剛才的紀錄消失，釘選的還在。

**每日總結**
- [ ] Ollama 開著，主視窗「每日總結」按「現在產生」→ 一到幾分鐘後顯示日報，點「n 筆」右側列出原始片段。
- [ ] 關掉 Ollama 再按「重新產生」→ 顯示「連不到 Ollama」和 `ollama serve` 提示。
- [ ] App 開著過了 23:50，`~/Documents/pastes-daily/` 出現當天的日報。

**資料**
- [ ] 設定頁「匯入舊版 pastes」匯入 `~/.pastes`，再匯入一次不會重複。
- [ ] `target/release/pastes-cli bench 100000` 的每一行搜尋都在 100 毫秒以內。

**一週自用**（規格的最終驗收）
- [ ] 連續一週用 pastes 取代 Maccy，每天都有日報。

---

## 開發

```
crates/pastes-core/   平台無關的核心：分類、遮蔽、隱私判斷、SQLite + FTS5、匯入舊版、pastes-cli
src-tauri/            Tauri App：選單列、快捷鍵、視窗、指令；src/platform/macos.rs 是 macOS 剪貼簿與貼上
ui/                   前端（Svelte 5）：panel.html 快速面板、main.html 主視窗
scripts/              每晚總結腳本與測試、launchd 範本、check.sh
rules/                App 與腳本共用的敏感字串規則
docs/                 第一期說明、截圖
```

```sh
./scripts/check.sh          # 全部測試：svelte-check、vitest、cargo test、Python
npm run dev                 # 只開前端，用瀏覽器看 http://localhost:1420/panel.html（示範資料，不需要 Rust）
cargo run -p pastes-core --bin pastes-cli -- search kubectl   # 指令列搜尋同一個資料庫
cargo run --release -p pastes-core --bin pastes-cli -- bench 100000
```

`pastes-cli` 也可以 `import`、`stats`、`add`，加 `--home 資料夾` 指定資料位置。

---

## 已知限制（第一期）

- 只支援 macOS。Linux 版能編譯、能跑（開發測試用），但沒有自動貼上；Windows 沒測過。跨平台在第三期。
- 模擬 ⌘V 用的是實體按鍵位置，Dvorak 等鍵盤配置可能貼不上（會變成別的鍵）。
- 圖片沒有 OCR，圖片內的文字搜不到（第二期）。
- 富文字只保存 HTML 與 RTF；其他格式（例如 Office 的私有格式）貼回時會變成純文字或 HTML。
- 選單列圖示按住 ⌥ 點擊「忽略下一次複製」的手勢沒有做，改成選單項目。
- 每日總結只在 App 開著時自動產生。
- 沒有 Apple 開發者簽章與公證（第三期再決定是否付 99 美元年費）。
