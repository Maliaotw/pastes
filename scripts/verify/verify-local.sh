#!/bin/bash
# pastes 本機驗收：可以在自己的 Mac 上跑，不需要輔助使用權限、不需要 sudo。
#
#   scripts/verify/verify-local.sh [輸出資料夾]
#
# 先 `npm run tauri build -- --bundles app` 與 `cargo build --release -p pastes-core --bin pastes-cli`。
#
# 不動使用者的東西：
# - 資料放在輸出資料夾（PASTES_HOME），不碰 ~/.pastes、~/Documents
# - 用具名的剪貼簿（PASTES_PASTEBOARD），不蓋掉系統剪貼簿，正在用的 pastes 也不會記錄
# - 不改權限資料庫、不關使用者的 App；只關自己開的測試 App
# 會看得到的：全螢幕那一項會開一個測試視窗並切成全螢幕約 10 秒，然後自己結束。
#
# 用 App 的驗證通道（PASTES_VERIFY_CMDS，見 src-tauri/src/verify.rs）代替按快捷鍵與點選單列，
# 走的是同一段程式。要真的按鍵、貼到別的 App、看畫面的項目，列在 README「手動驗收」。
# 每項一列 results.tsv：編號、pass/fail/skip、說明。編號對應 README 驗收步驟（P1-、P2- 開頭）。

set -u
export LC_ALL=en_US.UTF-8 LANG=en_US.UTF-8
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT=${1:-$(mktemp -d "${TMPDIR:-/tmp}/pastes-verify.XXXXXX")}
mkdir -p "$OUT/work"
OUT=$(cd "$OUT" && pwd)
APP=${PASTES_APP:-$ROOT/target/release/bundle/macos/pastes.app}
CLI=${PASTES_CLI:-$ROOT/target/release/pastes-cli}
FIX=$HERE/fixtures
HOME_DIR=$OUT/home
DB=$HOME_DIR/pastes.sqlite
PB=pastes-verify-$$
CMDS=$OUT/cmds.txt
ERR=$OUT/app.err
RES=$OUT/results.tsv
LOG=$OUT/verify.log
: >"$RES"; : >"$LOG"; : >"$CMDS"

[ -x "$APP/Contents/MacOS/pastes" ] || { echo "找不到 ${APP}，先 npm run tauri build -- --bundles app" >&2; exit 2; }
[ -x "$CLI" ] || { echo "找不到 ${CLI}，先 cargo build --release -p pastes-core --bin pastes-cli" >&2; exit 2; }

log() { echo "[$(date +%H:%M:%S)] $*" | tee -a "$LOG"; }
result() { printf '%s\t%s\t%s\n' "$1" "$2" "$3" >>"$RES"; log "== $1 $2：$3"; }
pass() { result "$1" pass "$2"; }
fail() { result "$1" fail "$2"; }
skip() { result "$1" skip "$2"; }
sql() { sqlite3 -batch -noheader "$DB" "$1" 2>>"$LOG"; }
q() { printf "%s" "$1" | sed "s/'/''/g"; }

# ---------- 工具 ----------
log "編譯驗證小工具"
swiftc -O "$HERE/pbtool.swift" -o "$OUT/work/pbtool" 2>>"$LOG" || { echo "pbtool 編譯失敗" >&2; exit 2; }
swiftc -O "$HERE/wintool.swift" -o "$OUT/work/wintool" 2>>"$LOG" || { echo "wintool 編譯失敗" >&2; exit 2; }
FSAPP=$OUT/work/FullscreenTest.app
mkdir -p "$FSAPP/Contents/MacOS" && cp "$OUT/work/wintool" "$FSAPP/Contents/MacOS/wintool"
cat >"$FSAPP/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>wintool</string><key>CFBundleIdentifier</key><string>tw.maliao.pastes.verify-fullscreen</string><key>CFBundleName</key><string>wintool</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>
EOF
# 模擬系統截圖程式：一個短暫執行就結束的 App，App 用 PASTES_SCREENSHOT_BUNDLES 把它當成截圖程式
SHOTAPP=$OUT/work/FakeScreenshot.app; SHOTID=tw.maliao.pastes.verify-screenshot
mkdir -p "$SHOTAPP/Contents/MacOS" && cp "$OUT/work/wintool" "$SHOTAPP/Contents/MacOS/wintool"
cat >"$SHOTAPP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>wintool</string><key>CFBundleIdentifier</key><string>$SHOTID</string><key>CFBundleName</key><string>FakeScreenshot</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>
PLIST
P() { "$OUT/work/pbtool" "$PB" "$@"; }
WT() { "$OUT/work/wintool" "$@"; }

# 等某段文字被記錄（最多 3 秒）
wait_clip() {
  local t; t=$(q "$1")
  for _ in $(seq 1 30); do
    local id; id=$(sql "select id from clips where text='$t' or masked='$t' order by last_seen desc limit 1")
    [ -n "$id" ] && { echo "$id"; return 0; }
    sleep 0.1
  done
  return 1
}
# 確定某段文字「沒有」被記錄（等 2.5 秒：監看 250ms 一次，空白時最多重讀 2 秒）
no_clip() {
  sleep 2.5
  local t; t=$(q "$1")
  [ "$(sql "select count(*) from clips where text like '%$t%' or masked like '%$t%'")" = "0" ]
}
# 送一個驗證指令，等 App 回報結果
# 指令編號＝指令檔第幾行（不用變數計數：在 $(...) 裡呼叫時變數改不到外面）
vcmd() {
  local NCMD; NCMD=$(( $(wc -l <"$CMDS") + 1 ))
  printf '%s\n' "$*" >>"$CMDS"
  for _ in $(seq 1 80); do
    local line; line=$(grep -m1 "^\[verify\] $NCMD " "$ERR" 2>/dev/null)
    [ -n "$line" ] && { echo "${line#*→ }"; return 0; }
    sleep 0.1
  done
  echo "逾時"; return 1
}

# 在 App 的網頁裡執行一段 JavaScript（async 函式的內容，只能一行），印出回傳值；出錯印「err …」
vjs() {
  local r; r=$(vcmd "js $1 $2"); local id=${r##*sent }
  case "$r" in "sent "*) ;; *) echo "err $r"; return 1;; esac
  for _ in $(seq 1 $(( ${3:-10} * 10 ))); do
    local line; line=$(grep -m1 "^\[verify\] js-result $id " "$ERR" 2>/dev/null)
    [ -n "$line" ] && { line=${line#*js-result $id }; echo "${line#ok }"; case "$line" in ok*) return 0;; *) return 1;; esac; }
    sleep 0.1
  done
  echo "err 逾時"; return 1
}

# ---------- 開 App ----------
mkdir -p "$HOME_DIR" "$OUT/save"
# 框選截圖的假截圖：主螢幕大小的灰底，紅色方塊在邏輯座標 (200,150) 起 300×200，棋盤格在 (560,160) 起 120×120
read -r _ _ SW SH SCALE <<<"$(WT screens | head -1)"; SC=${SCALE%.*}; [ -n "$SC" ] && [ "$SC" -ge 1 ] 2>/dev/null || SC=1
CAPIMG=$OUT/work/capture.png
WT testimage $((SW * SC)) $((SH * SC)) "$CAPIMG" $((200 * SC)) $((150 * SC)) $((300 * SC)) $((200 * SC)) $((560 * SC)) $((160 * SC)) $((120 * SC)) $((120 * SC))
# 暫存鑰匙圈（App 用 PASTES_KEYCHAIN 存 API key，不碰登入鑰匙圈）與假的模型服務
KC=$OUT/work/verify.keychain-db
security create-keychain -p pastes-verify "$KC" 2>>"$LOG" && security unlock-keychain -p pastes-verify "$KC" 2>>"$LOG"
FAKELOG=$OUT/work/fake_llm.jsonl; : >"$FAKELOG"
python3 "$HERE/fake_llm.py" "$FAKELOG" "$OUT/work/fake_llm.port" 2>>"$LOG" &
FAKEPID=$!
log "啟動 ${APP}（PASTES_HOME=${HOME_DIR}，剪貼簿 ${PB}）"
launch() {
  PASTES_KEYCHAIN="$KC" PASTES_HOME="$HOME_DIR" PASTES_PASTEBOARD="$PB" PASTES_VERIFY_CMDS="$CMDS" PASTES_SCREENSHOT_BUNDLES="$SHOTID" PASTES_DEBUG_SHOW=none PASTES_DEBUG_PANEL=1 \
    PASTES_CAPTURE_IMAGE="$CAPIMG" PASTES_CAPTURE_SAVE_DIR="$OUT/save" \
    "$APP/Contents/MacOS/pastes" >>"$OUT/app.log" 2>"$ERR" &
  PID=$!
}
launch
cleanup() { kill "$PID" "$FAKEPID" 2>/dev/null; security delete-keychain "$KC" 2>/dev/null; pkill -f "$FSAPP/Contents/MacOS/wintool" 2>/dev/null; pkill -f "$SHOTAPP/Contents/MacOS/wintool" 2>/dev/null; }
trap cleanup EXIT
for _ in $(seq 1 50); do [ -f "$DB" ] && grep -q '面板模式' "$ERR" 2>/dev/null && break; sleep 0.2; done
sleep 1

# P1-1 選單列 App：沒有 Dock 圖示（accessory），選單列有圖示（狀態列層級 25 的視窗）
policy=$(WT policy "$PID"); vcmd state >/dev/null; tray=$(grep -m1 '^\[verify\] state tray' "$ERR")
case "$policy $tray" in
  "accessory "*"present rect=Some"*) pass P1-1 "App 啟動後是選單列 App（activationPolicy=accessory，不在 Dock），選單列圖示已放上選單列（${tray#*rect=}）";;
  *) fail P1-1 "activationPolicy=${policy}；${tray:-沒有選單列圖示的狀態}";;
