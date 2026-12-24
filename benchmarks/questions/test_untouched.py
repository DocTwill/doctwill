"""untouched.py on made-up texts and packets."""

import json
import sys
import zlib
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import untouched

WORDS = [str(i) for i in range(1000, 1700)]
TEXT = "  " + "  ".join(WORDS) + " &amp; <td>\r\n"
PACKET = {
    "index": "",
    "text": "| a | b |\n| 1 | 2 |\n| 3 | 4 |\n| 5 | 6 |",
    "units": [
        ["i", 0, 9, "Sheet: ", 0, 19],
        ["i", 10, 19, "Sheet: ", 10, 29],
        ["i", 30, 39, "Sheet: ", 30, 39],
    ],
}


def window(n):
    """The window n of TEXT."""
    after = 224 * n + 256
    end = TEXT.index(WORDS[after]) if after < len(WORDS) else len(TEXT)
    return TEXT[TEXT.index(WORDS[224 * n]) : end].rstrip()


@pytest.fixture
def run(tmp_path, monkeypatch, capsys):
    (tmp_path / "texts").mkdir()
    (tmp_path / "packets").mkdir()
    (tmp_path / "texts/a.pdf.txt").write_bytes(TEXT.encode())
    (tmp_path / "packets/a.pdf.z").write_bytes(zlib.compress(json.dumps(PACKET).encode()))

    def ask(name, passages, **more):
        control = {
            "id": "1",
            "arm": name,
            "scope": "known",
            "sent": True,
            "documents": ["a.pdf"] * len(passages),
        }
        said = {"問題": "why?", "片段": [{"編號": n, "內容": x} for n, x in enumerate(passages, 1)], **more}
        messages = [{"role": "system", "content": "s"}, {"role": "user", "content": json.dumps(said)}]
        (tmp_path / "control.jsonl").write_text(json.dumps(control) + "\n")
        (tmp_path / "tasks.jsonl").write_text(json.dumps({"id": "1", "messages": messages}) + "\n")
        given = [f"--texts=reader={tmp_path / 'texts'}", f"--packets=ingest={tmp_path / 'packets'}"]
        monkeypatch.setattr(sys, "argv", ["untouched.py", str(tmp_path), *given, "--jobs", "1"])
        untouched.main()
        return capsys.readouterr().out

    return ask


def test_windows_of_the_text_pass(run):
    assert "1 requests with 3 passages" in run("reader", [window(1), window(0), window(2)])


@pytest.mark.parametrize(
    "passage",
    (
        window(0).replace("1005  ", "1005 "),  # a blank is missing
        window(2).replace("&amp;", "&"),
        window(2).replace("<td>", ""),
        window(0)[:-1],  # cut, although the request is not full
        window(0)[1:],
        window(0) + "\n" + window(2),
        TEXT[TEXT.index("1000") : TEXT.index("1480")].rstrip(),  # the windows 0 and 1 joined
    ),
)
def test_a_changed_passage_ends_it(run, passage):
    with pytest.raises(SystemExit, match="is no chunk of reader's own text of a.pdf"):
        run("reader", [passage])


def test_only_the_last_passage_of_a_full_request_may_be_cut(run, monkeypatch):
    cut = window(1)[:-7]
    monkeypatch.setattr(untouched, "ROOM", len(window(0)) + len(cut))
    assert "2 passages" in run("reader", [window(0), cut])
    with pytest.raises(SystemExit, match="passage 1 is no chunk"):
        run("reader", [cut, window(0)])


def test_excerpts_of_ingest(run):
    first, second = "Sheet: | a | b |\n| 1 | 2 |", "Sheet: | 1 | 2 |\n| 3 | 4 |"
    assert "3 passages" in run(
        "ingest", [second, "Sheet: | 5 | 6 |", first]
    )  # two of them overlap, both stand there
    for wrong in ("Sheet: " + PACKET["text"][0:29], "| 5 | 6 |", "Sheet: | 5 | 6"):  # the first: joined
        with pytest.raises(SystemExit, match="is no chunk of ingest's own text"):
            run("ingest", [wrong])


def test_a_message_that_holds_more_ends_it(run):
    with pytest.raises(SystemExit, match="something else than a question"):
        run("reader", [window(0)], reader="reader")
