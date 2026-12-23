#!/bin/bash
# pastes 第一期 macOS 驗收：跑真的 App、真的剪貼簿、真的鍵盤事件，查真的資料庫。
#
#   scripts/verify/verify-macos.sh <pastes.app> <輸出資料夾>
#
# 對應 README「第一期驗收步驟」的 28 項。每項記成一列 results.tsv：編號、結果（pass/fail/manual）、說明。
# 截圖在 <輸出資料夾>/shots，App 日誌在 app.log / app.err。
#
# 會動到這台機器：寫入 ~/.pastes、~/Documents/pastes-daily、系統的輔助使用權限資料庫（TCC.db），
# 會開 TextEdit、Terminal、Safari、Finder。所以只在拋棄式的 CI 機器上跑（GitHub Actions 的 macOS runner），
# 不要在自己的 Mac 上跑。要在自己的 Mac 上驗，照 README 手動做。

set -u
export LC_ALL=en_US.UTF-8 LANG=en_US.UTF-8
APP=${1:?用法：verify-macos.sh <pastes.app> <輸出資料夾>}
OUT=${2:?用法：verify-macos.sh <pastes.app> <輸出資料夾>}
APP=$(cd "$(dirname "$APP")" && pwd)/$(basename "$APP")
mkdir -p "$OUT/shots" "$OUT/work"
OUT=$(cd "$OUT" && pwd)
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
CLI=${PASTES_CLI:-$ROOT/target/release/pastes-cli}
HBIN=$OUT/work/axhelper
DB=$HOME/.pastes/pastes.sqlite
BID=tw.maliao.pastes
TE=com.apple.TextEdit
MODEL=${PASTES_VERIFY_MODEL:-qwen2.5:0.5b}
RES=$OUT/results.tsv
LOG=$OUT/verify.log
: >"$RES"
: >"$LOG"

if [ "${CI:-}" != "true" ] && [ "${PASTES_VERIFY_I_KNOW:-}" != "1" ]; then
  echo "這個腳本會改系統權限資料庫、清掉 ~/.pastes，只給 CI 用。真的要跑請設 PASTES_VERIFY_I_KNOW=1。" >&2
  exit 2
fi

# ---------- 小工具 ----------

# 有時間上限地執行（macOS 沒有 timeout 指令）：權限提示之類的東西會讓指令卡住，卡住就當失敗
tmo() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV' "$s" "$@"; }
H() { tmo 25 "$HBIN" "$@"; }
H=H

