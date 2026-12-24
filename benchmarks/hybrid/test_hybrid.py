"""The search of the second question test on made-up texts and numbers; no model, no network, no graphics card."""

import inspect
import json
import math
import random
import sys
from pathlib import Path

import numpy as np
import pytest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "chunking/rag"), str(HERE.parent / "questions")]
import ask
import bm25
import find
import fusion
import joined
import models
import prepare
import vectors


def test_words_of_many_scripts():
    assert bm25.words("Total: 1,234.5 €/m² in Ångström") == ["total", "1", "234", "5", "m2", "in", "ångström"]
    assert bm25.words("東京都の人口") == ["東京", "京都", "都の", "の人", "人口"]
    assert bm25.words("字 ＡＢＣ１２３ x_y") == ["字", "abc123", "x", "y"]
    assert bm25.words("한국의 인구는") == ["한국의", "인구는"]
    assert bm25.words("naïve cafe\u0301 हिन्दी") == ["naïve", "café", "हिन्दी"]
    assert bm25.words("ไทย")[0] == "ไท" and len(bm25.words("ไทย")) == 2
    assert bm25.words(" .,;") == []


def test_bm25_equals_its_formula():
    draw = random.Random(4)
    known = ["alpha", "beta", "gamma", "42", "東京", "人口", "ไทย", "straße"]
    texts = [" ".join(draw.choice(known) for _ in range(draw.randint(0, 40))) for _ in range(200)] + [
        "",
        "...",
    ]
    asked = ["alpha beta beta 42?", "東京の人口", "Straße", "nothing here", "ไทย gamma"]
    numbers = bm25.vocabulary(asked)
    index = bm25.Index(*bm25.count(texts, numbers), numbers)
    tokens = [bm25.words(t) for t in texts]
    mean = sum(map(len, tokens)) / len(texts)
    for q in asked:
        want = {}
        for i, t in enumerate(tokens):
            score = 0.0
            for w in bm25.words(q):
                n, f = sum(w in u for u in tokens), t.count(w)
                if f:
                    idf = math.log(1 + (len(texts) - n + 0.5) / (n + 0.5))
                    score += idf * f / (f + 1.2 * (1 - 0.75 + 0.75 * len(t) / mean))
            if score:
                want[i] = score
        found, scores = index.scores(q)
        assert found.tolist() == sorted(want)
        assert scores == pytest.approx([want[i] for i in found.tolist()])


def test_fusion_order_and_budget():
    assert fusion.ranked([5, 3, 3, 9], [0.1, 0.9, 0.2, 0.9]) == [3, 9, 5]
    assert fusion.fused([1, 2, 3], [3, 4, 1]) == [1, 3, 2, 4]  # 1 and 3 have equal sums, and so have 2 and 4
    assert fusion.fused([], [7, 8]) == [7, 8]
    found = list(range(40))
    score = {p: (p == 29) * 2.0 + (p == 3) for p in range(30)}
    rest = [p for p in range(30) if p not in (3, 29)]
    assert fusion.final(found, score) == [29, 3, *rest, *range(30, 40)]
    assert fusion.filled(["a" * 5000, "b" * 5000, "c"]) == ["a" * 5000, "b" * 3000]
    assert len(fusion.filled(["x"] * 300)) == 300
    assert fusion.short("| a      | b |\n|--------|---|\n--") == "| a | b |\n|---|---|\n--"


@pytest.mark.parametrize(("passages", "block"), [(300, 64), (300, 1 << 16), (90, 7), (3, 2)])
def test_nearest_equals_a_full_sort(passages, block):
    draw = np.random.default_rng(passages + block)
    at = np.repeat(np.arange(passages), draw.integers(1, 4, passages))
    held = draw.integers(-3, 4, (len(at), 6)).astype(np.float16)  # small whole numbers: many equal scores
    asked = draw.integers(-3, 4, (9, 6)).astype(np.float32)
    found, scores = vectors.nearest(asked, held, at, passages, 100, block=block, some=4)
    for i, q in enumerate(asked):
        every = held.astype(np.float32) @ q
        best = np.array([every[at == p].max() for p in range(passages)])
        want = np.lexsort((np.arange(passages), -best))[:100]
        assert found[i].tolist() == want.tolist() and scores[i].tolist() == best[want].tolist()


