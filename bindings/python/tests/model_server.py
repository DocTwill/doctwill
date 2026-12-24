"""A server on this machine that answers like OpenAI (Chat Completions), Anthropic (Messages) and Gemini
(generateContent), for the tests of OCR by a model. Nothing here leaves the machine."""

import base64
import hashlib
import json
import threading
import time
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

KEY = "test-key-6f1d"
# What each maker answers to a key that it does not know.
WRONG_KEY = {
    "openai": (
        401,
        {
            "error": {
                "message": "Incorrect API key provided: {key}. You can find your API key at https://platform.openai.com/account/api-keys.",
                "type": "invalid_request_error",
                "param": None,
                "code": "invalid_api_key",
            }
        },
    ),
    "anthropic": (
        401,
        {"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}},
    ),
    "gemini": (
        400,
        {
            "error": {
                "code": 400,
                "message": "API key not valid. Please pass a valid API key.",
                "status": "INVALID_ARGUMENT",
                "details": [
                    {"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": "API_KEY_INVALID"}
                ],
            }
        },
    ),
}


def words(picture: bytes) -> str:
    """The words of a picture: a number of its own, so that an answer at a wrong place is seen."""
    return "Words " + hashlib.sha256(picture).hexdigest()[:8]


def form(text: str, **more) -> dict:
    """A filled form, as the prompt asks for it."""
    empty = {"kind": "page", "legibility": "clear", "unsure": [], "values": [], "links": [], "boxes": []}
    return {**empty, "text": text, "status": "ok", **more}


@dataclass
class Reply:
    """An answer: a text or a filled form. `stop` is ok, cut, refused or blocked (Gemini: no candidate at all)."""

    text: object = ""
    stop: str = "ok"
    status: int = 200
    headers: dict = field(default_factory=dict)
    body: object = None
    wait: float = 0.0


@dataclass
class Call:
    family: str
    path: str
    headers: dict
    body: dict
    pictures: list
    began: float


class Models:
    """`answer(call, turn)` makes the reply to a request, `turn` counting the requests from one."""

    def __init__(self, answer=None):
        self.answer = answer or (lambda call, turn: Reply(form(words(call.pictures[0]))))
        self.calls: list[Call] = []
        self.now = self.most = 0
        self._lock = threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def do_POST(self):
                outer._answered(self)

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()

    def environment(self) -> dict:
        """What leads each family here, by the names that the makers' own programs know."""
        return {
            "OPENAI_API_KEY": KEY,
            "OPENAI_BASE_URL": self.url + "/v1",
            "ANTHROPIC_API_KEY": KEY,
            "ANTHROPIC_BASE_URL": self.url,
            "GEMINI_API_KEY": KEY,
            "GOOGLE_GEMINI_BASE_URL": self.url,
        }

    def _answered(self, request):
        body = json.loads(request.rfile.read(int(request.headers["Content-Length"])))
        family = (
            "gemini"
            if ":generateContent" in request.path
            else "anthropic"
            if request.path.endswith("/messages")
            else "openai"
        )
        headers = {k.lower(): v for k, v in request.headers.items()}
        call = Call(family, request.path, headers, body, _pictures(family, body), time.monotonic())
        with self._lock:
            self.calls.append(call)
            turn = len(self.calls)
            self.now += 1
            self.most = max(self.most, self.now)
        try:
            shown = headers.get("x-goog-api-key") or headers.get("x-api-key") or ""
            shown = shown or headers.get("authorization", "").removeprefix("Bearer ")
            if shown != KEY:
                status, error = WRONG_KEY[family]
                reply = Reply(status=status, body=json.loads(json.dumps(error).replace("{key}", shown)))
            else:
                reply = self.answer(call, turn)
            if reply.wait:
                time.sleep(reply.wait)
            data = reply.body if reply.body is not None else _body(family, reply)
            data = data if isinstance(data, bytes) else json.dumps(data).encode()
        finally:
            with self._lock:
                self.now -= 1
        try:
            request.send_response(reply.status)
            for name, value in reply.headers.items():
                request.send_header(name, value)
            request.send_header("Content-Type", "application/json")
            request.send_header("Content-Length", str(len(data)))
            request.end_headers()
            request.wfile.write(data)
        except OSError:
            pass  # the caller has gone


def _pictures(family, body):
    if family == "gemini":
        parts = [p.get("inlineData") or p.get("inline_data") for c in body["contents"] for p in c["parts"]]
        coded = [p["data"] for p in parts if p]
    elif family == "anthropic":
        blocks = body["messages"][0]["content"]
        coded = [b["source"]["data"] for b in blocks if b["type"] == "image"]
    else:
        blocks = body.get("messages", [{"content": []}])[0]["content"]
        coded = [b["image_url"]["url"].split(",", 1)[1] for b in blocks if b["type"] == "image_url"]
    return [base64.urlsafe_b64decode(c.replace("+", "-").replace("/", "_")) for c in coded]


def _body(family, reply):
    if reply.status != 200:
        return {"error": {"message": "The server is not well.", "type": "server_error", "code": None}}
    text = reply.text if isinstance(reply.text, str) else json.dumps(reply.text)
    if family == "openai":
        refused = reply.stop in ("refused", "blocked")
        message = {"role": "assistant", "content": None if refused else text, "refusal": None}
        if refused:
            message["refusal"] = "I can't help with that."
        return {
            "id": "chatcmpl-1",
            "object": "chat.completion",
            "created": 1766500000,
            "model": "a-model",
            "choices": [
                {"index": 0, "message": message, "finish_reason": "length" if reply.stop == "cut" else "stop"}
            ],
            "usage": {"prompt_tokens": 19, "completion_tokens": 5, "total_tokens": 24},
        }
    if family == "anthropic":
        refused = reply.stop in ("refused", "blocked")
        thought = {"type": "thinking", "thinking": "", "signature": "c2ln"}
        return {
            "id": "msg_1",
            "type": "message",
            "role": "assistant",
            "model": "a-model",
            "content": [] if refused else [thought, {"type": "text", "text": text}],
            "stop_reason": {"ok": "end_turn", "cut": "max_tokens"}.get(reply.stop, "refusal"),
            "usage": {"input_tokens": 19, "output_tokens": 5},
        }
    usage = {
        "promptTokenCount": 19,
        "candidatesTokenCount": 3,
        "thoughtsTokenCount": 2,
        "totalTokenCount": 24,
    }
    if reply.stop == "blocked":
        return {"promptFeedback": {"blockReason": "PROHIBITED_CONTENT"}, "usageMetadata": usage}
    parts = [{"text": "Let me look.", "thought": True}, {"text": text}]
    return {
        "candidates": [
            {
                "content": {"role": "model", "parts": [] if reply.stop == "refused" else parts},
                "finishReason": {"ok": "STOP", "cut": "MAX_TOKENS"}.get(reply.stop, "SAFETY"),
                "index": 0,
            }
        ],
        "usageMetadata": usage,
        "modelVersion": "a-model",
    }
