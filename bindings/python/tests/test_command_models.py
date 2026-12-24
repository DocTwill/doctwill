"""The command `doctwill` with OCR by a model, from outside and after the plain installation: no extra, a server on this
machine that answers like OpenAI, Anthropic and Gemini."""

# ruff: noqa: F811 - the fixtures of test_command serve here too

import json
import shutil
import signal
import time

import doctwill
import pytest
from doctwill.ocr.setting import DEFAULT_MODELS
from model_server import KEY, Models, Reply, form, words
from test_command import WINDOWS, alike, command, empty, files, got, line, program, put, wheel  # noqa: F401

FAMILIES = {
    "openai": ("OPENAI", "/v1/chat/completions"),
    "anthropic": ("ANTHROPIC", "/v1/messages"),
    "gemini": ("GEMINI", ":generateContent"),
}


class Words:
    """The same answers in Python, asked for at the place of each picture, for pictures as a provider gets them."""

    provider, model = "stand-in", "words"

    def __init__(self, family="openai-compatible"):
        self.picture_profile = family

    def recognize(self, picture, neighbors):
        return form(words(picture))


@pytest.mark.parametrize("family", FAMILIES)
def test_a_model_reads_many_pictures_at_once_after_the_plain_installation(command, files, family):
    def late(call, turn):
        # The first picture is answered last.
        return Reply(form(words(call.pictures[0])), wait=max(0.0, 0.5 - 0.1 * turn))

    with Models(late) as models:
        done = command(files / "pages.pdf", "--ocr", family, **models.environment())
        assert done.code == 0, done.err
        assert done.text == doctwill.convert(files / "pages.pdf", ocr=Words(family))
        assert done.text.count("Words") == 5
        assert len(models.calls) == 5 and models.most > 1
        assert all(c.path.endswith(FAMILIES[family][1]) for c in models.calls)
        # One line before the first request, with the file, the number, the service and the model.
        (told,) = done.err.splitlines()
        model = DEFAULT_MODELS[family][0]
        for part in ("5 pictures", "pages.pdf", family, "127.0.0.1", model):
            assert part in told, told
        assert KEY not in done.err + done.text
        quiet = command(files / "pages.pdf", "--ocr", family, "--quiet", **models.environment())
        assert (quiet.code, quiet.err, quiet.out) == (0, "", done.out)


def test_the_settings_of_ocr_reach_the_request(command, files):
    with Models() as models:
        more = ["--ocr-set", "max_tokens=700", "--ocr-set", "reasoning_effort=low", "--ocr-set", "seed=7"]
        done = command(files / "scan.png", "--ocr", "openai:gpt-x", *more, **models.environment())
        assert done.code == 0, done.err
        (call,) = models.calls
        sent = {k: call.body.get(k) for k in ("model", "max_completion_tokens", "reasoning_effort", "seed")}
        assert sent == {"model": "gpt-x", "max_completion_tokens": 700, "reasoning_effort": "low", "seed": 7}
        plain = command(
            files / "scan.png", "--ocr", "openai", "--ocr-set", "structured=false", **models.environment()
        )
        assert plain.code == 0 and "JSON" not in models.calls[-1].body["messages"][0]["content"][-1]["text"]