esac

# ---------- 擷取 ----------
P text 'kubectl get pods'; id=$(wait_clip 'kubectl get pods')
[ -n "$id" ] && [ "$(sql "select kind from clips where id=$id")" = code ] && pass P1-3 "指令 kubectl get pods 記成「程式碼」" || fail P1-3 "id=${id:-沒記錄} kind=$(sql "select kind from clips where id=${id:-0}")"

P html '<b>粗體字</b> 和一般字 pastes-rich' '粗體字 和一般字 pastes-rich'; id=$(wait_clip '粗體字 和一般字 pastes-rich')
fmt=$(sql "select format from blobs where clip_id=${id:-0} and format in ('public.html','public.rtf') limit 1")
[ -n "$id" ] && [ "$(sql "select kind from clips where id=$id")" = text ] && [ -n "$fmt" ] && pass P1-4 "含格式的文字記成「文字」，另存 ${fmt}（↵ 保留格式、⇧↵ 去掉格式用）" || fail P1-4 "id=${id:-沒記錄} 格式=${fmt:-沒有}"

P text 'https://github.com/Maliaotw/pastes'; l=$(wait_clip 'https://github.com/Maliaotw/pastes')
P text '#2563EB'; c=$(wait_clip '#2563EB')
kl=$(sql "select kind from clips where id=${l:-0}"); kc=$(sql "select kind from clips where id=${c:-0}")
[ "$kl" = link ] && [ "$kc" = color ] && pass P1-5 "網址記成「連結」、#2563EB 記成「顏色」" || fail P1-5 "網址 ${kl:-沒記錄}、顏色 ${kc:-沒記錄}"

before=$(sql "select count(*) from clips where kind='image'")
P image "$FIX/wrapped_token.png"; sleep 1.2
img=$(sql "select id from clips where kind='image' order by id desc limit 1")
bp=$(sql "select path from blobs where clip_id=${img:-0} and format='public.png' limit 1")
[ "$(sql "select count(*) from clips where kind='image'")" -gt "$before" ] && [ -f "$bp" ] && pass P1-6 "剪貼簿上的圖片記成「圖片」，原圖存在 blobs" || fail P1-6 "圖片 id=${img:-沒記錄} 原圖=${bp:-沒有}"

touch "$OUT/work/finder-file.txt"
P files "$OUT/work/finder-file.txt"; sleep 1.2
kf=$(sql "select kind||' '||text from clips where kind='file' order by id desc limit 1")
case "$kf" in "file "*finder-file.txt*) pass P1-7 "Finder 複製的檔案記成「檔案」，存路徑";; *) fail P1-7 "最新的檔案紀錄：${kf:-沒有}";; esac

P text 'dup-check 重複測試'; wait_clip 'dup-check 重複測試' >/dev/null; P text 'dup-other 中間'; wait_clip 'dup-other 中間' >/dev/null
P text 'dup-check 重複測試'; sleep 1
n=$(sql "select count(*)||' '||max(copy_count) from clips where text='dup-check 重複測試'")
top=$(sql "select text from clips where pinned=0 order by last_seen desc limit 1")
[ "$n" = "1 2" ] && [ "$top" = 'dup-check 重複測試' ] && pass P1-8 "同一段複製兩次：1 筆、2 次、排到最上面" || fail P1-8 "筆數與次數 ${n}，最上面「${top}」"

# 別的 App 先清空剪貼簿、0.7 秒後才寫入：監看讀到空的那一刻不能把這次複製丟掉
P slow 700 'slow-writer 慢慢寫入的一筆'
id=$(wait_clip 'slow-writer 慢慢寫入的一筆')
[ -n "$id" ] && pass S-1 "剪貼簿清空 0.7 秒後才寫入內容，仍然記錄到（讀到空的時候會重讀）" || fail S-1 "清空後才寫入的內容沒有記錄"

# ---------- 隱私 ----------
P concealed 'secret-from-1password 機密'
no_clip 'secret-from-1password' && pass P1-18 "標成 org.nspasteboard.ConcealedType 的內容沒有記錄" || fail P1-18 "機密格式的內容被記錄了"

P text 'password=abc12345'; id=$(wait_clip 'password=abc12345')
masked=$(sql "select redacted||' '||coalesce(masked,'') from clips where id=${id:-0}")
hits=$("$CLI" --home "$HOME_DIR" search abc12345 2>&1 | tail -1)
case "$masked" in "1 "*已遮蔽*) case "$hits" in 0\ 筆*) pass P1-19 "password=abc12345 遮蔽顯示「${masked#1 }」，搜尋 abc12345 0 筆";; *) fail P1-19 "遮蔽了但搜得到：${hits}";; esac;; *) fail P1-19 "沒有遮蔽：${masked:-沒記錄}";; esac

vcmd menu pause:30 >/dev/null
P text 'while-paused 暫停中'
paused_ok=no; no_clip 'while-paused' && paused_ok=yes
vcmd menu resume >/dev/null
P text 'after-resume 恢復後'; r=$(wait_clip 'after-resume 恢復後')
[ "$paused_ok" = yes ] && [ -n "$r" ] && pass P1-20 "選單「暫停記錄 30 分鐘」後複製沒記錄；「恢復記錄」後恢復" || fail P1-20 "暫停中沒記錄=${paused_ok}，恢復後=${r:-沒記錄}"

vcmd menu ignore >/dev/null
P text 'ignored-first 要忽略'; ig=no; no_clip 'ignored-first' && ig=yes
P text 'ignored-second 要記錄'; s2=$(wait_clip 'ignored-second 要記錄')
[ "$ig" = yes ] && [ -n "$s2" ] && pass P1-21 "「忽略下一次複製」後第一次沒記錄、第二次有" || fail P1-21 "第一次沒記錄=${ig}，第二次=${s2:-沒記錄}"

# 「忽略下一次」遇到清空後才寫入的複製：要忽略的是那次複製的內容，不是清空的瞬間
vcmd menu ignore >/dev/null
P slow 700 'ignored-slow 慢寫入要忽略'; igs=no; no_clip 'ignored-slow' && igs=yes
P text 'after-ignored-slow 要記錄'; s3=$(wait_clip 'after-ignored-slow 要記錄')
[ "$igs" = yes ] && [ -n "$s3" ] && pass S-2 "「忽略下一次」遇到清空 0.7 秒後才寫入的複製：那次內容沒記錄，下一次有" || fail S-2 "慢寫入的內容沒記錄=${igs}，下一次=${s3:-沒記錄}"

k=$(sql "select id from clips where text='kubectl get pods'")
sql "update clips set pinned=1, pin_sort=1 where id=${k:-0}"
recent=$(sql "select count(*) from clips where pinned=0 and keep=0")
vcmd menu delete15 >/dev/null; sleep 0.5
left=$(sql "select count(*) from clips where pinned=0 and keep=0"); pinned=$(sql "select count(*) from clips where pinned=1")
[ "$recent" -gt 0 ] && [ "$left" = 0 ] && [ "$pinned" = 1 ] && pass P1-22 "「刪除最近 15 分鐘」刪掉 ${recent} 筆，釘選的 1 筆還在" || fail P1-22 "刪除前 ${recent} 筆，刪除後剩 ${left} 筆，釘選 ${pinned} 筆"