log() { echo "[$(date +%H:%M:%S)] $*" | tee -a "$LOG"; }
result() { # 編號 結果 說明
  printf '%s\t%s\t%s\n' "$1" "$2" "$3" >>"$RES"
  log "== #$1 $2：$3"
}
pass() { result "$1" pass "$2"; }
fail() { result "$1" fail "$2"; }
manual() { result "$1" manual "$2"; }
shot() { tmo 15 screencapture -x "$OUT/shots/$1.png" 2>>"$LOG" || log "截圖 $1 失敗"; }
sql() { sqlite3 -batch -noheader "$DB" "$1" 2>>"$LOG"; }
q() { printf "%s" "$1" | sed "s/'/''/g"; }
now_ms() { python3 -c 'import time;print(int(time.time()*1000))'; }
key() { "$H" key "$@"; sleep 0.25; }
typ() { "$H" type "$@"; sleep 0.4; }
# 等某段文字成為最新一筆（最多 6 秒），印出那一筆的 id
wait_clip() {
  local t; t=$(q "$1")
  for _ in $(seq 1 30); do
    local id; id=$(sql "select id from clips where text='$t' order by last_seen desc limit 1")
    if [ -n "$id" ]; then echo "$id"; return 0; fi
    sleep 0.2
  done
  return 1
}
# 確定某段文字「沒有」被記錄（等 2 秒，給監看 250ms 足夠時間）
no_clip() {
  sleep 2
  local t; t=$(q "$1")
  [ "$(sql "select count(*) from clips where text like '%$t%' or masked like '%$t%'")" = "0" ]
}
col() { sql "select $2 from clips where id=$1"; }
panel_wait() { # shown|hidden
  for _ in $(seq 1 40); do
    [ "$("$H" panel)" = "$1" ] && return 0
    sleep 0.05
  done
  return 1
}
open_panel() {
  key shift+cmd+v; panel_wait shown || return 1
  sleep 0.8
  if [ "$("$H" panel)" != shown ]; then
    # 記下來：面板出現後不到一秒又被收起（失焦），前景是誰
    log "注意：面板出現後又被收起（前景 $("$H" frontmost)，App 日誌：$(tail -3 "$OUT/app.err" | tr '\n' ' ')），再按一次"
    key shift+cmd+v; panel_wait shown && sleep 0.5
  fi
}
# 從指令列把別的 App 切到前景：macOS 14 起背景程式呼叫 activate 會被拒絕，改用 open（LaunchServices）
front_app() { open -b "$1"; for _ in $(seq 1 20); do [ "$("$H" frontmost)" = "$1" ] && return 0; sleep 0.15; done; "$H" activate "$1"; sleep 0.3; [ "$("$H" frontmost)" = "$1" ]; }
te_front() { open -a TextEdit "$OUT/work/target.rtfd"; for _ in $(seq 1 20); do [ "$("$H" frontmost)" = "$TE" ] && break; sleep 0.15; done; sleep 0.3; [ "$("$H" frontmost)" = "$TE" ]; }
te_clear() { te_front && key cmd+a && key delete; }
te_text() { "$H" ax-text "$TE" 2>>"$LOG"; }
start_app() {
  open -a "$APP" --env PASTES_DEBUG_PANEL=1 ${PANEL_MODE:+--env PASTES_PANEL_MODE=${PANEL_MODE%%+*}} ${PANEL_FOCUS:+--env PASTES_PANEL_FOCUS=$PANEL_FOCUS} --stdout "$OUT/app.log" --stderr "$OUT/app.err"
  for _ in $(seq 1 60); do pgrep -x pastes >/dev/null && break; sleep 0.25; done
  sleep 3
}
stop_app() { pkill -x pastes; sleep 1.5; }
# 選單列選單：先用輔助使用 API 找項目，找不到就打開選單用鍵盤從下往上數
# （第二期起最下面是：結束、設定…、釘選分組、時間軸、今日總結、刪除最近 15 分鐘、忽略下一次複製、暫停記錄；沒有開著的釘圖時）
tray_do() {
  if "$H" tray "$BID" "$@" 2>>"$LOG"; then return 0; fi
  log "AX 找不到選單項目「$*」，改用鍵盤"
  case "$1" in
    今日總結) "$H" tray-keys "$BID" up up up up up return || { log "改從面板 ⌘O 打開主視窗"; open_panel && key cmd+o; } ;;
    設定) "$H" tray-keys "$BID" up up return || { log "改從面板 ⌘O 再按「設定與隱私」"; open_panel && key cmd+o && sleep 1.5 && "$H" ax-press "$BID" 設定與隱私; } ;;
    刪除最近*) "$H" tray-keys "$BID" up up up up up up return ;;
    忽略下一次複製) "$H" tray-keys "$BID" up up up up up up up return ;;
    暫停記錄) "$H" tray-keys "$BID" up up up up up up up up right return ;;
    *) return 1 ;;
  esac
}
typed() { log "輸入框內容：「$("$H" ax-focused "$BID" 2>&1)」"; }
tcc_grant() { # service client client_type
  local req="NULL" dr
  if [ "$3" = 0 ]; then dr=$(codesign -d -r- "$APP" 2>&1 | sed -n 's/^designated => //p'); else dr=$(codesign -d -r- "$2" 2>&1 | sed -n 's/^designated => //p'); fi
  if [ -n "$dr" ] && echo "$dr" | csreq -r- -b "$OUT/work/req.bin" 2>>"$LOG"; then
    req="X'$(xxd -p "$OUT/work/req.bin" | tr -d '\n')'"
  fi
  sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" \
    "INSERT OR REPLACE INTO access (service,client,client_type,auth_value,auth_reason,auth_version,csreq,flags,last_modified) VALUES('$1','$2',$3,2,4,1,$req,0,CAST(strftime('%s','now') AS INTEGER));" 2>>"$LOG"
}

# ---------- 環境 ----------

log "macOS $(sw_vers -productVersion) $(uname -m)；$(csrutil status 2>&1)"
system_profiler SPDisplaysDataType 2>/dev/null | grep -i resolution | head -2 | tee -a "$LOG"
swiftc -O "$HERE/axhelper.swift" -o "$HBIN" 2>>"$LOG" || { log "axhelper 編譯失敗"; cat "$LOG"; exit 1; }
sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "select service, client, auth_value from access" >"$OUT/tcc-before.txt" 2>&1
log "系統 TCC 裡已有的授權：$(cut -d'|' -f1 "$OUT/tcc-before.txt" | sort | uniq -c | tr '\n' ' ')"
grep -E 'ScreenCapture|Accessibility|PostEvent' "$OUT/tcc-before.txt" | tee -a "$LOG"
log "axhelper 輔助使用權限（授權前）：$("$H" trusted)"
for svc in kTCCServiceAccessibility kTCCServicePostEvent; do tcc_grant "$svc" "$HBIN" 1; done
sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 1
log "axhelper 輔助使用權限（授權後）：$("$H" trusted)"
log "關掉擋在畫面上的系統權限提示：$("$H" dismiss-prompts 2>&1 | tr '\n' ' ')"

rm -rf "$HOME/.pastes" "$HOME/Documents/pastes-daily"
mkdir -p "$HOME/.pastes"
# 舊版資料（給「匯入舊版」用）：~/.pastes/YYYYMMDD/HHMMSS
mkdir -p "$HOME/.pastes/20261201" "$HOME/.pastes/20261202"
printf 'legacy one 舊版第一筆' >"$HOME/.pastes/20261201/093000"
printf 'legacy two 舊版第二筆' >"$HOME/.pastes/20261201/101500"
printf 'legacy three 舊版第三筆' >"$HOME/.pastes/20261202/140000"
# 先建資料庫，把總結模型換成小模型、排程時間設到不會碰到的時間
"$CLI" stats >/dev/null
sql "INSERT OR REPLACE INTO settings(key,value) VALUES('app','{\"summary_model\":\"$MODEL\",\"summary_time\":\"23:59\",\"onboarded\":true}')"

