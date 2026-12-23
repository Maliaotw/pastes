#!/usr/bin/env python3
"""pastes-daily：每晚讀 Maccy 的剪貼簿紀錄，封存到 ~/.pastes，再用本機 Ollama 寫當日總結。

只用 Python 標準庫，不需要 pip 安裝任何套件。
用法：
    python3 pastes_daily.py                 # 總結今天（凌晨 6 點前執行則總結昨天）
    python3 pastes_daily.py --date 2026-12-22
    python3 pastes_daily.py --dry-run       # 只印出要送給模型的內容，不呼叫模型
"""
from __future__ import annotations

import argparse
import atexit
import datetime as dt
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import base64
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

HOME = Path.home()
DEFAULT_DB = HOME / "Library/Containers/org.p0deje.Maccy/Data/Library/Application Support/Maccy/Storage.sqlite"
DEFAULT_ARCHIVE = HOME / ".pastes"
DEFAULT_OUT = HOME / "Documents/pastes-daily"
DEFAULT_MODEL = "qwen2.5:7b"
OLLAMA_URL = os.environ.get("OLLAMA_HOST", "http://localhost:11434").rstrip("/")

# Core Data 的時間是從 2001-01-01 UTC 起算的秒數
CORE_DATA_EPOCH = dt.datetime(2001, 1, 1, tzinfo=dt.timezone.utc)

TEXT_TYPES = ("public.utf8-plain-text", "public.utf16-plain-text", "NSStringPboardType", "public.plain-text")
IMAGE_TYPES = {"public.png": "png", "public.tiff": "tiff", "public.jpeg": "jpg", "NSTIFFPboardType": "tiff"}
FILE_TYPES = ("public.file-url", "NSFilenamesPboardType")

# 這些 App 複製的內容一律不封存、不送模型
SKIP_APPS = ("1password", "bitwarden", "keychain", "passwords", "lastpass", "keepass", "enpass", "dashlane")

