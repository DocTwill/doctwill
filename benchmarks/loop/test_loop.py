import gzip
import importlib.util
import json
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest


def step(name):
    # Other benchmarks also have a score.py, so do not import by bare name.
    path = Path(__file__).resolve().with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(f"loop_{name}", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


select = step("read").select
losses = step("score").losses


def entry(status="ok", recall=1.0, rows=3, title=1):
    return {
        "status": status,
        "text": {"recall": recall},
        "facets": {"row_pair": rows},
        "journal": {"title": title},
    }


def test_select_keeps_the_split_apart():
    cases = [{"file": f"{c}{i}.pdf", "format": "pdf"} for c in "0379af" for i in range(2)]
    cases.append({"file": "1b.xml", "format": "xml"})
    dev = {c["file"] for c in select(cases)}
    held = {c["file"] for c in select(cases, split="held")}
    assert dev == {"00.pdf", "01.pdf", "30.pdf", "31.pdf", "1b.xml"}
    assert not dev & held and len(dev | held) == len(select(cases, split="all")) == 13
    assert select(cases, formats={"xml"}) == [cases[-1]]
    assert [c["file"] for c in select(cases, files={"a"})] == ["a0.pdf", "a1.pdf"]


def test_losses_reports_each_worse_dimension_only():
    old = entry()
    assert list(losses(old, entry())) == []
    assert list(losses(old, entry(recall=1.1, rows=4))) == []
    assert list(losses(old, entry(recall=0.5, rows=2))) == [
        ("text.recall", 1.0, 0.5),
        ("facets.row_pair", 3, 2),
    ]
    assert ("status", 1, 0) in list(losses(old, entry("empty", None, 0, 0)))
    assert list(losses(entry(recall=None), entry(recall=None))) == []


def test_files_outside_the_ledger_are_scored_without_a_baseline(tmp_path, monkeypatch, capsys):
    """As the unseen set is: no committed ledger holds one of its files."""
    score = step("score")
    (tmp_path / "benchmark-0.2.0.dev7/refs").mkdir(parents=True)
    (tmp_path / "benchmark-0.2.0.dev7/refs/references.csv").write_text("file\n0a.pdf\n")
    (tmp_path / "rag-0.2.0.dev8").mkdir()
    (tmp_path / "rag-0.2.0.dev8/facets-bank.jsonl.gz").write_bytes(gzip.compress(b""))
    run = tmp_path / "run"
    run.mkdir()
    (run / "documents.csv").write_text("file\n0a.pdf\n")
    monkeypatch.setenv("DOCTWILL_DATA", str(tmp_path))
    monkeypatch.setattr(score, "ProcessPoolExecutor", ThreadPoolExecutor)
    monkeypatch.setattr(score, "measure_file", lambda job: {"file": job[2]["file"], **entry()})
    monkeypatch.setattr(sys, "argv", ["score.py", str(run)])
    score.main()
    assert "no baseline" in capsys.readouterr().out
    assert json.loads((run / "scores.jsonl").read_text())["file"] == "0a.pdf"


def test_a_run_from_a_copy_without_git_records_the_commit_it_is_given(tmp_path, monkeypatch):
    monkeypatch.setenv("DOCTWILL_COMMIT", "f" * 40)
    assert step("read").revision(tmp_path) == {"commit": "f" * 40, "modified": None}
    monkeypatch.setenv(
        "DOCTWILL_MODIFIED", "false"
    )  # stated by the caller, as for a copy made with git archive
    assert step("read").revision(tmp_path) == {"commit": "f" * 40, "modified": False}


rag = step("rag")


def test_natural_questions_keep_answer_forms_and_the_split(tmp_path):
    import json

    assert (
        rag.in_split("0a.pdf", "dev") and rag.in_split("4a.pdf", "held") and not rag.in_split("4a.pdf", "dev")
    )
    dev = tmp_path / "dev.jsonl"
    lines = [
        {
            "id": "a",
            "file": "0a.pdf",
            "question": "q",
            "answer": "12 mm",
            "accept": ["12", "12 mm", "Twelve"],
        },
        {
            "id": "d",
            "file": "0a.pdf",
            "question": "q",
            "answer": "4",
            "accept": ["four"],
            "evidence": ["4S", "x"],
        },
        {"id": "b", "file": "0b.pdf", "question": "q", "answer": "", "accept": [], "answerable": False},
        {"id": "c", "file": "9c.pdf", "question": "q", "answer": "x", "answerable": True},
    ]
    dev.write_text("\n".join(json.dumps(r) for r in lines) + "\n")
    # A bare short answer counts only inside the source words that contain it.
    assert [(q["id"], q["answers"]) for q in rag.natural([dev], {"0a.pdf", "0b.pdf"})] == [
        ("a", ["12 mm", "twelve"]),
        ("d", ["four", "4 s"]),
    ]
    # The final run joins questions and answers that are kept in two files.
    asked = tmp_path / "held.questions.jsonl"
    asked.write_text(json.dumps({"id": "h", "file": "9c.pdf", "question": "q"}) + "\n")
    (tmp_path / "held.answers.jsonl").write_text(
        json.dumps({"id": "h", "answer": "7.5 kN", "accept": []}) + "\n"
    )
    assert [(q["id"], q["answers"]) for q in rag.natural([asked], {"9c.pdf"})] == [("h", ["7 5 kn"])]


def test_a_passage_ranks_by_its_best_vector_and_ties_keep_source_order():
    import numpy as np

    vectors = np.array([[1, 0], [1, 0], [0, 1], [0.6, 0.8]], np.float32)
    query = np.array([[1, 0]], np.float32)
    assert rag.top(query, vectors, np.array([0, 1, 1, 2]), depth=3).tolist() == [[0, 1, 2]]
    # One passage with many strong vectors must not hide the next passages.
    vectors = np.array([[1, 0]] * 100 + [[0.8, 0.6], [0, 1]], np.float32)
    parents = np.array([0] * 100 + [1, 2])
    assert rag.top(query, vectors, parents, depth=3).tolist() == [[0, 1, 2]]
    assert rag.top(query, vectors[:1], parents[:1], depth=3).tolist() == [[0, -1, -1]]


def test_a_hit_needs_the_right_file_and_the_budget_cuts_long_passages():
    import numpy as np

    texts = ["<td>Total</td><td>12 kN</td>", "filler " * 300 + "Total 12 kN", "Total 12 kN"]
    library = rag.Library("t", ["0a.pdf", "0b.pdf"], texts, [0, 0, 1], [0, 1, 2], None, True)
    asked = [{"id": "q", "file": "0a.pdf", "answers": ["12 kN"]}]

    def judged(found):
        ranks = {s: np.array([found + [-1] * (5 - len(found))]) for s in rag.SCOPES}
        (r,) = rag.judge(library, asked, np.array([0]), ranks)
        return r["global"], r["available"], r["available_budget"]

    # Passage 2 holds the answer but belongs to another file; passage 1 holds it after 1,600 characters.
    assert judged([2, 1, 0]) == ([2, 2, 1, 3], 1, 1)
    assert judged([1, 2]) == ([1, 1, 0, 0], 1, 1)
    assert judged([2]) == ([0, 0, 0, 0], 1, 1)


def test_a_unit_finds_its_passage_and_the_model_sees_the_stretch_around_it():
    import numpy as np

    text = "intro " * 400 + "Total 12 kN " + "tail " * 400
    at = text.index("Total")
    # Passage 0 has three units; the second holds the answer, 2,400 characters into the passage.
    spans = [(0, 1200), (at - 100, at + 100), (at + 100, len(text)), (0, 11)]
    vectors = np.array([[0.6, 0.8], [1, 0], [0.8, 0.6], [0.9, 0.1]], np.float32)
    texts = [text, "Total 12 kN"]
    library = rag.Library("t", ["0a.pdf", "0b.pdf"], texts, [0, 1], [0, 0, 0, 1], vectors, True, None, spans)
    query = np.array([[1, 0]], np.float32)
    passages, found = rag.top(query, vectors, library.parents, depth=3, found=True)
    # Two units of one passage are one place, found by its best unit.
    assert passages.tolist() == [[0, 1, -1]] and found[0, :2].tolist() == [1, 3]
    asked = [{"id": "q", "file": "0a.pdf", "answers": ["12 kN"]}]
    (r,) = rag.judge(
        library, asked, np.array([0]), {s: passages for s in rag.SCOPES}, dict.fromkeys(rag.SCOPES, found)
    )
    assert r["global"] == [1, 1, 1, 1] and r["available_budget"] == 1
    # Two questions, two files: availability is judged per file from the units of that file.
    asked2 = asked + [{"id": "q2", "file": "0b.pdf", "answers": ["12 kN"]}]
    both = np.vstack([passages, [[1, 0, -1]]])
    via = np.vstack([found, [[3, 1, -1]]])
    r1, r2 = rag.judge(
        library, asked2, np.array([0, 1]), dict.fromkeys(rag.SCOPES, both), dict.fromkeys(rag.SCOPES, via)
    )
    assert r1["global"] == [1, 1, 1, 1] and r2["global"] == [1, 1, 1, 1] and r2["available_budget"] == 1
    # Found by the first unit, the stretch around it does not reach the answer. By the equal rule the second
    # unit of the passage is a hit of its own and gives new text around itself.
    other = np.array([[0, 1, -1]])
    (r,) = rag.judge(
        library, asked, np.array([0]), {s: passages for s in rag.SCOPES}, dict.fromkeys(rag.SCOPES, other)
    )
    assert r["global"] == [1, 1, 0, 2]
    assert rag.stretch("abcdefghij", 4, 6, 4) == "defg"
    assert rag.stretch("abcdefghij", 0, 2, 4) == "abcd"
    assert rag.stretch("abcdefghij", 8, 10, 4) == "ghij"
    assert rag.stretch("abcdefghij", 2, 9, 4) == "cdef"


def test_a_later_hit_in_a_passage_gives_only_text_that_no_earlier_hit_gave():
    text = "abcdefghijklmnopqrst"
    # With nothing given, a hit gives the stretch around its unit.
    for start, end in ((4, 6), (0, 2), (18, 20), (2, 9), (0, 20)):
        (piece,) = rag.merge(rag.give(len(text), start, end, (), 4))
        assert text[slice(*piece)] == rag.stretch(text, start, end, 4)
    # A second hit beside the first takes its room from the text next to it, never twice the same character.
    first = rag.give(len(text), 4, 6, (), 4)
    assert first == [(3, 4), (4, 6), (6, 7)]
    second = rag.give(len(text), 5, 7, first, 4)
    assert second == [(1, 3), (7, 9)]
    assert rag.merge(first + second) == [(1, 9)]
    # A hit whose whole passage was given already gives nothing.
    assert rag.give(4, 0, 2, [(0, 4)], 4) == []


def test_the_equal_rule_counts_each_embedded_text_as_one_hit():
    import numpy as np

    text = "intro " * 400 + "Total 12 kN " + "tail " * 400
    at = text.index("Total")
    spans = [(0, 1200), (at - 100, at + 100), (0, 11), (0, 11)]
    vectors = np.array([[1, 0], [0.8, 0.6], [0.9, 0.1], [0.7, 0.7]], np.float32)
    texts = [text, "Total 12 kN", "other 12 kN"]
    files = ["0a.pdf", "0b.pdf", "0c.pdf"]
    library = rag.Library("t", files, texts, [0, 1, 2], [0, 0, 1, 2], vectors, True, None, spans)
    query = np.array([[1, 0]], np.float32)
    passages, found, near = rag.top(query, vectors, library.parents, depth=3, found=True, hits=True)
    # By passage, the two units of passage 0 are one place; as hits they are two, in score order.
    assert passages.tolist() == [[0, 1, 2]] and near.tolist() == [[0, 2, 1]]
    asked = [{"id": "q", "file": "0a.pdf", "answers": ["12 kN"]}]
    judged = rag.judge(
        library,
        asked,
        np.array([0]),
        dict.fromkeys(rag.SCOPES, passages),
        dict.fromkeys(rag.SCOPES, found),
        None,
        dict.fromkeys(rag.SCOPES, near),
    )
    # The first hit gives the start of passage 0, the second is another file's, the third gives the answer.
    assert judged[0]["global"] == [1, 1, 0, 3]
    table = rag.tally(judged, asked, {f: "pdf" for f in files})
    assert [table["global", "pdf"][k] for k in ("given1", "given3", "given5", "budget")] == [0, 1, 1, 0]
    # A window is one hit and gives its first 1,600 characters, as the budget always cut it.
    windows = rag.Library("w", files[:1], [text, "Total 12 kN"], [0, 0], [0, 1], vectors[:2], False)
    w_passages, w_found, w_near = rag.top(
        query, windows.vectors, windows.parents, depth=3, found=True, hits=True
    )
    (w,) = rag.judge(
        windows,
        asked,
        np.array([0]),
        dict.fromkeys(rag.SCOPES, w_passages),
        dict.fromkeys(rag.SCOPES, w_found),
        None,
        dict.fromkeys(rag.SCOPES, w_near),
    )
    assert w["global"] == [1, 1, 1, 2]


def test_own_text_judges_each_hit_alone_without_the_text_beside_it():
    import numpy as np

    # The answer stands across two units of one passage: near, each hit gives the passage around it; own, a
    # hit gives its unit's text and no two hits go together.
    text = "Pump flow is 12 kN per hour"
    spans = [(0, 15), (15, 27)]
    vectors = np.array([[1, 0], [0.9, 0.1]], np.float32)
    query = np.array([[1, 0]], np.float32)
    asked = [{"id": "q", "file": "0a.pdf", "answers": ["12 kN"]}]
    for own, expected in ((False, [1, 1, 1, 1]), (True, [1, 1, 0, 0])):
        library = rag.Library("t", ["0a.pdf"], [text], [0], [0, 0], vectors, True, None, spans)
        library.own = own
        passages, found, near = rag.top(query, vectors, library.parents, depth=3, found=True, hits=True)
        (judged,) = rag.judge(
            library,
            asked,
            np.array([0]),
            dict.fromkeys(rag.SCOPES, passages),
            dict.fromkeys(rag.SCOPES, found),
            None,
            dict.fromkeys(rag.SCOPES, near),
        )
        assert judged["global"] == expected, own
        assert judged["available"] == 1 and judged["available_budget"] == int(not own)
    # A unit that holds the answer whole counts at once by both.
    library = rag.Library("t", ["0a.pdf"], [text], [0], [0, 0], vectors, True, None, [(5, 27), (0, 5)])
    library.own = True
    passages, found, near = rag.top(query, vectors, library.parents, depth=3, found=True, hits=True)
    (judged,) = rag.judge(
        library,
        asked,
        np.array([0]),
        dict.fromkeys(rag.SCOPES, passages),
        dict.fromkeys(rag.SCOPES, found),
        None,
        dict.fromkeys(rag.SCOPES, near),
    )
    assert judged["global"] == [1, 1, 1, 1]


def test_an_excerpt_gives_the_names_above_the_stretch_judged_alone_and_cut_at_the_budget():
    import numpy as np

    # A later unit of a table: its stretch holds a row, its excerpt the column names above it.
    text = "| Pump | Flow |\n| --- | --- |\n| P-7 | 12 |"
    at = text.index("| P-7")
    spans, leads = [(0, at - 1), (at, len(text))], ["", "| Pump | Flow |\n"]
    vectors = np.array([[0.9, 0.1], [1, 0]], np.float32)
    query = np.array([[1, 0]], np.float32)
    asked = [{"id": "q", "file": "0a.csv", "answers": ["Flow | P-7"]}]

    def judged(library):
        passages, found, near = rag.top(query, vectors, library.parents, depth=3, found=True, hits=True)
        (result,) = rag.judge(
            library,
            asked,
            np.array([0]),
            dict.fromkeys(rag.SCOPES, passages),
            dict.fromkeys(rag.SCOPES, found),
            None,
            dict.fromkeys(rag.SCOPES, near),
        )
        return result["global"]

    # With its excerpt the first hit counts; its stretch alone does not, nor the first unit, which is another row.
    library = rag.Library("t", ["0a.csv"], [text], [0], [0, 0], vectors, True, None, spans, leads)
    library.own = True
    assert judged(library) == [1, 1, 1, 1]
    library = rag.Library("t", ["0a.csv"], [text], [0], [0, 0], vectors, True, None, spans, None)
    library.own = True
    assert judged(library) == [1, 1, 0, 0]
    # The excerpt is cut at the budget like a window: names that fill it leave no room for the row.
    long = ["", "x" * rag.BUDGET[1] + "\n| Pump | Flow |\n"]
    library = rag.Library("t", ["0a.csv"], [text], [0], [0, 0], vectors, True, None, spans, long)
    library.own = True
    assert judged(library) == [1, 1, 0, 0]


def test_a_widened_excerpt_is_judged_by_its_range_and_hits_of_one_passage_are_handed_out_once():
    import numpy as np

    # One passage, three units; the answer stands in the third, outside the first unit's span but inside the
    # range that its excerpt gives.
    text = "a " * 50 + "b " * 50 + "Total 12 kN " + "c " * 44
    spans = [(0, 100), (100, 200), (200, 300)]
    vectors = np.array([[1, 0], [0.9, 0.1], [0.1, 0.9]], np.float32)
    query = np.array([[1, 0]], np.float32)
    asked = [{"id": "q", "file": "0a.pdf", "answers": ["12 kN"]}]

    def judged(ranges):
        library = rag.Library(
            "t", ["0a.pdf"], [text], [0], [0, 0, 0], vectors, True, None, spans, ["", "", ""]
        )
        library.own = True
        library.ranges = ranges
        passages, found, near = rag.top(query, vectors, library.parents, depth=3, found=True, hits=True)
        (result,) = rag.judge(
            library,
            asked,
            np.array([0]),
            dict.fromkeys(rag.SCOPES, passages),
            dict.fromkeys(rag.SCOPES, found),
            None,
            dict.fromkeys(rag.SCOPES, near),
        )
        return result["global"], result["handed"]["global"]

    # By its span alone the first hit misses, and the third unit, the third hit, holds the answer.
    record, handed = judged(None)
    assert record == [1, 1, 0, 3]
    # Spans that touch join: 100 characters at one hit, 300 at three and five; the budget's one passage gives
    # its best unit's 100; the five hits apart give the same 300.
    assert handed == [100, 300, 300, 100, 300]
    # Widened to the first 250 characters, the first hit holds the answer, and so does the budget.
    record, handed = judged([(0, 250), (0, 250), (150, 300)])
    assert record == [1, 1, 1, 1]
    # Overlapping excerpts of one passage are handed out once: 300 characters at three hits, not 750.
    assert handed == [250, 300, 300, 250, 650]


def test_ingest_keeps_the_names_that_each_unit_repeats(tmp_path):
    import json
    import zlib

    rows = [f"| P-{i} | {i * 7} l/s | valve V-{i % 13} checked |" for i in range(300)]
    path = tmp_path / "0a.md"
    path.write_text("\n".join(["# Flows", "", "| Pump | Flow | Note |", "| --- | --- | --- |", *rows]) + "\n")
    record = rag.ingest_one((path, tmp_path, {}, False))
    assert record["status"] == "ok"
    items = [
        json.loads(x) for x in zlib.decompress((tmp_path / "0a.md.z").read_bytes()).decode().splitlines()
    ]
    later = [u for item in items for u in item.get("units", ())[1:]]
    # A later unit of a passage keeps the names above its rows, with the line break that ends them: the column
    # names where its passage holds them, else the heading.
    assert len(later) > 3 and all(len(u) in (4, 6) and u[3].endswith("\n") for u in later)
    assert all(u[3].endswith("| Pump | Flow | Note |\n") for u in items[0]["units"][1:])
    # A unit whose excerpt gives more than its span keeps the range of that excerpt, which holds the span.
    wide = [u for u in later if len(u) == 6]
    assert wide and all(u[4] <= u[1] <= u[2] <= u[5] for u in wide)


def test_layer_sets_have_one_name_and_unknown_kinds_fail():
    import argparse

    import pytest

    assert rag.layer_kinds("records") == "records"
    assert rag.layer_kinds("detail+content+detail") == "content+detail"
    assert rag.layer_kinds("all") == "content+scope+detail+relation"
    assert rag.layer_kinds("units+scope") == "units+scope"
    assert rag.layer_kinds("units+relation+scope+scope") == "units+scope+relation"
    for wrong in ("content+summary", "", "records+content", "units+", "units+summary", "units+units"):
        with pytest.raises(argparse.ArgumentTypeError):
            rag.layer_kinds(wrong)


def test_centroid_join_leaves_one_vector_per_passage_and_drops_none():
    import numpy as np

    vectors = np.array([[1, 0], [0, 1], [0.6, 0.8]], np.float32)
    library = rag.Library("t", ["0a.pdf"], ["a", "b", "c"], [0, 0, 0], [0, 0, 2], vectors, True, [5, 7, 9])
    library.centroids()
    assert library.parents.tolist() == [0, 2]
    np.testing.assert_allclose(library.vectors, [[2**-0.5, 2**-0.5], [0.6, 0.8]], rtol=1e-6)
    assert library.sizes.tolist() == [12, 9]


def test_no_xlsx_searches_the_split_without_workbooks_and_leaves_their_questions_out():
    import numpy as np

    files = ["0a.pdf", "0b.xlsx", "0c.xlsm", "0d.csv"]
    fmt = {"0a.pdf": "pdf", "0b.xlsx": "xlsx", "0c.xlsm": "xlsm", "0d.csv": "csv"}
    texts = ["Pump 12 kN", "Pump 12 kN", "Pump 12 kN", "Pump 12 kN"]
    # The workbook passages lie closest to the question.
    vectors = np.array([[0.6, 0.8], [1, 0], [0.9, 0.1], [0.5, 0.86]], np.float32)
    library = rag.Library("t", files, texts, [0, 1, 2, 3], [0, 1, 2, 3], vectors, False)
    asked = [{"id": f"q{i}", "file": f, "answers": ["12 kN"]} for i, f in enumerate(files)]
    query = np.array([[1, 0]] * 4, np.float32)
    gold, ranks, units, hits = rag.search(library, asked, query, fmt)
    assert ranks["global"][0, :4].tolist() == [1, 2, 0, 3]
    assert ranks["no-xlsx"][:, :2].tolist() == [[0, 3], [-1, -1], [-1, -1], [0, 3]]
    results = rag.judge(library, asked, gold, ranks, units, fmt, hits)
    assert [r["no-xlsx"] for r in results] == [[1, 1, 1, 1], None, None, [2, 2, 1, 2]]
    assert [r["global"] for r in results] == [[3, 3, 1, 3], [1, 1, 1, 1], [2, 2, 1, 2], [4, 4, 0, 4]]
    table = rag.tally(results, asked, fmt)
    assert table["no-xlsx", "all"]["questions"] == 2 and table["global", "all"]["questions"] == 4
    assert ("no-xlsx", "xlsx") not in table and table["no-xlsx", "pdf"]["hit1"] == 1


def test_sliced_search_equals_a_full_sort_with_ties_and_members(monkeypatch):
    import numpy as np

    rng = np.random.default_rng(7)
    vectors = rng.normal(size=(40, 4)).astype(np.float32)
    vectors[[5, 9, 30]] = vectors[2]  # equal scores on both sides of every cut
    query = np.concatenate([vectors[[2]], rng.normal(size=(6, 4)).astype(np.float32)])
    every = np.arange(40)
    some = np.flatnonzero(every % 3 != 1)

    def brute(members, parents, depth):
        out = []
        for row in query @ vectors[members].T:
            ranked = members[np.lexsort((np.arange(len(members)), -row))]
            seen = list(dict.fromkeys(parents[ranked].tolist()))[:depth]
            out.append(seen + [-1] * (depth - len(seen)))
        return out

    for parents in (np.repeat(np.arange(20), 2), every):  # two vectors per passage, or one
        for depth in (1, 3, 5):
            for members in (None, some):
                expected = brute(every if members is None else members, parents, depth)
                assert rag.top(query, vectors, parents, depth=depth, members=members).tolist() == expected
                monkeypatch.setattr(rag, "SLICE", 3)
                monkeypatch.setattr(rag, "SCORES", 4)
                assert rag.top(query, vectors, parents, depth=depth, members=members).tolist() == expected
                monkeypatch.undo()


def test_embedding_cache_encodes_each_new_text_once(tmp_path):
    import numpy as np

    class Model:
        def __init__(self):
            self.seen = []

        def encode(self, texts, max_length=None, normalize=True):
            self.seen.extend(texts)
            out = np.zeros((len(texts), 256), np.float32)
            for i, t in enumerate(texts):
                out[i, len(t) % 256] = 1
            return out

    model = Model()
    first = rag.embed(model, ["a", "bb", "a"], tmp_path)
    assert model.seen == ["a", "bb"] and first[:, 1:3].tolist() == [[1, 0], [0, 1], [1, 0]]
    again = rag.embed(model, ["ccc", "bb", "ccc", "a"], tmp_path)
    assert model.seen == ["a", "bb", "ccc"]
    assert np.flatnonzero(again).tolist() == [3, 256 + 2, 512 + 3, 768 + 1]
    assert rag.embed(model, [], tmp_path).shape == (0, 256)
    plain = rag.embed(model, ["dddd", "dddd"], None)
    assert np.flatnonzero(plain).tolist() == [4, 256 + 4]


def test_each_layer_leads_back_to_the_stretch_that_it_stands_for(tmp_path):
    import json
    import zlib

    import numpy as np

    class Model:
        def encode(self, texts, max_length=None, normalize=True):
            return np.ones((len(texts), 256), np.float32) / 16

    # Characters that end a line for str.splitlines() are text of a packet, not the end of its record.
    text = "Pump P-1\nruns at\u202812\u0085l/s"
    items = [
        {
            "id": "a",
            "index": text,
            "text": text,
            # A unit, the whole passage, and a layer of an older run that has no span.
            "layers": [["content", text, 0, len(text)], ["detail", "Pump P-1", 0, 8], ["scope", "Plant"]],
            "units": [["Pump P-1", 0, 8], [text[9:], 9, len(text), "Pump P-1\n"]],
        },
        {
            "id": "b",
            "index": "Valve",
            "text": "Valve",
            "layers": [["content", "Valve", 0, 5]],
            "lead": "Plant\n",
        },
    ]
    (tmp_path / "ingest/packets").mkdir(parents=True)
    (tmp_path / "ingest/documents.csv").write_text("format,file,status\npdf,0a.pdf,ok\n")
    data = "".join(json.dumps(i, ensure_ascii=False) + "\n" for i in items).encode()
    (tmp_path / "ingest/packets/0a.pdf.z").write_bytes(zlib.compress(data))
    library = rag.native(tmp_path, ["0a.pdf"], Model(), None, "content+scope+detail")
    assert library.parents.tolist() == [0, 0, 0, 1]
    assert [tuple(s) for s in library.spans] == [(0, len(text)), (0, 8), (0, len(text)), (0, 5)]
    units = rag.native(tmp_path, ["0a.pdf"], Model(), None, "units")
    assert units.parents.tolist() == [0, 0, 1] and [tuple(s) for s in units.spans] == [
        (0, 8),
        (9, 23),
        (0, 5),
    ]
    # A unit's excerpt repeats the names that it keeps, a whole passage those of its only unit.
    assert units.leads == ["", "Pump P-1\n", "Plant\n"]
    assert library.leads == ["", "", "", ""]
    # Units and one more layer: the units first, then the layer, which stands for the whole passage without a span.
    both = rag.native(tmp_path, ["0a.pdf"], Model(), None, "units+scope")
    assert both.parents.tolist() == [0, 0, 0, 1]
    assert [tuple(s) for s in both.spans] == [(0, 8), (9, 23), (0, len(text)), (0, 5)]
    assert rag.native(tmp_path, ["0a.pdf"], Model(), None, "records").spans is None


def test_a_baseline_is_found_as_a_result_folder_or_a_run_scored_the_same_way(tmp_path):
    import pytest

    for folder in ("rag", "rag-layers=units"):
        (tmp_path / folder).mkdir()
        (tmp_path / folder / "summary.csv").write_text("set,reader\n")
    assert rag.compared(tmp_path, "rag-layers=units") == tmp_path / "rag-layers=units/summary.csv"
    assert rag.compared(tmp_path, "rag-layers=all") == tmp_path / "rag/summary.csv"
    assert rag.compared(tmp_path / "rag", "rag-layers=all") == tmp_path / "rag/summary.csv"
    with pytest.raises(SystemExit):
        rag.compared(tmp_path / "missing", "rag")


@pytest.mark.parametrize("foreign", [False, True], ids=["alone", "after another module named evidence"])
def test_the_loop_scores_doctwill_on_the_same_shown_forms_and_names_them(tmp_path, monkeypatch, foreign):
    import gzip
    import hashlib
    import json
    import sys
    import types

    if foreign:  # the drawings' evidence.py, imported first by a bare name in the same process
        monkeypatch.setitem(sys.modules, "evidence", types.ModuleType("evidence"))

    fact = [["steel", "amount", "1234.5"], "xl/worksheets/sheet1.xml | 'S'!B2"]
    bank = {"a.xlsx": {"facets": {"header_row_value": [fact]}}, "b.docx": {"facets": {"row_pair": []}}}
    shown = tmp_path / "shown.jsonl.gz"
    with gzip.open(shown, "wt") as f:
        print(json.dumps({"file": "a.xlsx", "forms": [["1234.5", "1,234.50"]]}), file=f)
    step("score").add_shown(bank, shown, tmp_path)
    assert bank["a.xlsx"]["facets"]["header_row_shown"] == [
        (["steel", "amount", "1234.5\x1f1,234.50"], fact[1])
    ]
    assert bank["b.docx"]["facets"] == {"row_pair": []}
    named = json.loads((tmp_path / "shown.json").read_text())
    assert named == {"shown forms": hashlib.sha256(shown.read_bytes()).hexdigest()}