# ---------- 第二期：圖片文字辨識與截圖判斷 ----------
P image "$FIX/zh_lines.png"; t0=$(date +%s)
zh=""; for _ in $(seq 1 100); do zh=$(sql "select id from clips where kind='image' and ocr_status='done' and ocr_masked like '%報表%'"); [ -n "$zh" ] && break; sleep 0.1; done
secs=$(( $(date +%s) - t0 ))
if [ -n "$zh" ]; then
  s1=$("$CLI" --home "$HOME_DIR" search 報表 | grep -c "^#$zh "); s2=$("$CLI" --home "$HOME_DIR" search connection | grep -c "^#$zh "); s3=$("$CLI" --home "$HOME_DIR" search abc12345 2>&1 | tail -1)
  om=$(sql "select ocr_masked from clips where id=$zh" | tr '\n' '|')
  if [ "$s1" = 1 ] && [ "$s2" = 1 ] && case "$s3" in 0\ 筆*) true;; *) false;; esac && case "$om" in *已遮蔽*) true;; *) false;; esac; then
    pass P2-ocr "截圖裡的中文「報表」與英文「connection」都搜得到（約 ${secs} 秒內辨識完）；圖中的 password=abc12345 遮蔽、搜不到"
  else fail P2-ocr "報表=${s1} connection=${s2} abc12345=${s3} 圖中文字=${om}"; fi
else fail P2-ocr "10 秒內沒有辨識出「報表」：$(sql "select ocr_status||' '||coalesce(ocr_masked,'') from clips where kind='image' order by id desc limit 1")"; fi

# ⌃⇧⌘4：截圖程式框選時一直開著，寫進剪貼簿後馬上結束，監看讀到圖片時它已經不在了
open -n "$SHOTAPP" --args linger 1; sleep 1.6
running=$(pgrep -f "$SHOTAPP/Contents/MacOS/wintool" >/dev/null && echo 還在 || echo 已結束)
P image "$FIX/shot_sample.png"; sleep 1
sh=$(sql "select shot from clips where kind='image' order by last_seen desc limit 1")
[ "$sh" = 1 ] && pass P2-shot "截圖程式剛結束（${running}）時剪貼簿出現的純圖片標成截圖" || fail P2-shot "截圖程式剛結束（${running}）時出現的圖片 shot=${sh}，沒有標成截圖"
sleep 3.5   # 超過 3 秒，之後的圖片不再算截圖

P image-url "$FIX/wrapped_token.png" 'https://example.com/a.png'; sleep 1
sh=$(sql "select shot from clips where kind='image' order by last_seen desc limit 1")
[ "$sh" = 0 ] && pass P2-shot-web "附網址的圖片（瀏覽器「拷貝影像」）不標成截圖" || fail P2-shot-web "附網址的圖片 shot=${sh}"

# ---------- 第二期：全螢幕 App 上的快速面板與釘圖 ----------
open -n "$FSAPP" --args fullscreen-app 12
for _ in $(seq 1 40); do [ "$(WT fullscreen-on)" = yes ] && break; sleep 0.25; done
fs=$(WT fullscreen-on); sleep 1
vcmd panel >/dev/null; sleep 0.8
panel_on=$(WT onscreen "$PID" | awk '$1==1000' | wc -l | tr -d ' ')
st_panel=$(grep '^\[verify\] state panel' "$ERR" | tail -1)
pinr=$(vcmd pin "$zh"); sleep 1.2
pin_on=$(WT onscreen "$PID" | awk '$1==3' | wc -l | tr -d ' ')
panel_after=$(WT onscreen "$PID" | awk '$1==1000' | wc -l | tr -d ' ')
fs_after=$(WT fullscreen-on)
log "全螢幕：全螢幕 App=${fs}/${fs_after}，面板在畫面上=${panel_on}，釘圖=${pinr} 在畫面上=${pin_on}，釘圖後面板=${panel_after}"
if [ "$fs" != yes ]; then
  # macOS 14 起是合作式啟動：使用者正在用別的 App 時，測試 App 到不了前景、切不了全螢幕
  if ioreg -n Root -d1 -a 2>/dev/null | grep -A1 CGSSessionScreenIsLocked | grep -q '<true/>'; then
    skip P2-fullscreen "測試 App 沒能切成全螢幕（螢幕鎖定中，App 到不了前景）。解鎖後再跑一次"
  else
    skip P2-fullscreen "測試 App 沒能切成全螢幕（使用者正在用 $(osascript -e 'tell application "System Events" to name of first process whose frontmost is true' 2>/dev/null)，macOS 不讓它到前景）。電腦閒置時再跑一次"
  fi
elif [ "$fs" = yes ] && [ "$fs_after" = yes ] && [ "$panel_on" -ge 1 ] && [ "$pin_on" -ge 1 ] && [ "$panel_after" = 0 ]; then
  pass P2-fullscreen "全螢幕 App 前景時：叫出的面板在同一個畫面上；⌘T 後面板收起、釘圖出現在全螢幕畫面上，全螢幕 App 還在前面"
else fail P2-fullscreen "全螢幕 App=${fs}/${fs_after}，面板 ${panel_on}，釘圖（${pinr}）${pin_on}，釘圖後面板 ${panel_after}"; fi
pkill -f "$FSAPP/Contents/MacOS/wintool" 2>/dev/null; sleep 2
pin_still=$(WT onscreen "$PID" | awk '$1==3' | wc -l | tr -d ' ')
if [ "$fs" != yes ]; then skip P2-pin-spaces "全螢幕那一項沒跑成"
else [ "$pin_still" -ge 1 ] && pass P2-pin-spaces "離開全螢幕回到一般桌面，釘圖還在（出現在所有桌面）" || fail P2-pin-spaces "離開全螢幕後釘圖不在畫面上"; fi

# ---------- 資料 ----------
LEG=$OUT/work/legacy; mkdir -p "$LEG/20261201" "$LEG/20261202"
printf 'legacy one 舊版第一筆' >"$LEG/20261201/093000"; printf 'legacy two 舊版第二筆' >"$LEG/20261201/101500"; printf 'legacy three 舊版第三筆' >"$LEG/20261202/140000"
"$CLI" --home "$HOME_DIR" import "$LEG" >>"$LOG" 2>&1; n1=$(sql "select count(*) from clips where keep=1")
"$CLI" --home "$HOME_DIR" import "$LEG" >>"$LOG" 2>&1; n2=$(sql "select count(*) from clips where keep=1")
[ "$n1" = 3 ] && [ "$n2" = 3 ] && pass P1-26 "匯入舊版資料夾 3 筆，再匯入一次還是 3 筆（App 開著時用 pastes-cli 匯入）" || fail P1-26 "第一次 ${n1} 筆，第二次 ${n2} 筆"

exp=$("$CLI" --home "$HOME_DIR" export --json 2>>"$LOG")
if echo "$exp" | grep -q 'legacy one' && ! echo "$exp" | grep -q 'abc12345'; then pass P2-export "匯出 JSON 有紀錄，敏感字串已遮蔽"; else fail P2-export "匯出內容不對（有沒有 legacy one、abc12345 是否遮蔽）"; fi

# 第二期升級：第一期 pastes-cli 建的資料庫（版本 1），新版打開後升到版本 2，資料與釘選都在，App 照常記錄。
# 要給第一期的 pastes-cli：git worktree add /tmp/pastes-v1 22b49ea && cargo build --release -p pastes-core --bin pastes-cli
if [ -n "${PASTES_V1_CLI:-}" ] && [ -x "$PASTES_V1_CLI" ]; then
  UH=$OUT/work/upgrade; mkdir -p "$UH"
  for t in 'kubectl get pods' '月底報表要寄給 PM' 'password=abc12345'; do "$PASTES_V1_CLI" --home "$UH" add "$t" >/dev/null; done
  sqlite3 "$UH/pastes.sqlite" "update clips set pinned=1, pin_sort=1 where text='kubectl get pods'"
  v_before=$(sqlite3 "$UH/pastes.sqlite" "pragma user_version")
  "$CLI" --home "$UH" stats >/dev/null 2>>"$LOG"
  v_after=$(sqlite3 "$UH/pastes.sqlite" "pragma user_version"); kept=$(sqlite3 "$UH/pastes.sqlite" "select count(*)||'/'||sum(pinned) from clips")
  found=$("$CLI" --home "$UH" search 報表 2>&1 | tail -1)
  cols=$(sqlite3 "$UH/pastes.sqlite" "select count(*) from pragma_table_info('clips') where name in ('shot','pin_group','note','note_at')")
  if [ "$v_before" = 1 ] && [ "$v_after" = 3 ] && [ "$cols" = 4 ] && [ "$kept" = "3/1" ] && case "$found" in 1\ 筆*) true;; *) false;; esac; then
    pass P2-upgrade "第一期的資料庫（版本 1）打開後直接升到版本 3（第二期與第四期的欄位都加上）：3 筆與 1 個釘選都在，搜尋正常"
  else fail P2-upgrade "版本 ${v_before} → ${v_after}，新欄位 ${cols}/4，紀錄/釘選 ${kept}，搜尋「報表」${found}"; fi
