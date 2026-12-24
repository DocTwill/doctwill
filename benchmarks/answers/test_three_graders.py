"""three_graders.py on made-up replies and votes; nothing is asked."""

import concurrent.futures
import io
import json
import sys
import threading
import urllib.error
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from three_graders import NO_ANSWER, NOTE, Limit, clean, join, key_of, pairs, patient, two_of_three


@pytest.mark.parametrize(
    ("reply", "passages", "answer"),
    [
        ("2000, 5", 8, "2000"),
        ("New York, 2239, 5", 7, "New York, 2239"),
        ("Oslo, 2, 4", 6, "Oslo, 2"),
        ("5, 3, 7", 8, "5, 3"),
        ("Oslo, 片段 1、片段 2", 8, "Oslo"),
        ("Oslo (片段 3, 2)", 8, "Oslo"),
        ("Oslo, 片段 12", 8, "Oslo"),
        ("Oslo (passages 2 and 5)", 8, "Oslo"),
        ("Oslo (5, 3)", 8, "Oslo"),
        ("3, 5", 1, "3, 5"),
        ("分機151，編號5", 1, "分機151"),
        ("Arial, 9; 6", 10, "Arial, 9"),
        ("42,5", 8, "42,5"),
        ("42,5, 3", 8, "42,5"),
        ("459，1", 3, "459"),
        ("11, 12", 1, "11, 12"),
        ("11, 12, 1", 1, "11, 12"),
        ("44人（片段3）", 3, "44人"),
        ("Oslo\n片段編號：1", 5, "Oslo"),
        ("“x” (4, 5)", 8, "“x”"),
        ("109件、片段1", 5, "109件"),
        ("15天，片段10", 1, "15天"),
        ("NumPy, 19, 片段 1, 2", 6, "NumPy, 19"),
        ("Iraq, 2, 片段 3", 6, "Iraq, 2"),
        ("Horizon 2020. [2, 1]", 3, "Horizon 2020."),
        ("50, 51 (1)", 4, "50, 51"),
        ("Rosas (1). [3, 1]", 5, "Rosas (1)."),
        ("a price (17)", 5, "a price (17)"),
        ("5 (fragmentos 1, 2, 3, 4, 5)", 6, "5"),
        ("答案：協會，片段編號：2", 1, "協會"),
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


def refusal(code):
    return urllib.error.HTTPError("https://example.org", code, "", {}, io.BytesIO(b"no"))


def test_at_the_limit_the_waits_double_up_to_128_seconds_and_go_on_at_128(tmp_path):
    waits, left = [], [13]
    limit = Limit(waits.append)

    def call():
        left[0] -= 1
        if left[0] >= 0:
            raise refusal(429)
        return "answer"

    assert patient(call, tmp_path / "PAUSE", limit) == "answer"
    assert waits == [1, 2, 4, 8, 16, 32, 64, 128, 128, 128, 128, 128, 128]
    # After an answer the next wait is one second again.
    left[0], waits[:] = 2, []
    assert patient(call, tmp_path / "PAUSE", limit) == "answer"
    assert waits == [1, 2]


def test_a_thousand_refusals_do_not_end_the_waiting(tmp_path):
    waits, left = [], [1000]

    def call():
        left[0] -= 1
        if left[0] >= 0:
            raise refusal(429)
        return "answer"

    assert patient(call, tmp_path / "PAUSE", Limit(waits.append)) == "answer"
    assert len(waits) == 1000 and set(waits[7:]) == {128}


def test_at_the_limit_one_request_tries_and_the_others_wait(tmp_path):
    waits, lock, state = [], threading.Lock(), {"under way": 0, "most": 0, "asked": 0}
    all_sent, refused_once = threading.Barrier(6, timeout=10), threading.Semaphore(0)

    class Counted(Limit):
        def leave(self, tried, reached):
            super().leave(tried, reached)
            if not tried and reached:
                refused_once.release()

    def sleep(seconds):
        if not waits:  # a second is long enough for the refusals of all six
            assert all(refused_once.acquire(timeout=10) for _ in range(6))
        waits.append(seconds)

    limit = Counted(sleep)

    def call():
        with lock:
            state["asked"] += 1
            first = state["asked"] <= 6
            state["under way"] += not first
            if not first and state["asked"] <= 10:
                state["most"] = max(state["most"], state["under way"])
            refused = state["asked"] <= 10
        if first:
            all_sent.wait()  # six are under way when the limit is reached
        with lock:
            state["under way"] -= not first
        if refused:
            raise refusal(429)
        return "answer"

    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        asked = [pool.submit(patient, call, tmp_path / "PAUSE", limit) for _ in range(6)]
        got = [one.result(20) for one in asked]
    assert got == ["answer"] * 6
    # Six refusals at once are one refusal, and only the one that tries makes the wait longer.
    assert waits == [1, 2, 4, 8, 16]
    assert state["most"] == 1


def test_a_fault_of_one_request_does_not_hold_the_others(tmp_path):
    waits, limit, faults = [], None, [ConnectionResetError(), refusal(503), KeyError("candidates")]
    limit = Limit(waits.append)

    def call():
        if faults:
            assert limit.seconds == 0
            raise faults.pop(0)
        return "answer"

    assert patient(call, tmp_path / "PAUSE", limit) == "answer"
    assert waits == [1, 2, 4]


def test_a_wrong_request_ends_the_run_and_lets_the_others_go(tmp_path):
    limit = Limit(lambda seconds: None)
    limit.leave(False, True)

    def call():
        raise refusal(400)

    with pytest.raises(SystemExit, match="HTTP 400"):
        patient(call, tmp_path / "PAUSE", limit)
    assert not limit.trying
