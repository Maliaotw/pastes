"""pastes_daily.py 的測試。用 Rust 的 pastes-cli 建一個真的 pastes 資料庫，再用假的 Ollama 伺服器跑整個流程。

    cargo build --release -p pastes-core --bin pastes-cli
    python3 -m unittest scripts/test_pastes_daily.py -v

找不到 pastes-cli 時，需要它的測試會略過。
"""
from __future__ import annotations

import http.server
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE))
import pastes_daily as pd  # noqa: E402


def find_cli() -> str | None:
    cands = [os.environ.get("PASTES_CLI", "")]
    for t in (os.environ.get("CARGO_TARGET_DIR", ""), str(ROOT / "target"), "/home/user/target"):
        if t:
            cands += [f"{t}/release/pastes-cli", f"{t}/debug/pastes-cli"]
    return next((c for c in cands if c and Path(c).exists()), None)


class FakeOllama(http.server.BaseHTTPRequestHandler):
    prompts: list[dict] = []
    # 模擬 7B 模型常見的問題：直接總結時大部分要點沒寫來源編號
    sloppy = False

    headers_seen: list[dict] = []
    # 回 401 並把收到的 key 原樣寫在錯誤訊息裡（測試錯誤訊息不能露出 key）
    reject = False

    @staticmethod
    def answer(user: str) -> str:
        if "[C" in user:
            groups = [tok.split("]")[0] for tok in user.split("[C")[1:]]
            return (f"## 今天做了什麼\n- 重啟服務 [C{groups[0]}]\n- 查訂單 [C{groups[-1]}]\n- 不存在的群 [C99]\n"
                    "## 重要片段\n- 無\n## 待辦或未完成\n無")
        ids = [tok.split("]")[0] for tok in user.split("[#")[1:]]
        cites = "".join(f"[#{i}]" for i in ids[:2])
        if FakeOllama.sloppy:
            return f"## 今天做了什麼\n- 重啟服務 {cites}\n- 查訂單\n- 開會\n## 重要片段\n- 無\n## 待辦或未完成\n無"
        return f"<think>先想一下</think>## 今天做了什麼\n- 重啟服務並查訂單 {cites}\n## 重要片段\n- 無\n## 待辦或未完成\n無"

    on_request = None  # 測試用：模型「思考中」時做點事（例如使用者同時改了日報檔）

    def do_POST(self):  # noqa: N802
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if FakeOllama.on_request:
            FakeOllama.on_request()
        FakeOllama.prompts.append(body)
        FakeOllama.headers_seen.append({"path": self.path, **{k.lower(): v for k, v in self.headers.items()}})
        if FakeOllama.reject:
            key = self.headers.get("x-api-key") or self.headers.get("Authorization", "")
            return self.reply(401, {"error": {"message": f"invalid key {key}"}})
        last = body["messages"][-1]["content"]
        if isinstance(last, list):  # OpenAI／Claude 的多段內容
            last = "".join(b.get("text", "") for b in last if isinstance(b, dict))
        text = FakeOllama.answer(last)
        if self.path.endswith("/chat/completions"):
            return self.reply(200, {"choices": [{"message": {"role": "assistant", "content": text}}]})
        if self.path.endswith("/v1/messages"):
            return self.reply(200, {"content": [{"type": "text", "text": text}]})
        self.reply(200, {"message": {"role": "assistant", "content": text}})

    def reply(self, code: int, obj: dict):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *a):
        pass