else
  skip P2-upgrade "沒有給第一期的 pastes-cli（PASTES_V1_CLI），升級沒驗"
fi

# ---------- 介面（在網頁裡操作，和點按鈕、按鍵走同一套前端程式；真的滑鼠拖曳與 ⌘V 要人做） ----------
W='const w=ms=>new Promise(r=>setTimeout(r,ms)); const btn=t=>[...document.querySelectorAll("button")].find(b=>b.innerText.trim()===t);'
# P1-9 面板 ↓ ↵：貼上面板第二列那一筆（沒有輔助使用權限，所以只驗到寫進剪貼簿、收起面板）
P text 'panel-enter 第一筆'; wait_clip 'panel-enter 第一筆' >/dev/null; P text 'panel-enter 最新'; wait_clip 'panel-enter 最新' >/dev/null
vcmd panel >/dev/null; sleep 0.8
row2=$(vjs panel 'const k=key=>(document.activeElement||document.body).dispatchEvent(new KeyboardEvent("keydown",{key,bubbles:true,cancelable:true})); const rows=[...document.querySelectorAll(".row")]; const t=rows[1]?.innerText||""; k("ArrowDown"); await new Promise(r=>setTimeout(r,80)); k("Enter"); return t.replace(/\n/g," ")')
sleep 1.5
pid_=$(grep -o '貼上 #[0-9]* 寫入剪貼簿' "$ERR" | tail -1 | grep -o '[0-9]*')
ptext=$(sql "select coalesce(masked,text) from clips where id=${pid_:-0}")
msg=$(vjs panel 'return document.body.innerText.match(/已貼上|已複製[^\n]*/)?.[0] || ""')
vcmd hide >/dev/null
if [ -n "$pid_" ] && [ -n "$ptext" ] && case "$row2" in *"${ptext:0:12}"*) true;; *) false;; esac; then
  pass P1-9 "面板按 ↓ ↵：貼上第二列那一筆（#${pid_}「${ptext:0:20}」），後端 $(grep "貼上 #$pid_ " "$ERR" | sed -n 's/.*寫入剪貼簿：\([0-9]*\) ms.*/\1/p' | tail -1) ms 寫好剪貼簿，面板顯示「${msg}」。送出 ⌘V 要輔助使用權限，見手動清單"
else fail P1-9 "第二列「${row2}」，貼上 #${pid_:-沒有}「${ptext}」"; fi

# P1-settings 設定頁：改模型與日報資料夾、按「儲存設定」，資料庫裡的設定跟著變
DAILY=$OUT/daily; mkdir -p "$DAILY"; MODEL=${PASTES_VERIFY_MODEL:-qwen2.5:7b}
vcmd 'menu settings' >/dev/null; sleep 1
r=$(vjs main "$W"' const f=t=>[...document.querySelectorAll("label")].find(l=>l.innerText.trim().startsWith(t)).querySelector("input"); const set=(el,v)=>{el.value=v; el.dispatchEvent(new Event("input",{bubbles:true}));}; set(f("模型名稱"),"'"$MODEL"'"); set(f("日報資料夾"),"'"$DAILY"'"); await w(100); btn("儲存設定").click(); await w(800); return /已儲存/.test(document.body.innerText)')
st=$(sql "select json_extract(value,'\$.summary_model')||'|'||json_extract(value,'\$.summary_out_dir') from settings where key='app'")
[ "$r" = true ] && [ "$st" = "$MODEL|$DAILY" ] && pass P1-settings "設定頁改模型名稱（${MODEL}）與日報資料夾、按「儲存設定」：畫面顯示已儲存，資料庫的設定跟著變" || fail P1-settings "畫面 ${r}，資料庫 ${st}"

# P1-summary 日報頁按「現在產生」：要給本機有的模型（PASTES_VERIFY_MODEL），會呼叫 Ollama 一次
if [ -n "${PASTES_VERIFY_MODEL:-}" ]; then
  vcmd 'menu summary' >/dev/null; sleep 1
  vjs main "$W"' btn("現在產生").click(); return 1' >/dev/null
  today=$(date +%F); srow=""
  for _ in $(seq 1 180); do srow=$(sql "select status||'|'||coalesce(path,'') from summaries where date='$today' and status in ('ok','error','empty')"); [ -n "$srow" ] && break; sleep 1; done
  sleep 0.5; r=$(vjs main 'return (document.querySelector("main")?.innerText.match(/[0-9]+ 筆紀錄[^\n]*/)?.[0] || "").slice(0,90)')
  if [ "${srow%%|*}" = ok ] && [ -f "$DAILY/$today.md" ] && ! grep -q abc12345 "$DAILY/$today.md"; then
    pass P1-summary "日報頁按「現在產生」：${r}；日報檔在指定的資料夾，敏感字串沒有寫進去"
  else fail P1-summary "畫面「${r}」，資料庫 ${srow}"; fi
else skip P1-summary "沒有給本機模型（PASTES_VERIFY_MODEL），日報沒驗"; fi

