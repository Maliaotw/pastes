#!/usr/bin/env python3
"""pastes-daily：每晚讀剪貼簿紀錄，用本機 Ollama 寫當日總結。

資料來源二選一：
  --source pastes  新版 pastes App 的資料庫 ~/.pastes/pastes.sqlite（預設，有這個檔案時）
  --source maccy   Maccy 的資料庫（沿用第一版的做法）

只用 Python 標準庫，不需要 pip 安裝任何套件。
用法：
    python3 pastes_daily.py                 # 總結今天（凌晨 6 點前執行則總結昨天）
    python3 pastes_daily.py --date 2026-12-22
    python3 pastes_daily.py --dry-run       # 只印出要送給模型的內容，不呼叫模型

pastes App 的「重新產生」和每晚排程也是呼叫這支腳本（加上 --status-json）。

第二期：
  - 讀 App 設定裡「記錄但不總結的 App」，那些 App 複製的內容不送模型。
  - --strategy auto|direct|cluster：auto 先直接總結，要點帶來源編號的比例低於八成時，
    改用「先分群再總結」（把時間相近、同一個 App 的紀錄分成一群，每群一個編號，模型引用群編號，
    再換回原始紀錄的編號），讓日報每一點都能點回原始片段。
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
MACCY_DB = HOME / "Library/Containers/org.p0deje.Maccy/Data/Library/Application Support/Maccy/Storage.sqlite"
PASTES_HOME = Path(os.environ.get("PASTES_HOME") or HOME / ".pastes")
PASTES_DB = PASTES_HOME / "pastes.sqlite"
DEFAULT_ARCHIVE = HOME / ".pastes"
DEFAULT_OUT = HOME / "Documents/pastes-daily"
DEFAULT_MODEL = "qwen2.5:7b"
OLLAMA_URL = os.environ.get("OLLAMA_HOST", "http://localhost:11434").rstrip("/")
DEFAULT_BASE_URL = {"ollama": OLLAMA_URL, "openai": "https://api.openai.com/v1", "anthropic": "https://api.anthropic.com"}
PROVIDER_LABEL = {"ollama": "Ollama", "openai": "OpenAI 相容 API", "anthropic": "Claude"}

# Core Data 的時間是從 2001-01-01 UTC 起算的秒數
CORE_DATA_EPOCH = dt.datetime(2001, 1, 1, tzinfo=dt.timezone.utc)

TEXT_TYPES = ("public.utf8-plain-text", "public.utf16-plain-text", "NSStringPboardType", "public.plain-text")
IMAGE_TYPES = {"public.png": "png", "public.tiff": "tiff", "public.jpeg": "jpg", "NSTIFFPboardType": "tiff"}
FILE_TYPES = ("public.file-url", "NSFilenamesPboardType")

# 這些 App 複製的內容一律不封存、不送模型
SKIP_APPS = ("1password", "bitwarden", "keychain", "passwords", "lastpass", "keepass", "enpass", "dashlane")

# 敏感字串：命中就換成 [已遮蔽]。和 App 共用 rules/secret_patterns.json；找不到檔案時用下面這份（內容相同）。
_BUILTIN_PATTERNS = [
    r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
    r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{16,}",                       # OpenAI / Anthropic / Stripe 類 key
    r"\bgh[pousr]_[A-Za-z0-9]{20,}",                             # GitHub token
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",
    r"\bAKIA[0-9A-Z]{16}\b",                                     # AWS access key
    r"\bxox[abprs]-[A-Za-z0-9\-]{10,}",                          # Slack token
    r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",  # JWT
    r"(?i)\b(?:password|passwd|pwd|secret|token|api[_-]?key)\s*[:=]\s*\S+",
    r"\b[A-Fa-f0-9]{40,}\b",                                     # 長 hex（token、hash）
]
_BUILTIN_CARD = r"\b(?:\d[ -]?){13,19}\b"


def _load_rules() -> tuple[list[re.Pattern], re.Pattern]:
    here = Path(__file__).resolve().parent
    for cand in (here / "secret_patterns.json", here.parent / "rules" / "secret_patterns.json"):
        if cand.exists():
            try:
                data = json.loads(cand.read_text(encoding="utf-8"))
                return [re.compile(p["pattern"]) for p in data["patterns"]], re.compile(data["card_pattern"])
            except (ValueError, KeyError, re.error) as exc:
                print(f"警告：{cand} 讀取失敗（{exc}），改用內建規則", file=sys.stderr)
    return [re.compile(p) for p in _BUILTIN_PATTERNS], re.compile(_BUILTIN_CARD)


SECRET_PATTERNS, CARD_RE = _load_rules()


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
    pk: int  # pastes 來源時是 clips.id，日報用 [#pk] 引用
    when: dt.datetime
    app: str
    title: str
    shot: bool = False
    text: str | None = None
    images: list[tuple[str, bytes]] = field(default_factory=list)  # (副檔名, 資料)
    files: list[str] = field(default_factory=list)
    note: str | None = None  # 視覺模型對圖片的描述；兩種總結方式都會帶上
    user_note: str | None = None  # 使用者在 pastes 裡寫在這一筆上的備註（第四期）
    note_today: bool = False  # 備註是這天寫的（重點）；不是的話只是這段內容的說明


def columns(conn: sqlite3.Connection, table: str) -> set[str]:
    return {row[1].upper() for row in conn.execute(f"PRAGMA table_info({table})")}


def pick(cols: set[str], *names: str) -> str | None:
    for n in names:
        if n in cols:
            return n
    return None


def open_db(path: Path) -> sqlite3.Connection:
    if not path.exists():
        fail(f"找不到資料庫：{path}\n請確認 App 已安裝並至少複製過一次東西，或用 --db 指定路徑。")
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
        fail("資料庫裡沒有 ZHISTORYITEM / ZHISTORYITEMCONTENT，Maccy 的資料格式可能改了。")

    t_col = pick(icols, "ZLASTCOPIEDAT", "ZFIRSTCOPIEDAT")
    app_col = pick(icols, "ZAPPLICATION")
    title_col = pick(icols, "ZTITLE")
    fk_col = pick(ccols, "ZITEM", "ZHISTORYITEM")
    type_col = pick(ccols, "ZTYPE")
    val_col = pick(ccols, "ZVALUE")
    missing = [n for n, c in (("時間", t_col), ("內容關聯", fk_col), ("類型", type_col), ("值", val_col)) if not c]
    if missing:
        fail(f"Maccy 資料表缺少欄位：{', '.join(missing)}。現有欄位：{sorted(icols)} / {sorted(ccols)}")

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


PASTE_SOURCE = "pastes 貼上"  # 從歷史貼回時 App 記在 copy_events 的來源名稱


def open_pastes_db(path: Path) -> sqlite3.Connection:
    if not path.exists():
        fail(f"找不到 pastes 資料庫：{path}\n請確認 pastes App 已經啟動過，或用 --db 指定路徑。")
    return open_db(path)


def pastes_settings(conn: sqlite3.Connection) -> dict:
    """App 存在 settings 表的設定（JSON）；讀不到就是空的。"""
    try:
        row = conn.execute("SELECT value FROM settings WHERE key = 'app'").fetchone()
        return json.loads(row[0]) if row else {}
    except (sqlite3.Error, ValueError):
        return {}


def app_matches(rules: list[str], *names: str | None) -> bool:
    """和 App 一樣的比對：不分大小寫、子字串，比 bundle id 或名稱。"""
    for rule in rules:
        r = rule.strip().lower()
        if r and any(n and r in n.lower() for n in names):
            return True
    return False


def load_items_pastes(conn: sqlite3.Connection, start: dt.datetime, end: dt.datetime,
                      no_summary: list[str] | None = None) -> tuple[list[Item], int]:
    """讀新版 pastes 的資料庫：當天每一次複製都記在 copy_events，同一筆內容只算一次，時間取當天第一次。
    「記錄但不總結」和來源 App 都看當天的複製紀錄，不看這筆內容最後一次是從哪裡複製的：
    同一段文字今天從終端機複製、明天又從密碼管理器複製，今天的日報要照今天的來源判斷。
    回傳 (紀錄, 因為「記錄但不總結」略過的筆數)。"""
    tables = {r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    if not {"clips", "copy_events", "blobs"} <= tables:
        fail(f"這不是 pastes 的資料庫（缺少資料表），現有：{sorted(tables)}")
    s_ms = int(start.timestamp() * 1000)
    e_ms = int(end.timestamp() * 1000)
    cols = columns(conn, "clips")
    shot_col = "c.shot" if "SHOT" in cols else "0"
    note_col = "c.note, c.note_at" if "NOTE" in cols else "NULL, NULL"
    q = f"""SELECT c.id, e.at, e.source_app, c.source_app, c.source_bundle, c.kind, c.text, {shot_col}, {note_col}
           FROM copy_events e JOIN clips c ON c.id = e.clip_id
           WHERE e.at >= ? AND e.at < ?
           ORDER BY e.at, e.id"""
    days: dict[int, dict] = {}
    for cid, at, ev_app, clip_app, bundle, kind, text, shot, note, note_at in conn.execute(q, (s_ms, e_ms)):
        d = days.setdefault(cid, {"at": at, "apps": [], "clip_app": clip_app, "bundle": bundle,
                                  "kind": kind, "text": text, "shot": shot, "note": note,
                                  "note_today": bool(note_at and s_ms <= note_at < e_ms)})
        if ev_app and ev_app not in d["apps"]:
            d["apps"].append(ev_app)
    items: list[Item] = []
    hidden = 0
    for cid, d in days.items():
        real = [a for a in d["apps"] if a != PASTE_SOURCE]
        # bundle id 只記在 clips 上，是「最後一次」的來源；只有那個 App 今天也複製過時才拿來比
        bundle = d["bundle"] if d["clip_app"] in real else None
        if no_summary and (any(app_matches(no_summary, a) for a in real) or app_matches(no_summary, bundle)):
            hidden += 1
            continue
        when = dt.datetime.fromtimestamp(d["at"] / 1000).astimezone()
        if real:
            app = real[0]
        elif d["apps"]:
            app = "從 pastes 歷史貼上"
        else:
            app = d["clip_app"] or d["bundle"] or ""
        it = Item(pk=cid, when=when, app=app, title="", shot=bool(d["shot"]), user_note=d["note"] or None,
                  note_today=d["note_today"])
        kind, text = d["kind"], d["text"]
        if kind == "file":
            it.files = [line for line in (text or "").splitlines() if line]
        elif kind == "image":
            row = conn.execute(
                "SELECT path FROM blobs WHERE clip_id = ? AND format IN ('public.png', 'thumb') "
                "ORDER BY CASE format WHEN 'public.png' THEN 0 ELSE 1 END LIMIT 1", (cid,)).fetchone()
            if row and Path(row[0]).exists():
                it.images.append(("png", Path(row[0]).read_bytes()))
            else:
                it.images.append(("png", b""))
        else:
            it.text = text
        items.append(it)
    return items, hidden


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


def app_name(app: str) -> str:
    # Maccy 存的是 bundle id（com.googlecode.iterm2 → iterm2）；pastes 存的是 App 名稱（可能含空白），原樣使用
    if not app:
        return "未知"
    if " " not in app and app.count(".") >= 2:
        return app.rsplit(".", 1)[-1]
    return app


@dataclass
class Record:
    """送給模型的一段內容。內容太長要切段時，接續的段落開頭重複 cont，模型才知道這段屬於哪個編號。"""
    lines: list[str]
    cont: str


def item_lines(it: Item, head: str, max_chars_per_item: int) -> tuple[list[str], int]:
    out, redacted = [], 0
    if it.text:
        body, n = redact(it.text.strip())
        redacted += n
        if len(body) > max_chars_per_item:
            body = body[:max_chars_per_item] + f"…（截斷，原長 {len(body)} 字）"
        out.append(f"{head} 文字：{body}")
    for _ in it.images:
        line = f"{head} {'截圖' if it.shot else '圖片'}"
        if it.note:
            line += f"，內容：{it.note}"
        out.append(line)
    for f in it.files:
        out.append(f"{head} 檔案：{Path(f.replace('file://', '')).name}")
    if it.user_note:
        note, n = redact(it.user_note.strip())
        redacted += n
        out.append(f"{head} {'使用者今天的備註' if it.note_today else '使用者之前寫的說明'}：{note}")
    # 文字本身有換行時，一筆會占好幾行
    return "\n".join(out).splitlines(), redacted


def build_records(items: list[Item], max_chars_per_item: int, cite: bool = False) -> tuple[list[Record], int]:
    records, redacted = [], 0
    for it in items:
        head = f"[{it.when.strftime('%H:%M')}] ({app_name(it.app)})"
        cont = f"（接上一段）[{it.when.strftime('%H:%M')}]"
        if cite:
            head = f"[#{it.pk}] " + head
            cont = f"（接上一段）[#{it.pk}]"
        lines, n = item_lines(it, head, max_chars_per_item)
        redacted += n
        if lines:
            records.append(Record(lines, cont))
    return records, redacted


def build_digest(items: list[Item], max_chars_per_item: int, cite: bool = False) -> tuple[str, int]:
    records, redacted = build_records(items, max_chars_per_item, cite)
    return "\n".join(line for r in records for line in r.lines), redacted


SYSTEM_PROMPT = """你是使用者的工作日誌助理。下面是使用者今天複製到剪貼簿的內容（依時間排序，括號內是來源 App）。
請用繁體中文寫一份當日總結，格式：
## 今天做了什麼
（3 到 7 點，每點一句，依主題歸納，不要逐條重複剪貼簿內容）
## 重要片段
（值得留下的指令、網址、筆記，最多 5 個）
## 待辦或未完成
（從內容推測的未完成事項，沒有就寫「無」）
不要捏造剪貼簿裡沒有的事；推測的內容標【推測】。
帶「使用者今天的備註」的是使用者今天標為重要的內容，請優先寫進總結；
「使用者之前寫的說明」只是解釋那段內容是什麼（例如常用指令的用途），不代表今天的重點。
最後如果附了「使用者今天自己寫的筆記」，那是使用者親手寫的，比剪貼簿更可靠：用它來歸納主題、
判斷哪些事做完了，但不要逐字抄進總結（筆記會另外原樣放在日報裡）。
筆記沒有編號：只有剪貼簿裡真的有相關內容時才附那幾筆的編號，不要把筆記的內容掛到不相干的編號上；
剪貼簿完全沒有、只在筆記裡的事，寫進「待辦或未完成」或略過。"""

CITE_RULE = """
每一筆剪貼簿內容前面有編號，例如 [#1842]。「今天做了什麼」與「重要片段」的每一點最後，
請附上它根據的編號，原樣寫出，例如：查訂單狀態並匯出報表 [#1842][#1850]。不要自己編號碼。"""


# ---------- 日報檔的區塊（第四期）：規則與 crates/pastes-core/src/daynote.rs 相同 ----------

NOTES_HEADING = "## 我的筆記"
MARKED_HEADING = "## 重點片段（我加了備註的）"
BLOCK_RE = re.compile(r"<!-- pastes:(model|notes|marked)(?: hash=([0-9a-f]+))? -->\n?(.*?)\n?<!-- /pastes:(?:model|notes|marked) -->", re.S)


def fnv_hex(text: str) -> str:
    """FNV-1a 64 位元，十六進位。只用來判斷模型區有沒有被改過。"""
    h = 0xcbf29ce484222325
    for b in text.strip().encode("utf-8"):
        h ^= b
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


@dataclass
class DayNote:
    header: str = ""
    model: str | None = None
    model_hash: str | None = None
    notes: str = ""
    marked: str = ""
    extra: str = ""
    legacy: bool = False

    @classmethod
    def parse(cls, text: str) -> "DayNote":
        text = text.replace("\r\n", "\n")
        d = cls()
        first_start = None
        rest, last = "", 0
        for m in BLOCK_RE.finditer(text):
            if first_start is None:
                first_start = m.start()
            if m.start() > last:
                rest += text[last:m.start()]
            rest += "\n"
            last = m.end()
            body = (m.group(3) or "").strip("\n")
            if m.group(1) == "model":
                d.model, d.model_hash = body, m.group(2)
            elif m.group(1) == "notes":
                d.notes = body
            else:
                d.marked = body
        if first_start is None:
            # 舊格式：開頭的標題與 > 說明是檔頭，從第一個 ## 起都是模型寫的
            d.legacy = True
            lines = text.split("\n")
            cut = next((i for i, l in enumerate(lines) if l.startswith("## ")), len(lines))
            d.header = "\n".join(lines[:cut]).strip()
            body = "\n".join(lines[cut:]).strip()
            d.model = body or None
            return d
        rest += text[last:]
        d.header = text[:first_start].strip()
        d.extra = "\n".join(l for l in rest[first_start:].split("\n")
                            if l.strip() not in (NOTES_HEADING, MARKED_HEADING)).strip()
        return d

    def model_edited(self) -> bool:
        return self.model is not None and self.model_hash is not None and fnv_hex(self.model) != self.model_hash

    def set_model_generated(self, text: str) -> None:
        self.model = text.strip()
        self.model_hash = fnv_hex(text)
        self.legacy = False

    def render(self) -> str:
        out = self.header.strip() + "\n\n"
        if self.model is not None:
            h = self.model_hash or fnv_hex(self.model)
            out += f"<!-- pastes:model hash={h} -->\n{self.model.strip()}\n<!-- /pastes:model -->\n\n"
        if self.notes.strip():
            out += f"{NOTES_HEADING}\n<!-- pastes:notes -->\n{self.notes.strip()}\n<!-- /pastes:notes -->\n\n"
        if self.marked.strip():
            out += f"{MARKED_HEADING}\n<!-- pastes:marked -->\n{self.marked.strip()}\n<!-- /pastes:marked -->\n\n"
        if self.extra.strip():
            out += self.extra.strip() + "\n"
        return out.rstrip() + "\n"


def title_of(text: str, limit: int = 60) -> str:
    line = next((l.strip() for l in text.splitlines() if l.strip()), "")
    return line[:limit] + ("…" if len(line) > limit else "")


def marked_line(cid: int, kind: str, title: str, shot: bool, note: str) -> str:
    if kind == "image":
        what = "［截圖］" if shot else "［圖片］"
    else:
        first = (title.split("\n") or [""])[0][:80]
        what = "`" + first.replace("`", "'") + "`"
    return f"- {what} — {' '.join(note.split())} [#{cid}]"


def load_marked(conn: sqlite3.Connection, start: dt.datetime, end: dt.datetime) -> str:
    """當天的重點片段：那天寫（或最後一次改）的備註（和 App 的 Store::noted_on 相同）。"""
    cols = columns(conn, "clips")
    if "NOTE" not in cols:
        return ""
    s_ms, e_ms = int(start.timestamp() * 1000), int(end.timestamp() * 1000)
    shot_col = "c.shot" if "SHOT" in cols else "0"
    rows = conn.execute(
        f"""SELECT c.id, c.kind, COALESCE(c.masked, c.text), {shot_col}, c.note FROM clips c
            WHERE c.note IS NOT NULL AND c.note_at >= ?1 AND c.note_at < ?2
            ORDER BY c.note_at, c.id""", (s_ms, e_ms)).fetchall()
    out = []
    for cid, kind, text, shot, note in rows:
        if kind == "file":
            title = "、".join(l.rsplit("/", 1)[-1] for l in (text or "").splitlines() if l)
        elif kind == "image":
            title = ""
        else:
            title = title_of(text or "")
        out.append(marked_line(cid, kind, title, bool(shot), note))
    return "\n".join(out)


STATUS_JSON = False


def fail(msg: str) -> None:
    """結束並回報錯誤。--status-json 時多印一行 JSON 給 App 讀。"""
    if STATUS_JSON:
        print(json.dumps({"status": "error", "message": msg}, ensure_ascii=False))
    sys.exit(msg)


# 一份日報用不到這麼多字。小模型偶爾會陷入重複，沒有上限時會一直生成到逾時（CI 上 0.5B 模型生成了九千多個 token、跑了十分鐘）。
MAX_OUTPUT_TOKENS = 2048


class LLM:
    """要送去哪個模型服務。API key 只從環境變數 PASTES_LLM_API_KEY 讀（App 從鑰匙圈取出來傳），不接受命令列參數。"""
    provider = "ollama"
    base_url = OLLAMA_URL
    api_key = ""
    allow_cloud = False


def is_local_url(url: str) -> bool:
    """本機或內網：localhost、私有網段、*.local、沒有點的主機名稱。其他都算雲端。和 pastes-core 的 llm::is_local 一致。"""
    import ipaddress
    import urllib.parse
    host = (urllib.parse.urlsplit(url if "//" in url else "//" + url).hostname or "").lower().rstrip(".")
    if not host:
        return False
    if host == "localhost" or host.endswith(".localhost") or host.endswith(".local") or "." not in host and ":" not in host:
        return True
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    if ip.version == 4 and ip in ipaddress.ip_network("100.64.0.0/10"):  # Tailscale 等 CGNAT 內網
        return True
    return ip.is_private or ip.is_loopback or ip.is_link_local


def _hide_key(text: str) -> str:
    return text.replace(LLM.api_key, "***") if LLM.api_key else text


def _post(url: str, payload: dict, headers: dict, timeout: int) -> dict:
    req = urllib.request.Request(url, data=json.dumps(payload).encode(), headers={"Content-Type": "application/json", **headers})
    name = PROVIDER_LABEL.get(LLM.provider, LLM.provider)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.loads(r.read())
    except urllib.error.HTTPError as exc:
        detail = _hide_key(exc.read().decode("utf-8", "replace")[:300])
        hint = {401: "API key 不對或沒有填。", 403: "API key 沒有權限。", 404: "網址或模型名稱不對。"}.get(exc.code, "")
        if LLM.provider == "ollama" and exc.code == 404:
            hint = f"找不到模型的話，請執行 `ollama pull {payload.get('model')}`。"
        fail(f"{name} 回應錯誤 {exc.code}：{detail}\n{hint}".rstrip())
    except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as exc:
        extra = "請確認 Ollama 已啟動（ollama serve）。" if LLM.provider == "ollama" else "請確認網址對、服務開著。"
        fail(f"連不到 {name}（{LLM.base_url}）：{_hide_key(str(exc))}\n{extra}")
    except json.JSONDecodeError:
        fail(f"{name}（{LLM.base_url}）回傳的不是 JSON，網址可能不對。")


def _strip_think(text: str) -> str:
    # 會思考的模型（Qwen3 等）有時把思考過程放在 <think>…</think> 裡
    return re.sub(r"(?s)<think>.*?</think>", "", text).strip()


def llm_chat(model: str, prompt: str, system: str, images: list[str] | None = None, timeout: int = 600,
             max_tokens: int = MAX_OUTPUT_TOKENS) -> str:
    """送一次對話給設定的模型服務，回傳文字。images 是 base64 的 PNG。"""
    if not LLM.allow_cloud and not is_local_url(LLM.base_url):
        fail(f"{LLM.base_url} 是雲端服務，設定頁「允許把剪貼簿內容送到雲端模型」沒有打開，沒有送出。")
    base = LLM.base_url.rstrip("/")
    if LLM.provider == "openai":
        content: list | str = prompt
        if images:
            content = [{"type": "text", "text": prompt}] + [
                {"type": "image_url", "image_url": {"url": f"data:image/png;base64,{b}"}} for b in images]
        payload = {"model": model, "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}]}
        official = "api.openai.com" in base
        # OpenAI 官方的新模型只收 max_completion_tokens，也不一定能調 temperature；其他相容服務用通用的寫法
        if official:
            payload["max_completion_tokens"] = max_tokens
        else:
            payload.update({"max_tokens": max_tokens, "temperature": 0.3})
        headers = {"Authorization": f"Bearer {LLM.api_key}"} if LLM.api_key else {}
        data = _post(f"{base}/chat/completions", payload, headers, timeout)
        try:
            return _strip_think(data["choices"][0]["message"].get("content") or "")
        except (KeyError, IndexError, TypeError):
            fail(f"OpenAI 相容 API 回傳的格式看不懂：{_hide_key(json.dumps(data, ensure_ascii=False)[:200])}")
    if LLM.provider == "anthropic":
        blocks = [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": b}} for b in images or []]
        payload = {"model": model, "max_tokens": max_tokens, "temperature": 0.3, "system": system,
                   "messages": [{"role": "user", "content": blocks + [{"type": "text", "text": prompt}]}]}
        headers = {"x-api-key": LLM.api_key, "anthropic-version": "2023-06-01"}
        data = _post(f"{base}/v1/messages", payload, headers, timeout)
        try:
            return _strip_think("".join(b.get("text", "") for b in data["content"] if b.get("type") == "text"))
        except (KeyError, TypeError):
            fail(f"Claude API 回傳的格式看不懂：{_hide_key(json.dumps(data, ensure_ascii=False)[:200])}")
    msg = {"role": "user", "content": prompt}
    if images:
        msg["images"] = images
    payload = {
        "model": model,
        "stream": False,
        "messages": [{"role": "system", "content": system}, msg],
        "options": {"num_ctx": 16384, "temperature": 0.3, "num_predict": max_tokens, "repeat_penalty": 1.15},
    }
    return _strip_think(_post(f"{base}/api/chat", payload, {}, timeout)["message"]["content"])


def chunks(records: list[Record], size: int) -> list[str]:
    """依行切段，每段約 size 字。一筆內容被切開時，下一段開頭重複它的編號。"""
    out, buf, n = [], [], 0
    for r in records:
        for i, line in enumerate(r.lines):
            if n + len(line) > size and buf:
                out.append("\n".join(buf))
                buf, n = [], 0
                if i > 0:
                    buf.append(r.cont)
                    n += len(r.cont) + 1
            buf.append(line)
            n += len(line) + 1
    if buf:
        out.append("\n".join(buf))
    return out


def summarize(records: list[Record], model: str, chunk_chars: int, cite: bool = False) -> str:
    system = SYSTEM_PROMPT + (CITE_RULE if cite else "")
    parts = chunks(records, chunk_chars)
    if len(parts) == 1:
        return llm_chat(model, parts[0], system)
    # 內容太長：先分段摘要，再合併
    partials = []
    for i, part in enumerate(parts, 1):
        partials.append(llm_chat(model, part,
                                    f"以下是使用者今天剪貼簿的第 {i}/{len(parts)} 段。用繁體中文條列重點（10 點以內），不要捏造。"
                                    + ("每點最後保留原本的 [#編號]。" if cite else "")))
    merged = "\n\n".join(f"### 第 {i} 段重點\n{p}" for i, p in enumerate(partials, 1))
    return llm_chat(model, merged, system + "\n（輸入是分段重點，請合併成一份，保留 [#編號]。）")


# 日報要點的寫法。App（ui/src/lib/markdown.ts）用同一套規則，兩邊都跑 rules/citation_cases.json 的例子。
CITE_RE = re.compile(r"\[#\d+(?:\s*[,，、]\s*#\d+)*\]")
HEADING_RE = re.compile(r"^(?:#{1,6}\s+(.+?)\s*#*|\*\*(.+?)\*\*\s*[:：]?)$")
BULLET_RE = re.compile(r"^(?:[-*+]\s+|[•・●▪]\s*|\d+[.)．]\s+|\d+、\s*|[（(]\d+[)）]\s*)")
NONE_RE = re.compile(r"^(?:無|沒有|暫無|无)(?:特別|重要)?(?:的)?(?:片段|事項|內容|待辦)?$")
CITED_SECTIONS = re.compile("今天做了什麼|重要片段")


def citation_rate(md: str) -> tuple[int, int]:
    """「今天做了什麼」與「重要片段」底下的要點，有幾點帶 [#編號]。寫「無」的不算一點。"""
    section, cited, total = "", 0, 0
    for raw in md.splitlines():
        line = raw.strip()
        h = HEADING_RE.match(line)
        if h:
            section = h.group(1) or h.group(2) or ""
            continue
        m = BULLET_RE.match(line)
        if not CITED_SECTIONS.search(section) or not m:
            continue
        rest = re.sub(r"[\s。.！!（）()]", "", line[m.end():])
        if NONE_RE.match(rest):
            continue
        total += 1
        if CITE_RE.search(line):
            cited += 1
    return cited, total


def clean_citations(md: str, valid: set[int]) -> tuple[str, int]:
    """只留下當天真的有的編號（模型偶爾會編號碼），寫成 [#1][#3]。回傳 (結果, 拿掉幾個)。"""
    dropped = 0

    def sub(m: re.Match) -> str:
        nonlocal dropped
        ids = [int(x) for x in re.findall(r"#(\d+)", m.group(0))]
        keep = [i for i in ids if i in valid]
        dropped += len(ids) - len(keep)
        return "".join(f"[#{i}]" for i in keep)

    out = CITE_RE.sub(sub, md)
    # 拿掉編號後留下的行尾空白
    out = re.sub(r"[ \t]+$", "", out, flags=re.M)
    return out, dropped


@dataclass
class Cluster:
    cid: int
    items: list[Item]


def make_clusters(items: list[Item], gap_min: int = 15, max_size: int = 8) -> list[Cluster]:
    """依時間排序，同一個 App、相鄰兩筆不超過 gap_min 分鐘的放在同一群，每群最多 max_size 筆。"""
    out: list[Cluster] = []
    for it in sorted(items, key=lambda x: x.when):
        last = out[-1] if out else None
        if (last and last.items[-1].app == it.app and len(last.items) < max_size
                and (it.when - last.items[-1].when) <= dt.timedelta(minutes=gap_min)):
            last.items.append(it)
        else:
            out.append(Cluster(cid=len(out) + 1, items=[it]))
    return out


def build_cluster_records(clusters: list[Cluster], max_chars_per_item: int) -> list[Record]:
    records = []
    for c in clusters:
        first, last = c.items[0].when.strftime("%H:%M"), c.items[-1].when.strftime("%H:%M")
        span = first if first == last else f"{first}–{last}"
        lines = [f"[C{c.cid}] {span} ({app_name(c.items[0].app)}) {len(c.items)} 筆："]
        for it in c.items:
            body, _ = item_lines(it, f"[{it.when.strftime('%H:%M')}]", max_chars_per_item)
            lines += ["  " + line for line in body]
        records.append(Record(lines, f"[C{c.cid}]（接上一段）"))
    return records


def build_cluster_digest(clusters: list[Cluster], max_chars_per_item: int) -> str:
    return "\n".join(line for r in build_cluster_records(clusters, max_chars_per_item) for line in r.lines)


CLUSTER_RULE = """
輸入已經依時間與 App 分成好幾群，每群前面有群編號，例如 [C3]。「今天做了什麼」與「重要片段」的每一點最後，
一定要附上它根據的群編號，原樣寫出，例如：查訂單狀態並匯出報表 [C3][C5]。不要自己編號碼。"""


# 模型會寫成 [C3]、[C1, C2]、[C1、C2]、[c1]、[C 1]、(C1)、（C1）、【C1】
CLUSTER_REF_RE = re.compile(
    r"[\[（(【]\s*[Cc]\s*\d+(?:\s*[,，、/]\s*[Cc]?\s*\d+)*\s*[\]）)】]")


def expand_clusters(md: str, clusters: list[Cluster], per_cluster: int = 5) -> str:
    """把 [C3] 換回那一群原始紀錄的 [#編號]（每群最多 per_cluster 個）；不存在的群編號拿掉。"""
    by_id = {c.cid: c for c in clusters}

    def sub(m: re.Match) -> str:
        out = []
        for n in re.findall(r"\d+", m.group(0)):
            c = by_id.get(int(n))
            if c:
                out += [f"[#{it.pk}]" for it in c.items[:per_cluster]]
        return "".join(out)

    return CLUSTER_REF_RE.sub(sub, md)


def summarize_clustered(items: list[Item], model: str, chunk_chars: int, max_chars_per_item: int,
                        extra: list[Record] | None = None) -> str:
    clusters = make_clusters(items)
    system = SYSTEM_PROMPT + CLUSTER_RULE
    parts = chunks(build_cluster_records(clusters, max_chars_per_item) + (extra or []), chunk_chars)
    if len(parts) == 1:
        out = llm_chat(model, parts[0], system)
    else:
        partials = [llm_chat(model, part, f"以下是使用者今天剪貼簿的第 {i}/{len(parts)} 段，已分群。用繁體中文條列重點（10 點以內），"
                                "每點最後保留原本的 [C群編號]，不要捏造。") for i, part in enumerate(parts, 1)]
        merged = "\n\n".join(f"### 第 {i} 段重點\n{p}" for i, p in enumerate(partials, 1))
        out = llm_chat(model, merged, system + "\n（輸入是分段重點，請合併成一份，保留 [C群編號]。）")
    return expand_clusters(out, clusters)


def describe_images(items: list[Item], model: str, limit: int) -> int:
    """選用：用本機視覺模型描述圖片，寫進 Item.note。用 macOS 內建的 sips 縮圖，不需要額外套件。回傳描述了幾張。"""
    done = 0
    sips = shutil.which("sips")
    for it in items:
        for ext, data in it.images:
            if not data:
                continue
            if done >= limit:
                return done
            with tempfile.TemporaryDirectory() as td:
                src = Path(td) / f"in.{ext}"
                src.write_bytes(data)
                out = Path(td) / "out.png"
                if sips:
                    subprocess.run([sips, "-Z", "1024", "-s", "format", "png", str(src), "--out", str(out)],
                                   capture_output=True)
                img = (out if out.exists() else src).read_bytes()
            desc = llm_chat(model, "用一句繁體中文描述這張截圖的內容（是什麼畫面、在做什麼）。", "你是看圖助理。",
                               images=[base64.b64encode(img).decode()], timeout=300, max_tokens=200)
            it.note = " ".join(desc.split())
            done += 1
    return done


def main() -> None:
    global STATUS_JSON
    default_source = "pastes" if PASTES_DB.exists() or not MACCY_DB.exists() else "maccy"
    ap = argparse.ArgumentParser(description="讀剪貼簿紀錄（pastes 或 Maccy），用模型寫每日總結（預設本機 Ollama）")
    ap.add_argument("--source", choices=["pastes", "maccy"], default=os.environ.get("PASTES_DAILY_SOURCE", default_source),
                    help=f"資料來源；預設 {default_source}")
    ap.add_argument("--date", help="要總結的日期 YYYY-MM-DD；預設今天，凌晨 6 點前執行則預設昨天")
    ap.add_argument("--db", type=Path, help="資料庫路徑；預設依來源是 ~/.pastes/pastes.sqlite 或 Maccy 的 Storage.sqlite")
    ap.add_argument("--archive-dir", type=Path, default=Path(os.environ.get("PASTES_ARCHIVE", DEFAULT_ARCHIVE)))
    ap.add_argument("--out-dir", type=Path, default=Path(os.environ.get("PASTES_DAILY_OUT", DEFAULT_OUT)))
    ap.add_argument("--model", default=os.environ.get("PASTES_DAILY_MODEL", DEFAULT_MODEL))
    ap.add_argument("--vision-model", default=os.environ.get("PASTES_DAILY_VISION_MODEL"),
                    help="選用：看圖模型（例如 qwen2.5vl:7b），設定後會描述圖片；和 --model 用同一個服務")
    ap.add_argument("--provider", choices=["ollama", "openai", "anthropic"], default=os.environ.get("PASTES_LLM_PROVIDER", "ollama"),
                    help="模型服務：ollama（預設）、openai（OpenAI 相容 API，例如 vLLM、LM Studio、OpenRouter）、anthropic（Claude）。"
                         "API key 放環境變數 PASTES_LLM_API_KEY")
    ap.add_argument("--base-url", default=os.environ.get("PASTES_LLM_BASE_URL") or None,
                    help="服務網址；預設 ollama 是 OLLAMA_HOST 或 http://localhost:11434，openai 是 https://api.openai.com/v1")
    ap.add_argument("--allow-cloud", action="store_true", default=os.environ.get("PASTES_LLM_ALLOW_CLOUD") == "1",
                    help="允許送到雲端服務（不是本機或內網的網址）。沒給的話雲端網址一律不送")
    ap.add_argument("--test-connection", action="store_true", help="只送一句話測試模型服務，印出結果")
    ap.add_argument("--max-images", type=int, default=10, help="最多描述幾張圖片")
    ap.add_argument("--max-chars-per-item", type=int, default=1500)
    ap.add_argument("--chunk-chars", type=int, default=12000)
    ap.add_argument("--archive", action="store_true", help="把當日原文封存到 ~/.pastes/YYYYMMDD/（maccy 來源預設會封存）")
    ap.add_argument("--no-archive", action="store_true", help="不封存")
    ap.add_argument("--dry-run", action="store_true", help="只印出要送給模型的內容")
    ap.add_argument("--status-json", action="store_true", help="最後印一行 JSON 結果（給 pastes App 用）")
    ap.add_argument("--overwrite-edits", action="store_true",
                    help="日報的模型總結被手動改過時也照樣重新產生（「我的筆記」永遠不會被蓋掉）")
    ap.add_argument("--strategy", choices=["auto", "direct", "cluster"], default=os.environ.get("PASTES_DAILY_STRATEGY", "auto"),
                    help="auto：先直接總結，帶來源編號的要點不到八成時改用分群；direct：只直接總結；cluster：先分群再總結（只用於 pastes 來源）")
    args = ap.parse_args()
    STATUS_JSON = args.status_json
    LLM.provider = args.provider
    LLM.base_url = (args.base_url or DEFAULT_BASE_URL[args.provider]).strip().rstrip("/")
    LLM.api_key = os.environ.get("PASTES_LLM_API_KEY", "").strip()
    LLM.allow_cloud = args.allow_cloud
    cloud = not is_local_url(LLM.base_url)
    model_label = f"{args.model}（{PROVIDER_LABEL[args.provider]}{'，雲端' if cloud else ''}）"

    if args.test_connection:
        import time
        t0 = time.monotonic()
        reply = llm_chat(args.model, "回答「可以」兩個字就好。", "你是測試連線用的助理。", timeout=60, max_tokens=64)
        ms = int((time.monotonic() - t0) * 1000)
        msg = f"可以用 · 回應 {ms / 1000:.1f} 秒" + ("（雲端）" if cloud else "") + (f" · 模型回答：{reply[:30]}" if reply else "")
        print(msg)
        if STATUS_JSON:
            print(json.dumps({"status": "ok", "message": msg, "model": args.model, "ms": ms}, ensure_ascii=False))
        return

    if args.date:
        try:
            day = dt.date.fromisoformat(args.date)
        except ValueError:
            fail(f"日期格式不對：{args.date}（要 YYYY-MM-DD）")
    else:
        now = dt.datetime.now()
        # Mac 睡著錯過排程、過了午夜才補跑時，總結的是前一天
        day = (now - dt.timedelta(days=1)).date() if now.hour < 6 else now.date()
    tz = dt.datetime.now().astimezone().tzinfo
    start = dt.datetime.combine(day, dt.time.min, tzinfo=tz)
    end = start + dt.timedelta(days=1)

    # 已有的日報：使用者的筆記與標記外的內容要留著；模型區被手改過就先停下來問
    out = args.out_dir / f"{day.isoformat()}.md"
    existing = DayNote.parse(out.read_text(encoding="utf-8")) if out.exists() else DayNote()
    if existing.model_edited() and not args.overwrite_edits and not args.dry_run:
        msg = "日報的模型總結被手動改過，沒有重新產生（要蓋掉請加 --overwrite-edits；「我的筆記」不會被動到）"
        print(msg, file=sys.stderr)
        if STATUS_JSON:
            print(json.dumps({"status": "edited", "path": str(out), "message": msg, "model": args.model}, ensure_ascii=False))
        return

    cite = args.source == "pastes"
    hidden = 0
    marked = existing.marked
    if args.source == "pastes":
        conn = open_pastes_db(args.db or PASTES_DB)
        no_summary = [str(x) for x in pastes_settings(conn).get("no_summary_apps", []) if str(x).strip()]
        loaded, hidden = load_items_pastes(conn, start, end, no_summary)
        items = [it for it in loaded if not skipped(it)]
        marked = load_marked(conn, start, end)
    else:
        conn = open_db(args.db or MACCY_DB)
        items = [it for it in load_items(conn, start, end) if not skipped(it)]
    conn.close()

    # 新版 pastes 自己有資料庫和保留天數，預設不再另外封存原文（封存檔不會被自動清理，也不遮蔽）
    do_archive = (args.archive or args.source == "maccy") and not args.no_archive
    if do_archive and not args.dry_run:
        folder = archive(items, args.archive_dir, day)
        print(f"已封存 {len(items)} 筆到 {folder}")

    n_text = sum(1 for it in items if it.text or it.files)
    n_img = sum(len(it.images) for it in items)

    if args.vision_model and n_img and not args.dry_run:
        describe_images(items, args.vision_model, args.max_images)
    records, redacted = build_records(items, args.max_chars_per_item, cite=cite)
    day_notes: list[Record] = []
    if existing.notes.strip():
        body, n = redact(existing.notes.strip())
        redacted += n
        day_notes = [Record(["使用者今天自己寫的筆記："] + body.splitlines(), "（接上一段）使用者今天自己寫的筆記：")]
    records += day_notes
    digest = "\n".join(line for r in records for line in r.lines)

    if args.dry_run:
        print(f"# {day}：{n_text} 筆文字、{n_img} 張圖片、遮蔽 {redacted} 處"
              + (f"、{hidden} 筆來自不總結的 App" if hidden else "") + "\n")
        print(digest or "（這天沒有剪貼簿紀錄）")
        return

    strategy_used = None
    valid_ids = {it.pk for it in items}
    if not records:
        summary = "這天沒有剪貼簿紀錄。"
    elif not items:
        # 只有使用者自己寫的筆記：照筆記整理，沒有來源編號可附
        summary, strategy_used = summarize(records, args.model, args.chunk_chars, cite=False), "direct"
    elif cite and args.strategy == "cluster":
        summary, strategy_used = summarize_clustered(items, args.model, args.chunk_chars, args.max_chars_per_item,
                                                     day_notes), "cluster"
    else:
        summary, strategy_used = summarize(records, args.model, args.chunk_chars, cite=cite), "direct"
        if cite:
            summary, _ = clean_citations(summary, valid_ids)
        if cite and args.strategy == "auto":
            cited, total = citation_rate(summary)
            # 一點要點都認不出來（格式跑掉）也算不及格
            if not total or cited / total < 0.8:
                print(f"帶來源編號的要點只有 {cited}/{total}，改用先分群再總結", file=sys.stderr)
                alt, _ = clean_citations(
                    summarize_clustered(items, args.model, args.chunk_chars, args.max_chars_per_item, day_notes), valid_ids)
                a_cited, a_total = citation_rate(alt)
                if a_total and a_cited / a_total > (cited / total if total else 0):
                    summary, strategy_used = alt, "cluster"
    if cite and strategy_used == "cluster" and args.strategy == "cluster":
        summary, _ = clean_citations(summary, valid_ids)
    cited, points = citation_rate(summary) if cite and items else (0, 0)

    notes = []
    if hidden:
        notes.append(f"{hidden} 筆來自不總結的 App，沒有送給模型")
    if cite and points:
        notes.append(f"來源編號 {cited}/{points} 點" + ("（先分群再總結）" if strategy_used == "cluster" else ""))
    header = (f"# {day.isoformat()} 剪貼簿日報\n\n"
              f"> {n_text} 筆文字、{n_img} 張圖片，遮蔽敏感字串 {redacted} 處。模型：{model_label}"
              f"{'、' + args.vision_model if args.vision_model else ''}"
              f"{'。' + '；'.join(notes) if notes else ''}\n\n")
    args.out_dir.mkdir(parents=True, exist_ok=True)
    # 模型跑了好幾分鐘，這段時間使用者可能在 App 或 Obsidian 改了筆記：寫回前重讀一次，以檔案當下的內容為準
    if out.exists():
        fresh = DayNote.parse(out.read_text(encoding="utf-8"))
        if fresh.model_edited() and not existing.model_edited() and not args.overwrite_edits:
            msg = "產生期間日報的模型總結被手動改過，沒有寫回（「我的筆記」不受影響）"
            print(msg, file=sys.stderr)
            if STATUS_JSON:
                print(json.dumps({"status": "edited", "path": str(out), "message": msg, "model": args.model}, ensure_ascii=False))
            return
        existing = fresh
    existing.header = header.strip()
    existing.set_model_generated(summary)
    existing.marked = marked
    # 先寫暫存檔再換名字：App 同時在存筆記時，不會讀到寫一半的檔案
    tmp = out.with_name(out.name + ".tmp")
    tmp.write_text(existing.render(), encoding="utf-8")
    os.replace(tmp, out)
    print(f"已寫入 {out}")
    if STATUS_JSON:
        print(json.dumps({"status": "ok" if records else "empty", "path": str(out), "clip_count": len(items),
                          "model": args.model, "message": None, "strategy": strategy_used,
                          "cited": cited, "points": points, "hidden": hidden}, ensure_ascii=False))


if __name__ == "__main__":
    main()