class RulesTest(unittest.TestCase):
    def test_builtin_rules_match_shared_json(self):
        rules = json.loads((ROOT / "rules/secret_patterns.json").read_text(encoding="utf-8"))
        self.assertEqual([p["pattern"] for p in rules["patterns"]], pd._BUILTIN_PATTERNS)
        self.assertEqual(rules["card_pattern"], pd._BUILTIN_CARD)

    def test_redact(self):
        text, n = pd.redact("OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234 卡 4111 1111 1111 1111 訂單 1234567890123")
        self.assertNotIn("sk-proj", text)
        self.assertIn("[已遮蔽卡號]", text)
        self.assertIn("1234567890123", text)
        self.assertEqual(n, 2)

    def test_citation_rate_and_clusters(self):
        import datetime as dt
        md = "## 今天做了什麼\n- a [#1]\n- b\n1. c [#2, #3]\n## 重要片段\n- 無\n## 待辦或未完成\n- d [#4]\n"
        self.assertEqual(pd.citation_rate(md), (2, 3))
        t = dt.datetime(2026, 12, 23, 9, 0)
        mk = lambda pk, mins, app: pd.Item(pk=pk, when=t + dt.timedelta(minutes=mins), app=app, title="", text=str(pk))
        cl = pd.make_clusters([mk(1, 0, "iTerm2"), mk(2, 5, "iTerm2"), mk(3, 40, "iTerm2"), mk(4, 41, "Slack")])
        self.assertEqual([[i.pk for i in c.items] for c in cl], [[1, 2], [3], [4]])
        self.assertEqual(pd.expand_clusters("- x [C1][C3]\n- y [C9]", cl), "- x [#1][#2][#4]\n- y ")

    def test_citation_rate_shared_cases(self):
        cases = json.loads((ROOT / "rules/citation_cases.json").read_text(encoding="utf-8"))["cases"]
        for c in cases:
            with self.subTest(c["name"]):
                self.assertEqual(pd.citation_rate(c["md"]), (c["cited"], c["total"]))

    def test_clean_citations_drops_made_up_ids(self):
        out, dropped = pd.clean_citations("- a [#1, #999]\n- b [#888]\n- c [#2]", {1, 2})
        self.assertEqual(out, "- a [#1]\n- b\n- c [#2]")
        self.assertEqual(dropped, 2)
        self.assertEqual(pd.citation_rate("## 今天做了什麼\n" + out), (2, 3))

    def test_cluster_reference_formats(self):
        import datetime as dt
        t = dt.datetime(2026, 12, 23, 9, 0)
        mk = lambda pk, mins, app: pd.Item(pk=pk, when=t + dt.timedelta(minutes=mins), app=app, title="", text=str(pk))
        cl = pd.make_clusters([mk(1, 0, "A"), mk(2, 40, "B"), mk(3, 80, "C")])
        for ref in ["[C1, C2]", "[C1、C2]", "[c1][c2]", "[C 1][C 2]", "(C1)(C2)", "（C1）（C2）", "【C1】【C2】", "[C1,C2]"]:
            with self.subTest(ref):
                self.assertEqual(pd.expand_clusters(f"- x {ref}", cl), "- x [#1][#2]")

    def test_cluster_digest_keeps_text_and_notes(self):
        import datetime as dt
        t = dt.datetime(2026, 12, 23, 9, 0)
        a = pd.Item(pk=1, when=t, app="iTerm2", title="", text="echo (a) b\nls (x) y")
        b = pd.Item(pk=2, when=t + dt.timedelta(minutes=1), app="iTerm2", title="", shot=True, images=[("png", b"x")],
                    note="Grafana 儀表板顯示 5xx 暴增")
        digest = pd.build_cluster_digest(pd.make_clusters([a, b]), 1500)
        self.assertIn("echo (a) b", digest, "每一行的內容都要原樣保留")
        self.assertIn("  ls (x) y", digest)
        self.assertIn("Grafana", digest, "分群時也要帶上圖片描述")
        direct, _ = pd.build_digest([a, b], 1500, cite=True)
        self.assertIn("[#2] [09:01] (iTerm2) 截圖，內容：Grafana", direct)

    def test_long_item_split_repeats_its_number(self):
        import datetime as dt
        t = dt.datetime(2026, 12, 23, 9, 0)
        long_text = "\n".join(f"line {i} " + "x" * 50 for i in range(40))
        items = [pd.Item(pk=7, when=t, app="iTerm2", title="", text=long_text)]
        parts = pd.chunks(pd.build_records(items, 100000, cite=True)[0], 800)
        self.assertGreater(len(parts), 1)
        for p in parts:
            self.assertIn("[#7]", p, "切開的每一段都要看得出是哪一筆")
        clusters = pd.make_clusters(items)
        parts = pd.chunks(pd.build_cluster_records(clusters, 100000), 800)
        for p in parts:
            self.assertIn("[C1]", p)

    def test_local_url_shared_cases(self):
        cases = json.loads((ROOT / "rules/llm_local_cases.json").read_text(encoding="utf-8"))["cases"]
        for url, local in cases:
            with self.subTest(url):
                self.assertEqual(pd.is_local_url(url), local)

    def test_app_name(self):
        self.assertEqual(pd.app_name("com.googlecode.iterm2"), "iterm2")
        self.assertEqual(pd.app_name("VS Code"), "VS Code")
        self.assertEqual(pd.app_name("iTerm2"), "iTerm2")
        self.assertEqual(pd.app_name(""), "未知")