# ---------- 第三期 A：日報接其他模型服務（假的 OpenAI 相容服務與 Claude 服務，跑在本機） ----------
FPORT=$(cat "$OUT/work/fake_llm.port" 2>/dev/null); FKEY=sk-verify-NOTREAL0123456789
SETF='const f=t=>[...document.querySelectorAll("label")].find(l=>l.innerText.trim().startsWith(t)); const inp=t=>f(t).querySelector("input,select"); const set=(el,v)=>{el.value=v; el.dispatchEvent(new Event("input",{bubbles:true})); el.dispatchEvent(new Event("change",{bubbles:true}));};'
if [ -z "$FPORT" ]; then fail P3-llm "假的模型服務沒起來"; else
  vcmd 'menu settings' >/dev/null; sleep 1
  # 選 OpenAI 相容、填本機網址與 key、存進鑰匙圈、測試連線、儲存
  r=$(vjs main "$W $SETF"' set(inp("模型服務"),"openai"); await w(200); set(inp("服務網址"),"http://127.0.0.1:'"$FPORT"'/v1"); set(inp("模型名稱"),"fake-model"); await w(300); set(inp("API key"),"'"$FKEY"'"); await w(100); btn("存進鑰匙圈").click(); await w(800); const km=document.body.innerText.includes("已存進鑰匙圈"); btn("測試連線").click(); for(let i=0;i<100&&!/可以用|錯誤|失敗|雲端/.test(document.querySelector("[role=status]")?.innerText||"");i++) await w(100); const tm=[...document.querySelectorAll("[role=status]")].map(e=>e.innerText).join(" / "); btn("儲存設定").click(); await w(800); return km+" | "+tm' 20)
  kc_key=$(security find-generic-password -s tw.maliao.pastes.llm -a openai -w "$KC" 2>/dev/null)
  auth=$(python3 -c 'import json,sys;l=[json.loads(x) for x in open(sys.argv[1])];print(l[-1]["headers"].get("authorization","") if l else "")' "$FAKELOG")
  in_db=$(sql "select count(*) from settings where value like '%$FKEY%'")
  st=$(sql "select json_extract(value,'\$.llm_provider')||'|'||json_extract(value,'\$.llm_base_url')||'|'||json_extract(value,'\$.summary_model') from settings where key='app'")
  case "$r" in "true | 可以用"*) ok1=yes;; *) ok1=no;; esac
  if [ "$ok1" = yes ] && [ "$kc_key" = "$FKEY" ] && [ "$auth" = "Bearer $FKEY" ] && [ "$in_db" = 0 ] && [ "$st" = "openai|http://127.0.0.1:$FPORT/v1|fake-model" ]; then
    pass P3-llm "設定頁選「OpenAI 相容 API」、填本機網址與 API key：key 存進鑰匙圈（不在資料庫），「測試連線」顯示「${r#true | }」，服務收到 Bearer key"
  else fail P3-llm "畫面「${r}」，鑰匙圈 ${kc_key:-沒有}，服務收到「${auth}」，資料庫有 key ${in_db} 筆，設定 ${st}"; fi

  # 用這個服務產生日報：日報檔頭寫服務名稱、思考過程與 key 不寫進去、送出的內容已遮蔽
  # （App 的錯誤輸出裡只排除驗證通道回顯的 js 指令：那一行是這個腳本自己送進去、含 key 的指令）
  n0=$(wc -l <"$FAKELOG" | tr -d ' ')
  vcmd 'menu summary' >/dev/null; sleep 1
  vjs main "$W"' const b=[...document.querySelectorAll("button")].find(b=>/^(現在產生|重新產生)$/.test(b.innerText.trim())); b.click(); return 1' >/dev/null
  today=$(date +%F); srow=""
  for _ in $(seq 1 60); do srow=$(sql "select status from summaries where date='$today' and model='fake-model' and status in ('ok','error','empty')"); [ -n "$srow" ] && break; sleep 0.5; done
  md="$DAILY/$today.md"; sent=$(tail -n +$((n0 + 1)) "$FAKELOG")
  if [ "$srow" = ok ] && grep -q 'fake-model（OpenAI 相容 API）' "$md" && grep -q '假模型寫的重點' "$md" && ! grep -q '<think>' "$md" \
     && ! grep -q "$FKEY" "$md" && ! grep -v '^\[verify\] [0-9]* js ' "$ERR" | grep -q "$FKEY" && [ -n "$sent" ] && ! echo "$sent" | grep -q abc12345; then
    pass P3-llm-summary "日報頁「重新產生」改用 OpenAI 相容服務：日報檔頭寫「fake-model（OpenAI 相容 API）」，思考過程與 API key 沒寫進日報，送出的內容已遮蔽密碼"
  else fail P3-llm-summary "狀態 ${srow:-沒有}，日報 $(head -3 "$md" 2>/dev/null | tr '\n' ' ')"; fi

  # ---------- 第四期：日報即筆記（沿用上面的假服務） ----------
  # P4-note 面板 ⌘E 寫備註：列表顯示 ✎、搜尋找得到備註裡的字、資料庫有
  vcmd panel >/dev/null; sleep 0.8
  NOTE='驗收備註 部署卡住先跑'
  r=$(vjs panel "$W"' const q=document.getElementById("q"); const k=(el,key,o={})=>el.dispatchEvent(new KeyboardEvent("keydown",{key,bubbles:true,cancelable:true,...o})); const id=(q.getAttribute("aria-activedescendant")||"").slice(4); k(q,"e",{metaKey:true}); for(let i=0;i<50&&!document.getElementById("note-in");i++) await w(20); const ta=document.getElementById("note-in"); if(!ta) return id+"|沒有備註欄|"; ta.value="'"$NOTE"'"; ta.dispatchEvent(new Event("input",{bubbles:true})); k(ta,"Enter"); for(let i=0;i<60&&!document.querySelector(".row.on .rnote");i++) await w(50); const shown=document.querySelector(".row.on .rnote")?.innerText||""; q.value="部署卡住"; q.dispatchEvent(new Event("input",{bubbles:true})); for(let i=0;i<40&&document.querySelectorAll(".row").length>3;i++) await w(50); return id+"|"+shown+"|"+[...document.querySelectorAll(".row")].map(r=>r.id).join(",")' 15)
  vcmd hide >/dev/null
  nid=${r%%|*}; rest=${r#*|}; shown=${rest%%|*}; rows=${rest#*|}
  dbnote=$(sql "select note from clips where id=${nid:-0}")
  if [ -n "$nid" ] && [ "$dbnote" = "$NOTE" ] && [ "$shown" = "✎ $NOTE" ] && [ "$rows" = "opt-$nid" ]; then
    pass P4-note "面板 ⌘E 在第一筆寫備註、↵ 存：列表顯示「${shown}」，搜尋「部署卡住」只找到這一筆，資料庫有備註"
  else fail P4-note "畫面「${r}」，資料庫備註「${dbnote}」"; fi
  md="$DAILY/$today.md"
  grep -q "<!-- pastes:marked -->" "$md" && grep -q "— $NOTE \[#$nid\]" "$md" \
    && pass P4-marked "寫了備註，今天日報檔的「重點片段（我加了備註的）」自動多一行：$(grep -m1 -- "— $NOTE" "$md")" \
    || fail P4-marked "日報檔沒有這一行：$(grep -A3 '重點片段' "$md" 2>/dev/null | tr '\n' ' ')"

  # P4-daynote 日報頁寫「我的筆記」：停手後自動存進檔案，重開頁面還在
  DN='驗收筆記：結論是權限問題，明天找 PM'
  vcmd 'menu summary' >/dev/null; sleep 1
  r=$(vjs main "$W"' const ta=document.querySelector("textarea.notes"); if(!ta) return "沒有筆記欄"; ta.value="'"$DN"'"; ta.dispatchEvent(new Event("input",{bubbles:true})); for(let i=0;i<60&&!/已儲存/.test(document.querySelector(".save-state")?.innerText||"");i++) await w(100); return document.querySelector(".save-state")?.innerText||""' 15)
  vjs main 'location.reload(); return 1' >/dev/null; sleep 2
  r2=$(vjs main "$W"' for(let i=0;i<50&&!document.querySelector("textarea.notes");i++) await w(100); return document.querySelector("textarea.notes")?.value||""' 10)
  if [ "$r" = 已儲存 ] && grep -q "$DN" "$md" && grep -q '<!-- pastes:notes -->' "$md" && [ "$r2" = "$DN" ]; then
    pass P4-daynote "日報頁「我的筆記」打字：顯示「已儲存」，日報檔多了「## 我的筆記」區塊，重新載入頁面還在"
  else fail P4-daynote "畫面「${r}」，重載後「${r2}」，檔案 $(grep -c "$DN" "$md" 2>/dev/null) 處"; fi

  # P4-regen／P4-summary-input 重新產生：我的筆記與重點片段還在、模型區換新；送出的內容有備註與筆記
  regen_wait() { for _ in $(seq 1 60); do [ "$(wc -l <"$FAKELOG" | tr -d ' ')" -gt "$1" ] && grep -q '假模型寫的重點' "$md" && ! grep -q "$2" "$md" 2>/dev/null && return 0; sleep 0.5; done; return 1; }
  n0=$(wc -l <"$FAKELOG" | tr -d ' ')
  vjs main "$W"' btn("重新產生").click(); return 1' >/dev/null
  regen_wait "$n0" '還沒產生總結'; sleep 1
  sent=$(tail -n +$((n0 + 1)) "$FAKELOG")
  if echo "$sent" | grep -q "使用者今天的備註：$NOTE" && echo "$sent" | grep -q '使用者今天自己寫的筆記' && echo "$sent" | grep -q "$DN"; then
    pass P4-summary-input "重新產生時送給模型的內容包含紀錄備註（使用者今天的備註：${NOTE}）與日報上的「我的筆記」"
  else fail P4-summary-input "送出的內容沒有備註或筆記（$(echo "$sent" | wc -c | tr -d ' ') 字元）"; fi
  # 改模型區 → 重新產生會先問；取消不動，確定才蓋掉，筆記與重點片段都還在
  r=$(vjs main "$W"' btn("編輯").click(); for(let i=0;i<30&&!document.querySelector("textarea.model-edit");i++) await w(50); const ta=document.querySelector("textarea.model-edit"); ta.value=ta.value.replace("假模型寫的重點","假模型寫的重點（驗收改的）"); ta.dispatchEvent(new Event("input",{bubbles:true})); btn("儲存").click(); for(let i=0;i<40&&!/你改過/.test(document.querySelector(".meta")?.innerText||"");i++) await w(50); btn("重新產生").click(); await w(300); const asked=!!document.querySelector(".box.warn"); btn("取消").click(); await w(200); return asked+"|"+/你改過/.test(document.querySelector(".meta")?.innerText||"")' 15)
  n1=$(wc -l <"$FAKELOG" | tr -d ' '); sleep 1; edited_kept=$(grep -c '驗收改的' "$md")
  n2=$(wc -l <"$FAKELOG" | tr -d ' ')
  vjs main "$W"' btn("重新產生").click(); await w(300); btn("蓋掉並重新產生").click(); return 1' >/dev/null
  regen_wait "$n2" '驗收改的'; sleep 1
  if [ "$r" = "true|true" ] && [ "$n1" = "$n2" ] && [ "$edited_kept" = 1 ] && ! grep -q '驗收改的' "$md" && grep -q "$DN" "$md" && grep -q "\[#$nid\]" "$md"; then
    pass P4-regen "日報頁改模型總結並儲存 → 按「重新產生」先跳出確認，取消時不呼叫模型、檔案不動；按「蓋掉並重新產生」才換新，「我的筆記」與「重點片段」都還在"
  else fail P4-regen "確認／標示「${r}」，取消時呼叫 ${n1}→${n2}，取消後改的內容 ${edited_kept} 處，最後檔案：$(grep -c '驗收改的' "$md") 處改的、筆記 $(grep -c "$DN" "$md")"; fi

  # 雲端網址、沒有允許：不送出，畫面標示雲端
  vcmd 'menu settings' >/dev/null; sleep 1; n1=$(wc -l <"$FAKELOG" | tr -d ' ')
  r=$(vjs main "$W $SETF"' set(inp("服務網址"),"https://api.example.com/v1"); await w(500); const warn=document.body.innerText.includes("雲端服務"); btn("測試連線").click(); for(let i=0;i<50&&!/雲端服務，|可以用/.test([...document.querySelectorAll("[role=status]")].map(e=>e.innerText).join(" "));i++) await w(100); return warn+" | "+[...document.querySelectorAll("[role=status]")].map(e=>e.innerText).join(" / ")' 10)
  n2=$(wc -l <"$FAKELOG" | tr -d ' ')
  case "$r" in "true | "*"沒有打開，沒有送出"*) [ "$n1" = "$n2" ] && pass P3-llm-cloud "網址改成雲端（api.example.com）、沒有允許：畫面標示雲端服務，「測試連線」不送出" || fail P3-llm-cloud "沒允許卻送出了（${n1} → ${n2}）";;
    *) fail P3-llm-cloud "畫面「${r}」";; esac
  vjs main "$W"' const b=[...document.querySelectorAll("button")].find(b=>b.innerText.trim()==="還原"); b&&b.click(); return 1' >/dev/null
