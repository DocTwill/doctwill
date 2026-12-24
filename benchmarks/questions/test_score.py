"""score.py on a made-up panel of three questions; no model and no real reply."""

import csv
import importlib.util
import json
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
ANSWERS = str(HERE.parent / "answers")
sys.path.insert(0, ANSWERS)
import three_graders

# By its path: other benchmarks have a score.py and a grade.py, too, and their tests can run in the same process.
spec = importlib.util.spec_from_file_location("questions_score", HERE / "score.py")
score = importlib.util.module_from_spec(spec)
spec.loader.exec_module(score)

QUESTIONS = [
    {"id": "q1", "question": "Which town?", "answer": "Oslo", "accept": ["the town of Oslo"]},
    {"id": "q2", "question": "How long is it?", "answer": "12 m", "unit": "m", "answerable": True},
    {"id": "q3", "question": "Who signed?", "answerable": False},
]
REPLIES = {"1": "Oslo, 5", "2": "12 m, 片段 7", "3": "無法判定", "4": "Bergen, 2"}


@pytest.fixture(autouse=True)
def programs(monkeypatch):
    """score.py imports these by name when it needs them: here they are the ones of answers/, whatever ran before."""
    monkeypatch.syspath_prepend(ANSWERS)
    names = ("grade", "grade_frozen", "three_graders")
    others = {name: sys.modules.pop(name, None) for name in names}
    yield
    for name, module in others.items():
        sys.modules.pop(name, None)
        if module:
            sys.modules[name] = module


@pytest.fixture
def panel(tmp_path):
    control = [
        {
            "id": str(n),
            "arm": "my-reader",
            "scope": scope,
            "question_id": q,
            "format": "pdf",
            "answerable": q != "q3",
            "documents": ["x.pdf"] * passages,
            "passages": ["…"] * passages,
            "sent": passages > 0,
        }
        for n, q, scope, passages in (
            (1, "q1", "known", 8),
            (2, "q2", "known", 8),
            (3, "q3", "known", 8),
            (4, "q1", "global", 8),
            (5, "q2", "global", 0),
            (6, "q3", "global", 0),
        )
    ]
    score.write(tmp_path / "control.jsonl", control)
    score.write(tmp_path / "questions.jsonl", QUESTIONS)
    score.write(tmp_path / "receipts.jsonl", [{"id": k, "text": v} for k, v in REPLIES.items()])
    return tmp_path


def test_the_program_gets_replies_with_a_number_it_knows(panel):
    rows = score.jsonl(score.cleaned(panel))
    assert {r["id"]: r["text"] for r in rows} == {
        "1": "Oslo, 1",
        "2": "12 m, 1",
        "3": "無法判定",
        "4": "Bergen, 1",
    }


def test_the_program_does_not_run_on_the_new_search_unasked(panel):
    with pytest.raises(SystemExit, match="--search new"):
        score.program(panel, False)


def test_the_answers_are_what_the_three_graders_read(panel):
    score.answers(panel, panel / "answers")
    pairs = three_graders.pairs(panel / "answers")
    assert sorted((p["question"], p["expected_answer"], p["reply"]) for p in pairs.values()) == [
        ("How long is it?", "12 m", "12 m"),
        ("Which town?", "Oslo", "Bergen"),
        ("Which town?", "Oslo", "Oslo"),
        ("Who signed?", three_graders.NO_ANSWER, "無法判定"),
    ]
    lines = [json.loads(x) for x in (panel / "answers/my-reader.jsonl").open(encoding="utf-8")]
    assert [x["refused"] for x in lines] == [False, False, False, False, True, True]


def test_votes_are_counted(panel, capsys):
    votes = {"1": "right", "2": "part", "3": "refused", "4": "refused"}
    with (panel / "votes.csv").open("w", newline="") as f:
        csv.writer(f).writerows([("id", "verdict"), *votes.items()])
    rows = score.voted(panel, panel / "votes.csv")
    assert [r["correct"] for r in rows] == ["1", "0", "1", "0", "0", "1"]  # nothing found is no answer
    score.table(rows, False)
    said = capsys.readouterr().out
    assert "1 (50.0%)" in said and "0 (0.0%)" in said and "1 of 1" in said and "pdf 1 of 2" in said