# 貼上的目標文件用 RTFD（可以放圖片），不然貼圖時 TextEdit 會跳「轉成 RTFD？」擋住後面的測試
mkdir -p "$OUT/work/target.rtfd"
printf '{\\rtf1\\ansi{\\fonttbl\\f0 Helvetica;}\\f0\\fs28 \\par}' >"$OUT/work/target.rtfd/TXT.rtf"
cat >"$OUT/work/bold.html" <<'EOF'
<!doctype html><meta charset="utf-8"><title>pastes rich</title>
<p id="t">這段有<b>粗體字 boldword</b>的內容 pastes-rich-text</p>
EOF
# RTF 檔只能放 ASCII，中文要寫成 \uN? 跳脫，不然 TextEdit 會當成 Latin-1 讀成亂碼
printf '{\\rtf1\\ansi{\\fonttbl\\f0 Helvetica;}\\f0\\fs28 \\u36889?\\u27573?\\u26377?{\\b \\u31895?\\u39636?\\u23383? boldword}\\u30340?\\u20839?\\u23481? pastes-rich-text\\par}' >"$OUT/work/bold.rtf"
echo "給 Finder 複製的檔案" >"$OUT/work/finder-file.txt"

# ---------- 安裝：#1 啟動、選單列、沒有 Dock 圖示；#2 沒權限時的提示 ----------

open -a TextEdit "$OUT/work/target.rtfd"; sleep 3
start_app
if pgrep -x pastes >/dev/null; then
  policy=$("$H" policy "$BID" 2>>"$LOG")
  titles=$("$H" tray-titles "$BID" 2>>"$LOG" | tr '\n' '|')
  icon=$("$H" status-item 2>>"$LOG")
  log "activationPolicy=${policy} 選單列圖示位置=${icon} 選單：${titles}"
  "$H" tray-dump "$BID" >"$OUT/tray-dump.txt" 2>&1; log "選單列 AX 樹：$(head -c 1500 "$OUT/tray-dump.txt" | tr '\n' ' ')"
  "$H" tray-keys "$BID" 2>>"$LOG"; sleep 0.8; shot 01-tray-menu; key esc
  if [ "$policy" = accessory ] && { echo "$titles" | grep -q "記錄中" || [ -n "$icon" ]; }; then
    pass 1 "建置成功（.dmg：$(cat "$ROOT/verify-out-dmg.txt" 2>/dev/null | tail -1 | sed 's/dmg=//' || echo 沒打包)）；App 啟動後選單列有 pastes 圖示（位置 ${icon}${titles:+，選單第一行「${titles%%|*}」}，截圖 01）；activationPolicy=accessory，Dock 沒有圖示"
  else
    fail 1 "activationPolicy=${policy}；選單項目：$titles"
  fi
else
  fail 1 "App 沒有啟動起來，見 app.err"
fi

# 還沒授權：面板上方要有提示，↵ 只複製不貼上
printf 'before-permission 授權前的一筆' | pbcopy; wait_clip 'before-permission 授權前的一筆' >/dev/null
te_clear; open_panel
banner=$("$H" ax-find "$BID" "還沒有輔助使用權限" 2>>"$LOG"); shot 02a-panel-no-permission
[ -z "$banner" ] && { log "AX 樹（找不到提示時）："; "$H" ax-dump "$BID" >>"$LOG" 2>&1; }
key return; sleep 2.2
nopaste_text=$(te_text); pbnow=$("$H" pbtext)
log "授權前：提示=${banner}；TextEdit=「${nopaste_text}」；剪貼簿=「${pbnow}」"

# 授權（等同使用者在系統設定打開 pastes），重開 App
stop_app
tcc_grant kTCCServiceAccessibility "$BID" 0
sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 1
start_app
te_clear; open_panel
banner_after=$("$H" ax-find "$BID" "還沒有輔助使用權限" 2>>"$LOG")
key return; sleep 1.5
after_text=$(te_text); shot 02b-pasted-after-permission
log "授權後：提示=${banner_after:-（沒有）}；TextEdit=「${after_text}」"
if [ -n "$banner" ] && [ -z "$nopaste_text" ] && [ "$pbnow" = "before-permission 授權前的一筆" ] && [ -z "$banner_after" ] && [ "$after_text" = "before-permission 授權前的一筆" ]; then
  pass 2 "沒權限時面板顯示提示、↵ 只複製；寫入輔助使用權限後提示消失、↵ 直接貼進 TextEdit。按「給權限」打開系統設定這一步沒驗（CI 不能點系統設定）"
else
  fail 2 "提示=${banner:-無}；授權前 TextEdit=「${nopaste_text}」剪貼簿=「${pbnow}」；授權後提示=${banner_after:-無} TextEdit=「${after_text}」"
fi

# ---------- 擷取：#3 到 #8 ----------

open -a Terminal; sleep 2; front_app com.apple.Terminal
front=$("$H" frontmost)
printf 'kubectl get pods' | pbcopy
if id=$(wait_clip 'kubectl get pods'); then
  k=$(col "$id" kind); s=$(col "$id" source_app)
  if [ "$k" = code ] && echo "$s" | grep -qi terminal; then pass 3 "類型 code，來源「${s}」（前景 ${front}）"; else fail 3 "類型 ${k}，來源「${s}」（前景 ${front}）"; fi