def test_store_joins_folders_and_keeps_every_part(tmp_path):
    draw, true = np.random.default_rng(2), {}
    texts = [f"text {i}" for i in range(60)]
    several = [1 + 2 * (i % 7 == 0) for i in range(60)]
    for name, some in (("one", range(40)), ("two", range(30, 60))):
        out = vectors.Writer(tmp_path / name, "part", 8)
        for i in some:
            rows = np.stack(
                [true.setdefault((i, p), draw.normal(size=8).astype(np.float16)) for p in range(several[i])]
            )
            out.add([vectors.key(texts[i])] * several[i], range(several[i]), rows)
        out.close()
    store = vectors.Store(tmp_path, 8)
    asked = draw.integers(0, 60, 200)
    rows, at = store.rows(vectors.keys([texts[i] for i in asked]))
    want = [(n, i, p) for n, i in enumerate(asked.tolist()) for p in range(several[i])]
    assert at.tolist() == [n for n, _, _ in want]
    assert np.array_equal(store.take(rows), np.stack([true[i, p] for _, i, p in want]))
    assert store.missing(vectors.keys(["text 3", "not there"])).tolist() == [False, True]
    with pytest.raises(SystemExit, match="1 texts have no vector"):
        store.rows(vectors.keys(["not there"]))


def test_a_long_text_loses_nothing():
    ids = [*range(100, 125), 9]
    cut = vectors.parts(ids, 10, 9)
    assert [len(p) for p in cut] == [10, 10, 8] and all(p[-1] == 9 for p in cut)
    assert [i for p in cut for i in p[:-1]] == ids[:-1]
    assert vectors.parts([5, 9], 10, 9) == [[5, 9]] and vectors.parts([9], 10, 9) == [[9]]


class Letters:
    """A stand-in for a tokenizer: one token for every character."""

    def encode(self, text, add_special_tokens=True):
        kind = type("Encoding", (), {})()
        kind.ids = [ord(c) for c in text] + ([0] if add_special_tokens else [])
        kind.offsets = [(i, i + 1) for i in range(len(text))]
        return kind

    def encode_batch(self, texts):
        return [self.encode(t) for t in texts]

    def token_to_id(self, word):
        return {"yes": 1, "no": 2}[word]


def test_a_long_pair_is_read_in_parts(monkeypatch):
    monkeypatch.setattr(models, "LIMIT", 1000)
    passage = "".join(chr(1000 + i) for i in range(1500))
    cut = models.pair(Letters(), "why?", passage)
    front = [ord(c) for c in f"{models.HEAD}<Instruct>: {models.TASK}\n<Query>: why?\n<Document>: "]
    tail = [ord(c) for c in models.TAIL]
    assert len(cut) > 1 and all(
        len(p) <= 1000 and p[: len(front)] == front and p[-len(tail) :] == tail for p in cut
    )
    assert [i for p in cut for i in p[len(front) : -len(tail)]] == [ord(c) for c in passage]
    assert models.pair(Letters(), "why?", "short") == [front + [ord(c) for c in "short"] + tail]
    with pytest.raises(SystemExit, match="no room"):
        models.pair(Letters(), "w" * 900, passage)


def test_batches_hold_every_text_once():
    lengths = [5, 90, 7, 7, 300, 1, 40, 40]
    found = list(models.batches(lengths, 100, 3))
    assert sorted(i for b in found for i in b.tolist()) == list(range(8))
    assert all(len(b) == 1 or len(b) * max(lengths[i] for i in b) <= 100 for b in found)
    assert all(len(b) <= 3 for b in found)


class Fake:
    """Models that know a passage by its letters: a vector of letter counts, and a score by the letters shared."""

    def __init__(self, folder, reranker=False):
        self.calls = 0

    def vectors(self, ids):
        rows = np.zeros((len(ids), 4), np.float32)
        for row, one in zip(rows, ids):
            for i in one:
                row[i % 4] += 1
        return rows / np.linalg.norm(rows, axis=1, keepdims=True)

    def scores(self, ids, yes, no):
        return np.array([float(one.count(ord("z"))) for one in ids], np.float32)


def test_the_places_of_the_windows():
    draw = random.Random(8)
    known = [
        "alpha",
        "1,234",
        "3.5",
        "東京都",
        "x_y",
        "ไทย",
        "|",
        "---",
        "&amp;",
        "<td>b</td>",
        "\n\n",
        "  ",
        "naïve",
    ]
    for size in (0, 1, 200, 254, 255, 256, 257, 258, 479, 480, 481, 700, 3000):
        for words in ([f"w{i}" for i in range(size)], [draw.choice(known) for _ in range(size)]):
            text = prepare.text_clean(" ".join(words) + draw.choice(["", " ", "\n--\n"]), True)
            cut = [text[a:b] for a, b in joined.places(text)]
            assert cut == list(prepare.chunks(text, False))