fi

# P2-pins 釘選分組：新增分組、把一筆釘選拖進去（網頁的拖放事件；真的滑鼠拖曳見手動清單）
for t in 'pin-drag 甲' 'pin-drag 乙'; do P text "$t"; i=$(wait_clip "$t"); sql "update clips set pinned=1, pin_sort=$i where id=$i"; done
vcmd 'menu pins' >/dev/null; sleep 1
r=$(vjs main "$W"' const inp=document.querySelector("#gname"); inp.value="驗證分組"; inp.dispatchEvent(new Event("input",{bubbles:true})); await w(150); btn("新增分組").click(); await w(800); const sec=[...document.querySelectorAll("section")].find(s=>s.innerText.includes("驗證分組")); if(!sec) return "沒有新分組"; const src=[...document.querySelectorAll("li[draggable=true]")].find(l=>l.innerText.includes("pin-drag 乙")); if(!src) return "找不到釘選"; const dt=new DataTransfer(); src.dispatchEvent(new DragEvent("dragstart",{bubbles:true,dataTransfer:dt})); await w(50); const to=sec.querySelector(".drop-hint")||sec; to.dispatchEvent(new DragEvent("dragover",{bubbles:true,cancelable:true,dataTransfer:dt})); to.dispatchEvent(new DragEvent("drop",{bubbles:true,cancelable:true,dataTransfer:dt})); src.dispatchEvent(new DragEvent("dragend",{bubbles:true,dataTransfer:dt})); await w(800); return [...document.querySelectorAll("section")].find(s=>s.innerText.includes("驗證分組")).innerText.includes("pin-drag 乙")')
g=$(sql "select g.name from clips c join pin_groups g on g.id=c.pin_group where c.text='pin-drag 乙'")
[ "$r" = true ] && [ "$g" = 驗證分組 ] && pass P2-pins "新增分組「驗證分組」，把釘選拖進去：畫面與資料庫都在新分組" || fail P2-pins "畫面 ${r}，資料庫分組 ${g:-沒有}"

# ---------- 第三期 B：框選截圖、標註、釘圖（用 PASTES_CAPTURE_IMAGE 的假截圖，不需要螢幕錄製權限） ----------
# 框選層的網頁操作：等截圖載入、用指標事件拖曳、按鍵
# 螢幕鎖定（或顯示器關掉）時 macOS 把視窗當成看不見，網頁的計時器會被延後很久，所以這裡只用微任務等待：
# 框選層的指標與按鍵處理是同步的，畫面更新在微任務裡就完成。按鍵排在回傳結果之後才送（框選層收起後網頁會暫停）
CJ='const u=async(n=8)=>{for(let i=0;i<n;i++) await Promise.resolve();}; const w=async()=>u(); for(let i=0;i<200&&!(document.querySelector("canvas.bg")?.width>0);i++) await new Promise(r=>setTimeout(r,50)); const root=document.querySelector(".root"); const pe=(t,x,y)=>root.dispatchEvent(new PointerEvent(t,{clientX:x,clientY:y,button:0,buttons:t==="pointerup"?0:1,bubbles:true,pointerId:1})); const drag=async(a,b,c,d)=>{pe("pointerdown",a,b);await u();pe("pointermove",(a+c)/2,(b+d)/2);await u();pe("pointermove",c,d);await u();pe("pointerup",c,d);await u();}; const key=(k,o={})=>{let n=0; const go=()=>{ if(n++<40) queueMicrotask(go); else window.dispatchEvent(new KeyboardEvent("keydown",{key:k,bubbles:true,cancelable:true,...o})); }; go();}; const tb=l=>document.querySelector("[aria-label=\""+l+"\"]");'
cap_hidden() { vcmd state >/dev/null; sleep 0.2; grep '^\[verify\] state cap-' "$ERR" | tail -1 | grep -q 'visible=false'; }
maxid() { sql "select coalesce(max(id),0) from clips"; }
nowms() { python3 -c 'import time;print(int(time.time()*1000))'; }
# 這個時間之後記錄（或再次出現）的框選截圖；同樣內容的截圖會對到同一筆，所以看 last_seen 不看 id
new_shot() { for _ in $(seq 1 40); do local id; id=$(sql "select id from clips where last_seen>=$1 and shot=1 and source_app='pastes 框選截圖' order by last_seen desc limit 1"); [ -n "$id" ] && { echo "$id"; return 0; }; sleep 0.1; done; return 1; }
png_of() { sql "select path from blobs where clip_id=$1 and format='public.png'"; }
EW=$((300 * SC)); EH=$((200 * SC))

# P3-capture 框選 → Enter 複製：輸出就是框到的範圍（Retina 是兩倍像素），記成截圖，框選層收起
n0=$(maxid); t0=$(nowms); vcmd 'menu capture' >/dev/null; sleep 1
r=$(vjs cap-0 "$CJ"' await drag(200,150,500,350); const s=document.querySelector(".size")?.innerText; key("Enter"); return s')
cid=$(new_shot "$t0"); st=$( [ -n "$cid" ] && WT pngstat "$(png_of "$cid")" )
if [ "${st%% *}" = "$EW" ] && case "$st" in "$EW $EH 1.00 "*) true;; *) false;; esac && cap_hidden; then
  pass P3-capture "選單列「框選截圖」，拖曳框住紅色方塊、按 Enter：畫面顯示「${r}」，剪貼簿紀錄是 ${EW}×${EH} 的全紅截圖（來源「pastes 框選截圖」），框選層收起"
else fail P3-capture "畫面「${r}」，紀錄 ${cid:-沒有}，圖片 ${st:-沒有}"; fi

# P3-annotate 標註：藍色矩形＋馬賽克蓋住棋盤格，輸出圖裡有藍色、棋盤格的黑白方格消失
n0=$(maxid); t0=$(nowms); vcmd 'menu capture' >/dev/null; sleep 1
r=$(vjs cap-0 "$CJ"' await drag(100,100,700,400); tb("矩形").click(); await w(50); tb("顏色 #3B82F6").click(); await w(50); await drag(130,120,190,180); tb("馬賽克").click(); await w(50); await drag(555,155,690,290); key("Enter"); return document.querySelector(".size")?.innerText')
cid=$(new_shot "$t0"); f=$(png_of "$cid"); blue=$(WT pngcount "$f" '#3B82F6' 2>/dev/null); black=$(WT pngcount "$f" '#000000' 2>/dev/null)
white=$(WT pngcount "$f" '#FFFFFF' 2>/dev/null); full=$(( 120 * SC * 120 * SC / 2 ))
if [ -n "$cid" ] && [ "${blue:-0}" -gt 200 ] && [ "${black:-$full}" -lt $(( full / 20 )) ] && [ "${white:-$full}" -lt $(( full / 20 )) ]; then
  pass P3-annotate "框好後畫藍色矩形、把棋盤格打上馬賽克：輸出圖有 ${blue} 個藍色像素，棋盤格的黑白像素剩 ${black}／${white}（原本各 ${full}）"
else fail P3-annotate "畫面「${r}」，紀錄 ${cid:-沒有}，藍色 ${blue:-?}、黑白 ${black:-?}／${white:-?}（原本各 ${full}）"; fi