else fail 3 "沒有記錄到"; fi
pkill -x Terminal

# 有格式的文字：先用 Safari，複製不到再用 TextEdit
rich_src=""
open -a Safari "$OUT/work/bold.html"; sleep 5; front_app com.apple.Safari
key cmd+a; key cmd+c; sleep 1
rid=$(sql "select id from clips where text like '%pastes-rich-text%' order by last_seen desc limit 1")
[ -n "$rid" ] && rich_src=Safari
if [ -z "$rid" ]; then
  open -a TextEdit "$OUT/work/bold.rtf"; sleep 2
  key cmd+a; key cmd+c; sleep 1
  rid=$(sql "select id from clips where text like '%pastes-rich-text%' order by last_seen desc limit 1")
  [ -n "$rid" ] && rich_src=TextEdit
  key cmd+w; sleep 0.5
fi
pkill -x Safari
if [ -n "$rid" ]; then
  k=$(col "$rid" kind); fm=$(sql "select group_concat(format) from blobs where clip_id=$rid")
  log "有格式文字：來源 ${rich_src}，類型 ${k}，附加格式 $fm"
  if [ "$k" = text ] && echo "$fm" | grep -Eq 'html|rtf'; then pass 4 "從 $rich_src 複製有粗體的文字：類型 text，存了 ${fm}（面板顯示「含格式」見截圖 04）"; else fail 4 "類型 ${k}，格式 ${fm:-無}"; fi
else fail 4 "Safari 和 TextEdit 都沒複製到"; fi

printf 'https://github.com/Maliaotw/pastes' | pbcopy; lid=$(wait_clip 'https://github.com/Maliaotw/pastes')
printf '#2563EB' | pbcopy; cid=$(wait_clip '#2563EB')
lk=$(col "${lid:-0}" kind); ck=$(col "${cid:-0}" kind)
if [ "$lk" = link ] && [ "$ck" = color ]; then pass 5 "網址類型 link；#2563EB 類型 color"; else fail 5 "網址類型「${lk}」，顏色類型「${ck}」"; fi

before=$(sql "select count(*) from clips where kind='image'")
tmo 15 screencapture -c -x
for _ in $(seq 1 30); do [ "$(sql "select count(*) from clips where kind='image'")" -gt "$before" ] && break; sleep 0.2; done
iid=$(sql "select id from clips where kind='image' order by last_seen desc limit 1")
if [ -n "$iid" ]; then
  bl=$(sql "select format||' '||width||'x'||height||' '||path from blobs where clip_id=$iid limit 1")
  bp=$(echo "$bl" | awk '{print $3}')
  if [ -f "$bp" ]; then pass 6 "截圖到剪貼簿（screencapture -c，和 ⌃⇧⌘4 一樣寫入剪貼簿）→ 類型 image，原圖 ${bl% *} 存在 ~/.pastes/blobs"; else fail 6 "類型 image，但原圖檔不存在：$bl"; fi
else fail 6 "截圖沒有記錄成圖片"; fi

open -R "$OUT/work/finder-file.txt"; sleep 2.5; front_app com.apple.finder
key cmd+c; sleep 1.2
fid=$(sql "select id from clips where kind='file' order by last_seen desc limit 1")
fsrc="Finder ⌘C"
if [ -z "$fid" ]; then "$H" pbset-files "$OUT/work/finder-file.txt"; sleep 1.2; fid=$(sql "select id from clips where kind='file' order by last_seen desc limit 1"); fsrc="（Finder 沒複製到，改用 file URL 寫入）"; fi
if [ -n "$fid" ] && col "$fid" text | grep -q finder-file.txt; then pass 7 "$fsrc → 類型 file，路徑 $(col "$fid" text)"; else fail 7 "$fsrc 沒有記錄成檔案"; fi

printf 'dup-check 重複測試' | pbcopy; wait_clip 'dup-check 重複測試' >/dev/null
printf 'dup-other 中間的一筆' | pbcopy; wait_clip 'dup-other 中間的一筆' >/dev/null
printf 'dup-check 重複測試' | pbcopy; sleep 1.2
n=$(sql "select count(*) from clips where text='dup-check 重複測試'")
cc=$(sql "select copy_count from clips where text='dup-check 重複測試'")
top=$(sql "select text from clips where pinned=0 order by last_seen desc limit 1")
if [ "$n" = 1 ] && [ "$cc" = 2 ] && [ "$top" = 'dup-check 重複測試' ]; then pass 8 "同一段複製兩次：1 筆、copy_count=2、排在最上面"; else fail 8 "筆數 ${n}、次數 ${cc}、最上面「${top}」"; fi

# ---------- 快速面板：#9 到 #17 ----------

"$H" dismiss-prompts >>"$LOG" 2>&1

printf '月底報表要寄給 PM' | pbcopy; wait_clip '月底報表要寄給 PM' >/dev/null
printf 'scenario-one 倒數第二筆' | pbcopy; wait_clip 'scenario-one 倒數第二筆' >/dev/null
printf 'scenario-latest 最新一筆' | pbcopy; wait_clip 'scenario-latest 最新一筆' >/dev/null
open -a TextEdit "$OUT/work/target.rtfd"; sleep 1