def test_a_server_of_ones_own_needs_an_address_and_a_model(command, files, tmp_path):
    with Models() as models:
        here = ["--ocr-url", models.url + "/v1"]
        done = command(
            files / "scan.png",
            "--ocr",
            "openai-compatible",
            "--ocr-model",
            "m",
            *here,
            "--ocr-key-env",
            "MINE",
            MINE=KEY,
        )
        assert (done.code, done.text) == (0, doctwill.convert(files / "scan.png", ocr=Words())), done.err
        assert models.calls[0].body["model"] == "m"
        # A key of the environment belongs to its own service and goes nowhere else.
        elsewhere = command(files / "scan.png", "--ocr", "openai", *here, OPENAI_API_KEY="sk-of-openai")
        assert elsewhere.code == 2 and "--ocr-key-env" in elsewhere.err and len(models.calls) == 1
        # A server of one's own often needs none.
        without = command(
            files / "scan.png", "--ocr", "openai-compatible:m", *here, OPENAI_API_KEY="sk-of-openai"
        )
        assert without.code == 2 and "--ocr-key-env" in without.err
        assert "sk-of-openai" not in str(models.calls[-1].headers) + without.err
    for arguments, word in (
        (["--ocr", "openai-compatible", "--ocr-model", "m"], "--ocr-url"),
        (["--ocr", "openai-compatible", "--ocr-url", "http://127.0.0.1:9/v1"], "--ocr-model"),
        (["--ocr", "openai"], "OPENAI_API_KEY"),
        (["--ocr", "vertex-gemini"], "pip install 'doctwill[vertex-gemini]'"),
        (["--ocr", "openai", "--ocr-set", "api_key=sk-1234"], "--ocr-key-env"),
        (["--ocr", "openai", "--ocr-key-env", "sk-proj-1234"], "--ocr-key-env"),
        (["--ocr", "opnai"], "openai"),
    ):
        wrong = command(files / "scan.png", *arguments)
        assert wrong.code == 2 and word in wrong.err and wrong.err.count("\n") == 1, wrong.err
        assert "1234" not in wrong.err


def test_only_a_server_near_by_needs_no_word_about_a_key(command, program, files):
    near = ["localhost:1", "127.0.0.1:1", "[::1]:1", "10.1.2.3", "192.168.0.9", "172.16.0.1", "100.64.1.1"]
    near += ["169.254.1.1", "[fd00::1]", "model:11434", "model.local", "a.internal"]
    far = [
        "example.org",
        "8.8.8.8",
        "100.128.0.1",
        "172.32.0.1",
        "localhost.example.org",
        "user:pw-1234@localhost",
    ]
    far += ["", "[::1", "a b"]
    # The file has no picture, so nobody is asked.
    known = {"cwd": files, "OPENAI_API_KEY": KEY}
    for host in near + far:
        words = ["parts.csv", "--ocr", "openai-compatible:m", "--ocr-url", f"http://{host}/v1"]
        done = command(*words, **known)
        assert done.code == (0 if host in near else 2), (host, done.err)
        assert host in near or "--ocr-key-env" in done.err and "1234" not in done.err, done.err
        assert not alike(command, program, words, **known), host


@pytest.mark.parametrize("family", FAMILIES)
def test_what_a_service_says_instead_of_an_answer(command, files, family):
    def run(answer, path="scan.png", *arguments, **more):
        with Models(answer) as models:
            began = time.monotonic()
            done = command(files / path, "--ocr", family, *arguments, **{**models.environment(), **more})
            return done, models.calls, time.monotonic() - began

    text = doctwill.convert(files / "scan.png", ocr=Words(family))

    def good(call):
        return Reply(form(words(call.pictures[0])))

    # Too many requests, and a server that is not well for a moment: asked again.
    for status, headers in ((429, {"Retry-After": "1"}), (500, {}), (503, {})):
        done, calls, _ = run(
            lambda c, turn, s=status, h=headers: good(c) if turn > 1 else Reply(status=s, headers=h)
        )
        assert (done.code, done.text, len(calls)) == (0, text, 2), (status, done.err)
    assert run(lambda c, turn: Reply(stop="refused"))[0].text == ""
    refused, calls, _ = run(lambda c, turn: Reply(stop="refused"))
    assert "refused" in refused.err and refused.code == 1 and len(calls) == 1
    cut, calls, _ = run(lambda c, turn: Reply('{"text": "INVOICE 784', stop="cut"))
    assert cut.text == "" and "output limit" in cut.err and cut.code == 1 and len(calls) == 2
    # A wrong key is one sentence, and the rest of the file is not sent.
    names = {"openai": "OPENAI_API_KEY", "anthropic": "ANTHROPIC_API_KEY", "gemini": "GEMINI_API_KEY"}
    wrong, calls, _ = run(None, "pages.pdf", "--ocr-requests", "1", **{names[family]: "wrong-key-55"})
    last = wrong.err.splitlines()[-1]
    assert wrong.code == 2 and wrong.out == b"" and "refused" in last and len(calls) == 1
    assert "wrong-key-55" not in wrong.err


