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
            calls.append((self.path, req, {k.lower(): v for k, v in self.headers.items()}))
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
            elif self.path.endswith("/responses"):
                payload = {
                    "id": "resp_123",
                    "object": "response",
                    "created_at": 1600000000,
                    "status": "completed",
                    "model": "gpt-5.4-mini",
                    "output": [
                        {
                            "type": "message",
                            "id": "msg_123",
                            "role": "assistant",
                            "status": "completed",
                            "content": [{"type": "output_text", "text": text, "annotations": []}],
                        }
                    ],
                    "usage": {
                        "input_tokens": 19,
                        "output_tokens": 5,
                        "total_tokens": 24,
                        "input_tokens_details": {"cached_tokens": 0},
                        "output_tokens_details": {"reasoning_tokens": 1},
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
            elif "messages" in self.path or ":rawPredict" in self.path:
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
    _path, request, _headers = calls[0]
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


@pytest.mark.parametrize(
    "provider,model,route,parameters",
    [
        ("openai", "gpt-5.4-mini", "/chat/completions", {"reasoning_effort": "low"}),
        (
            "openai-official",
            "gpt-5.4-mini",
            "/responses",
            {"reasoning_effort": "medium", "use_responses_api": True},
        ),
        (
            "openai-compatible",
            "local-vision",
            "/chat/completions",
            {"reasoning_effort": "low", "extra_body": {"min_p": 0.2}},
        ),
        ("gemini", "gemini-2.5-flash", ":generateContent", {"thinking_budget": 128}),
        (
            "anthropic",
            "claude-sonnet-4-6",
            "/v1/messages",
            {"reasoning_effort": "low", "thinking": {"type": "adaptive"}},
        ),
        (
            "vertex-gemini",
            "gemini-3-flash-preview",
            ":generateContent",
            {"project": "test-project", "location": "global", "reasoning_effort": "minimal"},
        ),
        (
            "vertex-anthropic",
            "claude-sonnet-4-6",
            ":rawPredict",
            {
                "project": "test-project",
                "location": "us-east5",
                "reasoning_effort": "medium",
                "thinking": {"type": "adaptive"},
            },
        ),
    ],
)
def test_override_transports(server, provider, model, route, parameters, monkeypatch):
    package = (
        "langchain_google_genai"
        if "gemini" in provider
        else "langchain_anthropic"
        if "anthropic" in provider
        else "langchain_openai"
    )
    pytest.importorskip(package)
    url, calls = server
    for key in ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GOOGLE_API_KEY", "GEMINI_API_KEY"):
        monkeypatch.setenv(key, "unrelated-secret")
    token = "per-request-test"
    loader = doctwill.UnifiedDocumentLoader(
        ocr_provider=provider,
        model=model,
        base_url=url + "/proxy",
        api_key=token,
        max_tokens=2048,
        max_retries=0,
        timeout=4,
        **parameters,
    )
    image = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    )
    doc = doctwill.load_bytes("scan.png", image, ocr=loader.ocr)
    assert len(calls) == 1, doc.warnings
    path, req, headers = calls[0]
    assert path.startswith("/proxy/") and path.endswith(route)
    assert "unrelated-secret" not in str(headers)
    assert token not in str(req) and token not in path
    assert "tools" not in req
    if provider == "gemini":
        assert headers["x-goog-api-key"] == token
    elif provider == "anthropic":
        assert headers.get("x-api-key") == token or headers.get("authorization") == "Bearer " + token
    else:
        assert headers["authorization"] == "Bearer " + token
    if provider.startswith("vertex"):
        assert f"/projects/test-project/locations/{parameters['location']}/publishers/" in path
    if "anthropic" in provider:
        assert req["output_config"]["effort"] == parameters["reasoning_effort"]
        assert req["thinking"]["type"] == "adaptive" and req["max_tokens"] == 2048
        if provider.startswith("vertex"):
            assert req["anthropic_version"] and model in path and "model" not in req
        sent = req["messages"][0]["content"][0]["source"]["data"]
    elif "gemini" in provider:
        sent = req["contents"][0]["parts"][0]["inlineData"]["data"]
        config = req["generationConfig"]
        assert config["maxOutputTokens"] == 2048
        if provider.startswith("vertex"):
            assert (
                config["thinkingConfig"]
                .get("thinkingLevel", config["thinkingConfig"].get("thinking_level", ""))
                .lower()
                == "minimal"
            )
        else:
            assert (
                config["thinkingConfig"].get(
                    "thinkingBudget", config["thinkingConfig"].get("thinking_budget")
                )
                == 128
            )
    elif route == "/responses":
        sent = req["input"][0]["content"][0]["image_url"].split(",", 1)[1]
        assert req["reasoning"]["effort"] == "medium"
        assert req["max_output_tokens"] == 2048
    else:
        sent = req["messages"][0]["content"][0]["image_url"]["url"].split(",", 1)[1]
        assert req["reasoning_effort"] == "low"
        if provider == "openai-compatible":
            assert req["min_p"] == 0.2
    # Loading a file normalizes the PNG in Rust. Compression can change.
    from io import BytesIO

    from PIL import Image

    with Image.open(BytesIO(image)) as original, Image.open(BytesIO(base64.urlsafe_b64decode(sent))) as wire:
        assert (
            original.size == wire.size
            and original.convert("RGBA").tobytes() == wire.convert("RGBA").tobytes()
        )
    assert doc.content == "INVOICE 78421" and doc.metadata["token_usage"]["total_tokens"] == 24, doc.warnings


@pytest.mark.parametrize(
    "provider,model,settings",
    [
        ("openai-compatible", "local", {}),
        ("openai", "gpt-4.1-mini", {"reasoning_effort": "high"}),
        ("anthropic", "claude-3-5-sonnet", {"reasoning_effort": "high"}),
        ("anthropic", "claude-sonnet-4-6", {"thinking_budget": 600}),
        ("vertex-anthropic", "claude-sonnet-4-6", {"thinking_budget": 1024, "max_tokens": 1024}),
        ("gemini", "gemini-2.5-pro", {"thinking_budget": 0}),
        ("gemini", "gemini-3-pro-preview", {"reasoning_effort": "medium"}),
        ("vertex-gemini", "gemini-4-hydrogen", {"thinking_level": "minimal"}),
        ("vertex_ai", "gemini-3-flash-preview", {"thinking_budget": 512}),
        (
            "vertex_ai",
            "gemini-3.1-pro-preview",
            {"thinking_config": {"thinking_level": "low"}, "thinking_budget": 1},
        ),
    ],
)
def test_settings_fail_at_configuration(provider, model, settings):
    with pytest.raises(ValueError):
        doctwill.OCRAgent.from_provider(provider, model, **settings)


@pytest.mark.parametrize(
    "provider", ["openai", "openai-compatible", "gemini", "anthropic", "vertex-anthropic", "vertex-gemini"]
)
def test_custom_endpoints_require_explicit_credentials(provider):
    with pytest.raises(ValueError, match="api_key"):
        doctwill.OCRAgent.from_provider(provider, "my-model", base_url="https://example.invalid")


def test_aliases_and_configuration_are_per_instance():
    opts = {"api_key": "one", "base_url": "https://example.invalid/v1", "cache_namespace": "tenant"}
    config = doctwill.OCRConfig(reasoning_effort="low", max_tokens=2048)
    a = doctwill.OCRAgent.from_provider(
        doctwill.OCRProvider.OPENAI_COMPATIBLE, "private", config=config, **opts
    )
    b = doctwill.OCRAgent.from_provider(
        "openai-compatible", "private", config=config, reasoning_effort="high", **opts
    )
    assert a.model_kwargs["reasoning_effort"] == "low" and b.model_kwargs["reasoning_effort"] == "high"
    assert a.cache_key != b.cache_key and a.max_tokens == 2048
    assert doctwill.UnifiedDocumentLoader(ocr_provider="vertex_ai").ocr.provider == "vertex_gemini"


def test_reasoning_presets_and_explicit_budget():
    from doctwill.ocr.transports import normalize

    assert normalize("gemini", "gemini-2.5-flash", {"reasoning_effort": "low"}) == {"thinking_budget": 1024}
    assert normalize("vertex_gemini", "gemini-3-flash-preview", {"reasoning_effort": "medium"}) == {
        "thinking_level": "medium"
    }
    assert normalize("vertex_anthropic", "claude-sonnet-4-6", {"thinking_budget": 1536, "max_tokens": 3072})[
        "thinking"
    ] == {"type": "enabled", "budget_tokens": 1536}
    with pytest.raises(ValueError, match="temperature"):
        normalize("openai", "gpt-5.4-mini", {"reasoning_effort": "high", "temperature": 0.1})
    with pytest.raises(ValueError, match="top_k"):
        normalize("openai", "gpt-5.4-mini", {"top_k": 40})
    opts = {
        "base_url": "https://example.invalid/v1",
        "api_key": "dummy",
        "top_k": 20,
        "extra_body": {"seed": 42},
    }
    assert normalize("openai", "private-ocr", opts) == opts
