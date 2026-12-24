"""驗收用的假模型服務：OpenAI 相容（/v1/chat/completions）與 Claude（/v1/messages）。

    python3 fake_llm.py <記錄檔.jsonl> <port 檔>

每個請求的路徑、標頭、內容寫成一行 JSON 到記錄檔；回一份帶來源編號的日報。只聽 127.0.0.1。
"""
import http.server
import json
import re
import sys

LOG, PORT_FILE = sys.argv[1], sys.argv[2]


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):  # noqa: N802
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])) or b"{}")
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps({"path": self.path, "headers": {k.lower(): v for k, v in self.headers.items()}, "body": body},
                               ensure_ascii=False) + "\n")
        last = body.get("messages", [{}])[-1].get("content", "")
        if isinstance(last, list):
            last = "".join(b.get("text", "") for b in last if isinstance(b, dict))
        ids = re.findall(r"\[#(\d+)\]", last)[:2]
        text = ("<think>假的思考</think>## 今天做了什麼\n- 假模型寫的重點 " + "".join(f"[#{i}]" for i in ids) +
                "\n## 重要片段\n- 無\n## 待辦或未完成\n無") if ids else "可以"
        if self.path.endswith("/v1/messages"):
            out = {"content": [{"type": "text", "text": text}]}
        else:
            out = {"choices": [{"message": {"role": "assistant", "content": text}}]}
        data = json.dumps(out).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *a):
        pass


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
with open(PORT_FILE, "w") as f:
    f.write(str(srv.server_port))
srv.serve_forever()