def test_neighbouring_windows_shared_nothing_before_rule_26():
    word = [str(i) for i in range(1000, 3000)]
    windows = joined.Windows({"b.pdf": " ".join(word), "a.pdf": "short  text"})
    assert windows.files == ["a.pdf", *["b.pdf"] * 9] and windows.passages[0] == "short  text"
    assert joined.Windows({"a.pdf": "short  text"}, fusion.short).passages == ["short text"]
    assert windows.passages[1].split() == word[:256] and windows.passages[2].split() == word[224:480]
    everything = 100_000
    texts, files = windows.together([3, 0, 5, 2], everything)
    assert files == ["b.pdf", "a.pdf", "b.pdf"]  # 2 joins 3 at the better place; 5 has no neighbour
    assert texts[0].split() == word[224:704] and texts[2].split() == word[896:1152]
    texts, files = windows.together([1, 0, 3, 2], everything)  # 2 closes the gap between 1 and 3
    assert files == ["b.pdf", "a.pdf"] and texts[0].split() == word[:704]
    apart = len(windows.passages[1]) + len(windows.passages[2])
    texts, files = windows.together([1, 2, 0, 5], apart)  # the next hits fill the room of the 32 shared words
    assert files == ["b.pdf", "a.pdf", "b.pdf"] and sum(map(len, texts)) == apart
    assert windows.together([], 10) == ([], [])


def test_every_hit_goes_to_the_model_as_it_is():
    word = [str(i) for i in range(1000, 3000)]
    windows = joined.Windows({"b.pdf": " ".join(word), "a.pdf": "short  text"})
    texts, files = windows.given([3, 0, 2, 5], 100_000)  # 2 and 3 overlap, and both stand there whole
    assert texts == [windows.passages[p] for p in (3, 0, 2, 5)] and files == [
        "b.pdf",
        "a.pdf",
        "b.pdf",
        "b.pdf",
    ]
    room = len(windows.passages[3]) + 11 + 5
    texts, files = windows.given([3, 0, 2, 5], room)
    assert texts == [windows.passages[3], "short  text", windows.passages[2][:5]] and len(files) == 3
    assert windows.given([], 10) == ([], [])


def test_the_example_of_the_documentation():
    guide = (HERE.parents[1] / "docs/ingestion.md").read_text(encoding="utf-8")
    assert inspect.getsource(joined.handed) in guide


def test_excerpts_of_one_packet_are_joined():
    text = "".join(f"line {i:02}\n" for i in range(40))

    def unit(start, end, names="# Title\n"):
        return {
            "excerpt_span": [start, end],
            "lead": len(names),
            "excerpt": names + text[start:end],
            "excerpt_source_ids": [],
        }

    one, two = ({"id": "c1", "text": text} for _ in range(2))  # two documents number their packets alike
    hits = [("a", one, unit(80, 160)), ("b", two, unit(0, 80)), ("a", one, unit(120, 200))]
    assert joined.excerpts(hits) == ["# Title\n" + text[80:200], "# Title\n" + text[:80]]
    again = [hits[0], hits[0], hits[1]]  # an excerpt that the model has already takes no room
    assert joined.excerpts(again, 100) == ["# Title\n" + text[80:160], "# Title\n" + text[:4]]


def test_find_in_both_ways(tmp_path, monkeypatch):
    monkeypatch.setattr(models, "Model", Fake)
    monkeypatch.setattr(models, "tokenizer", lambda folder: Letters())
    monkeypatch.setattr(models, "instruction", lambda folder: "")
    (tmp_path / "config.json").write_text('{"hidden_size": 4}')
    files = ["a.pdf", "b.docx", "c.pdf"]
    passages = ["red house", "red red zz", "blue car z", "green tree", "red house"]
    owners = [0, 0, 1, 1, 1]
    asked = [{"question": "red house?", "file": "b.docx"}, {"question": "tree", "file": "c.pdf"}]
    order = find.find(
        passages, owners, files, asked, tmp_path, tmp_path, tmp_path / "work", say=lambda text: None
    )
    assert sorted(order["known"][0]) == [2, 3, 4] and order["known"][1] == []  # c.pdf gave no text
    assert order["global"][0][:2] == [1, 2] and sorted(order["global"][0]) == [
        0,
        1,
        2,
        3,
        4,
    ]  # by the letters z
    kept = (tmp_path / "work/scores.txt").read_text()
    again = find.find(
        passages, owners, files, asked, tmp_path, tmp_path, tmp_path / "work", say=lambda text: None
    )
    assert again == order and (tmp_path / "work/scores.txt").read_text() == kept  # nothing is computed twice