def test_what_the_agent_has_to_say_is_a_line_as_all_others(command, program, files):
    line = "warning: The pictures and the key go to http://model.invalid without encryption."
    words = [
        "scan.png",
        "--ocr",
        "openai-compatible:m",
        "--ocr-url",
        "http://model.invalid/v1",
        "--ocr-key-env",
        "MINE",
    ]
    known = {"cwd": files, "MINE": KEY}
    done = command(*words, **known)
    # Such a name leads nowhere: the picture stays here.
    assert done.code == 2 and done.err.splitlines()[0] == line and KEY not in done.err, done.err
    assert "warning" not in command(*words, "-q", **known).err
    assert not alike(command, program, words, **known)


def test_a_wrong_setting_is_told_at_once_and_without_its_value(command, program, files):
    """One of the values can be a key in the wrong place."""
    names = [
        "structured",
        "max_concurrency",
        "max_retries",
        "timeout",
        "temperature",
        "top_k",
        "default_query",
    ]
    names += [
        "model_kwargs",
        "extra_body",
        "thinking",
        "reasoning",
        "stop",
        "betas",
        "http_proxy",
        "streaming",
    ]
    refused = 0
    with Models() as models:
        known = {"cwd": files, **models.environment()}
        for family in FAMILIES:
            for name in names:
                # A file without a picture: what is wrong with the line does not wait for one.
                words = ["parts.csv", "--ocr", family, "--ocr-set", f"{name}=sk-secret-1234"]
                done = command(*words, **known)
                assert done.code in (0, 2) and "sk-secret" not in done.err, (words, done.err)
                # What is not sent is a warning, what cannot be is one sentence.
                told = [x for x in done.err.splitlines() if not x.startswith("warning: ")]
                assert len(told) == (done.code == 2), (words, done.err)
                assert not alike(command, program, words, **known), words
                refused += done.code == 2
    assert refused > 15 and models.calls == []


def test_a_server_that_stays_ill_and_no_network_are_told_with_what_to_do(command, files):
    with Models(lambda call, turn: Reply(status=500)) as models:
        ill = command(files / "scan.png", "--ocr", "openai", **models.environment())
        assert ill.code == 1 and "500" in ill.err and len(models.calls) == 3
    with Models() as gone:
        known = gone.environment()
    for family in FAMILIES:
        began = time.monotonic()
        none = command(files / "pages.pdf", "--ocr", family, "--ocr-set", "max_retries=0", **known)
        last = none.err.splitlines()[-1]
        assert none.code == 2 and none.out == b"" and "127.0.0.1" in last and "reach" in last, none.err
        assert time.monotonic() - began < 20


