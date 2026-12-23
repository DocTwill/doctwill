"""three_graders.py on made-up replies and votes; nothing is asked."""

import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from three_graders import NO_ANSWER, NOTE, clean, join, key_of, pairs, two_of_three


@pytest.mark.parametrize(
    ("reply", "passages", "answer"),
    [
        ("2000, 5", 8, "2000"),
        ("New York, 2239, 5", 7, "New York, 2239"),
        ("Oslo, 2, 4", 6, "Oslo"),
        ("Arial, 9; 6", 10, "Arial, 9"),
        ("42,5", 8, "42,5"),
        ("42,5, 3", 8, "42,5"),
        ("459，1", 3, "459"),
        ("11, 12", 1, "11, 12"),
        ("11, 12, 1", 1, "11, 12"),
        ("44人（片段3）", 3, "44人"),
        ("Oslo\n片段編號：1", 5, "Oslo"),
        ("“x” (4, 5)", 8, "“x”"),
        ("Floor 3", 5, "Floor 3"),
        ("4", 8, "4"),
        ("無法判定", 8, "無法判定"),
    ],
)
def test_the_number_of_the_passage_is_taken_off(reply, passages, answer):
    assert clean(reply, passages) == answer


@pytest.mark.parametrize(
    ("votes", "answerable", "verdict"),
    [
        (("right", "right", "wrong"), True, "right"),
        (("right", "refused", "wrong"), True, "wrong"),
        (("right", "refused", "wrong"), False, "refused"),
        (("refused", "refused", "right"), True, "refused"),
        (("part", "part", "right"), True, "part"),
        (("part", "wrong", "several"), True, "wrong"),
        (("no verdict", "right", "right"), True, "right"),
        (("no verdict", "no verdict", "right"), True, "wrong"),
    ],
)
def test_two_of_three_decide(votes, answerable, verdict):
    assert two_of_three(votes, answerable) == verdict


def test_five_answers_make_one_verdict():
    good = {"refused": 0.0, "several": 0.1, "same": 0.9, "every_part": 0.8, "unit_missing": 0.2}
    assert join(good) == "right"
    assert join(good | {"unit_missing": 0.7}) == "wrong"
    assert join(good | {"every_part": 0.3}) == "part"
    assert join(good | {"same": 0.2, "every_part": 0.3}) == "wrong"
    assert join(good | {"several": 0.6}) == "several"
    assert join(good | {"refused": 0.9, "several": 0.6}) == "refused"


def test_equal_replies_are_asked_once_and_no_reader_is_named(tmp_path):
    line = {
        "id": "1",
        "engine": "a-reader",
        "question_id": "q1",
        "question": "Which town?",
        "expected_answer": "Oslo",
        "accepted_forms": ["the town of Oslo"],
        "unit": None,
        "answerable": True,
        "files_given": ["x", "x"],
        "reply": "Oslo, 1",
        "refused": False,
    }
    other = line | {"id": "2", "engine": "b-reader", "reply": "Oslo, 2"}
    none = line | {"id": "3", "refused": True, "reply": ""}
    open_ = line | {
        "id": "4",
        "question_id": "q2",
        "answerable": False,
        "expected_answer": None,
        "reply": "17, 12",
    }
    for name, lines in (("a", [line, none, open_]), ("b", [other])):
        (tmp_path / f"{name}.jsonl").write_text(
            "".join(json.dumps(x) + "\n" for x in lines), encoding="utf-8"
        )
    found = pairs(tmp_path)
    assert set(found) == {key_of("q1", "Oslo"), key_of("q2", "17, 12")}
    assert found[key_of("q1", "Oslo")] == {
        "question": "Which town?",
        "expected_answer": "Oslo",
        "accepted_forms": ["the town of Oslo"],
        "reply": "Oslo",
    }
    assert found[key_of("q2", "17, 12")] == {
        "question": "Which town?",
        "expected_answer": NO_ANSWER,
        "reply": "17, 12",
        "note": NOTE,
    }
