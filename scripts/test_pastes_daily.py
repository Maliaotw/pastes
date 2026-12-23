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

    def do_POST(self):  # noqa: N802
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        FakeOllama.prompts.append(body)
        user = body["messages"][-1]["content"]
        ids = [tok.split("]")[0] for tok in user.split("[#")[1:]]
        cites = "".join(f"[#{i}]" for i in ids[:2])
        answer = f"## 今天做了什麼\n- 重啟服務並查訂單 {cites}\n## 重要片段\n- 無\n## 待辦或未完成\n無"
        data = json.dumps({"message": {"role": "assistant", "content": answer}}).encode()
        self.send_response(200)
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

    def test_app_name(self):
        self.assertEqual(pd.app_name("com.googlecode.iterm2"), "iterm2")
        self.assertEqual(pd.app_name("VS Code"), "VS Code")
        self.assertEqual(pd.app_name("iTerm2"), "iTerm2")
        self.assertEqual(pd.app_name(""), "未知")


@unittest.skipUnless(find_cli(), "找不到 pastes-cli，請先 cargo build --release -p pastes-core --bin pastes-cli")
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

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_script(self, *extra, ollama: str | None = None):
        env = dict(os.environ, OLLAMA_HOST=ollama or f"http://127.0.0.1:{self.server.server_port}", HOME=str(self.tmp))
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

    def test_ollama_down_reports_error(self):
        import datetime as dt
        r = self.run_script("--date", dt.date.today().isoformat(), ollama="http://127.0.0.1:9")
        self.assertNotEqual(r.returncode, 0)
        status = json.loads(r.stdout.strip().splitlines()[-1])
        self.assertEqual(status["status"], "error")
        self.assertIn("Ollama", status["message"])

    def test_wrong_db(self):
        r = self.run_script("--date", "2026-12-23", "--db", str(self.tmp / "nope.sqlite"))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("找不到", r.stderr)


if __name__ == "__main__":
    unittest.main()