# 敏感字串：命中就換成 [已遮蔽]
SECRET_PATTERNS = [
    re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----", re.S),
    re.compile(r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{16,}"),          # OpenAI / Anthropic / Stripe 類 key
    re.compile(r"\bgh[pousr]_[A-Za-z0-9]{20,}"),                # GitHub token
    re.compile(r"\bgithub_pat_[A-Za-z0-9_]{20,}"),
    re.compile(r"\bAKIA[0-9A-Z]{16}\b"),                        # AWS access key
    re.compile(r"\bxox[abprs]-[A-Za-z0-9\-]{10,}"),             # Slack token
    re.compile(r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}"),  # JWT
    re.compile(r"(?i)\b(password|passwd|pwd|secret|token|api[_-]?key)\s*[:=]\s*\S+"),
    re.compile(r"\b[A-Fa-f0-9]{40,}\b"),                        # 長 hex（token、hash）
]
CARD_RE = re.compile(r"\b(?:\d[ -]?){13,19}\b")


def luhn_ok(digits: str) -> bool:
    total, alt = 0, False
    for ch in reversed(digits):
        d = int(ch)
        if alt:
            d *= 2
            if d > 9:
                d -= 9
        total += d
        alt = not alt
    return total % 10 == 0


def redact(text: str) -> tuple[str, int]:
    count = 0
    for pat in SECRET_PATTERNS:
        text, n = pat.subn("[已遮蔽]", text)
        count += n

    def card_sub(m: re.Match) -> str:
        nonlocal count
        digits = re.sub(r"\D", "", m.group(0))
        if 13 <= len(digits) <= 19 and luhn_ok(digits):
            count += 1
            return "[已遮蔽卡號]"
        return m.group(0)

    text = CARD_RE.sub(card_sub, text)
    return text, count


@dataclass
class Item:
    pk: int
    when: dt.datetime
    app: str
    title: str
    text: str | None = None
    images: list[tuple[str, bytes]] = field(default_factory=list)  # (副檔名, 資料)
    files: list[str] = field(default_factory=list)


def columns(conn: sqlite3.Connection, table: str) -> set[str]:
    return {row[1].upper() for row in conn.execute(f"PRAGMA table_info({table})")}


def pick(cols: set[str], *names: str) -> str | None:
    for n in names:
        if n in cols:
            return n
    return None


def open_db(path: Path) -> sqlite3.Connection:
    if not path.exists():
        sys.exit(f"找不到 Maccy 資料庫：{path}\n請確認已安裝 Maccy 並至少複製過一次東西，或用 --db 指定路徑。")
    # 先複製一份再讀（含 WAL），避免和正在執行的 Maccy 搶鎖
    tmp = Path(tempfile.mkdtemp(prefix="pastes-daily-"))
    atexit.register(shutil.rmtree, tmp, True)
    for suffix in ("", "-wal", "-shm"):
        src = Path(str(path) + suffix)
        if src.exists():
            shutil.copy2(src, tmp / (path.name + suffix))
    conn = sqlite3.connect(f"file:{tmp / path.name}?mode=ro", uri=True)
    return conn


def load_items(conn: sqlite3.Connection, start: dt.datetime, end: dt.datetime) -> list[Item]:
    icols = columns(conn, "ZHISTORYITEM")
    ccols = columns(conn, "ZHISTORYITEMCONTENT")
    if not icols or not ccols:
        sys.exit("資料庫裡沒有 ZHISTORYITEM / ZHISTORYITEMCONTENT，Maccy 的資料格式可能改了。")

    t_col = pick(icols, "ZLASTCOPIEDAT", "ZFIRSTCOPIEDAT")
    app_col = pick(icols, "ZAPPLICATION")
    title_col = pick(icols, "ZTITLE")
    fk_col = pick(ccols, "ZITEM", "ZHISTORYITEM")
    type_col = pick(ccols, "ZTYPE")
    val_col = pick(ccols, "ZVALUE")
    missing = [n for n, c in (("時間", t_col), ("內容關聯", fk_col), ("類型", type_col), ("值", val_col)) if not c]
    if missing:
        sys.exit(f"Maccy 資料表缺少欄位：{', '.join(missing)}。現有欄位：{sorted(icols)} / {sorted(ccols)}")

    s = (start - CORE_DATA_EPOCH).total_seconds()
    e = (end - CORE_DATA_EPOCH).total_seconds()
    q = f"""SELECT Z_PK, {t_col}, {app_col or "''"}, {title_col or "''"}
            FROM ZHISTORYITEM WHERE {t_col} >= ? AND {t_col} < ? ORDER BY {t_col}"""
    items: dict[int, Item] = {}
    for pk, t, app, title in conn.execute(q, (s, e)):
        when = (CORE_DATA_EPOCH + dt.timedelta(seconds=t)).astimezone()
        items[pk] = Item(pk=pk, when=when, app=app or "", title=title or "")
    if not items:
        return []

    marks = ",".join("?" * len(items))
    q = f"SELECT {fk_col}, {type_col}, {val_col} FROM ZHISTORYITEMCONTENT WHERE {fk_col} IN ({marks})"
    for fk, ctype, value in conn.execute(q, list(items)):
        it = items[fk]
        if value is None:
            continue
        raw = value if isinstance(value, bytes) else str(value).encode()
        if ctype in TEXT_TYPES and it.text is None:
            enc = "utf-16" if "utf16" in ctype else "utf-8"
            it.text = raw.decode(enc, errors="replace")
        elif ctype in IMAGE_TYPES:
            it.images.append((IMAGE_TYPES[ctype], raw))
        elif ctype in FILE_TYPES:
            it.files.append(raw.decode("utf-8", errors="replace"))
    for it in items.values():
        if it.text is None and not it.images and it.title:
            it.text = it.title
    return list(items.values())


def skipped(item: Item) -> bool:
    app = item.app.lower()
    return any(s in app for s in SKIP_APPS)


def archive(items: list[Item], root: Path, day: dt.date) -> Path:
    folder = root / day.strftime("%Y%m%d")
    folder.mkdir(parents=True, exist_ok=True)
    for it in items:
        stem = it.when.strftime("%H%M%S")
        if it.text:
            (folder / f"{stem}_{it.pk}.txt").write_text(it.text, encoding="utf-8")
        for i, (ext, data) in enumerate(it.images):
            (folder / f"{stem}_{it.pk}_{i}.{ext}").write_bytes(data)
    return folder


def app_name(bundle: str) -> str:
    return bundle.rsplit(".", 1)[-1] if bundle else "未知"


def build_digest(items: list[Item], max_chars_per_item: int) -> tuple[str, int]:
    lines, redacted = [], 0
    for it in items:
        head = f"[{it.when.strftime('%H:%M')}] ({app_name(it.app)})"
        if it.text:
            body, n = redact(it.text.strip())
            redacted += n
            if len(body) > max_chars_per_item:
                body = body[:max_chars_per_item] + f"…（截斷，原長 {len(body)} 字）"
            lines.append(f"{head} 文字：{body}")
        for _ in it.images:
            lines.append(f"{head} 圖片")
        for f in it.files:
            lines.append(f"{head} 檔案：{Path(f.replace('file://', '')).name}")
    return "\n".join(lines), redacted


SYSTEM_PROMPT = """你是使用者的工作日誌助理。下面是使用者今天複製到剪貼簿的內容（依時間排序，括號內是來源 App）。
請用繁體中文寫一份當日總結，格式：
## 今天做了什麼
（3 到 7 點，每點一句，依主題歸納，不要逐條重複剪貼簿內容）
## 重要片段
（值得留下的指令、網址、筆記，最多 5 個）
## 待辦或未完成
（從內容推測的未完成事項，沒有就寫「無」）
不要捏造剪貼簿裡沒有的事；推測的內容標【推測】。"""


def ollama_chat(model: str, prompt: str, system: str, images: list[str] | None = None, timeout: int = 600) -> str:
    msg = {"role": "user", "content": prompt}
    if images:
        msg["images"] = images
    payload = {
        "model": model,
        "stream": False,
        "messages": [{"role": "system", "content": system}, msg],
        "options": {"num_ctx": 16384, "temperature": 0.3},
    }
    req = urllib.request.Request(f"{OLLAMA_URL}/api/chat", data=json.dumps(payload).encode(),
                                 headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.loads(r.read())["message"]["content"].strip()
    except urllib.error.URLError as exc:
        sys.exit(f"連不到 Ollama（{OLLAMA_URL}）：{exc}\n請確認 Ollama 已啟動，並已執行 `ollama pull {model}`。")


def chunks(text: str, size: int) -> list[str]:
    out, buf, n = [], [], 0
    for line in text.splitlines():
        if n + len(line) > size and buf:
            out.append("\n".join(buf))
            buf, n = [], 0
        buf.append(line)
        n += len(line) + 1
    if buf:
        out.append("\n".join(buf))
    return out


def summarize(digest: str, model: str, chunk_chars: int) -> str:
    parts = chunks(digest, chunk_chars)
    if len(parts) == 1:
        return ollama_chat(model, parts[0], SYSTEM_PROMPT)
    # 內容太長：先分段摘要，再合併
    partials = []
    for i, part in enumerate(parts, 1):
        partials.append(ollama_chat(model, part,
                                    f"以下是使用者今天剪貼簿的第 {i}/{len(parts)} 段。用繁體中文條列重點（10 點以內），不要捏造。"))
    merged = "\n\n".join(f"### 第 {i} 段重點\n{p}" for i, p in enumerate(partials, 1))
    return ollama_chat(model, merged, SYSTEM_PROMPT + "\n（輸入是分段重點，請合併成一份。）")


def describe_images(items: list[Item], model: str, limit: int) -> list[str]:
    """選用：用本機視覺模型描述圖片。用 macOS 內建的 sips 縮圖，不需要額外套件。"""
    notes = []
    sips = shutil.which("sips")
    for it in items:
        for ext, data in it.images:
            if len(notes) >= limit:
                return notes
            with tempfile.TemporaryDirectory() as td:
                src = Path(td) / f"in.{ext}"
                src.write_bytes(data)
                out = Path(td) / "out.png"
                if sips:
                    subprocess.run([sips, "-Z", "1024", "-s", "format", "png", str(src), "--out", str(out)],
                                   capture_output=True)
                img = (out if out.exists() else src).read_bytes()
            desc = ollama_chat(model, "用一句繁體中文描述這張截圖的內容（是什麼畫面、在做什麼）。", "你是看圖助理。",
                               images=[base64.b64encode(img).decode()], timeout=300)
            notes.append(f"[{it.when.strftime('%H:%M')}] ({app_name(it.app)}) 圖片內容：{desc}")
    return notes


def main() -> None:
    ap = argparse.ArgumentParser(description="讀 Maccy 剪貼簿紀錄，用本機 Ollama 寫每日總結")
    ap.add_argument("--date", help="要總結的日期 YYYY-MM-DD；預設今天，凌晨 6 點前執行則預設昨天")
    ap.add_argument("--db", type=Path, default=DEFAULT_DB, help="Maccy 的 Storage.sqlite 路徑")
    ap.add_argument("--archive-dir", type=Path, default=Path(os.environ.get("PASTES_ARCHIVE", DEFAULT_ARCHIVE)))
    ap.add_argument("--out-dir", type=Path, default=Path(os.environ.get("PASTES_DAILY_OUT", DEFAULT_OUT)))
    ap.add_argument("--model", default=os.environ.get("PASTES_DAILY_MODEL", DEFAULT_MODEL))
    ap.add_argument("--vision-model", default=os.environ.get("PASTES_DAILY_VISION_MODEL"),
                    help="選用：本機視覺模型（例如 qwen2.5vl:7b），設定後會描述圖片")
    ap.add_argument("--max-images", type=int, default=10, help="最多描述幾張圖片")
    ap.add_argument("--max-chars-per-item", type=int, default=1500)
    ap.add_argument("--chunk-chars", type=int, default=12000)
    ap.add_argument("--no-archive", action="store_true", help="不把當日內容封存到 ~/.pastes")
    ap.add_argument("--dry-run", action="store_true", help="只印出要送給模型的內容")
    args = ap.parse_args()

    if args.date:
        day = dt.date.fromisoformat(args.date)
    else:
        now = dt.datetime.now()
        # Mac 睡著錯過排程、過了午夜才補跑時，總結的是前一天
        day = (now - dt.timedelta(days=1)).date() if now.hour < 6 else now.date()
    tz = dt.datetime.now().astimezone().tzinfo
    start = dt.datetime.combine(day, dt.time.min, tzinfo=tz)
    end = start + dt.timedelta(days=1)

    conn = open_db(args.db)
    items = [it for it in load_items(conn, start, end) if not skipped(it)]
    conn.close()

    if not args.no_archive and not args.dry_run:
        folder = archive(items, args.archive_dir, day)
        print(f"已封存 {len(items)} 筆到 {folder}")

    digest, redacted = build_digest(items, args.max_chars_per_item)
    n_text = sum(1 for it in items if it.text)
    n_img = sum(len(it.images) for it in items)

    if args.vision_model and n_img and not args.dry_run:
        notes = describe_images(items, args.vision_model, args.max_images)
        if notes:
            digest += "\n" + "\n".join(notes)

    if args.dry_run:
        print(f"# {day}：{n_text} 筆文字、{n_img} 張圖片、遮蔽 {redacted} 處\n")
        print(digest or "（今天沒有剪貼簿紀錄）")
        return

    if not items:
        summary = "今天沒有剪貼簿紀錄。"
    else:
        summary = summarize(digest, args.model, args.chunk_chars)

    args.out_dir.mkdir(parents=True, exist_ok=True)
    out = args.out_dir / f"{day.isoformat()}.md"
    header = (f"# {day.isoformat()} 剪貼簿日報\n\n"
              f"> {n_text} 筆文字、{n_img} 張圖片，遮蔽敏感字串 {redacted} 處。模型：{args.model}"
              f"{'、' + args.vision_model if args.vision_model else ''}\n\n")
    out.write_text(header + summary + "\n", encoding="utf-8")
    print(f"已寫入 {out}")


if __name__ == "__main__":
    main()
