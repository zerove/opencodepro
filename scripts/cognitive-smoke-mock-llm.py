#!/usr/bin/env python3
"""认知循环成功路径 smoke 用的最小 OpenAI 兼容 mock LLM。

按 prompt 内容返回各阶段可解析的固定响应，使 `POST /api/execute/goal`
能够走完 predict → execute → reflect → evolve 并返回成功（无 HTTP 错误）。

用途：作为真实 bridge 进程的运行时成功路径对照证据（`errors_total` 应保持 0）。
不用于评估模型质量，也不替代真实 LLM workload。

用法：
    scripts/cognitive-smoke-mock-llm.py --port 11510 --log /tmp/opencode/mock_requests.jsonl
    SISYPHUS_LLM_API_KEY=mock \
    SISYPHUS_LLM_ENDPOINT=http://127.0.0.1:11510/v1/chat/completions \
    SISYPHUS_LLM_MODEL=mock-tailored \
    SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true \
      ./target/debug/sisyphus-bridge

也支持 OpenAI 兼容 `/embeddings`（返回确定性 128 维向量）。
"""

import argparse
import json
import re
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DELAY_MS = 0
LOG_PATH = None


def pick_content(payload: dict) -> str:
    messages = payload.get("messages") or []
    text = "\n".join(str(m.get("content", "")) for m in messages)
    if "Return ONLY 'Standard' or 'UltraWork'" in text:
        return "Standard"
    match = re.search(
        r"Current SOP Config \(JSON\):\n(\{.*?\})\n\nPlease propose", text, re.S
    )
    if match:
        return match.group(1)
    if "Please review this proposal" in text:
        return json.dumps({"approved": True, "feedback": "ok"})
    if "Predict the output of this node" in text:
        return json.dumps(
            {"output": "ok", "flaw": "none", "severity": "Info", "confidence": 1.0}
        )
    if "Analyze the following execution trace" in text:
        return json.dumps({"deviation": 0.0, "suggestions": [], "analysis": "ok"})
    if "critical_findings" in text and "should_proceed" in text:
        return json.dumps(
            {
                "critical_findings": [],
                "risk_score": 0.0,
                "suggested_refinement": "none",
                "should_proceed": True,
            }
        )
    if (
        "generate a list of EvolutionOps" in text
        or "Return a JSON array of ops" in text
    ):
        return "[]"
    if "GAP_FOUND" in text:
        return "NO_GAP"
    return "Standard"


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    # 关闭 Nagle：合并头与 body 单次写出，减少本地 smoke 的测量伪影。
    disable_nagle_algorithm = True

    def log_message(self, fmt, *args):  # noqa: N802 - 静默访问日志
        pass

    def _send_json(self, body: bytes) -> None:
        head = (
            b"HTTP/1.1 200 OK\r\n"
            b"Content-Type: application/json\r\n"
            + f"Content-Length: {len(body)}\r\n".encode()
            + b"Connection: close\r\n\r\n"
        )
        self.wfile.write(head + body)
        self.wfile.flush()

    def _record(self, record: dict) -> None:
        if not LOG_PATH:
            return
        with open(LOG_PATH, "a", encoding="utf-8") as f:
            f.write(json.dumps(record, ensure_ascii=False) + "\n")

    def do_POST(self):  # noqa: N802
        started = time.time()
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length) if length else b""
        try:
            payload = json.loads(raw or b"{}")
        except json.JSONDecodeError:
            payload = {}

        if self.path.rstrip("/").endswith("embeddings"):
            text = payload.get("input", "")
            if isinstance(text, list):
                text = "\n".join(str(x) for x in text)
            text = str(text)
            vec = [((len(text) + i) % 17) / 17.0 for i in range(128)]
            body = json.dumps(
                {
                    "object": "list",
                    "data": [
                        {"object": "embedding", "index": 0, "embedding": vec}
                    ],
                    "model": payload.get("model", "mock-embed"),
                    "usage": {"prompt_tokens": 1, "total_tokens": 1},
                }
            ).encode("utf-8")
            self._record(
                {
                    "kind": "embed",
                    "path": self.path,
                    "input": text,
                    "ts": started,
                    "elapsed_ms": int((time.time() - started) * 1000),
                }
            )
            self._send_json(body)
            return

        messages = payload.get("messages") or []
        prompt = "\n".join(str(m.get("content", "")) for m in messages)
        content = pick_content(payload)
        if DELAY_MS > 0:
            time.sleep(DELAY_MS / 1000.0)
        body = json.dumps(
            {
                "id": "mock-chatcmpl",
                "object": "chat.completion",
                "model": payload.get("model", "mock"),
                "choices": [
                    {
                        "index": 0,
                        "message": {"role": "assistant", "content": content},
                        "finish_reason": "stop",
                    }
                ],
                "usage": {
                    "prompt_tokens": 10,
                    "completion_tokens": 10,
                    "total_tokens": 20,
                },
            }
        ).encode("utf-8")
        self._record(
            {
                "kind": "chat",
                "path": self.path,
                "prompt": prompt,
                "ts": started,
                "elapsed_ms": int((time.time() - started) * 1000),
            }
        )
        self._send_json(body)

    def do_GET(self):  # noqa: N802
        self._send_json(b'{"status":"ok"}')


class Server(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=11510)
    parser.add_argument("--delay-ms", type=int, default=0)
    parser.add_argument("--log", default=None, help="append JSONL request records")
    args = parser.parse_args()
    DELAY_MS = args.delay_ms
    LOG_PATH = args.log
    Server(("127.0.0.1", args.port), Handler).serve_forever()
