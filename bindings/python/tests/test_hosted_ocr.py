"""The agent for hosted models from outside: its requests go over real connections to servers on this machine."""

import base64
import datetime
import json
import multiprocessing
import os
import pickle
import signal
import socket
import ssl
import subprocess
import sys
import threading
import time
import warnings
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import doctwill
import pytest
from doctwill.ocr import OCRAgent, OCRConfig, OCRSettingError, errors
from ocr_certificates import make_certificates
from test_ocr_reading import page, scanned
from test_ocr_together import One, name

KEY = "sk-test-0123456789abcdef"
PNG = b"\x89PNG\r\n\x1a\n a picture"


def words(picture):
    """What the model of these tests reads in a picture: a number of its own."""
    return f"# Picture {name(picture)}\n\n| Hall | Flow |\n|---|---|\n| North | {name(picture)} |"


def form(text, **more):
    lists = {"unsure": [], "values": [], "links": [], "boxes": []}
    return json.dumps({"kind": "page", "legibility": "clear", "text": text, **lists, "status": "ok", **more})


def replied(family, text):
    if family == "gemini":
        part = {"content": {"role": "model", "parts": [{"text": text}]}, "finishReason": "STOP"}
        return {"candidates": [part], "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3}}
    if family == "claude":
        usage = {"input_tokens": 7, "output_tokens": 3}
        return {"content": [{"type": "text", "text": text}], "stop_reason": "end_turn", "usage": usage}
    choice = {"message": {"role": "assistant", "content": text}, "finish_reason": "stop"}
    return {"choices": [choice], "usage": {"prompt_tokens": 7, "completion_tokens": 3}}


def picture_of(path, body):
    """The family of a request and the first picture in it."""
    if ":generateContent" in path:
        return "gemini", base64.b64decode(body["contents"][0]["parts"][0]["inlineData"]["data"])
    block = body["messages"][0]["content"][0]
    if "source" in block:
        return "claude", base64.b64decode(block["source"]["data"])
    return "openai", base64.b64decode(block["image_url"]["url"].split(",", 1)[1])


class Model:
    """A server that reads pictures. `answer(picture, number)` gives a text, or a status, headers and a body."""

    def __init__(
        self, answer=lambda picture, number: form(words(picture)), certificate=None, certificates=None
    ):
        self.seen, self.now, self.most, lock, outer = [], 0, 0, threading.Lock(), self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                family, picture = picture_of(self.path, body)
                with lock:
                    outer.seen.append((self.path, {k.lower(): v for k, v in self.headers.items()}, body))
                    number = len(outer.seen)
                    outer.now += 1
                    outer.most = max(outer.most, outer.now)
                try:
                    said = answer(picture, number)
                finally:
                    with lock:
                        outer.now -= 1
                status, headers, body = said if isinstance(said, tuple) else (200, {}, replied(family, said))
                data = body if isinstance(body, bytes) else json.dumps(body).encode()
                try:
                    self.send_response(status)
                    for field, value in headers.items():
                        self.send_header(field, value)
                    self.send_header("Content-Length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data)
                except OSError:
                    pass  # the caller has gone

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_port
        if certificate:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(certificates / f"{certificate}.pem", certificates / f"{certificate}.key")
            self.server.socket = context.wrap_socket(self.server.socket, server_side=True)
        self.url = f"http{'s' if certificate else ''}://127.0.0.1:{self.port}"
        threading.Thread(target=self.server.serve_forever, args=(0.01,), daemon=True).start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()

    def agent(self, provider="openai-compatible", **settings):
        base = self.url + ("/v1" if provider.startswith("openai") or provider == "vertex-anthropic" else "")
        model = settings.pop("model", "a-model")
        config = settings.pop("config", None)
        if provider.startswith("vertex"):
            settings = {"project": "p", "location": "us", **settings}
        settings = {"api_key": KEY, "base_url": base, "timeout": 20, **settings}
        return OCRAgent.from_provider(provider, model, config=config, **settings)


@pytest.fixture(autouse=True)
def alone(monkeypatch):
    """No key and no proxy of the machine that runs the tests."""
    for variable in list(os.environ):
        if variable.lower().endswith("_proxy") or variable.startswith(
            ("OPENAI", "ANTHROPIC", "GEMINI", "GOOGLE")
        ):
            monkeypatch.delenv(variable)


@pytest.fixture(scope="module")
def pages():
    return scanned([page(f"PAGE {n}") for n in range(1, 13)])


SIX = ["openai", "openai-compatible", "anthropic", "gemini", "vertex-gemini", "vertex-anthropic"]


@pytest.mark.parametrize("provider", SIX)
def test_all_six_read_a_file_like_a_recognizer_that_is_asked_at_each_place(provider, pages):
    class Words(One):
        picture_profile = provider

    alone = Words(
        lambda picture: {
            "text": words(picture),
            "input_tokens": 7,
            "output_tokens": 3,
            "kind": "page",
            "legibility": "clear",
        }
    )
    first = doctwill.load_bytes("file.pdf", pages, ocr=alone).to_dict()
    for at_once in (1, 16):

        def late(picture, number):
            # The later a picture comes, the sooner its answer is there.
            time.sleep(max(0.0, 0.1 - 0.008 * number))
            return form(words(picture))

        with Model(late) as model:
            agent = model.agent(provider, config=OCRConfig(max_concurrency=at_once))
            second = doctwill.load_bytes("file.pdf", pages, ocr=agent).to_dict()
            assert len(model.seen) == 12 and (model.most > 1) == (at_once > 1)
        for reading in second["readings"]:
            assert (reading.pop("provider"), reading.pop("model")) == (provider, "a-model")
        for reading in first["readings"]:
            reading.pop("provider", None), reading.pop("model", None)
        for doc in (first, second):
            doc["metadata"]["ocr"].pop("provider", None), doc["metadata"]["ocr"].pop("model", None)
        assert first == second


def test_python_goes_on_while_the_model_thinks(pages):
    def slow(picture, number):
        time.sleep(0.3)
        return form("words")

    counted, over = [0], threading.Event()

    def count():
        while not over.is_set():
            counted[0] += 1
            time.sleep(0.001)

    beside = threading.Thread(target=count)
    with Model(slow) as model:
        agent = model.agent()
        beside.start()
        try:
            doctwill.load_bytes("file.pdf", pages, ocr=agent)
        finally:
            over.set()
            beside.join()
    # At least a third of the ticks of 0.3 seconds: the lock of the interpreter was free.
    assert counted[0] > 100


def test_nothing_is_imported_that_is_not_needed():
    """The agent needs no package beside doctwill, and who reads no pictures pays nothing for it."""
    code = """
import sys
import doctwill
assert not [m for m in sys.modules if m.startswith("doctwill.ocr")], "at the import"
agent = doctwill.OCR("openai", api_key="k", base_url=sys.argv[1]).agent()
assert agent.recognize(b"a picture")["text"].startswith("# Picture")
foreign = {"langchain", "openai", "httpx", "httpcore", "requests", "urllib3", "pydantic", "google", "certifi"}
if sys.platform.startswith("linux"):
    # Elsewhere the look for the proxy of the system takes urllib, and that ssl.
    foreign.add("ssl")
found = sorted({m.partition(".")[0] for m in sys.modules} & foreign)
assert not found, found
"""
    with Model() as model:
        run = subprocess.run(
            [sys.executable, "-I", "-c", code, model.url + "/v1"], check=False, capture_output=True, text=True
        )
        assert run.returncode == 0, run.stderr
        assert len(model.seen) == 1


def test_a_key_is_in_nothing_that_is_shown(pages):
    def refuse(picture, number):
        said = {"error": {"message": f"Incorrect API key provided: {KEY}", "code": KEY[:12], "type": KEY}}
        return [400, 401, 429, 500][number % 4], {"X-Key": KEY, "Retry-After": "999"}, said

    with Model(refuse) as model:
        agent = model.agent(max_retries=0)
        setting = doctwill.OCR(
            "openai-compatible", model="m", base_url=model.url, api_key=KEY, default_headers={"X": KEY}
        )
        shown = [repr(agent), repr(setting), repr(agent._native()), str(agent.cache_key)]
        for _ in range(4):
            with pytest.raises((errors.OCRRequestError, OCRSettingError)) as raised:
                agent.recognize(PNG)
            shown += [
                str(raised.value),
                repr(raised.value),
                str(raised.value.__dict__),
                str(raised.value.__cause__),
            ]
    with Model(lambda *_: refuse(None, 3)) as model:
        doc = doctwill.load_bytes("file.pdf", pages, ocr=model.agent(max_retries=0)).to_dict()
        assert {reading["status"] for reading in doc["readings"]} == {"failed"}
        shown.append(json.dumps(doc))
    assert not any("0123456789" in text or "sk-test" in text for text in shown), shown


def test_a_piece_of_the_key_comes_back_in_no_field_of_an_answer():
    key = "T4wRb8NcYd-Kq2Zx"
    for headers in (
        {"Content-Encoding": key[:10]},
        {"Location": f"https://{key[:10]}.example/v1"},
        {"Content-Encoding": "gzip"},
    ):
        for status in (200, 302, 401):
            with Model(lambda *_, s=status, h=headers: (s, h, {})) as model:
                with pytest.raises(Exception) as raised:
                    model.agent(api_key=key, max_retries=0).recognize(PNG)
                told = str(raised.value).lower()
                assert not any(key[n : n + 6].lower() in told for n in range(len(key) - 5)), told
                assert status != 401 or "refused the credentials (401)" in told


def test_a_line_end_in_a_setting_begins_no_field(monkeypatch):
    with Model() as model:
        # A secret out of a file has one behind it.
        monkeypatch.setenv("OPENAI_ORG_ID", "org-1\n")
        monkeypatch.setenv("OPENAI_PROJECT_ID", " proj-1\r\n")
        assert model.agent("openai", organization="org-2\n").recognize(PNG)["text"]
        assert model.agent("openai").recognize(PNG)["text"]
        sent = [(headers["openai-organization"], headers["openai-project"]) for _, headers, _ in model.seen]
        assert sent == [("org-2", "proj-1"), ("org-1", "proj-1")]
        monkeypatch.setenv("OPENAI_ORG_ID", "org-1\nX-Mine: 1")
        for provider, more in (
            ("openai", {}),
            ("anthropic", {"betas": ["a\nX-Mine: 1"]}),
            ("openai-compatible", {"organization": "a\r\nX-Mine: 1"}),
            ("openai-compatible", {"default_headers": {"X": "a\nX-Mine: 1"}}),
        ):
            with pytest.raises(OCRSettingError, match="has a sign that HTTP does not allow"):
                model.agent(provider, **more).recognize(PNG)
        for field in ("Content-Length", "transfer-encoding"):
            with pytest.raises(OCRSettingError, match="DocTwill writes it itself"):
                model.agent(default_headers={field: "5"}).recognize(PNG)
        with pytest.raises(OCRSettingError, match="location must be the name of a place"):
            model.agent("vertex-gemini", location="evil.example/").recognize(PNG)
        assert len(model.seen) == 2
        model.agent(default_headers={"Host": "gateway.example"}).recognize(PNG)
        assert model.seen[-1][1]["host"] == "gateway.example"


def test_a_method_that_a_test_replaces_is_called(monkeypatch, pages):
    with Model() as model:
        agent = model.agent()
        monkeypatch.setattr(OCRAgent, "recognize", lambda self, png, neighbors=(): {"text": "of the test"})
        doc = doctwill.load_bytes("file.pdf", pages, ocr=agent)
        assert doc.content.count("of the test") == 12 and not model.seen
        monkeypatch.undo()
        # Also in an object, and when the loader is there already.
        loader = doctwill.Loader(ocr=agent)
        agent.recognize = lambda png, neighbors=(): {"text": "of the object"}
        assert loader.load_bytes("file.pdf", pages).content.count("of the object") == 12 and not model.seen
        del agent.recognize
        assert loader.load_bytes("file.pdf", pages).content.count("Picture") == 12 and len(model.seen) == 12


def test_failures_have_names_and_sentences():
    said = {
        500: (errors.ServerError, "answered 500 (internal server error: a_code)"),
        400: (errors.RequestRejected, "answered 400 (bad request: a_code, a_param)"),
        429: (errors.TooManyRequests, "answered 429 (too many requests: a_code)"),
    }
    for status, (kind, sentence) in said.items():
        error = {
            "error": {"message": "secret words", "code": "a_code"}
            | ({"param": "a_param"} if status == 400 else {})
        }
        with Model(lambda *_, s=status, e=error: (s, {"Retry-After": "999"}, e)) as model:
            with pytest.raises(kind) as raised:
                model.agent(max_retries=0).recognize(PNG)
            assert raised.value.sentence == str(raised.value) == f"127.0.0.1:{model.port} {sentence}"
            assert raised.value.status_code == status and not raised.value.setting
            assert isinstance(raised.value, errors.OCRRequestError)
            again = pickle.loads(pickle.dumps(raised.value))
            assert (type(again), again.sentence, again.status_code) == (kind, raised.value.sentence, status)
    with (
        Model(lambda *_: (200, {}, {"hello": 1})) as model,
        pytest.raises(errors.UnreadableAnswer, match="is not its API"),
    ):
        model.agent(max_retries=0).recognize(PNG)
    late = pytest.raises(errors.NoAnswerInTime, match="gave no answer within 0.3 seconds")
    with Model(lambda *_: time.sleep(1) or form("late")) as model, late:
        model.agent(max_retries=0, timeout=0.3).recognize(PNG)
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        address = f"http://127.0.0.1:{free.getsockname()[1]}"
    agent = OCRAgent.from_provider("openai-compatible", "m", base_url=address, max_retries=0)
    with pytest.raises(errors.NoConnection, match="cannot be reached: the connection was refused") as raised:
        agent.recognize(PNG)
    assert raised.value.setting


def test_a_failure_is_told_in_the_readings_and_a_wrong_key_ends_the_read(pages):
    def some(picture, number):
        return (500, {}, {}) if number in (2, 5) else form(words(picture))

    with Model(some) as model:
        agent = model.agent(max_retries=0, config=OCRConfig(max_concurrency=1))
        doc = doctwill.load_bytes("file.pdf", pages, ocr=agent).to_dict()
        states = [reading["status"] for reading in doc["readings"]]
        assert states.count("read") == 10 and [states[1], states[4]] == ["failed", "failed"]
        sentence = f"127.0.0.1:{model.port} answered 500 (internal server error)"
        assert doc["readings"][1]["reason"] == sentence
    for provider, status, error in (
        ("openai", 401, {"error": {"code": "invalid_api_key"}}),
        ("anthropic", 401, {"error": {"type": "authentication_error"}}),
        ("gemini", 400, {"error": {"message": "API key not valid. Please pass a valid API key."}}),
    ):
        with Model(lambda *_, s=status, e=error: (s, {}, e)) as model:
            with pytest.raises(ValueError, match=rf"The {provider} API refused the credentials \({status}\)"):
                doctwill.load_bytes(
                    "file.pdf", pages, ocr=model.agent(provider, config=OCRConfig(max_concurrency=3))
                )
            assert len(model.seen) <= 6
    # A 400 of Gemini that says nothing of a key belongs to its picture.
    with Model(
        lambda *_: (400, {}, {"error": {"message": "The picture is broken", "status": "INVALID_ARGUMENT"}})
    ) as model:
        doc = doctwill.load_bytes("file.pdf", pages, ocr=model.agent("gemini")).to_dict()
        assert len(model.seen) == 12 and {r["status"] for r in doc["readings"]} == {"failed"}


def test_what_goes_out_is_told_before(pages, tmp_path):
    told = []
    path = tmp_path / "a file.pdf"
    path.write_bytes(pages)
    with Model() as model:

        def tell(sending):
            assert not model.seen
            told.append(sending)

        doctwill.load(path, ocr=model.agent(before_send=tell))
        assert told == [
            {
                "file": str(path),
                "pictures": 12,
                "beside": False,
                "again": False,
                "provider": "openai-compatible",
                "host": f"127.0.0.1:{model.port}",
                "model": "a-model",
            }
        ]
        model.seen.clear()

        class No(Exception):
            pass

        def refuse(sending):
            raise No("not this one")

        for read in (
            lambda ocr: doctwill.load(path, ocr=ocr),
            lambda ocr: list(doctwill.convert_all([path] * 3, ocr=ocr, workers=2)),
        ):
            with pytest.raises(No, match="not this one"):
                read(model.agent(before_send=refuse))
        assert not model.seen
        # The pages beside a page, and second readings, are told too.
        told.clear()
        model.seen.clear()

        def note(sending):
            told.append((sending["pictures"], sending["beside"], sending["again"]))

        doctwill.load(path, ocr=model.agent(before_send=note), context_pages=1)
        assert told == [(12, True, False)]
        # In a folder the whole path stands there, because two files can have one name.
        (tmp_path / "in" / "b").mkdir(parents=True)
        for place in ("in/file.pdf", "in/b/file.pdf"):
            (tmp_path / place).write_bytes(pages)
        for read in (doctwill.convert_all, doctwill.ingest):
            named = []
            list(
                read(
                    tmp_path / "in",
                    ocr=model.agent(before_send=lambda s, named=named: named.append(s["file"])),
                )
            )
            assert sorted(named) == ["b/file.pdf", "file.pdf"], named
    with Model(lambda picture, number: form("Rent 412 a month", legibility="partly")) as model:
        told.clear()
        doctwill.load(path, ocr=model.agent(before_send=note))
        assert told == [(12, False, False), (12, False, True)]


def test_one_number_holds_for_all_files_of_an_agent(pages, tmp_path):
    for n in range(4):
        (tmp_path / f"{n}.pdf").write_bytes(scanned([page(f"{n} PAGE {i}") for i in range(8)]))

    def slow(picture, number):
        time.sleep(0.02)
        return form(words(picture))

    with Model(slow) as model:
        agent = model.agent(config=OCRConfig(max_concurrency=5))
        read = list(doctwill.convert_all(tmp_path, ocr=agent, workers=4))
        assert len(read) == 4 and all(r.status == "ok" for r in read)
        assert len(model.seen) == 32 and 2 <= model.most <= 5


def test_ctrl_c_ends_the_wait_for_an_answer(pages, tmp_path):
    path = tmp_path / "file.pdf"
    path.write_bytes(pages)
    code = """
import signal, sys, threading, time
import doctwill
def press():
    # Windows sends no signal to one process alone.
    sys.stdin.readline()
    signal.raise_signal(signal.SIGINT)
if sys.platform == "win32":
    threading.Thread(target=press, daemon=True).start()
agent = doctwill.OCR("openai-compatible", model="m", base_url=sys.argv[1], config=doctwill.OCRConfig(max_concurrency=int(sys.argv[3])))
def slow():
    print("asked", flush=True)
    time.sleep(20)
read = {
    "load": lambda: doctwill.load(sys.argv[2], ocr=agent),
    "batch": lambda: list(doctwill.convert_all([sys.argv[2]] * 4, ocr=agent, workers=2)),
    "agent": lambda: agent.agent().recognize(b"a picture"),
    "key": lambda: doctwill.OCRAgent.from_provider("openai-compatible", "m", base_url=sys.argv[1], api_key=slow).recognize(b"a picture"),
}[sys.argv[4]]
print("ready", flush=True)
try:
    read()
except KeyboardInterrupt:
    print("ended", flush=True)
"""
    came = threading.Event()
    pipes = {"stdin": subprocess.PIPE, "stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "text": True}

    def press(child):
        if os.name == "posix":
            child.send_signal(signal.SIGINT)
        else:
            child.stdin.write("\n")
            child.stdin.flush()

    def think(picture, number):
        came.set()
        time.sleep(20)
        return form("late")

    with Model(think) as model:
        for way, at_once in (("load", 4), ("load", 1), ("batch", 4), ("agent", 1)):
            came.clear()
            arguments = [sys.executable, "-I", "-c", code, model.url + "/v1", str(path), str(at_once), way]
            child = subprocess.Popen(arguments, **pipes)
            assert child.stdout.readline() == "ready\n", child.stderr.read()
            assert came.wait(15), way
            asked, begun = len(model.seen), time.monotonic()
            press(child)
            out, error = child.communicate(timeout=10)
            assert out == "ended\n" and time.monotonic() - begun < 2, (way, error)
            assert len(model.seen) <= asked + at_once * 2
        # A function for the key that takes long does not hold it up either.
        arguments = [sys.executable, "-I", "-c", code, model.url + "/v1", str(path), "1", "key"]
        child = subprocess.Popen(arguments, **pipes)
        assert [child.stdout.readline(), child.stdout.readline()] == ["ready\n", "asked\n"]
        begun = time.monotonic()
        press(child)
        out, error = child.communicate(timeout=10)
        assert out == "ended\n" and time.monotonic() - begun < 2 and child.returncode == 0, error


def test_a_key_can_be_a_function():
    given = []

    def key():
        given.append(1)
        return f"token-{len(given)}"

    with Model() as model:
        agent = model.agent(api_key=key)
        assert agent.recognize(PNG)["text"] and agent.recognize(PNG)["text"]
        assert [headers["authorization"] for _, headers, _ in model.seen] == [
            "Bearer token-1",
            "Bearer token-2",
        ]

        def broken():
            raise RuntimeError("the vault is closed")

        with pytest.raises(RuntimeError, match="the vault is closed"):
            model.agent(api_key=broken).recognize(PNG)
        pages = scanned([page("PAGE")])
        with pytest.raises(ValueError, match="the function that gives the key raised RuntimeError"):
            doctwill.load_bytes("file.pdf", pages, ocr=model.agent(api_key=broken))
        assert len(model.seen) == 2
        # Sixteen wait for the same function. What it says to one of them counts for all.
        calls = []

        def slow():
            calls.append(1)
            time.sleep(0.3)
            raise RuntimeError("no network")

        begun = time.monotonic()
        with pytest.raises(ValueError, match="raised RuntimeError"):
            doctwill.load_bytes(
                "file.pdf", scanned([page(f"PAGE {n}") for n in range(12)]), ocr=model.agent(api_key=slow)
            )
        assert len(calls) == 1 and time.monotonic() - begun < 2 and len(model.seen) == 2


def test_the_token_of_google_is_fetched_in_python_and_renewed():
    google = pytest.importorskip("google.auth.credentials")

    class Credentials(google.Credentials):
        def __init__(self, seconds):
            super().__init__()
            self.count, self.seconds = 0, seconds
            self._quota_project_id = "payer"

        def refresh(self, request):
            self.count += 1
            self.token = f"token-{self.count}"
            self.expiry = datetime.datetime.now(datetime.timezone.utc).replace(
                tzinfo=None
            ) + datetime.timedelta(seconds=self.seconds)

    for provider in ("vertex-gemini", "vertex-anthropic"):
        with Model() as model:
            long, short = Credentials(3600), Credentials(60)
            for credentials, tokens in ((long, ["token-1"] * 2), (short, ["token-1", "token-2"])):
                agent = model.agent(provider, api_key=None, credentials=credentials)
                model.seen.clear()
                assert agent.recognize(PNG)["text"] and agent.recognize(PNG)["text"]
                assert [headers["authorization"] for _, headers, _ in model.seen] == [
                    f"Bearer {t}" for t in tokens
                ]
                assert {headers["x-goog-user-project"] for _, headers, _ in model.seen} == {"payer"}
        refused = Credentials(3600)
        with Model(lambda picture, number: (401, {}, {}) if number == 1 else form("read")) as model:
            assert model.agent(provider, api_key=None, credentials=refused).recognize(PNG)["text"] == "read"
            assert [headers["authorization"][-1] for _, headers, _ in model.seen] == ["1", "2"]


def test_google_that_gives_no_token_is_one_sentence(monkeypatch, tmp_path):
    pytest.importorskip("google.auth")
    monkeypatch.setenv("GOOGLE_APPLICATION_CREDENTIALS", str(tmp_path / "not-there.json"))
    with Model() as model:
        agent = model.agent("vertex-gemini", api_key=None, credentials=None, base_url=None)
        with pytest.raises(OCRSettingError, match="Google gives no token for OCR with vertex-gemini"):
            agent.recognize(PNG)


def child(code, *arguments, **environment):
    """A Python of its own: the certificates of a process are looked up once."""
    kept = {
        k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "SYSTEMROOT", "TMPDIR", "TEMP", "TMP")
    }
    run = [sys.executable, "-I", "-c", code, *map(str, arguments)]
    return subprocess.run(
        run, check=False, capture_output=True, text=True, env={**kept, **environment}, timeout=60
    )


ASK = """
import sys
import doctwill
agent = doctwill.OCRAgent.from_provider("openai-compatible", "m", base_url=sys.argv[1], api_key="k", max_retries=0)
try:
    print(agent.recognize(b"a picture")["text"].split()[1])
except Exception as error:
    print(type(error).__name__, error)
"""


@pytest.fixture(scope="module")
def certificates(tmp_path_factory):
    return make_certificates(tmp_path_factory.mktemp("tls"))


def test_local_server_certificates_fit_the_platform_validity_limit(certificates):
    from cryptography import x509

    now = datetime.datetime.now(datetime.timezone.utc)
    for host in ("localhost", "other", "expired"):
        cert = x509.load_pem_x509_certificate((certificates / f"{host}.pem").read_bytes())
        assert cert.not_valid_after_utc - cert.not_valid_before_utc <= datetime.timedelta(days=800)
        assert (cert.not_valid_before_utc <= now < cert.not_valid_after_utc) == (host != "expired")


def test_certificates_are_those_of_the_system_and_of_the_user(certificates):
    with Model(certificates=certificates, certificate="localhost") as model:
        here = f"https://localhost:{model.port}/v1"
        unknown = child(ASK, here)
        assert "NoConnection" in unknown.stdout and "certificate" in unknown.stdout, unknown
        assert not model.seen
        trusted = child(ASK, here, SSL_CERT_FILE=str(certificates / "authority.pem"))
        assert trusted.stdout == "Picture\n" and len(model.seen) == 1, trusted
    for certificate, why in (
        ("other", "its certificate is for another name"),
        ("expired", "its certificate has expired"),
    ):
        with Model(certificates=certificates, certificate=certificate) as model:
            url = f"https://localhost:{model.port}/v1"
            wrong = child(ASK, url, SSL_CERT_FILE=str(certificates / "authority.pem"))
            assert wrong.stdout == f"NoConnection localhost:{model.port} cannot be reached: {why}\n", wrong
            assert not model.seen


def test_a_refusal_before_the_picture_is_through_is_read_over_tls_as_well(certificates):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(certificates / "localhost.pem", certificates / "localhost.key")
    count = []

    def refuse(listener):
        while True:
            try:
                stream, _ = listener.accept()
            except OSError:
                return
            count.append(1)
            # Without this its answer can still wait in its own system when it closes, and is thrown away there.
            stream.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            with context.wrap_socket(stream, server_side=True) as secure:
                secure.settimeout(5)
                secure.recv(1000)
                secure.sendall(b"HTTP/1.1 413 No\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")

                # Closing with unread input can reset the connection on Windows.
                try:
                    while secure.recv(65536):
                        pass
                except OSError:
                    pass

    ask = ASK.replace('b"a picture"', "bytes(30 << 20)").replace("max_retries=0", "max_retries=2")
    with socket.create_server(("127.0.0.1", 0)) as listener:
        threading.Thread(target=refuse, args=(listener,), daemon=True).start()
        url = f"https://localhost:{listener.getsockname()[1]}/v1"
        run = child(ask, url, SSL_CERT_FILE=str(certificates / "authority.pem"))
        assert "answered 413 (the request is too large)" in run.stdout and len(count) == 1, run


def test_a_proxy_out_of_the_environment(certificates):
    seen = []

    def serve(listener, to):
        while True:
            try:
                stream, _ = listener.accept()
            except OSError:
                return
            head = b""
            while not head.endswith(b"\r\n\r\n"):
                head += stream.recv(1)
            seen.append(head.decode())
            there = socket.create_connection(("127.0.0.1", to))
            stream.sendall(b"HTTP/1.1 200 OK\r\n\r\n")

            def copy(one, other):
                try:
                    while data := one.recv(65536):
                        other.sendall(data)
                    other.shutdown(socket.SHUT_WR)
                except OSError:
                    pass

            for pair in ((stream, there), (there, stream)):
                threading.Thread(target=copy, args=pair, daemon=True).start()

    with (
        Model(certificates=certificates, certificate="other") as model,
        socket.create_server(("127.0.0.1", 0)) as listener,
    ):
        threading.Thread(target=serve, args=(listener, model.port), daemon=True).start()
        way = f"http://me:pass%20word@127.0.0.1:{listener.getsockname()[1]}"
        trust = {"SSL_CERT_FILE": str(certificates / "authority.pem")}
        through = child(ASK, "https://other.example/v1", HTTPS_PROXY=way, **trust)
        assert through.stdout == "Picture\n", through
        assert seen[0].startswith("CONNECT other.example:443 HTTP/1.1\r\n")
        word = base64.b64encode(b"me:pass word").decode()
        assert f"Proxy-Authorization: Basic {word}\r\n" in seen[0]
        # This machine is never asked for through a proxy.
        with Model() as plain:
            direct = child(ASK, f"http://localhost:{plain.port}/v1", HTTP_PROXY=way, ALL_PROXY=way)
            assert direct.stdout == "Picture\n" and len(seen) == 1, direct


def forked(agent, back):
    back.put(agent.recognize(PNG)["text"])


def test_a_child_of_a_fork_opens_connections_of_its_own():
    if sys.platform == "darwin":
        pytest.skip("macOS cannot safely fork with the server thread running")
    if "fork" not in multiprocessing.get_all_start_methods():
        pytest.skip("no fork here")
    with Model() as model:
        agent = model.agent()
        first = agent.recognize(PNG)["text"]
        context = multiprocessing.get_context("fork")
        back = context.SimpleQueue()
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            children = [context.Process(target=forked, args=(agent, back)) for _ in range(3)]
            for process in children:
                process.start()
        for process in children:
            process.join(20)
            assert process.exitcode == 0
        assert [back.get() for _ in children] == [first] * 3 and agent.recognize(PNG)["text"] == first


def test_settings_that_only_langchain_had_say_what_to_use_instead():
    def refused(**settings):
        with pytest.raises(OCRSettingError) as raised:
            OCRAgent.from_provider("openai", "m", api_key="k", **settings)
        return str(raised.value)

    assert "HTTPS_PROXY" in refused(http_client=object()) and "HTTPS_PROXY" in refused(
        openai_proxy="http://p"
    )
    assert "OCRAgent(chat_model, model_id=...)" in refused(callbacks=[object()])
    assert "in one piece" in refused(streaming=True)
    assert refused(seed=object()).endswith(
        "has no setting seed: only plain values can be sent, and this is one of object."
    )


def test_plain_http_to_another_machine_is_warned_of():
    agent = OCRAgent.from_provider("openai-compatible", "m", base_url="http://192.0.2.1/v1", api_key="k")
    with pytest.warns(
        UserWarning, match="The pictures and the key go to http://192.0.2.1 without encryption"
    ):
        agent._native()
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        OCRAgent.from_provider("openai-compatible", "m", base_url="http://localhost:1/v1")._native()
        OCRAgent.from_provider(
            "openai-compatible", "m", base_url="https://192.0.2.1/v1", api_key="k"
        )._native()


def test_a_subclass_is_asked_for_each_picture(pages):
    class Loud(OCRAgent):
        asked = 0

        def recognize(self, png, neighbors=()):
            Loud.asked += 1
            answer = super().recognize(png, neighbors)
            return {**answer, "text": answer["text"].upper()}

    with Model() as model:
        agent = Loud(
            provider="openai-compatible", model="m", base_url=model.url, config=OCRConfig(max_concurrency=4)
        )
        doc = doctwill.load_bytes("file.pdf", pages, ocr=agent)
        assert Loud.asked == 12 and "PICTURE" in doc.content and "Picture" not in doc.content


def test_answers_are_kept_under_a_name_of_the_caller(pages, tmp_path):
    with Model() as model:
        for namespace, calls in ((None, 12), (None, 24), ("mine", 36), ("mine", 36), ("other", 48)):
            agent = model.agent(cache_namespace=namespace)
            loader = doctwill.Loader(ocr=agent, cache_dir=tmp_path / "cache")
            assert loader.load_bytes("file.pdf", pages).content.count("Picture") == 12
            assert len(model.seen) == calls
        same = {
            model.agent(cache_namespace="n", **more).cache_key
            for more in ({}, {"timeout": 5}, {"api_key": "other"})
        }
        other = {
            model.agent(cache_namespace="n", **more).cache_key
            for more in ({"temperature": 0.5}, {"model": "b"})
        }
        assert len(same) == 1 and len(other) == 2 and not same & other
