"""在 Linux 虛擬螢幕上實際跑 pastes App，檢查第二期審查修掉的問題沒有回來。

需要：Xvfb（或任何 X 顯示）、xclip、xdotool、ImageMagick 的 import、tesseract，
以及已經建好的 App 與 pastes-cli（npx tauri build --debug --no-bundle）。

    python3 scripts/verify/verify_linux.py --old-cli <舊版 pastes-cli>

--old-cli 給第二期修正前的 pastes-cli，用它建資料庫，檢查新版 App 打開時的升級；
不給就用新版建。結果寫在 --out（預設 verify-linux-results.md），任何一項失敗時結束碼不是 0。
不會碰到你自己的 ~/.pastes：資料放在暫存資料夾。
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path(__file__).resolve().parent / "fixtures"
results: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    results.append((name, ok, detail))
    print(("通過" if ok else "失敗") + f"：{name}" + (f"（{detail}）" if detail else ""), flush=True)


def wait_for(fn, timeout: float = 20.0, step: float = 0.3):
    end = time.time() + timeout
    while time.time() < end:
        v = fn()
        if v:
            return v
        time.sleep(step)
    return fn()


class App:
    def __init__(self, binary: Path, home: Path, display: str):
        self.binary, self.home, self.display = binary, home, display
        self.proc: subprocess.Popen | None = None
        self.log = home / "app.log"

    def env(self, show: str = "") -> dict:
        return dict(os.environ, DISPLAY=self.display, PASTES_HOME=str(self.home), HOME=str(self.home / "home"),
                    LANG="zh_TW.UTF-8", PASTES_DEBUG_SHOW=show, WEBKIT_DISABLE_COMPOSITING_MODE="1")

    def start(self, show: str = "") -> None:
        (self.home / "home").mkdir(parents=True, exist_ok=True)
        self.proc = subprocess.Popen([str(self.binary)], env=self.env(show), stdout=open(self.log, "a"),
                                     stderr=subprocess.STDOUT)
        wait_for(lambda: "文字辨識" in self.log.read_text(errors="ignore"), 30)
        time.sleep(1.5)

    def stop(self) -> None:
        if self.proc:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
            self.proc = None


def db(home: Path) -> sqlite3.Connection:
    return sqlite3.connect(home / "pastes.sqlite", timeout=10)


def set_settings(home: Path, **kv) -> None:
    with db(home) as c:
        row = c.execute("SELECT value FROM settings WHERE key = 'app'").fetchone()
        cur = json.loads(row[0]) if row else {}
        cur.update(kv)
        c.execute("INSERT INTO settings(key, value) VALUES('app', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                  (json.dumps(cur),))


def clip(display: str, data: bytes | str, mime: str | None = None) -> None:
    # 文字用 xclip 預設的 UTF8_STRING，App（arboard）讀的是這個；圖片要指定 image/png
    target = ["-t", mime] if mime else []
    p = subprocess.Popen(["xclip", "-selection", "clipboard", *target, "-i"], stdin=subprocess.PIPE,
                         env=dict(os.environ, DISPLAY=display))
    p.communicate(data.encode() if isinstance(data, str) else data)


def preview_text(display: str, out: Path) -> str:
    """截整個螢幕，裁出面板（背景是黑的，-trim 留下視窗），再取右邊的預覽欄放大四倍辨識。"""
    subprocess.run(["import", "-display", display, "-window", "root", str(out)], check=True)
    pane = out.with_suffix(".pane.png")
    subprocess.run(["convert", str(out), "-trim", "+repage", "-gravity", "East", "-crop", "48%x100%+0+0", "+repage",
                    "-resize", "400%", str(pane)], check=True)
    r = subprocess.run(["tesseract", str(pane), "-", "-l", "chi_tra+eng", "--psm", "6"], capture_output=True, text=True)
    return "".join(r.stdout.split())


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", type=Path, default=ROOT / "target/debug/pastes")
    ap.add_argument("--cli", type=Path, default=ROOT / "target/debug/pastes-cli")
    ap.add_argument("--old-cli", type=Path, help="修正前的 pastes-cli，用來建舊格式資料庫")
    ap.add_argument("--display", default=os.environ.get("DISPLAY", ":99"))
    ap.add_argument("--out", type=Path, default=Path("verify-linux-results.md"))
    args = ap.parse_args()

    work = Path(tempfile.mkdtemp(prefix="pastes-verify-"))
    home = work / "pastes"
    seed_cli = args.old_cli or args.cli
    for t in ["kubectl -n demo rollout restart deploy/web", "SELECT 1;", "會被刪掉的最後一筆"]:
        subprocess.run([str(seed_cli), "--home", str(home), "add", t], check=True, capture_output=True)
    with db(home) as c:
        before = c.execute("SELECT COUNT(*) FROM clips").fetchone()[0]
        max_id = c.execute("SELECT MAX(id) FROM clips").fetchone()[0]
        # 使用者刪掉最新一筆（沒有 AUTOINCREMENT 時，這個 id 會被下一筆重用）
        c.execute("DELETE FROM copy_events WHERE clip_id = ?", (max_id,))
        c.execute("DELETE FROM clips WHERE id = ?", (max_id,))
        old_sql = c.execute("SELECT sql FROM sqlite_master WHERE name = 'clips'").fetchone()[0]
    set_settings(home, onboarded=True)

    app = App(args.app, home, args.display)
    try:
        app.start()
        with db(home) as c:
            sql = c.execute("SELECT sql FROM sqlite_master WHERE name = 'clips'").fetchone()[0]
            n = c.execute("SELECT COUNT(*) FROM clips").fetchone()[0]
            ver = c.execute("PRAGMA user_version").fetchone()[0]
        check("舊資料庫升級：clips 改成 AUTOINCREMENT、資料一筆不少",
              "AUTOINCREMENT" in sql and n == before - 1 and ver == 2,
              f"升級前 {'有' if 'AUTOINCREMENT' in old_sql else '沒有'} AUTOINCREMENT，{n} 筆，版本 {ver}")

        r = subprocess.run([str(args.cli), "--home", str(home), "days"], capture_output=True, text=True, timeout=30)
        check("App 開著時 pastes-cli 也能打開資料庫", r.returncode == 0, (r.stderr or r.stdout).strip()[:80])

        clip(args.display, "verify：新複製的一筆")
        new_id = wait_for(lambda: db(home).execute("SELECT id FROM clips WHERE text LIKE 'verify：%'").fetchone())
        check("刪掉的 id 不會給新紀錄", bool(new_id) and new_id[0] > max_id, f"刪掉 #{max_id}，新的是 #{new_id[0] if new_id else '無'}")

        clip(args.display, (FIXTURES / "wrapped_token.png").read_bytes(), "image/png")
        row = wait_for(lambda: db(home).execute(
            "SELECT id, ocr_status, ocr_masked, ocr FROM clips WHERE kind = 'image' AND ocr_status IS NOT NULL").fetchone(), 40)
        masked = (row[2] or "") if row else ""
        fts = db(home).execute("SELECT COUNT(*) FROM clips_fts WHERE clips_fts MATCH 'Lp9Tv3Yc'").fetchone()[0]
        check("截圖裡跨兩行的 token 辨識後會遮蔽，也搜不到",
              bool(row) and row[1] == "done" and "ghp_" not in masked and "Lp9Tv3" not in masked and fts == 0,
              f"狀態 {row[1] if row else '無'}；遮蔽後：{' / '.join(masked.splitlines())}；全文搜尋命中 {fts}")
        app.stop()

        # 文字辨識關掉時，還沒辨識的圖要照實說，不是「正在辨識」
        set_settings(home, ocr_enabled=False)
        app.start()
        img = FIXTURES / "wrapped_token.png"
        other = work / "other.png"
        subprocess.run(["convert", str(img), "-negate", str(other)], check=True)
        clip(args.display, other.read_bytes(), "image/png")
        wait_for(lambda: db(home).execute("SELECT COUNT(*) FROM clips WHERE kind = 'image'").fetchone()[0] == 2)
        app.stop()
        app.start(show="panel")
        time.sleep(2)
        text = preview_text(args.display, work / "panel-ocr-off.png")
        shutil.copy(work / "panel-ocr-off.png", args.out.with_name("verify-panel-ocr-off.png"))
        found = "設定裡關閉" in text
        check("文字辨識關掉時，預覽寫「已在設定裡關閉」，不是「正在辨識」", found and "正在辨識" not in text,
              "畫面上找到這句" if found else f"預覽欄的文字：{text[:120]}")
    finally:
        app.stop()

    ok = all(r[1] for r in results)
    lines = [f"# Linux 實機驗證（{time.strftime('%Y-%m-%d %H:%M')}）", "",
             f"App：`{args.app.name}`；建資料庫用：{'修正前的 pastes-cli' if args.old_cli else '新版 pastes-cli'}", ""]
    lines += [f"- {'通過' if r[1] else '**失敗**'}：{r[0]}" + (f"（{r[2]}）" if r[2] else "") for r in results]
    args.out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"\n{sum(r[1] for r in results)}/{len(results)} 通過，結果寫在 {args.out}")
    if ok:
        shutil.rmtree(work, ignore_errors=True)
    else:
        print(f"有失敗，資料與 App 紀錄留在 {work}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