@unittest.skipUnless(find_cli(), "找不到 pastes-cli，請先 cargo build --release -p pastes-core --bin pastes-cli")
class DayNoteTest(unittest.TestCase):
    """日報檔的區塊規則；App 端（daynote.rs）跑同一份例子。"""

    def test_shared_cases(self):
        cases = json.loads((ROOT / "rules/daynote_cases.json").read_text(encoding="utf-8"))
        self.assertGreaterEqual(len(cases), 5)
        for c in cases:
            with self.subTest(c["name"]):
                if c.get("hash_of") is not None:
                    self.assertEqual(pd.fnv_hex(c["hash_of"]), c["hash"])
                    continue
                d = pd.DayNote.parse(c["input"])
                self.assertEqual(d.model, c["model"])
                self.assertEqual(d.notes, c["notes"])
                self.assertEqual(d.marked, c["marked"])
                self.assertEqual(d.extra, c["extra"])
                self.assertEqual(d.legacy, c["legacy"])
                self.assertEqual(d.model_edited(), c["edited"])
                again = pd.DayNote.parse(d.render())
                self.assertEqual((again.model, again.notes, again.marked, again.extra), (d.model, d.notes, d.marked, d.extra))

    def test_marked_line(self):
        self.assertEqual(pd.marked_line(3, "code", "kubectl get pods\nmore", False, "看  狀態\n用"), "- `kubectl get pods` — 看 狀態 用 [#3]")
        self.assertEqual(pd.marked_line(4, "image", "", True, "成功畫面"), "- ［截圖］ — 成功畫面 [#4]")


class PastesSourceTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.home = self.tmp / "pastes"
        self.out = self.tmp / "out"
        cli = find_cli()
        for t in ["kubectl -n demo rollout restart deploy/web", "OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234",
                  "SELECT * FROM demo_order;", "kubectl -n demo rollout restart deploy/web"]:
            subprocess.run([cli, "--home", str(self.home), "add", t], check=True, capture_output=True)
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeOllama)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        FakeOllama.prompts = []
        FakeOllama.headers_seen = []
        FakeOllama.sloppy = False
        FakeOllama.reject = False
        FakeOllama.on_request = None

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_script(self, *extra, ollama: str | None = None, key: str | None = None):
        env = dict(os.environ, OLLAMA_HOST=ollama or f"http://127.0.0.1:{self.server.server_port}", HOME=str(self.tmp))
        env.pop("PASTES_LLM_API_KEY", None)
        if key:
            env["PASTES_LLM_API_KEY"] = key
        return subprocess.run(
            [sys.executable, str(HERE / "pastes_daily.py"), "--source", "pastes", "--db", str(self.home / "pastes.sqlite"),
             "--out-dir", str(self.out), "--status-json", *extra],
            capture_output=True, text=True, env=env)

    def test_summary_with_citations(self):
        import datetime as dt
        today = dt.date.today().isoformat()
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["status"], "ok")
        self.assertEqual(status["clip_count"], 3, "同內容複製兩次只算一筆")
        prompt = FakeOllama.prompts[0]["messages"][-1]["content"]
        self.assertIn("[#1]", prompt)
        self.assertNotIn("sk-proj", prompt, "送給模型前要遮蔽")
        self.assertIn("編號", FakeOllama.prompts[0]["messages"][0]["content"])
        # 輸出要有上限：小模型陷入重複時不能一直生成到逾時
        self.assertLessEqual(FakeOllama.prompts[0]["options"]["num_predict"], 4096)
        md = Path(status["path"]).read_text(encoding="utf-8")
        self.assertIn("[#1]", md)
        self.assertIn("剪貼簿日報", md)
        # pastes 來源預設不封存原文
        self.assertFalse((self.tmp / ".pastes").exists())

    def test_dry_run_and_empty_day(self):
        r = self.run_script("--date", "2001-01-01")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1])["status"], "empty")
        self.assertEqual(FakeOllama.prompts, [], "沒有紀錄就不呼叫模型")
        import datetime as dt
        r = self.run_script("--date", dt.date.today().isoformat(), "--dry-run")
        self.assertIn("[#2]", r.stdout)
        self.assertIn("[已遮蔽]", r.stdout)

    def test_notes_are_kept_and_sent_to_model(self):
        import datetime as dt
        import sqlite3
        today = dt.date.today().isoformat()
        db = self.home / "pastes.sqlite"
        with sqlite3.connect(db) as conn:
            conn.execute("UPDATE clips SET note = '重啟 web 的指令，下次照抄', note_at = last_seen WHERE id = 1")
        self.out.mkdir(parents=True)
        day_file = self.out / f"{today}.md"
        day_file.write_text(f"# {today} 剪貼簿日報\n\n> 還沒產生總結。\n\n## 我的筆記\n<!-- pastes:notes -->\n"
                            "結論：是權限問題\n- 明天找 PM\n<!-- /pastes:notes -->\n\n## 我在 Obsidian 加的\n不要刪我\n",
                            encoding="utf-8")
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        prompt = FakeOllama.prompts[0]["messages"][-1]["content"]
        self.assertIn("使用者今天的備註：重啟 web 的指令", prompt)
        self.assertIn("使用者今天自己寫的筆記", prompt)
        self.assertIn("結論：是權限問題", prompt)
        md = day_file.read_text(encoding="utf-8")
        d = pd.DayNote.parse(md)
        self.assertIn("重啟服務", d.model)
        self.assertEqual(d.notes, "結論：是權限問題\n- 明天找 PM")
        self.assertEqual(d.marked, "- `kubectl -n demo rollout restart deploy/web` — 重啟 web 的指令，下次照抄 [#1]")
        self.assertIn("不要刪我", d.extra)
        self.assertFalse(d.model_edited())
        # 手改模型區之後，沒有 --overwrite-edits 就不重新產生、檔案不動
        day_file.write_text(md.replace("重啟服務", "重啟服務（我改的）"), encoding="utf-8")
        edited = day_file.read_text(encoding="utf-8")
        FakeOllama.prompts = []
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1])["status"], "edited")
        self.assertEqual(FakeOllama.prompts, [])
        self.assertEqual(day_file.read_text(encoding="utf-8"), edited)
        r = self.run_script("--date", today, "--overwrite-edits")
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1])["status"], "ok")
        d = pd.DayNote.parse(day_file.read_text(encoding="utf-8"))
        self.assertNotIn("我改的", d.model)
        self.assertEqual(d.notes, "結論：是權限問題\n- 明天找 PM", "重新產生不動我的筆記")
        self.assertIn("不要刪我", d.extra)

    def test_old_note_is_context_not_highlight(self):
        """常用的釘選很久以前寫了說明，今天又複製：不列進今天的重點片段，送給模型時標成「之前寫的說明」。"""
        import datetime as dt
        import sqlite3
        today = dt.date.today().isoformat()
        with sqlite3.connect(self.home / "pastes.sqlite") as conn:
            conn.execute("UPDATE clips SET note = '正式機的重啟指令', note_at = 1000 WHERE id = 1")
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        prompt = FakeOllama.prompts[0]["messages"][-1]["content"]
        self.assertIn("使用者之前寫的說明：正式機的重啟指令", prompt)
        self.assertNotIn("使用者今天的備註", prompt)
        d = pd.DayNote.parse((self.out / f"{today}.md").read_text(encoding="utf-8"))
        self.assertEqual(d.marked, "")

    def test_notes_written_while_model_runs_are_kept(self):
        """按了重新產生、模型還在跑時使用者又在 App（或 Obsidian）寫了筆記：寫回時不能蓋掉。"""
        import datetime as dt
        today = dt.date.today().isoformat()
        self.out.mkdir(parents=True)
        f = self.out / f"{today}.md"
        f.write_text(pd.DayNote(header=f"# {today} 剪貼簿日報", notes="開始前寫的").render(), encoding="utf-8")

        def user_types():
            d = pd.DayNote.parse(f.read_text(encoding="utf-8"))
            d.notes = "開始前寫的\n模型跑的時候又寫了一行"
            d.extra = "## Obsidian 加的\n別動我"
            f.write_text(d.render(), encoding="utf-8")
        FakeOllama.on_request = user_types
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        d = pd.DayNote.parse(f.read_text(encoding="utf-8"))
        self.assertEqual(d.notes, "開始前寫的\n模型跑的時候又寫了一行")
        self.assertIn("別動我", d.extra)
        self.assertIn("重啟服務", d.model)
        self.assertFalse((self.out / f"{today}.md.tmp").exists())

    def test_model_edited_while_running_is_not_overwritten(self):
        import datetime as dt
        today = dt.date.today().isoformat()
        self.out.mkdir(parents=True)
        f = self.out / f"{today}.md"
        d0 = pd.DayNote(header=f"# {today} 剪貼簿日報")
        d0.set_model_generated("## 今天做了什麼\n- 舊的")
        f.write_text(d0.render(), encoding="utf-8")

        def user_edits_model():
            d = pd.DayNote.parse(f.read_text(encoding="utf-8"))
            d.model = "## 今天做了什麼\n- 我在 Obsidian 改的"
            f.write_text(d.render(), encoding="utf-8")
        FakeOllama.on_request = user_edits_model
        r = self.run_script("--date", today)
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1])["status"], "edited")
        self.assertIn("我在 Obsidian 改的", f.read_text(encoding="utf-8"))

    def test_legacy_file_is_upgraded(self):
        import datetime as dt
        today = dt.date.today().isoformat()
        self.out.mkdir(parents=True)
        f = self.out / f"{today}.md"
        f.write_text(f"# {today} 剪貼簿日報\n\n> 舊的\n\n## 今天做了什麼\n- 舊總結\n", encoding="utf-8")
        r = self.run_script("--date", today)
        self.assertEqual(r.returncode, 0, r.stderr)
        md = f.read_text(encoding="utf-8")
        self.assertIn("<!-- pastes:model hash=", md)
        self.assertNotIn("舊總結", md)

    def test_ollama_down_reports_error(self):
        import datetime as dt
        r = self.run_script("--date", dt.date.today().isoformat(), ollama="http://127.0.0.1:9")
        self.assertNotEqual(r.returncode, 0)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["status"], "error")
        self.assertIn("Ollama", status["message"])

    def test_no_summary_apps_are_left_out(self):
        import datetime as dt
        import sqlite3
        db = self.home / "pastes.sqlite"
        with sqlite3.connect(db) as conn:
            # 今天從 LINE 複製，之後同一段文字又從終端機複製（clips 記的是最後一次）：今天仍然不總結
            sel = conn.execute("SELECT id FROM clips WHERE text LIKE 'SELECT%'").fetchone()[0]
            conn.execute("UPDATE copy_events SET source_app = 'LINE' WHERE clip_id = ?", (sel,))
            conn.execute("UPDATE clips SET source_app = 'Terminal' WHERE id = ?", (sel,))
            # 反過來：今天從終端機複製，之後才從 LINE 複製：今天照常總結
            kube = conn.execute("SELECT id FROM clips WHERE text LIKE 'kubectl%'").fetchone()[0]
            conn.execute("UPDATE copy_events SET source_app = 'Terminal' WHERE clip_id = ?", (kube,))
            conn.execute("UPDATE clips SET source_app = 'LINE' WHERE id = ?", (kube,))
            conn.execute("INSERT INTO settings(key, value) VALUES('app', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                         (json.dumps({"no_summary_apps": ["line"]}),))
        r = self.run_script("--date", dt.date.today().isoformat())
        self.assertEqual(r.returncode, 0, r.stderr)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["clip_count"], 2)
        self.assertEqual(status["hidden"], 1)
        self.assertNotIn("SELECT", FakeOllama.prompts[0]["messages"][-1]["content"])
        self.assertIn("kubectl", FakeOllama.prompts[0]["messages"][-1]["content"])
        self.assertIn("(Terminal) 文字：kubectl", FakeOllama.prompts[0]["messages"][-1]["content"], "來源用當天的複製紀錄")
        self.assertIn("1 筆來自不總結的 App", Path(status["path"]).read_text(encoding="utf-8"))

    def test_auto_falls_back_to_clusters(self):
        import datetime as dt
        FakeOllama.sloppy = True
        r = self.run_script("--date", dt.date.today().isoformat())
        self.assertEqual(r.returncode, 0, r.stderr)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["strategy"], "cluster", r.stderr)
        self.assertEqual(len(FakeOllama.prompts), 2, "直接總結一次，分群後再一次")
        self.assertIn("[C1]", FakeOllama.prompts[1]["messages"][-1]["content"])
        md = Path(status["path"]).read_text(encoding="utf-8")
        self.assertNotIn("[C", md, "群編號要換回原始紀錄的編號")
        self.assertIn("[#1]", md)
        self.assertEqual((status["cited"], status["points"]), (2, 3))
        self.assertIn("先分群再總結", md)
        # direct 不會改用分群
        FakeOllama.prompts = []
        r = self.run_script("--date", dt.date.today().isoformat(), "--strategy", "direct")
        self.assertEqual(json.loads(r.stdout.strip().splitlines()[-1])["strategy"], "direct")
        self.assertEqual(len(FakeOllama.prompts), 1)

    # ---------- 其他模型服務（第三期 A） ----------
    KEY = "sk-test-SECRETKEY1234567890"

    def check_summary_ok(self, r):
        self.assertEqual(r.returncode, 0, r.stderr)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["status"], "ok")
        md = Path(status["path"]).read_text(encoding="utf-8")
        self.assertIn("[#1]", md)
        self.assertNotIn("<think>", md, "思考過程不能寫進日報")
        for out in (r.stdout, r.stderr, md):
            self.assertNotIn(self.KEY, out, "API key 不能出現在輸出與日報")
        return md

    def test_openai_compatible(self):
        import datetime as dt
        base = f"http://127.0.0.1:{self.server.server_port}/v1"
        r = self.run_script("--date", dt.date.today().isoformat(), "--provider", "openai", "--base-url", base,
                            "--model", "qwen3.8-flash-next", key=self.KEY)
        md = self.check_summary_ok(r)
        self.assertIn("OpenAI 相容 API", md)
        h = FakeOllama.headers_seen[0]
        self.assertEqual(h["path"], "/v1/chat/completions")
        self.assertEqual(h["authorization"], f"Bearer {self.KEY}")
        body = FakeOllama.prompts[0]
        self.assertEqual(body["model"], "qwen3.8-flash-next")
        self.assertLessEqual(body["max_tokens"], 4096)
        self.assertNotIn("sk-proj", json.dumps(body), "送出前要遮蔽")

    def test_anthropic(self):
        import datetime as dt
        base = f"http://127.0.0.1:{self.server.server_port}"
        r = self.run_script("--date", dt.date.today().isoformat(), "--provider", "anthropic", "--base-url", base,
                            "--model", "claude-haiku-5-5", key=self.KEY)
        md = self.check_summary_ok(r)
        self.assertIn("Claude", md)
        h = FakeOllama.headers_seen[0]
        self.assertEqual(h["path"], "/v1/messages")
        self.assertEqual(h["x-api-key"], self.KEY)
        self.assertEqual(h["anthropic-version"], "2023-06-01")
        body = FakeOllama.prompts[0]
        self.assertIn("編號", body["system"])
        self.assertNotIn("sk-proj", json.dumps(body))

    def test_cloud_needs_permission(self):
        import datetime as dt
        r = self.run_script("--date", dt.date.today().isoformat(), "--provider", "openai",
                            "--base-url", "https://api.example.com/v1", key=self.KEY)
        self.assertNotEqual(r.returncode, 0)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["status"], "error")
        self.assertIn("雲端", status["message"])
        self.assertNotIn(self.KEY, r.stdout + r.stderr)

    def test_bad_key_error_hides_key(self):
        import datetime as dt
        FakeOllama.reject = True
        base = f"http://127.0.0.1:{self.server.server_port}/v1"
        r = self.run_script("--date", dt.date.today().isoformat(), "--provider", "openai", "--base-url", base, key=self.KEY)
        self.assertNotEqual(r.returncode, 0)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertIn("401", status["message"])
        self.assertIn("API key", status["message"])
        self.assertNotIn(self.KEY, r.stdout + r.stderr, "伺服器把 key 寫進錯誤訊息時也要蓋掉")

    def test_test_connection(self):
        base = f"http://127.0.0.1:{self.server.server_port}/v1"
        r = self.run_script("--provider", "openai", "--base-url", base, "--test-connection")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("可以用", json.loads(r.stdout.strip().splitlines()[-1])["message"])
        self.assertEqual(len(FakeOllama.prompts), 1, "測試連線只送一次，不讀資料庫")

    def test_wrong_db(self):
        r = self.run_script("--date", "2026-12-23", "--db", str(self.tmp / "nope.sqlite"))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("找不到", r.stderr)


if __name__ == "__main__":
    unittest.main()