def test_ask_with_the_new_search(tmp_path, monkeypatch, capsys):
    questions = Path(__file__).resolve().parents[1] / "questions"
    monkeypatch.syspath_prepend(str(questions))
    import ask

    lines = (questions / "f/files.jsonl").read_text(encoding="utf-8").splitlines()
    gone = next(r["file"] for r in map(json.loads, lines) if (r.get("no_url") or "").startswith("left out"))
    assert gone in ask.left_out()
    data, texts = tmp_path / "f", tmp_path / "texts"
    data.mkdir()
    texts.mkdir()
    said = {
        "a.pdf": "red house zz\n\n| x        | y |\n|----------|---|",
        "b.csv": "blue " * 9000,
        gone: "zzzzzz secret",
    }
    sources = [{"file": f, "format": f.rsplit(".", 1)[-1]} for f in [*said, "c.pdf"]]
    asked = [
        {"id": str(i), "file": f, "format": "pdf", "type": "", "question": "house?", "answerable": True}
        for i, f in enumerate(["a.pdf", "b.csv", gone, "c.pdf"])
    ]
    for name, rows in (("sources", sources), ("questions", asked)):
        (data / f"{name}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows), encoding="utf-8")
    for f, text in said.items():
        (texts / f"{f}.txt").write_text(text, encoding="utf-8")
    model = tmp_path / "model"
    model.mkdir()
    (model / "config.json").write_text('{"hidden_size": 4}')
    monkeypatch.setattr(models, "Model", Fake)
    monkeypatch.setattr(models, "tokenizer", lambda folder: Letters())
    monkeypatch.setattr(models, "instruction", lambda folder: "")
    out = tmp_path / "out"
    given = ["ask.py", str(data), str(texts), str(out), "--encoder", str(model)]
    monkeypatch.setattr(sys, "argv", [*given, "--search", "new", "--reranker", str(model)])
    ask.main()
    control = [json.loads(s) for s in (out / "control.jsonl").read_text(encoding="utf-8").splitlines()]
    found = {(c["question_id"], c["scope"]): c for c in control}
    assert sorted(found) == [
        (q, s) for q in "013" for s in ("global", "known")
    ]  # no question on the left-out file
    assert not any(gone in c["documents"] or "secret" in str(c["passages"]) for c in control)
    first = found["0", "known"]
    assert first["documents"] == ["a.pdf"] and "| x        | y |\n|----------|---|" in first["passages"][0]
    assert sum(map(len, found["1", "known"]["passages"])) == fusion.BUDGET
    assert found["1", "global"]["documents"][0] == "a.pdf"  # the reranker likes the letters z
    assert not found["3", "known"]["sent"] and found["3", "global"]["sent"]
    assert len((out / "tasks.jsonl").read_text(encoding="utf-8").splitlines()) == sum(
        c["sent"] for c in control
    )
    given[3] = str(tmp_path / "cleaned")
    monkeypatch.setattr(sys, "argv", [*given, "--search", "new", "--reranker", str(model), "--cleaned"])
    ask.main()  # as before rule 26
    lines = (tmp_path / "cleaned/control.jsonl").read_text(encoding="utf-8").splitlines()
    older = {(c["question_id"], c["scope"]): c for c in map(json.loads, lines)}
    assert "| x | y |\n|---|---|" in older["0", "known"]["passages"][0]
    monkeypatch.setattr(sys, "argv", [*given, "--search", "new"])
    with pytest.raises(SystemExit):
        ask.main()
    assert "--search new needs --reranker" in capsys.readouterr().err


def test_a_text_is_searched_and_given_exactly_as_the_reader_wrote_it():
    text = (
        'Total&nbsp;1\r\n<table><tr><td colspan="2">a &amp; b</td></tr></table>\r'
        "| \ufb01rst      | x |\n|------------|---|\n![](embedded:image4.png) [d](https://e.org/f) CO<sub>2</sub>"
    )
    windows = joined.Windows({"a.pdf": text})
    assert windows.passages == [text] and windows.given([0]) == ([text], ["a.pdf"])


def test_line_ends_stay_and_the_older_rows_can_be_repeated(tmp_path):
    (tmp_path / "a.txt").write_bytes(b"one\r\ntwo\rthree\n")
    assert ask.text_of(tmp_path / "a.txt", exact=True) == "one\r\ntwo\rthree\n"
    assert ask.text_of(tmp_path / "a.txt", exact=False) == "one\ntwo\nthree\n"
    assert (tmp_path / "a.txt").read_text() == "one\ntwo\nthree\n"


def test_addresses_of_pictures_leave_and_descriptions_stay():
    text = "a ![](embedded:image4.png) b ![a house](img/house.png) [c](https://e.org/c) [d](embedded:x.bin)"
    assert ask.no_picture_addresses(text) == "a ![] b ![a house] [c](https://e.org/c) [d]"


@pytest.mark.parametrize("more", (["--cleaned"], ["--search", "new", "--no-picture-addresses"]))
def test_the_older_rows_are_no_option_of_another_search(more, monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["ask.py", "data", "texts", "out", "--encoder", "model", *more])
    with pytest.raises(SystemExit):
        ask.main()
    assert "--cleaned belongs to --search new" in capsys.readouterr().err