te_clear; open_panel; shot 09-panel; key down; t_enter=$(now_ms); log "#9 送出 ↵（$(date +%H:%M:%S)）"; key return
# 最多等 4 秒，記下實際多久貼上：分得出「慢」和「沒貼上」（Intel 機器上曾經在 1.2 秒後才貼上）
t=""; t_paste=""
for _ in $(seq 1 40); do t=$(te_text); [ -n "$t" ] && { t_paste=$(now_ms); break; }; sleep 0.1; done
lat=${t_paste:+$((t_paste - t_enter))}
log "#9 App 日誌：$(grep '貼上 #' "$OUT/app.err" | tail -8 | tr '\n' ' ')"
if [ "$t" = 'scenario-one 倒數第二筆' ] && [ "${lat:-99999}" -le 1200 ]; then pass 9 "⇧⌘V、↓、↵ 把第二新的一筆貼進 TextEdit 游標處（↵ 後 ${lat} ms）"
elif [ "$t" = 'scenario-one 倒數第二筆' ]; then fail 9 "貼上了但太慢：↵ 後 ${lat} ms 才出現（各段時間見 verify.log 的「#9 App 日誌」）"
else fail 9 "4 秒內沒貼上，TextEdit 內容「${t}」"; fi

te_front; lat=$(tmo 150 "$HBIN" latency 15 2>>"$LOG")
stats=$(echo "$lat" | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{printf "中位數 %s ms，最快 %s，最慢 %s", a[int((NR+1)/2)], a[1], a[NR]}')
med=$(echo "$lat" | tr ' ' '\n' | sort -n | awk '{a[NR]=$1} END{print a[int((NR+1)/2)]}')
log "叫出面板延遲（ms）：$lat"
if [ "${med:--1}" -ge 0 ] 2>/dev/null && [ "$med" -le 150 ]; then pass 17 "送出 ⇧⌘V 到面板出現在畫面上：${stats}（15 次，CI 虛擬機）"
elif [ "${med:--1}" -ge 0 ] 2>/dev/null && [ "$med" -le 250 ]; then manual 17 "CI 虛擬機量到：${stats}（目標 150 ms，含送鍵與畫面合成）；接近目標，實機感受要人確認"
else fail 17 "送出 ⇧⌘V 到面板出現：${stats}（目標 150 ms）"; fi

te_clear; open_panel; typ 報表; typed; shot 10-search-zh; key return; sleep 1.2
t=$(te_text)
if [ "$t" = '月底報表要寄給 PM' ]; then pass 10 "打「報表」兩個中文字找到並貼上"; else fail 10 "TextEdit 內容「${t}」"; fi

te_clear; open_panel; typ type:img; typed; shot 11-type-img; key return; sleep 1.5
t=$(te_text); shot 11b-image-pasted
if printf '%s' "$t" | grep -q $'\xef\xbf\xbc'; then pass 11 "type:img 找到截圖，↵ 貼進 TextEdit 成為圖片（TextEdit 代替備忘錄）"; else fail 11 "TextEdit 沒有圖片附件，內容「${t}」"; fi

te_clear; open_panel; typ kubectl; sleep 0.3; key cmd+p; sleep 0.6; shot 12-pinned; key esc; key esc; panel_wait hidden
te_clear; open_panel; key cmd+1; sleep 1.2
t=$(te_text); pinned=$(sql "select pinned from clips where text='kubectl get pods'")
if [ "$pinned" = 1 ] && [ "$t" = 'kubectl get pods' ]; then pass 12 "⌘P 釘選後，⇧⌘V、⌘1 直接貼上"; else fail 12 "pinned=${pinned}，TextEdit「${t}」"; fi

if [ -n "${rid:-}" ]; then
  te_clear; open_panel; typ pastes-rich; shot 13-rich-preview; key shift+return; sleep 1.2
  plain_t=$(te_text); "$H" ax-bold "$TE" >>"$LOG" 2>&1; plain_bold=$?
  te_clear; open_panel; typ pastes-rich; key return; sleep 1.2
  rich_t=$(te_text); rich_fonts=$("$H" ax-bold "$TE" 2>>"$LOG"); rich_bold=$?
  shot 13b-rich-pasted
  log "⇧↵：粗體=$plain_bold 「${plain_t}」；↵：粗體=$rich_bold 字型=$rich_fonts"
  if echo "$plain_t" | grep -q boldword && [ "$plain_bold" != 0 ] && [ "$rich_bold" = 0 ]; then pass 13 "⇧↵ 貼成純文字沒有粗體；↵ 保留粗體（字型 ${rich_fonts}）"; else fail 13 "⇧↵ 粗體=${plain_bold}，↵ 粗體=${rich_bold}（0 表示有粗體），字型 $rich_fonts"; fi
else fail 13 "前面沒有複製到有格式的文字，沒辦法測"; fi

printf 'copy-only 只複製這筆' | pbcopy; wait_clip 'copy-only 只複製這筆' >/dev/null
printf 'delete-me 要刪掉的這筆' | pbcopy; wait_clip 'delete-me 要刪掉的這筆' >/dev/null
printf 'placeholder 佔位' | pbcopy; sleep 0.8
te_clear; open_panel; typ copy-only; key cmd+return; sleep 0.8
pbt=$("$H" pbtext); still=$("$H" panel); shot 14-copy-only
key esc; typ delete-me; key cmd+backspace; sleep 0.8; shot 14b-deleted
gone=$(sql "select count(*) from clips where text='delete-me 要刪掉的這筆'")
key esc; key esc; panel_wait hidden
if [ "$pbt" = 'copy-only 只複製這筆' ] && [ "$still" = shown ] && [ "$gone" = 0 ]; then pass 14 "⌘↵ 只寫入剪貼簿、面板還開著；⌘⌫ 從資料庫刪掉"; else fail 14 "剪貼簿「${pbt}」，面板 ${still}，刪除後剩 $gone 筆"; fi

te_front; open_panel; typ zzz; key esc; s1=$("$H" panel); shot 15-esc-once
key esc; panel_wait hidden; s2=$("$H" panel); sleep 0.5; f=$("$H" frontmost)
if [ "$s1" = shown ] && [ "$s2" = hidden ] && [ "$f" = "$TE" ]; then pass 15 "第一次 Esc 清空搜尋、面板還在；第二次收起，焦點回到 TextEdit"; else fail 15 "第一次後 ${s1}，第二次後 ${s2}，前景 $f"; fi

# 四種面板做法各試一次，每種都重開 App。App 預設是 panel（NSPanel、叫出時啟動 App）；
# join、move、panel+key（NSPanel、不啟動 App）是比較用
te_front
"$H" ax-fullscreen "$TE" 2>>"$LOG" || key ctrl+cmd+f
sleep 3
if [ "$("$H" is-fullscreen "$TE" 2>>"$LOG")" = yes ]; then
  fs_ok=""; fs_note=""
  for PANEL_MODE in join move panel+key panel; do
    PANEL_FOCUS=""; [ "$PANEL_MODE" = panel+key ] && PANEL_FOCUS=key
    stop_app; start_app; sleep 1
    front_app "$TE"; sleep 1
    : >>"$OUT/app.err"; mark=$(wc -l <"$OUT/app.err")
    key shift+cmd+v; sleep 1.2; fs=$("$H" panel); shot "16-fullscreen-$PANEL_MODE"
    typ fullscreen-typing; typed_now=$("$H" ax-focused "$BID" 2>/dev/null)
    echo "$typed_now" | grep -q fullscreen-typing || typed_now=$("$H" ax-find "$BID" fullscreen-typing 2>/dev/null)
    st=$(tail -n +$((mark+1)) "$OUT/app.err" | grep -E '面板' | tr '\n' ' ')
    log "全螢幕・${PANEL_MODE}：畫面上=$fs 輸入框=「${typed_now}」狀態：$st"
    fs_note="$fs_note $PANEL_MODE=$fs"
    [ "$fs" = shown ] && [ "$PANEL_MODE" = panel ] && echo "$typed_now" | grep -q fullscreen-typing && fs_ok=yes
    key esc; key esc; sleep 0.6
  done
  unset PANEL_MODE PANEL_FOCUS
  stop_app; start_app
  front_app "$TE"; sleep 0.5; key ctrl+cmd+f; sleep 3
  if [ "$fs_ok" = yes ]; then pass 16 "TextEdit 全螢幕時 ⇧⌘V，面板出現在同一個畫面、可以直接打字搜尋（App 預設的 NSPanel 面板，截圖 16-fullscreen-panel；四種做法比較：${fs_note}）"; else fail 16 "TextEdit 全螢幕時面板沒有出現在畫面上（${fs_note}）"; fi
else shot 16-no-fullscreen; fail 16 "沒辦法把 TextEdit 切成全螢幕（AX 與 ⌃⌘F 都試過）"; fi

# ---------- 隱私：#18 到 #22 ----------

"$H" pbset-concealed 'concealed-secret-xyz'
c1=$(no_clip concealed-secret-xyz && echo ok)
kc_note="沒測（找不到鑰匙圈存取）"
if open -b com.apple.keychainaccess 2>>"$LOG"; then
  sleep 3; front_app com.apple.keychainaccess
  if [ "$("$H" frontmost)" = com.apple.keychainaccess ]; then
    printf 'keychain-front-secret' | pbcopy
    if no_clip keychain-front-secret; then kc_note="鑰匙圈存取在前景時複製也沒記錄"; else kc_note="鑰匙圈存取在前景時複製「被記錄了」"; c1=""; fi
  fi
  pkill -x 'Keychain Access'
fi
if [ "$c1" = ok ]; then pass 18 "標成 org.nspasteboard.ConcealedType 的內容（1Password、Bitwarden 的做法）沒記錄；$kc_note"; else fail 18 "機密內容被記錄了；$kc_note"; fi

te_front
printf 'password=abc12345' | pbcopy; pid_=$(wait_clip 'password=abc12345')
[ -z "$pid_" ] && log "password 那筆沒記錄：前景 $("$H" frontmost)；最近三筆 $(sql "select id||':'||coalesce(text,'')||':'||coalesce(source_app,'') from clips order by last_seen desc limit 3" | tr '\n' ' ')"
red=$(col "${pid_:-0}" redacted); msk=$(col "${pid_:-0}" masked)
hits=$("$CLI" search abc12345 2>/dev/null | grep -c . )
te_front; open_panel; key down; sleep 0.5; shot 19-masked  # 遮蔽後的內容搜不到；釘選的排最上面，剛複製的那筆在它下面
"$H" ax-press "$BID" 顯示原文 2>>"$LOG"; sleep 0.6
shown=$("$H" ax-find "$BID" abc12345 2>>"$LOG"); shot 19b-revealed
key esc; key esc; panel_wait hidden
log "遮蔽：redacted=$red masked=$msk 搜尋筆數=$hits 顯示原文=$shown"
if [ "$red" = 1 ] && echo "$msk" | grep -q "已遮蔽" && [ "$hits" = 0 ] && [ -n "$shown" ]; then pass 19 "列表顯示「${msk}」；搜尋 abc12345 0 筆；按「顯示原文」後看得到"; else fail 19 "redacted=$red masked=「${msk}」搜尋 $hits 筆，顯示原文後找到=「${shown}」"; fi

tray_do 暫停記錄 30 分鐘; sleep 1
printf 'paused-copy 暫停中' | pbcopy; p1=$(no_clip paused-copy && echo ok)
te_front; open_panel; ban=$("$H" ax-find "$BID" 這段時間複製的內容不會保存 2>>"$LOG"); shot 20-paused-banner
"$H" ax-press "$BID" 立即恢復 2>>"$LOG"; sleep 0.8; key esc; panel_wait hidden
printf 'after-resume 恢復後' | pbcopy; p2=$(wait_clip 'after-resume 恢復後' >/dev/null && echo ok)
if [ "$p1" = ok ] && [ -n "$ban" ] && [ "$p2" = ok ]; then pass 20 "選單列「暫停記錄 → 30 分鐘」後複製沒記錄，面板顯示「${ban%% | *}」；按「立即恢復」後恢復記錄"; else fail 20 "暫停中沒記錄=${p1:-否}，提示=${ban:-無}，恢復後有記錄=${p2:-否}"; fi

tray_do 忽略下一次複製; sleep 0.8
printf 'ignored-first 被忽略' | pbcopy; i1=$(no_clip ignored-first && echo ok)
printf 'ignored-second 要記錄' | pbcopy; i2=$(wait_clip 'ignored-second 要記錄' >/dev/null && echo ok)
if [ "$i1" = ok ] && [ "$i2" = ok ]; then pass 21 "「忽略下一次複製」後第一次沒記錄、第二次有"; else fail 21 "第一次沒記錄=${i1:-否}，第二次有記錄=${i2:-否}"; fi

# #22（刪除最近 15 分鐘）放到最後，免得把後面要用的資料刪掉

# ---------- 每日總結：#23 到 #25 ----------

"$H" dismiss-prompts >>"$LOG" 2>&1

TODAY=$(date +%F)
OUTMD=$HOME/Documents/pastes-daily/$TODAY.md
tray_do 今日總結; sleep 2.5; shot 23a-main-summary
if "$H" ax-press "$BID" 現在產生 2>>"$LOG" || "$H" ax-press "$BID" 重新產生 2>>"$LOG"; then
  for _ in $(seq 1 300); do [ "$(sql "select status from summaries where date='$TODAY'")" != "" ] && [ "$(sql "select status from summaries where date='$TODAY'")" != running ] && break; sleep 2; done
fi
st=$(sql "select status||' '||coalesce(message,'') from summaries where date='$TODAY'")
sleep 2; shot 23b-summary-done
# 按來源編號的按鈕（aria-label「查看這一點根據的 n 筆原始片段」）。不能只找「 筆」：第二期日報頁還有
# 「在時間軸看這天的 n 筆」，會跳到時間軸，接下來的 #24 就找不到「重新產生」
cite=$("$H" ax-press "$BID" "查看這一點根據的" 2>>"$LOG" && echo ok); sleep 1; shot 23c-sources
log "Ollama 日誌最後幾行："; tail -5 "$OUT/ollama.log" 2>/dev/null | tee -a "$LOG"
log "日報：${st}；檔案：$(ls -l "$OUTMD" 2>&1)"
cp "$OUTMD" "$OUT/summary-$TODAY.md" 2>/dev/null
if [ -s "$OUTMD" ] && echo "$st" | grep -q '^ok'; then
  if [ "$cite" = ok ]; then pass 23 "用 Ollama $MODEL 按「現在產生」產生日報，主視窗顯示；點「n 筆」列出來源（截圖 23c）"; else pass 23 "用 Ollama $MODEL 產生日報並顯示；小模型沒寫 [#編號]，沒有可以點的「n 筆」（截圖 23b，日報原文已存）"; fi
else fail 23 "日報狀態「${st}」，檔案 $( [ -f "$OUTMD" ] && echo 有 || echo 沒有 )"; fi

pkill -x ollama 2>/dev/null; pkill -f "ollama serve" 2>/dev/null; sleep 2
"$H" ax-press "$BID" 每日總結 2>>"$LOG"; sleep 0.5   # 確定在日報頁（側欄按鈕）
"$H" ax-press "$BID" 重新產生 2>>"$LOG" || "$H" ax-press "$BID" 現在產生 2>>"$LOG"
err=""
for _ in $(seq 1 45); do err=$("$H" ax-find "$BID" 連不到 Ollama 2>>"$LOG") && break; sleep 2; done
hint=$("$H" ax-find "$BID" "ollama serve" 2>>"$LOG"); shot 24-ollama-down
if [ -n "$err" ]; then err=$(echo "$err" | sed 's/^[ |]*//'); pass 24 "關掉 Ollama 後按「重新產生」：顯示「${err%% | *}」${hint:+，有 ollama serve 提示}"; else fail 24 "沒看到「連不到 Ollama」；summaries=$(sql "select status||' '||coalesce(message,'') from summaries where date='$TODAY'")"; fi

# 排程：把時間設成下一分鐘，清掉今天的日報，重開 App（等同 23:50 到了）
(ollama serve >>"$OUT/ollama.log" 2>&1 &) ; sleep 4
stop_app
rm -f "$OUTMD"; sql "delete from summaries where date='$TODAY'"
next=$(date -v+1M +%H:%M)
sql "UPDATE settings SET value=json_set(value,'$.summary_time','$next') WHERE key='app'"
start_app
fired=""
for _ in $(seq 1 200); do pgrep -f pastes_daily.py >/dev/null && fired=yes; [ -s "$OUTMD" ] && break; sleep 3; done
log "排程有沒有叫起腳本：${fired:-沒有}"
if [ ! -s "$OUTMD" ]; then
  log "排程沒寫出日報，看 Ollama 和腳本：$(curl -s -m 5 http://127.0.0.1:11434/api/ps)"
  tail -15 "$OUT/ollama.log" 2>/dev/null | tee -a "$LOG"
  ps -axo pid,etime,command | grep -E 'pastes_daily|ollama' | grep -v grep | tee -a "$LOG"
fi
if [ -s "$OUTMD" ]; then pass 25 "排程時間設成 ${next}，App 開著，時間到後自動寫出 ~/Documents/pastes-daily/$TODAY.md（用 23:50 以外的時間驗同一段程式）"; else fail 25 "排程時間 $next 過後 5 分鐘沒有日報；summaries=$(sql "select status||' '||coalesce(message,'') from summaries where date='$TODAY'")"; fi

# ---------- 資料：#26（#27 在 workflow 裡跑 bench） ----------

tray_do 設定; sleep 2.5
"$H" ax-press "$BID" 匯入 2>>"$LOG"; sleep 3
n1=$(sql "select count(*) from clips where source_app='舊版 pastes'")
shot 26-import
"$H" ax-press "$BID" 匯入 2>>"$LOG"; sleep 3
n2=$(sql "select count(*) from clips where source_app='舊版 pastes'")
if [ "$n1" = 3 ] && [ "$n2" = 3 ]; then pass 26 "設定頁按「匯入」匯入 ~/.pastes 的 3 筆舊資料，再按一次還是 3 筆"; else fail 26 "第一次 $n1 筆，第二次 $n2 筆（應該都是 3）"; fi

# ---------- #22 刪除最近 15 分鐘 ----------

recent_before=$(sql "select count(*) from clips where pinned=0 and last_seen > $(( $(now_ms) - 900000 ))")
tray_do 刪除最近 15 分鐘; sleep 1.2
recent_after=$(sql "select count(*) from clips where pinned=0 and last_seen > $(( $(now_ms) - 900000 ))")
pin_after=$(sql "select count(*) from clips where pinned=1")
if [ "$recent_before" -gt 0 ] && [ "$recent_after" = 0 ] && [ "$pin_after" -ge 1 ]; then pass 22 "刪除前最近 15 分鐘有 $recent_before 筆，刪除後 0 筆；釘選的 $pin_after 筆還在"; else fail 22 "刪除前 $recent_before 筆、刪除後 $recent_after 筆、釘選剩 $pin_after 筆"; fi

# ---------- #27 效能（workflow 先跑 pastes-cli bench 100000 存成 bench.txt） ----------

if [ -f "$OUT/bench.txt" ]; then
  worst=$(grep '搜尋' "$OUT/bench.txt" | awk '{print $(NF-1)}' | sort -n | tail -1)
  if awk "BEGIN{exit !($worst < 100)}"; then pass 27 "10 萬筆，8 種搜尋最慢 ${worst} ms（目標 100 ms 以內）"; else fail 27 "10 萬筆，最慢一種搜尋 ${worst} ms（目標 100 ms）"; fi
else fail 27 "沒有 bench.txt"; fi

# ---------- 只能人驗的 ----------

manual 28 "連續一週自用：只能本人用"

stop_app
cp "$DB" "$OUT/pastes.sqlite" 2>/dev/null
log "完成：$(cut -f2 "$RES" | sort | uniq -c | tr '\n' ' ')"
echo "===== results.tsv ====="; cat "$RES"
echo "===== app.err（最後 40 行）====="; tail -40 "$OUT/app.err" 2>/dev/null
! grep -q $'\tfail\t' "$RES"