# P3-color 游標移到紅色上按 C：複製色碼
vcmd 'menu capture' >/dev/null; sleep 1
vjs cap-0 "$CJ"' pe("pointermove",300,250); await u(); const c=document.querySelector(".loupe")?.innerText; key("c"); return c' >/dev/null
cc=$(wait_clip '#FF0000') && kind=$(sql "select kind from clips where id=$cc")
[ -n "$cc" ] && [ "$kind" = color ] && cap_hidden && pass P3-color "框選時游標移到紅色上按 C：複製「#FF0000」，記成顏色" || fail P3-color "紀錄 ${cc:-沒有}（${kind:-}）"

# P3-save ⌘S 存成 PNG 到存檔資料夾
vcmd 'menu capture' >/dev/null; sleep 1
vjs cap-0 "$CJ"' await drag(200,150,500,350); key("s",{metaKey:true}); return 1' >/dev/null
sf=""; for _ in $(seq 1 30); do sf=$(ls "$OUT/save/"*.png 2>/dev/null | head -1); [ -n "$sf" ] && break; sleep 0.1; done
st=$( [ -n "$sf" ] && WT pngstat "$sf" )
case "$st" in "$EW $EH 1.00 "*) pass P3-save "⌘S：存成「$(basename "$sf")」在設定的資料夾，${EW}×${EH} 全紅";; *) fail P3-save "存檔 ${sf:-沒有}，圖片 ${st:-}";; esac

# P3-pin ⌘T 釘到螢幕：出現一張置頂的釘圖，顯示剛框的截圖
n0=$(maxid); t0=$(nowms); vcmd 'menu capture' >/dev/null; sleep 1
vjs cap-0 "$CJ"' await drag(200,150,500,350); key("t",{metaKey:true}); return 1' >/dev/null
cid=$(new_shot "$t0"); sleep 0.8; pins=$(vcmd pins)
case "$pins" in *"\"id\":${cid:-x},"*) pass P3-pin "⌘T：截圖釘到螢幕（$(echo "$pins" | grep -o "{\"id\":$cid,[^}]*}")）";; *) fail P3-pin "紀錄 ${cid:-沒有}，釘圖 ${pins}";; esac

# P3-cancel Esc 取消：不記錄、框選層收起
n0=$(maxid); t0=$(nowms); vcmd 'menu capture' >/dev/null; sleep 1
vjs cap-0 "$CJ"' await drag(200,150,500,350); key("Escape"); return 1' >/dev/null
sleep 1; [ "$(maxid)" = "$n0" ] && cap_hidden && pass P3-cancel "框好後按 Esc：沒有記錄，框選層收起" || fail P3-cancel "多了 $(( $(maxid) - n0 )) 筆，或框選層沒收起"