@pytest.mark.parametrize("family", FAMILIES)
def test_both_programs_send_and_tell_the_same(command, program, files, family):
    def told(call, turn):
        # By the picture alone, so that both get the same answers in whatever order they ask.
        number = int(words(call.pictures[0])[6:], 16) % 5
        stops = {0: Reply(stop="refused"), 1: Reply('{"text": "INVOICE 784', stop="cut")}
        return stops.get(number) or Reply(
            form(words(call.pictures[0]), legibility="partly" if number == 2 else "clear")
        )

    with Models(told) as models:
        known = {"cwd": files, **models.environment()}
        here = ["--ocr", "openai-compatible:m", "--ocr-url", models.url + "/v1", "--ocr-key-env", "MINE"]
        todo = [
            [name, *shape, *ocr]
            for name in ("scan.png", "pages.pdf", "photos.docx", "plan.pdf", "broken.docx")
            for shape in ([], ["-t", "json"], ["-f", "agent"], ["-f", "batch"])
            for ocr in (["--ocr", family], ["--ocr", f"{family}:a-model", "--ocr-scope", "pictures"], here)
        ]
        todo += [
            ["many", "-f", "batch", "--ocr", family],
            ["--ocr", family, "scan.png"],
            ["--ocr", "nothing", "scan.png"],
        ]
        found = [alike(command, program, line, **known, MINE=KEY) for line in todo]
        assert not [f for f in found if f]
        for more in (
            ["--ocr", family, "--ocr-key-env", "NOT_SET"],
            ["--ocr", family, "--ocr-url", models.url],
            ["--ocr", family, "--ocr-set", "api_key=1234"],
            ["--ocr", "openai-compatible"],
            ["--ocr", "openai-compatible", "--ocr-url", "https://example.org/v1", "--ocr-model", "m"],
            ["--ocr", "--ocr-model", "m"],
            ["--ocr", family, "--ocr-requests", "0"],
        ):
            assert not alike(command, program, ["scan.png", *more], **known), more
        # The library of the Rust program writes more lines behind the same words.
        one, other = (run("scan.png", "--ocr-model", "m", **known) for run in (command, program))
        assert one.code == other.code == 2 and one.err.count("\n") == 1
        assert " ".join(other.err.split()).startswith(one.err.strip()), other.err
        assert not alike(command, program, ["scan.png", "--ocr", family], cwd=files)


def test_a_folder_of_scans_names_every_file_that_it_sends(command, files, tmp_path):
    folder = tmp_path / "scans"
    (folder / "b").mkdir(parents=True)
    shutil.copyfile(files / "pages.pdf", folder / "a.pdf")
    shutil.copyfile(files / "photos.docx", folder / "b/c.docx")
    put(folder / "d.txt", "No picture here.")
    with Models() as models:
        for to in ("passages", "chunks"):
            done = command(folder, "-t", to, "--ocr", "gemini", "--ocr-requests", "4", **models.environment())
            assert done.code == 0, done.err
            told = sorted((x for x in done.err.splitlines() if "gemini" in x), reverse=True)
            assert len(told) == 2 and "5 pictures" in told[0] and "a.pdf" in told[0], done.err
            assert "3 pictures" in told[1] and "b/c.docx" in told[1]
            if to == "passages":
                docs = doctwill.ingest(folder, ocr=Words("gemini"))
                expected = [{"path": d.path, **p, "units": p.units} for d in docs for p in d.chunks]
                assert done.text == "".join(map(line, expected))
        assert models.most <= 4
        out = command(folder, "-o", tmp_path / "out", "--ocr", "gemini", **models.environment())
        assert out.code == 0 and got(tmp_path / "out/a.pdf.md").count("Words") == 5
        batch = command(folder, "-f", "batch", "--ocr", "gemini", **models.environment())
        assert [json.loads(x)["path"] for x in batch.text.splitlines()] == ["a.pdf", "b/c.docx", "d.txt"]
        # A cache keeps answers that were paid for.
        cached = [folder / "a.pdf", "--ocr", "gemini", "--cache-dir", tmp_path / "cache"]
        one = command(*cached, **models.environment())
        asked = len(models.calls)
        assert command(*cached, **models.environment()).out == one.out and len(models.calls) == asked


@pytest.mark.skipif(WINDOWS, reason="Ctrl-C of a terminal is made here as POSIX has it")
def test_ctrl_c_ends_a_run_that_waits_for_a_model(command, files, tmp_path):
    (tmp_path / "scans").mkdir()
    shutil.copyfile(files / "pages.pdf", tmp_path / "scans/a.pdf")
    for path in (files / "pages.pdf", tmp_path / "scans", files / "photos.docx"):
        with Models(lambda call, turn: Reply("late", wait=30)) as models:
            began = time.monotonic()
            running = command.start(path, "-t", "chunks", "--ocr", "openai", "-q", **models.environment())
            while not models.calls and time.monotonic() - began < 20:
                time.sleep(0.02)
            running.send_signal(signal.SIGINT)
            out, said = running.communicate(timeout=10)
            assert (running.returncode, out, said) == (-signal.SIGINT, b"", b"")
