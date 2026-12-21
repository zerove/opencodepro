#!/usr/bin/env python3
"""认知循环成功路径 smoke 用的最小 OpenAI 兼容 mock LLM。

按 prompt 内容返回各阶段可解析的固定响应，使 `POST /api/execute/goal`
能够走完 predict → execute → reflect → evolve 并返回成功（无 HTTP 错误）。

用途：作为真实 bridge 进程的运行时成功路径对照证据（`errors_total` 应保持 0）。
不用于评估模型质量，也不替代真实 LLM workload。

用法：
    scripts/cognitive-smoke-mock-llm.py --port 11510
    SISYPHUS_LLM_API_KEY=mock \
    SISYPHUS_LLM_ENDPOINT=http://127.0.0.1:11510/v1/chat/completions \
    SISYPHUS_LLM_MODEL=mock-tailored \
    SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true \
      ./target/debug/sisyphus-bridge
"""

import argparse
import json
import re
import time
from http.server import BaseHTTPRequestHandler, HTTPServer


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

    def log_message(self, fmt, *args):  # noqa: N802 - 静默访问日志
        pass

    def _send_json(self, body: bytes) -> None:
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):  # noqa: N802
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length) if length else b""
        try:
            payload = json.loads(raw or b"{}")
        except json.JSONDecodeError:
            payload = {}
        content = pick_content(payload)
        body = json.dumps(
            {
                "id": "mock-cognitive-smoke-1",
                "object": "chat.completion",
                "created": int(time.time()),
                "model": "mock-tailored",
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
        self._send_json(body)

    def do_GET(self):  # noqa: N802
        self._send_json(b'{"status":"ok"}')


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=11510)
    args = parser.parse_args()
    HTTPServer(("127.0.0.1", args.port), Handler).serve_forever()