# P3-capture-window 不拖曳、點一下：框住游標下的視窗（系統回報的視窗範圍）
vcmd 'menu capture' >/dev/null; sleep 1
r=$(vjs cap-0 "$CJ"' const info=await window.__TAURI_INTERNALS__.invoke("capture_info"); const W=innerWidth,H=innerHeight; const win=info.windows.find(([x,y,ww,hh])=>ww>120&&hh>120&&x>=0&&y>=0&&x+ww<=W&&y+hh<=H); if(!win) { key("Escape"); return "none"; } const cx=win[0]+win[2]/2, cy=win[1]+win[3]/2; pe("pointermove",cx,cy); await u(); pe("pointerdown",cx,cy); await u(); pe("pointerup",cx,cy); await u(); const first=info.windows.find(([x,y,ww,hh])=>cx>=x&&cx<x+ww&&cy>=y&&cy<y+hh); const s=document.querySelector(".size")?.innerText; key("Escape"); return s+" | "+Math.round(first[2]*info.scale)+" × "+Math.round(first[3]*info.scale)')
case "$r" in none) skip P3-capture-window "畫面上沒有完整的一般視窗可以點";;
  *) a=${r%% | *}; b=${r##* | }; [ -n "$a" ] && [ "$a" = "$b" ] && pass P3-capture-window "點一下視窗：自動框住那個視窗（${a}）" || fail P3-capture-window "畫面「${a}」，預期「${b}」";; esac
sleep 0.5

# P3-pin-clipboard 把剪貼簿的文字釘到螢幕（選單列，等同 F3）：文字卡片
P text "釘剪貼簿驗證 第一行"; wait_clip "釘剪貼簿驗證 第一行" >/dev/null
vcmd 'menu pin_clipboard' >/dev/null; sleep 1; vcmd state >/dev/null; sleep 0.2
PL=$(grep -o '^\[verify\] state pin-[0-9]*' "$ERR" | awk '{print $3}' | sort -t- -k2 -n | tail -1)
r=$(vjs "$PL" 'return document.querySelector(".card")?.textContent')
[ "$r" = "釘剪貼簿驗證 第一行" ] && pass P3-pin-clipboard "選單列「把剪貼簿釘到螢幕」：出現文字卡片「${r}」" || fail P3-pin-clipboard "釘圖 ${PL:-沒有}，內容「${r}」"

# P3-pin-alpha ⌥＋滾輪調透明度（往下兩格 → 90%）
r=$(vjs "$PL" 'const w=ms=>new Promise(r=>setTimeout(r,ms)); const el=document.querySelector(".pin"); for(let i=0;i<2;i++){ el.dispatchEvent(new WheelEvent("wheel",{deltaY:100,altKey:true,bubbles:true,cancelable:true})); await w(250);} return document.querySelector(".zoom")?.innerText')
sleep 0.3; vcmd state >/dev/null; sleep 0.2; al=$(grep "^\[verify\] state $PL " "$ERR" | tail -1 | grep -o 'alpha=[0-9.]*')
[ "$al" = alpha=0.90 ] && pass P3-pin-alpha "釘圖上 ⌥＋滾輪：畫面顯示「${r}」，視窗透明度 0.90" || fail P3-pin-alpha "畫面「${r}」，視窗 ${al:-?}"

# P3-click-through 選單列切換「釘圖讓滑鼠穿透」：所有釘圖不接滑鼠，再切一次恢復
st_pins() { local n; n=$(wc -l <"$ERR"); vcmd state >/dev/null; sleep 0.3; tail -n +$((n + 1)) "$ERR" | grep '^\[verify\] state pin-' | grep -o 'ignoresMouse=[a-z]*' | sort | uniq -c | tr -s ' ' | tr '\n' ' '; }
vcmd 'menu click_through' >/dev/null; sleep 0.5; on=$(st_pins)
vcmd 'menu click_through' >/dev/null; sleep 0.5; off=$(st_pins)
if echo "$on" | grep -q true && ! echo "$on" | grep -q false && echo "$off" | grep -q false && ! echo "$off" | grep -q true; then
  pass P3-click-through "選單列「釘圖讓滑鼠穿透」：打開時所有釘圖不接滑鼠（${on}），再按一次恢復（${off}）"
else fail P3-click-through "打開：${on}；關掉：${off}"; fi

BH=$OUT/work/bench; mkdir -p "$BH"
"$CLI" --home "$BH" bench 100000 >"$OUT/bench.txt" 2>&1
worst=$(grep '^搜尋' "$OUT/bench.txt" | awk '{print $(NF-1)}' | sort -n | tail -1)
if [ -n "$worst" ] && awk -v w="$worst" 'BEGIN{exit !(w < 100)}'; then pass P1-27 "10 萬筆搜尋最慢 ${worst} ms（目標 100 ms 以內）"; else fail P1-27 "最慢 ${worst:-?} ms：$(tr '\n' ' ' <"$OUT/bench.txt")"; fi

# ---------- 格式相容：各 App 的剪貼簿格式，從 pastes 貼回去要每個格式都一樣 ----------
FX=$OUT/work/fx; mkdir -p "$FX"; SRC=$FIX/wrapped_token.png
cp "$SRC" "$FX/a.png"; sips -s format png -Z 40 "$SRC" --out "$FX/b.png" >/dev/null
for f in jpeg:a.jpg gif:a.gif tiff:a.tiff pdf:a.pdf; do sips -s format "${f%%:*}" "$SRC" --out "$FX/${f#*:}" >/dev/null 2>&1; done
python3 "$HERE/format_cases.py" "$FX" >/dev/null
fmt_cmp() { python3 - "$1" "$2" <<'PY'
import json,sys
o=json.loads(sys.argv[1]); a=json.loads(sys.argv[2]) if sys.argv[2].startswith("[") else []
SKIP={"public.utf16-external-plain-text","org.nspasteboard.source"}
bad=[]
if len(o)!=len(a): bad.append(f"項目 {len(o)}→{len(a)}")
for i,item in enumerate(o):
    ai=a[i] if i<len(a) else {}
    for ty,v in item.items():
        if ty in SKIP: continue
        if ty not in ai: bad.append(f"少了 {ty}")
        elif ai[ty]["hash"]!=v["hash"]: bad.append(f"{ty} 變了")
n=sum(1 for item in o for t in item if t not in SKIP)
print(("ok " if not bad else "bad ")+f"{len(o)} 個項目、{n} 種格式" + ("" if not bad else "：" + "、".join(bad)))
PY
}
fmt_paste() { vjs panel "await window.__TAURI_INTERNALS__.invoke(\"paste\",{id:$1,mode:\"copy\"}); return 1" >/dev/null; sleep 0.3; }
for j in "$FX"/json/*.json; do
  name=$(basename "$j" .json); no=${name%% *}; t0=$(nowms)
  P load "$j"; orig=$(P dump)
  id=""; for _ in $(seq 1 40); do id=$(sql "select id from clips where last_seen>=$t0 order by last_seen desc limit 1"); [ -n "$id" ] && break; sleep 0.1; done
  if [ -z "$id" ]; then fail "FMT-$no" "${name#* }：pastes 沒記下來"; continue; fi
  fmt_paste "$id"; r=$(fmt_cmp "$orig" "$(P dump)")
  case "$r" in ok*) pass "FMT-$no" "${name#* }：從 pastes 貼回，${r#ok } 都跟原本一樣";; *) fail "FMT-$no" "${name#* }：${r#bad }";; esac
done
# FMT-big 原生格式超過每筆上限（預設 20 MB）：只留基本格式，畫面註明；貼上照樣有文字與表格
dd if=/dev/urandom of="$FX/big.bin" bs=1m count=40 2>/dev/null
python3 -c 'import json,sys; json.dump([{"public.utf8-plain-text":{"text":"大表格\t1\n"},"public.html":{"text":"<table><tr><td>大表格</td></tr></table>"},"com.microsoft.Biff12":{"file":sys.argv[1]}}],open(sys.argv[2],"w"))' "$FX/big.bin" "$FX/big.json"
t0=$(nowms); P load "$FX/big.json"
id=""; for _ in $(seq 1 60); do id=$(sql "select id from clips where last_seen>=$t0 order by last_seen desc limit 1"); [ -n "$id" ] && break; sleep 0.2; done
note=$(sql "select coalesce(raw_note,'') from clips where id=${id:-0}"); fmt_paste "${id:-0}"; after=$(P dump)
if [ -n "$id" ] && case "$note" in *超過每筆上限*) true;; *) false;; esac && echo "$after" | grep -q '"public.html"' && echo "$after" | grep -q '"public.utf8-plain-text"' && ! echo "$after" | grep -q Biff12; then
  pass FMT-big "40 MB 的 Excel 原生格式超過每筆上限：只留基本格式並註明（${note%%，只留*}），貼上照樣有文字與 HTML 表格"
else fail FMT-big "紀錄 ${id:-沒有}，原因「${note}」，貼回 ${after:0:200}"; fi

# ---------- 整理後貼上（docs/tidy-spec.md） ----------
# TIDY-01 JSON 排版：鍵的順序與數字寫法照原樣；整理結果不另存一筆
JS='{"b":1.0,"a":[1,{"c":null}]}'
P text "$JS"; jid=$(wait_clip "$JS")
n0=$(sql "select count(*) from clips")
ops=$(vjs panel "return (await window.__TAURI_INTERNALS__.invoke(\"tidy_options\",{id:${jid:-0}})).map(o=>o.id).join(\",\")")
vjs panel "await window.__TAURI_INTERNALS__.invoke(\"paste_tidied\",{id:${jid:-0},op:\"json_pretty\",mode:\"copy\"}); return 1" >/dev/null; sleep 1
got=$(P get); n1=$(sql "select count(*) from clips")
want=$(printf '{\n  "b": 1.0,\n  "a": [\n    1,\n    {\n      "c": null\n    }\n  ]\n}')
if [ -n "$jid" ] && [ "$got" = "$want" ] && [ "$n0" = "$n1" ] && [ "$ops" = json_pretty ]; then
  pass TIDY-01 "一行的 JSON 只出現「JSON 排版」（已經是一行，不出現壓成一行）；排版後剪貼簿是兩格縮排、鍵順序與 1.0 照原樣，沒有多存一筆"
else fail TIDY-01 "紀錄 ${jid:-沒有}，動作「${ops}」，剪貼簿「${got}」，筆數 ${n0}→${n1}"; fi
# TIDY-02 面板 ⌘K → 打「Markdown」→ ⌘↵：Excel 的表格（TSV＋HTML）整理成 Markdown 表格只複製
python3 -c 'import json,sys; json.dump([{"public.utf8-plain-text":{"text":"整理驗證品名\t價格\n琴酒\t800\n"},"public.html":{"text":"<table><tr><td>整理驗證品名</td><td>價格</td></tr><tr><td>琴酒</td><td>800</td></tr></table>"}}],open(sys.argv[1],"w"))' "$FX/tidy.json"
t0=$(nowms); P load "$FX/tidy.json"
tid=""; for _ in $(seq 1 40); do tid=$(sql "select id from clips where last_seen>=$t0 order by last_seen desc limit 1"); [ -n "$tid" ] && break; sleep 0.1; done
vcmd panel >/dev/null; sleep 0.8
r=$(vjs panel 'const w=ms=>new Promise(r=>setTimeout(r,ms)); const q=document.getElementById("q"); const k=(el,key,o={})=>el.dispatchEvent(new KeyboardEvent("keydown",{key,bubbles:true,cancelable:true,...o})); q.value="整理驗證品名"; q.dispatchEvent(new Event("input",{bubbles:true})); for(let i=0;i<40&&document.querySelectorAll(".row").length!==1;i++) await w(50); k(q,"k",{metaKey:true}); let acts=""; for(let i=0;i<60;i++){ acts=[...document.querySelectorAll(".act")].map(a=>a.innerText.split("\n")[0]).filter(t=>t.startsWith("整理")).join("、"); if(acts) break; await w(50);} const m=document.getElementById("menu-q"); m.value="Markdown"; m.dispatchEvent(new Event("input",{bubbles:true})); await w(100); k(m,"Enter",{metaKey:true}); await w(600); return acts+"|"+(document.querySelector(".toast")?.innerText||"")' 15)
vcmd hide >/dev/null; got=$(P get)
want=$(printf '| 整理驗證品名 | 價格 |\n| --- | --- |\n| 琴酒 | 800 |')
if [ -n "$tid" ] && [ "$got" = "$want" ] && case "$r" in *整理：轉\ Markdown\ 表格*) true;; *) false;; esac; then
  pass TIDY-02 "面板 ⌘K 列出「${r%%|*}」；打「Markdown」⌘↵ 後剪貼簿是 Markdown 表格，提示「${r#*|}」"
else fail TIDY-02 "紀錄 ${tid:-沒有}，選單「${r}」，剪貼簿「${got}」"; fi

# P3-pin-restore 結束再打開：開著的釘圖放回原位，透明度也一樣
saved=$(vcmd pins); saved=${saved#*saved=}; k=$(echo "$saved" | grep -o '"id"' | wc -l | tr -d ' ')
vcmd quit >/dev/null; for _ in $(seq 1 30); do kill -0 "$PID" 2>/dev/null || break; sleep 0.2; done
: >"$CMDS"; mv "$ERR" "$OUT/app.err.1"; launch
for _ in $(seq 1 50); do grep -q '面板模式' "$ERR" 2>/dev/null && break; sleep 0.2; done; sleep 1.5
now=$(vcmd pins); now=${now#now=}; now=${now%% saved=*}
if [ "$k" -gt 0 ] && [ "$now" = "$saved" ] && grep -q "還原 $k 張釘圖" "$ERR"; then pass P3-pin-restore "結束 App 再打開：${k} 張釘圖放回原位、大小與透明度一樣"
else fail P3-pin-restore "結束前 ${saved}；重開後 ${now}"; fi

vcmd quit >/dev/null; sleep 1
np=$(awk -F'\t' '$2=="pass"' "$RES" | wc -l | tr -d ' '); nf=$(awk -F'\t' '$2=="fail"' "$RES" | wc -l | tr -d ' '); ns=$(awk -F'\t' '$2=="skip"' "$RES" | wc -l | tr -d ' ')
log "完成：${np} pass、${nf} fail、${ns} skip。結果 $RES"
[ "$nf" = 0 ]
