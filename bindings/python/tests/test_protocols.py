"""Run real provider serializers, transports and parsers against loopback only."""

import base64
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import doctwill
import pytest


@pytest.fixture
def server(monkeypatch):
    for name in ("LANGCHAIN_TRACING_V2", "LANGSMITH_TRACING", "LANGCHAIN_TRACING"):
        monkeypatch.setenv(name, "false")
    calls = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            calls.append((self.path, req))
            text = json.dumps({"text": "INVOICE 78421", "status": "ok"})
            if "generateContent" in self.path:
                payload = {
                    "candidates": [
                        {"content": {"role": "model", "parts": [{"text": text}]}, "finishReason": "STOP"}
                    ],
                    "usageMetadata": {
                        "promptTokenCount": 19,
                        "candidatesTokenCount": 5,
                        "totalTokenCount": 24,
                    },
                }
            elif "chat/completions" in self.path:
                payload = {
                    "id": "test",
                    "model": "test",
                    "object": "chat.completion",
                    "created": 123,
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": text},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {"prompt_tokens": 19, "completion_tokens": 5, "total_tokens": 24},
                }
            elif "messages" in self.path:
                payload = {
                    "id": "msg_test",
                    "role": "assistant",
                    "model": "local-anthropic-vision",
                    "type": "message",
                    "content": [{"type": "text", "text": text}],
                    "stop_reason": "end_turn",
                    "usage": {"input_tokens": 19, "output_tokens": 5},
                }
            else:
                payload = {
                    "model": "jev-1.13.0",
                    "usage": {"input_tokens": 6, "output_tokens": 0},
                    "answers": {
                        k: {"type": "noul", "noul": 0.99 if k == "legibility" else 0.01}
                        for k in req["questions"]
                    },
                }
            body = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    endpoint = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    t = threading.Thread(target=endpoint.serve_forever, daemon=True)
    t.start()
    try:
        yield f"http://127.0.0.1:{endpoint.server_port}", calls
    finally:
        endpoint.shutdown()
        endpoint.server_close()
        t.join()


@pytest.mark.parametrize(
    "provider,package,model",
    [
        ("anthropic", "langchain_anthropic", "local-anthropic-vision"),
        ("openai", "langchain_openai", "gpt-4o"),
        ("gemini", "langchain_google_genai", "gemini-2.5-flash"),
    ],
)
def test_image_protocol(server, provider, package, model):
    pytest.importorskip(package)
    url, calls = server
    agent = doctwill.OCRAgent.from_provider(
        provider, model, base_url=url, api_key="local-test", max_retries=0, timeout=3
    )
    data = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    )
    answer = agent.recognize(data)
    assert answer == {"text": "INVOICE 78421", "input_tokens": 19, "output_tokens": 5, "refused": False}
    assert len(calls) == 1
    _path, request = calls[0]
    if provider == "gemini":
        inline = request["contents"][0]["parts"][0]
        encoded = inline.get("inlineData", inline.get("inline_data"))["data"]
    else:
        block = request["messages"][0]["content"][0]
        encoded = (
            block["image_url"]["url"].split(",", 1)[1] if provider == "openai" else block["source"]["data"]
        )
    assert base64.urlsafe_b64decode(encoded) == data
    doc = doctwill.load_bytes("image.png", data, ocr=agent)
    assert doc.content == "INVOICE 78421" and doc.metadata["token_usage"]["total_tokens"] == 24
    assert len(calls) == 2


def test_judge_protocol(server):
    sdk = pytest.importorskip("typesafe_sdk")
    url, calls = server
    import inspect

    options = (
        {"compression": False} if "compression" in inspect.signature(sdk.TypeSafeClient).parameters else {}
    )
    client = sdk.TypeSafeClient(api_key="local-test", base_url=url, timeout=3, **options)
    judge = doctwill.TypeSafeJudge(cache_dir=False, client=client)
    try:
        for hook in ("legibility", "boilerplate", "non_content"):
            assert judge.score(hook, "Clear text") == pytest.approx(0.99 if hook == "legibility" else 0.01)
            assert judge.score(hook, "Clear text") is not None
        assert len(calls) == 3
        assert judge.usage()["input_tokens"] == 18
        assert judge.usage()["cached"] == 3
    finally:
        judge.close()
