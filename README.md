# pastes

[![ci](https://github.com/Maliaotw/pastes/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/Maliaotw/pastes/actions/workflows/ci.yml)

> 舊版 wxPython 1.0 保留在分支 [`v1-legacy`](https://github.com/Maliaotw/pastes/tree/v1-legacy)。`master` 是每天用的版本，開發在 `dev`（[分支規劃](docs/branching.md)）。

鍵盤叫出的剪貼簿紀錄，晚上用本機模型整理成日報。舊版 [pastes](https://github.com/Maliaotw/pastes)（wxPython、每秒 pbpaste、只存文字）的重寫版。

- **快速面板**：在任何 App 按 ⇧⌘V，打字就搜尋，↵ 直接貼回原本的 App。
- **什麼都存**：文字、程式碼、連結、顏色、圖片、檔案路徑；同內容只存一份。
- **隱私預設開啟**：密碼管理器不記錄、API key 等敏感字串遮蔽顯示、可暫停、可刪最近幾分鐘。
- **每日總結**：用模型寫日報，每一點都能點回原始片段。預設本機 Ollama；也能接內網的 vLLM 等 OpenAI 相容服務，或 Claude、OpenAI 等雲端服務（雲端要自己打開，預設不送）。
- **整理與回顧**（第二期）：時間軸依天瀏覽、釘選分組、截圖裡的字也搜得到（macOS 內建文字辨識）、⌘K 動作選單、Space 大預覽、匯出 Markdown 與 JSON。
- **釘到螢幕**（第二期）：選一張截圖按 ⌘T，變成浮在最上層的小視窗，照著設計稿寫畫面時很方便。

技術：Tauri 2（Rust）+ Svelte 5 + SQLite（FTS5 trigram 全文搜尋）+ Python 每晚總結腳本。

> **整體說明與規格書：[docs/spec.md](docs/spec.md)**（功能、快捷鍵、資料、架構、驗收、限制、路線一次看完）。
>
> 目前在**第三期**：日報可以接其他模型服務、框選截圖與標註、釘圖完整版（見 [docs/phase3-spec.md](docs/phase3-spec.md)）。第二期之後的穩定期修了第一、二期的問題。問題清單與驗證結果見 [docs/stability.md](docs/stability.md)；每一期做了什麼見 [docs/phase1.md](docs/phase1.md)、[docs/phase2.md](docs/phase2.md)。能自動驗的用 `scripts/verify/verify-local.sh` 在 Mac 上跑，要人按鍵的見下面「手動驗收」。

| 快速面板 | 每日總結 |
| --- | --- |
| ![快速面板](docs/screenshots/panel-linux.png) | ![每日總結](docs/screenshots/summary-sources-linux.png) |
| **圖中文字與截圖**（第二期） | **⌘K 動作選單**（第二期） |
| ![圖中文字](docs/screenshots/panel-ocr-linux.png) | ![動作選單](docs/screenshots/panel-menu-linux.png) |
| **時間軸**（第二期） | **釘選分組**（第二期） |
| ![時間軸](docs/screenshots/timeline-linux.png) | ![釘選分組](docs/screenshots/pins-linux.png) |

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
| Tab / ⇧Tab | 切換類型：全部、文字、程式碼、連結、圖片、截圖、檔案 |
| ⌘P | 釘選或取消釘選 |
| ⌘⌫ | 刪除這一筆 |
| ⌘O | 打開主視窗 |
| ⌘K | 動作選單（第二期）：貼上、純文字、只複製、釘選、釘到螢幕、複製圖中文字、標成截圖、在時間軸顯示、整理、刪除 |
| ⌘T | 把選取的圖片釘到螢幕（第二期） |
| ⌘E | 在這一筆寫備註：↵ 存、⇧↵ 換行、Esc 取消（第四期） |
| Space / ⌘Y | 大預覽：搜尋框空白時按 Space，有字時按 ⌘Y（第二期） |
| Esc | 先清空搜尋，再按一次收起並回到原本的 App |

搜尋框也接受前綴：`app:chrome`、`type:img`（text、code、link、img、shot、file、color；shot 是截圖）、`date:今天`、`date:昨天`、`date:12-20`、`date:2026-12-20`。中文一兩個字也搜得到。

### 選單列

最近 5 筆（點了直接貼上）、打開快速面板、暫停記錄（30 分鐘、1 小時、到明天、直到手動恢復）、框選截圖、把剪貼簿釘到螢幕、忽略下一次複製、刪除最近 15 分鐘、今日總結、釘選分組、關閉所有釘圖、釘圖讓滑鼠穿透、設定、結束。暫停時圖示會加一條斜線。

### 框選截圖（第三期）

按 **⌃⇧⌘A**（設定頁可改）或選單列「框選截圖」：每個螢幕凍結成一張圖，拖曳框出範圍；不拖曳、點一下就框住游標下的視窗。游標旁有放大鏡、座標和顏色，按 **C** 複製游標下的色碼。

- 框好之後：**↵ 或 ⌘C** 複製（記進 pastes、標成截圖、照常做文字辨識）、**⌘T** 釘到螢幕、**⌘S** 存成 PNG（預設桌面，設定頁可改）、**Esc** 或右鍵取消，雙擊框內也是複製。
- 方向鍵移動 1 點，⇧＋方向鍵調大小；拖曳框的邊角調整範圍。
- 標註：工具列的**矩形、箭頭、文字、馬賽克**（快捷鍵 R、A、T、M），六種顏色、三種粗細，⌘Z 復原、⇧⌘Z 重做。
- 需要「**螢幕與系統錄音**」權限：第一次用會帶你去系統設定，打開 pastes 後**重新啟動 pastes**。沒給權限時不會出現框選層，設定頁「框選截圖」會顯示原因。

<img src="docs/images/capture-annotate.png" width="830" alt="框好範圍後畫了紅框、箭頭和文字「這裡要改」，下方是工具列：矩形、箭頭、文字、馬賽克、復原、重做、釘到螢幕、存檔、取消、複製">

<img src="docs/images/settings-capture.png" width="700" alt="設定頁的快捷鍵：快速面板 ⇧⌘V、框選截圖 ⌃⇧⌘A、把剪貼簿釘到螢幕 F3，以及截圖存檔資料夾">

### 釘到螢幕

在面板選一筆按 ⌘T、框選截圖按 ⌘T，或按 **F3**（設定頁可改；MacBook 要按 fn＋F3）把剪貼簿現在的內容直接釘上去。圖片照原樣，文字和顏色釘成卡片。釘住的東西浮在最上層、所有桌面都看得到：

- 拖曳移動、滾輪縮放（文字卡片的滾輪是捲動）、**⌥＋滾輪調透明度**、⌘0 回到原本大小、⌘C 複製、Esc 或雙擊關閉。
- 選單列「**釘圖讓滑鼠穿透**」：打開後點不到釘圖，滑鼠直接操作底下的視窗；從同一個選單項目關掉。
- 結束 App 再打開，釘圖會放回原位（大小、透明度一樣）；那筆紀錄被刪掉的就不還原。

<img src="docs/images/pin-text.png" width="320" alt="釘在螢幕上的程式碼卡片（SQL）"> <img src="docs/images/pin-color.png" width="180" alt="釘在螢幕上的顏色卡片 #2563EB">

（以上是用瀏覽器示範模式拍的：`npm run dev` 後開 `capture.html`、`pin.html?id=5`。）

### 主視窗

- **每日總結 ⌘1**：←→ 換日期、重新產生、複製 Markdown、點「n 筆」看來源片段、每小時複製量；顯示幾點有來源編號。
- **時間軸 ⌘2**（第二期）：依天列出筆數與日報第一句，右邊是那天複製過的紀錄；「載入更早」、跳到某一天、匯出那天的 Markdown 或 JSON。
- **釘選分組 ⌘3**（第二期）：建立「RMS」「常用回覆」這類分組，拖曳或 ⌥ 加方向鍵排序；⌘1–⌘9 依這頁的順序。
- **設定與隱私 ⌘,**：第二期多了圖片文字辨識、記錄但不總結的 App、總結的做法、匯出全部、再走一次首次引導。

第一次打開 App 會先出現三步的引導（權限、快捷鍵、不記錄的 App），大約 1 分鐘。

---

## 每日總結

App 開著時，每天 23:50（可在設定改）自動整理當天複製過的內容，寫成 `~/Documents/pastes-daily/YYYY-MM-DD.md`，主視窗直接顯示。Mac 在那個時間睡著或 App 沒開，下次開 App 會補做前一天。也可以隨時在主視窗按「現在產生」。

模型服務在設定頁「每日總結」選：

- **本機 Ollama**（預設）：要先裝好，見下面。
- **OpenAI 相容 API**：填服務網址與模型名稱，例如內網 spark 的 vLLM、LM Studio、OpenRouter、OpenAI。重的推論可以不在 Mac 上跑。
- **Claude（Anthropic API）**：填模型名稱與 API key。

API key 按「存進鑰匙圈」存在 macOS 鑰匙圈，不放進資料庫、日報或匯出檔。「測試連線」送一句話確認能用。本機與內網的網址（localhost、192.168.*、10.*、*.local 等）直接可用；其他網址算雲端，要勾「允許把剪貼簿內容送到雲端模型」才會送，日報檔頭會註明用了哪個服務。「看圖模型」填了才會描述截圖。

用本機 Ollama 的話需要：

```sh
brew install ollama
ollama serve            # 或打開 Ollama App，讓它常駐
ollama pull qwen2.5:7b  # 約 4.7 GB；記憶體 16 GB 以上可改 qwen2.5:14b，在設定頁換模型名稱
```

送給模型前會再遮蔽一次敏感字串。日報每一點後面的 `[#123]` 是剪貼簿紀錄的編號，主視窗會顯示成可以點的「n 筆」。7B 模型常常漏寫編號，所以「總結的做法」預設「自動」：帶編號的要點不到八成時，改用「先分群再總結」（同一個 App、時間相近的紀錄分成一群，模型引用群編號，再換回原始紀錄的編號）重寫一次，那天會多花一次模型時間。設定頁可以固定用其中一種。

### 在日報上做筆記（第四期）

- 面板選一筆按 **⌘E** 寫備註（時間軸每一筆也有「備註」按鈕）。有備註的紀錄搜得到備註裡的字、不會被保留天數刪掉，會自動列進當天日報的「重點片段（我加了備註的）」，晚上總結時也會一起送給模型。
- 日報頁的 **「我的筆記」** 直接打字，停手 1 秒自動存進日報檔；還沒產生總結也能先寫。模型總結那一段按「編輯」可以改。
- **重新產生**只換模型那一段，我的筆記不會被動到；模型那一段你改過的話會先問。日報檔在 Obsidian 打開也能改，標記（`<!-- pastes:… -->`）看不到、別刪掉。

### 整理後貼上

面板選一筆按 ⌘K，打「整理」：只會列出這筆用得上的整理方式，例如 JSON 排版、SQL 排版、把 PDF 斷行接回一行、去掉項目符號、Excel 表格轉 Markdown 表格或 CSV、網頁或文件的富文本轉 Markdown。↵ 整理後貼上，⌘↵ 整理後只複製；原本那筆不會被改掉。

設定頁「記錄但不寫進日報的 App」裡的 App（例如私人聊天）照常記錄、搜得到，但不會送給模型。

### 也可以單獨跑腳本

腳本在 `scripts/pastes_daily.py`（App 裡也打包了一份），只用 Python 標準庫：

```sh
python3 scripts/pastes_daily.py --dry-run              # 看要送給模型的內容（已遮蔽）
python3 scripts/pastes_daily.py --date 2026-12-22      # 產生某一天
python3 scripts/pastes_daily.py --date 2026-12-22 --overwrite-edits  # 那天的模型總結改過也照樣換新（我的筆記不動）
python3 scripts/pastes_daily.py --source maccy         # 還是可以讀 Maccy 的資料庫
python3 scripts/pastes_daily.py --provider openai --base-url http://127.0.0.1:8099/v1 --model qwen3.8-flash-next --test-connection
PASTES_LLM_API_KEY=… python3 scripts/pastes_daily.py --provider anthropic --model claude-haiku-5-5 --allow-cloud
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

圖片文字辨識（第二期）用 macOS 內建的 Vision，在這台電腦上執行、不需要網路。辨識出的文字一樣套用上面的遮蔽規則，第二期只用在搜尋與預覽，不送模型。

---

## 手動驗收（本機腳本做不到的）

`scripts/verify/verify-local.sh` 已經在 Mac 上自動驗過擷取、隱私、暫停與忽略、圖片文字辨識、截圖判斷、全螢幕上的面板與釘圖、面板 ↓ ↵ 選到哪一筆、設定頁、日報「現在產生」與其他模型服務、釘選分組、匯入匯出、升級、搜尋效能，以及第三期的框選截圖、標註、存檔、釘圖卡片、透明度、滑鼠穿透、重開還原（框選用假的截圖代替真的螢幕畫面；見 [docs/stability.md](docs/stability.md)）。剩下要真的按鍵、授權、用眼睛看的，照順序做，大約 8 分鐘：

1. **換成新版**：選單列 pastes →「結束」，把 `target/release/bundle/macos/pastes.app` 拖進「應用程式」取代舊的，再打開。
2. **授權與貼上**：⇧⌘V →「給權限」→ 在系統設定打開 pastes → 回到備忘錄，⇧⌘V、↓、↵：倒數第二筆貼進去，沒有明顯延遲。在面板搜尋框打注音：選字窗看得到、沒被面板蓋住。（權限開著卻沒效果時，在輔助使用清單把 pastes 移除再加回。）
3. **截圖與全螢幕**：⌃⇧⌘4 框一段中文 → 把 VS Code 切成全螢幕 → ⇧⌘V：那張縮圖標「截」，搜尋圖裡的字找得到；按 ⌘T：釘圖出現在全螢幕上，拖曳、滾輪縮放、雙擊關閉。
4. **滑鼠拖曳**：主視窗 ⌘3，用滑鼠把一個釘選拖進別的分組。
5. **日報模型**：設定頁「每日總結」選模型服務。建議「OpenAI 相容 API」、網址 `http://127.0.0.1:8099/v1`（這台的 llm-pool，送到 spark）、模型 `qwen3.8-flash-next`，按「測試連線」再「儲存設定」。
6. **框選截圖**：按 ⌃⇧⌘A →「打開系統設定」→ 在「螢幕與系統錄音」打開 pastes → 選單列「結束」再打開 pastes。再按 ⌃⇧⌘A：畫面凍結、拖曳框一段、畫一個矩形、按 ↵，到備忘錄 ⌘V 貼得出來；再框一次按 ⌘T 釘住，按住 ⌥ 滾滾輪變淡。最後把 VS Code 切成全螢幕再按 ⌃⇧⌘A：框選層蓋在全螢幕上。
7. **F3**：複製一段文字，按 fn＋F3：文字卡片釘到螢幕。

有問題的話，把那一步和畫面告訴我。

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

## 第二期驗收步驟

在 Mac 上照順序做。標準與我在雲端測過的項目見 [docs/phase2.md](docs/phase2.md)。升級前建議先備份 `~/.pastes/pastes.sqlite`：第二期會把資料庫升到版本 2，第一期的 App 打不開版本 2。

**升級**
- [ ] 用第一期留下的 `~/.pastes` 打開第二期：舊紀錄與釘選都還在；接著複製一段文字，面板馬上看得到（升級後還能正常記錄）。

**首次引導**（要用全新的資料夾才看得到：`PASTES_HOME=/tmp/pastes-test npm run tauri dev`）
- [ ] 第一次打開出現三步引導；權限那步按「打開系統設定」能跳到輔助使用；三步走完不超過 1 分鐘，之後不再出現。

**截圖與文字辨識**
- [ ] ⌃⇧⌘4 框選一段有字的畫面（截到剪貼簿）→ 面板裡縮圖標「截」，類型是「截圖」。（這項是自動判斷，最需要在 Mac 確認。）
- [ ] 在 Safari 對網頁圖片按右鍵「拷貝影像」→ 類型是「圖片」，不是截圖。判斷錯的話 ⌘K「標成截圖」可以改。
- [ ] 幾秒後在面板搜尋截圖裡的一個英文字、一個中文詞 → 搜得到那張截圖；預覽的「圖中文字」正確。記下大約幾秒辨識完。
- [ ] 截一張含 `password=abc12345` 的畫面 → 「圖中文字」標「已遮蔽」，搜尋 `abc12345` 找不到，按「顯示原文」才看得到。
- [ ] Tab 切到「截圖」，或輸入 `type:shot` → 只剩截圖。

**釘到螢幕**（規格的情境 7）
- [ ] 截一張設計稿 → ⇧⌘V → ⌘T：面板收起、焦點回到原本的 App，截圖變成置頂小視窗，大小和原本看到的一樣（太大的縮到最長邊 480）。
- [ ] 拖曳移動、滾輪縮放、⌘0 回原大小、⌘C 複製、Esc（先點一下圖）與雙擊都能關閉。
- [ ] 切到另一個桌面（Space），釘圖還在。
- [ ] **全螢幕 App**（例如把 VS Code 全螢幕）裡按 ⇧⌘V 與 ⌘T → 面板與釘圖都出現在全螢幕畫面上。這是 tauri #9557 的風險，失敗的話請告訴我，第三期前要先改成 NSPanel。
- [ ] 同時釘 5 張，打字和切換 App 沒有變慢；活動監視器記下 pastes 的記憶體。
- [ ] 選單列「關閉所有釘圖」一次關掉。

**⌘K 與大預覽**
- [ ] ⌘K 打開動作選單，打「釘」篩選、↑↓ 選、↵ 執行、Esc 關閉；不能用的動作會說明原因。
- [ ] 搜尋框空白時 Space 打開大預覽，↑↓ 換一筆，Space 或 Esc 關閉；有字時用 ⌘Y。
- [ ] ⌘K「在主視窗的時間軸顯示」→ 主視窗跳到那天並框出那一筆。
- [ ] 整理：從 Chrome 網頁、Google 文件、Word、Excel、PDF 各拷一段，⌘K 打「整理」，貼到 Obsidian 或 VS Code 看結果對不對。

**時間軸與釘選分組**
- [ ] 主視窗 ⌘2：每天的筆數與日報第一句；「載入更早」能翻到 30 天前；「跳到」選一個日期。
- [ ] 「匯出 Markdown」「匯出 JSON」→ `~/Documents/pastes-export/` 出現檔案，敏感字串已遮蔽。
- [ ] ⌘3 新增「RMS」「常用回覆」兩個分組，用滑鼠把釘選拖進去並排序；回到面板，⌘1–⌘9 照這頁的順序，面板的釘選依分組分段。
- [ ] 鍵盤：點一筆後 ⌥↑ ⌥↓ 移動、⌥← ⌥→ 換組。重開 App 後排序還在。
- [ ] 刪除一個分組，裡面的釘選還在（移到未分組）。

**每日總結**
- [ ] 設定加一個「記錄但不寫進日報的 App」（例如 LINE），從它複製一段字，「現在產生」→ 日報開頭寫「1 筆來自不總結的 App」，內容沒提到它。
- [ ] 主視窗日報顯示「n/m 點有來源編號」。用一週後看這個比例是不是大多在八成以上。

**可存取性**
- [ ] 打開 VoiceOver（⌘F5），只用鍵盤走完情境 1（⇧⌘V、↓、↵），每一步都聽得懂念的內容。
- [ ] 深色模式下文字都看得清楚。

---

## 開發

```
crates/pastes-core/   平台無關的核心：分類、遮蔽、隱私判斷、SQLite + FTS5、匯入舊版、pastes-cli
src-tauri/            Tauri App：選單列、快捷鍵、視窗、指令；src/platform/macos.rs 是 macOS 剪貼簿與貼上
ui/                   前端（Svelte 5）：panel.html 快速面板、main.html 主視窗、pin.html 釘到螢幕的圖
scripts/              每晚總結腳本與測試、launchd 範本、check.sh
rules/                App 與腳本共用的敏感字串規則
docs/                 各期說明（phase1.md、phase2.md）、截圖
```

```sh
./scripts/check.sh          # 全部測試：svelte-check、vitest、cargo test、Python
npm run dev                 # 只開前端，用瀏覽器看 http://localhost:1420/panel.html（示範資料，不需要 Rust）
cargo run -p pastes-core --bin pastes-cli -- search kubectl   # 指令列搜尋同一個資料庫
cargo run --release -p pastes-core --bin pastes-cli -- bench 100000
```

`pastes-cli` 也可以 `import`、`stats`、`add`、`add-image 圖片 [--shot]`（驗證用）、`days`（有紀錄的日子）、`export [日期] [--json] [--raw]`，加 `--home 資料夾` 指定資料位置。

`scripts/verify/verify-local.sh` 在自己的 Mac 上跑驗收（先 `npm run tauri build -- --bundles app` 與 `cargo build --release -p pastes-core --bin pastes-cli`）。不需要輔助使用權限：資料放暫存資料夾（`PASTES_HOME`），用具名剪貼簿（`PASTES_PASTEBOARD`），用 App 的驗證通道（`PASTES_VERIFY_CMDS`，見 `src-tauri/src/verify.rs`）代替快捷鍵與選單列，用短暫執行的測試 App 模擬截圖程式（`PASTES_SCREENSHOT_BUNDLES`）。全螢幕那兩項會開一個測試視窗切成全螢幕約 10 秒；你正在用別的 App 時 macOS 不讓它到前景，這兩項記成 skip。設 `PASTES_V1_CLI` 指向第一期（commit 22b49ea）建出來的 pastes-cli 時，多跑一項「第一期資料庫升級」；設 `PASTES_VERIFY_MODEL` 為本機 Ollama 有的模型時，多跑一項「日報頁現在產生」（呼叫模型一次）。模型服務那幾項（P3-llm）用 `scripts/verify/fake_llm.py` 在本機起假的服務、用暫存鑰匙圈（`PASTES_KEYCHAIN`）存 API key，不碰登入鑰匙圈。驗證通道的 `js <視窗> <程式碼>` 在面板或主視窗的網頁裡執行 JavaScript，用來按按鈕、送按鍵給網頁。`scripts/verify/verify-macos.sh` 會改系統權限資料庫、清掉 `~/.pastes`，只在 GitHub 的 macOS 機器上跑。

`scripts/verify/verify_linux.py` 在 Linux 虛擬螢幕上實際開 App、用 xclip 複製文字與圖片，檢查第二期審查修掉的問題沒有回來（需要 Xvfb、xclip、ImageMagick、tesseract），結果寫成一份 Markdown。

在 Linux 上開發時，裝了 `tesseract`（加 `tesseract-ocr-chi-tra`）就會用它代替 Vision 辨識圖片文字，方便測整條流程；正式只支援 macOS 的 Vision。

---

## 已知限制

- 只支援 macOS。Linux 版能編譯、能跑（開發測試用），但沒有自動貼上；Windows 沒測過。跨平台在第五期。
- CI 的 Intel 機器上，⇧⌘V、↓、↵ 要約 1.5 到 2 秒才貼上（Apple Silicon 正常），原因還在查，見 [docs/stability.md](docs/stability.md)。
- 模擬 ⌘V 用的是實體按鍵位置，Dvorak 等鍵盤配置可能貼不上（會變成別的鍵）。
- 複製的內容照原樣保存（表格、含圖富文本、GIF、PDF、多張圖片、各 App 原生格式），↵ 貼回去跟直接從原 App 貼一樣；一筆的原樣超過「每筆上限」（預設 20 MB）時只留文字、HTML、RTF、圖片。
- 圖片文字辨識只用在搜尋與預覽，還不會寫進日報（第四期第二批）。原圖超過大小上限、只留縮圖的圖片不辨識。
- 截圖的自動判斷靠「系統截圖程式正在執行」這個線索，可能判斷錯，可以 ⌘K 手動改。
- 釘圖每張是一個網頁視窗，比原生的截圖工具多吃記憶體（一張約 36 MB）。
- 框選截圖用系統的 `screencapture` 指令先拍下每個螢幕再框，按下快捷鍵到出現框選層約 0.3～0.5 秒；拍的是當下的畫面，影片或動畫不會停在你按的那一瞬間之後。
- 標註只有矩形、箭頭、文字、馬賽克；橢圓、畫筆、螢光筆、編號標記，以及在釘圖上開標註，之後再做。
- 富文字只保存 HTML 與 RTF；其他格式（例如 Office 的私有格式）貼回時會變成純文字或 HTML。
- 選單列圖示按住 ⌥ 點擊「忽略下一次複製」的手勢沒有做，改成選單項目。
- 每日總結只在 App 開著時自動產生。
- 沒有 Apple 開發者簽章與公證（第五期再決定是否付 99 美元年費）。
