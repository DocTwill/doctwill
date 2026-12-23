"""The judge without the service: what is sent, the gate, the draw, the proof, and the grader's use of it."""

import csv
import io
import json
import subprocess
import sys
import urllib.error
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import judge

H1, H2, H3 = "a" * 64, "b" * 64, "c" * 64


def _lists(tmp_path):
    (tmp_path / "manifest.jsonl").write_text(
        json.dumps({"sha256": H1, "url": "https://example.org/a.pdf"})
        + "\n"
        + json.dumps({"file": f"{H2}.dxf", "source": "https://example.org/b"})
        + "\n"
        + json.dumps({"sha256": H3, "title": "no address"})
        + "\n"
    )
    return [tmp_path / "manifest.jsonl"]


def test_only_files_with_a_public_address_are_judged(tmp_path):
    assert judge.public_files(_lists(tmp_path)) == {H1, H2}
    (tmp_path / "list.csv").write_text(f"sha256,url\n{H3},https://example.org/c\n")
    assert judge.public_files([tmp_path]) == {H1, H2, H3}


def _q(**more):
    return {
        "id": "q1",
        "file": f"{H1}.pdf",
        "format": "pdf",
        "language": "en",
        "question": "Which payer has the most patients?",
        "answer": "Medi-Cal",
        "accept": ["Medi-Cal", "Medicaid in California"],
        "answerable": True,
        **more,
    }


def test_the_judge_reads_the_question_the_answer_and_the_reply_only():
    state = judge.state_of(_q(unit=""), "Medi-Cal is the payer")
    assert set(state) == {"question", "expected_answer", "accepted_forms", "reply"}
    assert judge.not_sendable(state, _q()) == ""
    assert judge.not_sendable(judge.state_of(_q(), "DocTwill says Medi-Cal"), _q())
    assert judge.not_sendable(judge.state_of(_q(), f"see {H1[:12]}"), _q())
    assert judge.key_of(state) == judge.key_of(judge.state_of(_q(unit=""), "Medi-Cal is the payer"))
    assert judge.key_of(state) != judge.key_of(judge.state_of(_q(), "Medicare"))


def _panel(tmp_path, replies):
    """A panel of one question per file, with `replies`: (arm, question id, text or None for nothing sent)."""
    questions = [
        _q(),
        _q(id="q2", file=f"{H3}.pdf", question="Which payer is second?", answer="Medicare", accept=[]),
        _q(id="q3", question="Which payer pays nothing?", answer="", accept=[], answerable=False),
    ]
    (tmp_path / "questions.jsonl").write_text("".join(json.dumps(q) + "\n" for q in questions))
    controls, receipts = [], []
    for i, (arm, qid, text) in enumerate(replies):
        controls.append(
            {
                "id": f"r{i}",
                "arm": arm,
                "scope": "known",
                "lane": "sheets",
                "question_id": qid,
                "file": next(q["file"] for q in questions if q["id"] == qid),
                "documents": [next(q["file"] for q in questions if q["id"] == qid)],
                "passages": ["Medi-Cal 51,416 patients"],
                "sent": text is not None,
            }
        )
        if text is not None:
            receipts.append({"id": f"r{i}", "text": text, "finish": "stop"})
    (tmp_path / "control.jsonl").write_text("".join(json.dumps(c) + "\n" for c in controls))
    (tmp_path / "receipts.jsonl").write_text("".join(json.dumps(r) + "\n" for r in receipts))
    return tmp_path


def test_one_question_and_reply_is_asked_once_for_all_readers(tmp_path):
    panel = _panel(
        tmp_path,
        [
            ("doctwill", "q1", "Medi-Cal, 1"),
            ("tika", "q1", "Medi-Cal, 2"),  # the same reply without its passage number
            ("xberg", "q1", "無法判定"),
            ("docling", "q2", "Medicare"),  # no public address
            ("markitdown", "q3", "Medicare"),  # a question without an answer
            ("pymupdf4llm", "q1", None),
        ],
    )
    found, counts, _ = judge.items(panel, [], _lists(tmp_path))
    assert len(found) == 1
    (item,) = found.values()
    assert item["arms"] == ["doctwill", "tika"] and item["requests"] == 2
    assert counts["read by the judge"] == 2 and counts["refusal: code decides"] == 1
    assert counts["no public address: the rules alone"] == 1
    assert (
        counts["question without an answer: code decides"] == 1 and counts["nothing sent: code decides"] == 1
    )


@pytest.mark.parametrize(
    "answer, reply, allowed",
    [
        ("5 ft", "five feet, that is 5 ft", True),
        ("5 ft", "6 ft", False),  # a wrong number
        ("5 ft", "5 m", False),  # a wrong unit
        ("5 ft", "5 ft or 6 ft", False),  # a guess
        ("Medi-Cal", "California's Medicaid programme", True),  # no number: the judge decides
        ("28 July 2015", "the report of 2015-07-28", True),
    ],
)
def test_code_keeps_numbers_units_and_dates(answer, reply, allowed):
    q = _q(answer=answer, accept=[], unit="ft" if "ft" in answer else "", question="How deep is it in feet?")
    assert judge.gate(q, reply) is allowed


TOTAL = {"answer": "2,886.39 MB", "accept": ["2886.39"], "question": "What was the total traffic, in MB?"}
LONGER = {"answer": "59,012 m", "accept": ["59012"], "question": "How much longer is the dike, in metres?"}


@pytest.mark.parametrize(
    "more, reply, allowed",
    [
        (
            {**TOTAL, "unit": "MB"},
            "2886.38563251495",
            True,
        ),  # rounds to it
        (
            {**TOTAL, "unit": "MB"},
            "2886.3956",
            False,
        ),  # a digit changed
        (
            {**LONGER, "unit": "m"},
            "66175 - 7163 = 59012",
            True,
        ),  # its sum shown
        ({**LONGER, "unit": "m"}, "59012 + 7163 = 66175", False),  # a sum
        ({"answer": "-10,6 %", "accept": [], "unit": "%", "language": "fr"}, "-10,6 %", True),
        ({"answer": "-106 %", "accept": [], "unit": "%", "language": "fr"}, "-10,6 %", False),
        ({"answer": "1.234", "accept": [], "unit": "m", "language": "de"}, "1,234", False),  # two readings
        ({"answer": "1,234", "accept": [], "unit": "m"}, "1'234", True),  # an apostrophe groups
        ({"answer": "1.234", "accept": [], "unit": "m"}, "1'234", False),
        ({"answer": "$5", "accept": [], "unit": "USD"}, "US$ 5", True),
        ({"answer": "$5", "accept": [], "unit": "USD"}, "€5", False),  # another currency
        ({"answer": "18.00%", "accept": ["0.18"], "unit": "%"}, "0.18", True),
        ({"answer": "18.00%", "accept": ["0.18"], "unit": "%"}, "0.18 %", False),
        (
            {"answer": "Q3 2019", "accept": ["2019 Q3"], "question": "Which quarter of 2019 was best?"},
            "Q3",
            True,
        ),
        (
            {"answer": "Q3 2019", "accept": ["2019 Q3"], "question": "Which quarter of 2019 was best?"},
            "Q2",
            False,
        ),
    ],
)
def test_the_gate_reads_numbers_as_the_rules_do(more, reply, allowed):
    assert judge.gate(_q(**{"question": "How much was it?", **more}), reply) is allowed


# The gate after the repair of 17 December 2026, on made-up answers and replies: what the judge may decide, and what code
# decides alone.
WARDS = {"answer": "4", "accept": ["four"], "unit": "wards", "question": "How many wards closed in 2033?"}
PAYER = {
    "answer": "the harbour board",
    "accept": ["port authority"],
    "question": "Who paid for the pier in 2033?",
}
OPENS = {"answer": "Q1 2033", "accept": ["first quarter of 2033"], "question": "When does the new line open?"}
COOLER = {"answer": "F20-15D", "accept": [], "question": "Which unit cools the east wing?"}
SIGNED = {"answer": "14 March 2033 in Bergen", "accept": [], "question": "When and where was it signed?"}
MOVED = {"answer": "14 March 2033, 12 wards", "accept": [], "question": "When did it move, with what?"}
SPENT = {"answer": "£7.36 billion", "accept": [], "unit": "GBP", "question": "What was spent in 2033?"}
PLANT = {"answer": "5 MW", "accept": ["5"], "unit": "MW", "question": "What power, in MW, does it have?"}
ROOM = {"answer": "12", "accept": [], "question": "Which room is the laboratory?"}
BAY = {"answer": "7C", "accept": ["bay 7C"], "question": "Which bay holds the pump?"}
CLAUSE = {"answer": "17.204.36", "accept": [], "question": "Which clause covers the stairs?"}
STEEL = {
    "answer": "4410-V2, 2 mm",
    "accept": [],
    "unit": "mm",
    "question": "Which steel is it, and how thick?",
}
JOINTS = {"answer": "574", "accept": ["574 joints"], "question": "How many joints does the frame have?"}
TREE = {"answer": "574", "accept": [], "question": "How old is the oldest tree?"}
WIRE = {"answer": "574 m", "accept": ["574"], "question": "How long is the wire?"}
LEASE = {
    "answer": "574 months",
    "accept": ["574"],
    "unit": "months",
    "question": "How many months does it run?",
}
BOARD = {"answer": "the harbour board", "accept": ["harbour board (574 members)"], "question": "Who paid?"}
SHEETS = {"answer": "C107-C112", "accept": [], "question": "Which sheets show the stairs?"}
STAGE = {"answer": "S3", "accept": [], "question": "Which stage is the project in?"}
STORM = {"answer": "VESNA", "accept": [], "question": "Which storm closed the harbour?"}


@pytest.mark.parametrize(
    "more, reply, allowed",
    [
        # a form without digits lets no number through that nothing explains
        (WARDS, "four wards", True),
        (WARDS, "vier Stationen", True),
        (WARDS, "四間病房", True),
        (WARDS, "quatre services en 2033", True),  # the question names the year
        (WARDS, "5", False),
        (WARDS, "5 wards", False),
        (WARDS, "fünf (5) Stationen", False),
        (WARDS, "14 in 2033", False),
        (PAYER, "die Hafenbehörde", True),
        (PAYER, "in 2033, the council that runs the harbour", True),
        (PAYER, "the council that runs the harbour, with 12 ships", False),
        # a code by other words is for the judge, another code is wrong
        (OPENS, "erstes Quartal 2033", True),
        (OPENS, "the first three months of 2033", True),
        (OPENS, "Q2 2033", False),
        (OPENS, "Q1 or Q2 2033", False),
        (COOLER, "the fan coil F20-15D", True),
        (COOLER, "F21-15D", False),
        (COOLER, "F20-15D2", False),
        # an unexplained code with other letters and other digits: in the place of the right one, or beside it?
        (OPENS, "H2 2033", True),
        (OPENS, "Q1 2033 (Table A3)", True),
        (OPENS, "first quarter of 2033 (Table A3)", True),
        (OPENS, "Q1 2033 (Figure S1)", True),
        (OPENS, "H1 2033", False),
        (COOLER, "F20-15D on sheet D4", True),
        (SHEETS, "C-107 to C-112", True),
        (SHEETS, "C-107 to C-113", False),
        (STEEL, "grade 4410-V2, 2 mm thick", True),
        (STEEL, "4410-W2, 2 mm", False),  # W2 is no W written to the 2 of 2 mm
        (BAY, "bay no. 7", True),
        (BAY, "RM7C", True),
        (BAY, "7D", False),
        (CLAUSE, "17.204.46", False),
        (CLAUSE, "17.204", False),
        (CLAUSE, "A17.204.36", True),
        # letters before the right number, or a number behind the right name: part of it or not?
        (OPENS, "quarter 1 of 2033", True),
        (OPENS, "quarter 2 of 2033", False),
        (STAGE, "stage 3", True),
        (STAGE, "stage 4", False),
        (ROOM, "T12", True),
        (ROOM, "T13", False),
        (STORM, "VESNA-7", True),
        (STORM, "storm 7", False),
        # a date in another writing, with the rest in other words
        (SIGNED, "2033-03-14, in the Norwegian port of that name", True),
        (SIGNED, "14 March 2033", True),
        (SIGNED, "2033-03-15 in Bergen", False),
        (SIGNED, "14 March 2033 or 15 March 2033 in Bergen", False),
        (MOVED, "2033-03-14 mit 12 Stationen", True),
        (MOVED, "2033-03-14 mit 13 Stationen", False),
        # units
        (SPENT, "£7.36 billion in 2033", True),
        (SPENT, "£7.36 billion in 2034", False),
        (PLANT, "5 MW", True),
        (PLANT, "5 mW", False),
        (LEASE, "574 Monate", True),
        (LEASE, "574 Tage", False),
        (WIRE, "574 km", False),
        # a unit that neither the answer nor the question has: forgotten, or wrong?
        (TREE, "574 years", True),
        (JOINTS, "574 km", True),
        (JOINTS, "575 km", False),
        # another number beside the right words
        (BOARD, "the harbour board (575 members)", False),
    ],
)
def test_the_gate_after_the_third_opening(more, reply, allowed):
    assert judge.gate(_q(**more), reply) is allowed


class _Response(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def test_a_call_sends_the_fixed_model_and_retries_when_asked(monkeypatch):
    monkeypatch.setattr(judge.time, "sleep", lambda s: None)
    seen = []

    def opener(request, timeout):
        seen.append(json.loads(request.data))
        if len(seen) == 1:
            raise urllib.error.HTTPError(
                judge.ENDPOINT, 429, "slow down", {"retry-after": "1"}, io.BytesIO(b"")
            )
        answer = {"type": "choice", "choice": "same", "confidence": 0.9, "probabilities": {"same": 0.93}}
        return _Response(
            json.dumps({"model": judge.MODEL, "answers": {judge.NAME: answer}, "usage": {}}).encode()
        )

    out = judge.call({"question": "q", "reply": "r"}, "key", opener=opener)
    assert out["choice"] == "same" and out["probabilities"]["same"] == 0.93
    assert len(seen) == 2 and seen[0]["model"] == "jev-1.14.0"
    assert seen[0]["questions"][judge.NAME] == judge.QUESTION


def test_answers_are_written_as_they_come(tmp_path):
    path = tmp_path / "answers.jsonl"
    done = judge.ask_many(
        {"k1": {"a": 1}, "k2": {"a": 2}}, path, lambda s: {"choice": "same", "n": s["a"]}, 2
    )
    assert done == 2 and judge.read_answers(path)["k2"]["n"] == 2


def _rows(n, rules, gate, p, label=None, arms=("doctwill",)):
    out = []
    for i in range(n):
        row = {
            "key": f"{rules}{gate}{p}{label}{i}{arms}",
            "rules": rules,
            "gate": gate,
            "p_same": p,
            "choice": "same" if p >= 0.5 else "other",
            "format": ["pdf", "xlsx", "dxf"][i % 3],
            "language": ["en", "zh"][i % 2],
            "arms": list(arms),
            "state": {"question": "q", "expected_answer": "a", "accepted_forms": [], "reply": f"r{i}"},
        }
        if label is not None:
            row["label"] = label
        out.append(row)
    return out


def test_the_draw_covers_every_cell_and_spreads_over_formats_and_languages():
    rows = _rows(300, 1, 1, 0.9) + _rows(200, 0, 0, 0.1) + _rows(20, 1, 1, 0.2) + _rows(50, 0, 1, 0.8)
    drawn = judge.draw(rows)
    cells = {c: [r for r in drawn if r["cell"] == c] for c in judge.CELLS}
    assert len(drawn) == 240 and len({r["label_id"] for r in drawn}) == 240
    assert {c: len(v) for c, v in cells.items()} == {
        "both yes": 85,
        "both no": 85,
        "only the rules yes": 20,
        "only the judge yes": 50,
    }
    formats = [r["format"] for r in cells["both yes"]]
    assert (
        max(formats.count(f) for f in ["pdf", "xlsx", "dxf"]) - min(formats.count(f) for f in ("pdf", "xlsx"))
        <= 2
    )
    assert "rules" not in judge.blind(drawn) and "doctwill" not in judge.blind(drawn)


def test_a_drawn_reply_is_judged_as_the_labeller_saw_it_and_read_by_the_fixed_reader():
    state = {
        "question": "Who takes the evidence?",
        "expected_answer": "UK law enforcement",
        "accepted_forms": [],
    }
    old = {**state, "reply": "UK law enforcement | 1"}  # as a reader that missed the bar gave it
    new = {**state, "reply": "UK law enforcement"}
    drawn = [
        {
            "label_id": "L001",
            "question_id": "q1",
            "key": judge.key_of(old),
            "state": old,
            "rules": 0,
            "gate": 0,
            "p_same": 0.4,
            "choice": "other",
            "arms": ["a"],
            "cell": "both no",
            "cell_size": 10,
        }
    ]
    # a checker changed the expected answer after the draw: the proof keeps the one the labeller saw
    questions = {
        "q1": {"id": "q1", "question": "Who takes the evidence?", "answer": "The police", "accept": []}
    }
    answered = {judge.key_of(new): {"probabilities": {"same": 0.97, "other": 0.03}, "choice": "same"}}
    (row,) = judge.as_labelled(drawn, questions, answered)
    assert (row["rules"], row["gate"], row["p_same"], row["choice"], row["read_again"]) == (
        1,
        1,
        0.97,
        "same",
        1,
    )
    assert (row["label_id"], row["cell"], row["cell_size"], row["arms"]) == ("L001", "both no", 10, ["a"])
    assert row["state"] == new
    with pytest.raises(SystemExit):
        judge.as_labelled(drawn, questions, {})


def _labelled(judge_good=True):
    """Labelled replies: the rules miss paraphrases; the judge is right where it is good."""
    rows = (
        _rows(40, 1, 1, 0.95, label=1)
        + _rows(40, 0, 0, 0.05, label=0)
        + _rows(30, 1, 1, 0.3, label=0)  # the rules accept a hedge
        # a paraphrase the rules miss; a poor judge accepts a wrong one as surely as a right one
        + _rows(30, 0, 1, 0.9 if judge_good else 0.95, label=1 if judge_good else 0)
    )
    for i, row in enumerate(rows):
        row["label_id"] = f"L{i:03d}"
        row["cell"] = judge.cell(row)
        row["cell_size"] = {
            "both yes": 400,
            "both no": 400,
            "only the rules yes": 60,
            "only the judge yes": 90,
        }[row["cell"]]
    return rows


def _drawn(qid, reply, expected="Medi-Cal"):
    state = {
        "question": f"Which payer ({qid})?",
        "expected_answer": expected,
        "accepted_forms": [],
        "reply": reply,
    }
    return {"key": judge.key_of(state), "state": state, "question_id": qid}


def test_the_second_draw_leaves_out_every_reply_of_the_first(tmp_path):
    first = tmp_path / "first.jsonl"
    first.write_text(
        "".join(json.dumps(r) + "\n" for r in [_drawn("q1", "Medi-Cal, 1"), _drawn("q2", "Medicare")])
    )
    before = judge.drawn_before([first])
    assert before(_drawn("q1", "Medi-Cal"))  # the same reply, read again without its passage number
    assert before(_drawn("q2", "Medicare", expected="Medicare Advantage"))  # a checker changed the question
    assert not before(_drawn("q2", "Medi-Cal")) and not before(_drawn("q3", "Medicare"))
    assert judge.drawn_before([])(_drawn("q2", "Medicare")) is False
    # a pool smaller than the cap is drawn whole, with the second seed
    pool = _rows(30, 1, 1, 0.9) + _rows(20, 0, 0, 0.1)
    assert len(judge.draw(pool, judge.SIZE, judge.SEEDS[1])) == 50
    assert len(judge.SEEDS) == 2 and judge.SEEDS[1] != judge.SEED


def _judge_main(tmp_path, command, *args):
    script = str(HERE / "judge.py")
    panel, folder = str(tmp_path / "panel"), str(tmp_path / "j")
    return subprocess.run(
        [sys.executable, "-I", script, command, panel, "--judge", folder, *args],
        capture_output=True,
        text=True,
        check=False,
    )


def test_there_is_no_third_draw_and_the_sample_stays_away_from_the_labeller(tmp_path):
    labels = tmp_path / "labels2"
    done = _judge_main(
        tmp_path,
        "draw",
        "--labels",
        str(labels),
        "--sample",
        str(tmp_path / "d" / "sample.jsonl"),
        "--exclude",
        str(tmp_path / "a.jsonl"),
        str(tmp_path / "b.jsonl"),
    )
    assert done.returncode != 0 and "no third round" in done.stderr
    done = _judge_main(
        tmp_path,
        "draw",
        "--labels",
        str(labels),
        "--sample",
        str(labels / "sample.jsonl"),
        "--exclude",
        str(tmp_path / "a.jsonl"),
    )
    assert done.returncode != 0 and "outside the labeller's folder" in done.stderr


def test_a_proof_refuses_a_grader_changed_after_the_draw(tmp_path):
    assert judge.grader_hash() == judge.grader_hash() and len(judge.grader_hash()) == 64
    (tmp_path / "d").mkdir()
    (tmp_path / "d" / "draw.json").write_text(json.dumps({"grader": "0" * 64}))
    done = _judge_main(
        tmp_path,
        "prove",
        "--labels",
        str(tmp_path / "labels2"),
        "--sample",
        str(tmp_path / "d" / "sample.jsonl"),
    )
    assert done.returncode != 0 and "the grader changed after the draw" in done.stderr


def test_the_proof_says_no_difference_found_with_its_replies_and_interval():
    md = judge.proof_md(judge.prove(_labelled(True)), {})
    assert "| doctwill |" in md and "no difference found (" in md and " replies, " in md
    rows = _labelled(True)
    for row in rows[:60]:
        row["arms"] = ["tika"]
    for row in rows:
        if row["arms"] == ["tika"] and row["label"] == 0:
            row["gate"], row["p_same"] = 1, 0.99
    md = judge.proof_md(judge.prove(rows), {})
    tika = next(line for line in md.splitlines() if line.startswith("| tika |"))
    assert "| difference found (" in tika


def test_a_good_judge_gives_the_main_number_and_a_poor_one_does_not():
    good = judge.prove(_labelled(True))
    assert 0.3 < good["threshold"] <= 0.9 and good["main"] == "judge"
    assert good["graders"]["judge"]["agreement"] == 1.0 and good["graders"]["rules"]["agreement"] < 1.0
    poor = judge.prove(_labelled(False))
    assert poor["main"] == "rules"


def test_a_judge_that_favours_one_reader_is_found():
    rows = _labelled(True)
    for row in rows[:60]:
        row["arms"] = ["tika"]
    for row in rows:
        if row["arms"] == ["tika"] and row["label"] == 0:
            row["gate"], row["p_same"] = 1, 0.99  # accepts every wrong reply of one reader
    out = judge.prove(rows)
    assert out["graders"]["judge"]["unequal"]["tika"]["unequal"] and out["main"] == "rules"


def test_the_grader_puts_the_proven_judge_beside_the_rules(tmp_path):
    panel = _panel(
        tmp_path,
        [
            ("doctwill", "q1", "California's Medicaid programme, 1"),
            ("tika", "q1", "Medi-Cal or Medicare, 1"),
            ("xberg", "q2", "Medicare, 1"),
        ],
    )
    folder = tmp_path / "judge"
    folder.mkdir()
    lists = _lists(tmp_path)
    found, _, _ = judge.items(panel, [], lists)
    p = {"California's Medicaid programme": 0.97, "Medi-Cal or Medicare": 0.05}
    with (folder / "answers.jsonl").open("w") as f:
        for key, item in found.items():
            same = p[item["state"]["reply"]]
            answer = {"choice": "same" if same > 0.5 else "several", "probabilities": {"same": same}}
            f.write(json.dumps({"key": key, **answer}) + "\n")
    (folder / "proof.json").write_text(
        json.dumps({"threshold": 0.5, "main": "judge", "why": ["it agrees better"]})
    )
    subprocess.run(
        [
            sys.executable,
            str(HERE / "grade.py"),
            str(panel),
            "--judge",
            str(folder),
            "--lists",
            *map(str, lists),
        ],
        check=True,
        capture_output=True,
    )
    with (panel / "graded.csv").open() as f:
        graded = {r["arm"]: r for r in csv.DictReader(f)}
    assert (graded["doctwill"]["correct"], graded["doctwill"]["judge_correct"]) == ("0", "1")  # a paraphrase
    assert (graded["tika"]["correct"], graded["tika"]["judge_correct"]) == ("1", "0")  # two answers
    assert graded["xberg"]["judge"] == "rules alone: no public address"
    with (panel / "differ.csv").open() as f:
        assert {r["arm"] for r in csv.DictReader(f)} == {"doctwill", "tika"}
    assert "Main number: **the judge**" in (panel / "answers.md").read_text()


def _graded(folder):
    with (folder / "graded.csv").open(newline="") as f:
        return list(csv.DictReader(f))


def _makers_table(tmp_path, files=(f"{H1}.pdf", f"{H3}.pdf")):
    """A table of makers as benchmarks/claims/makers.py writes it (save()), for `files`: its makers.jsonl."""
    import grade_frozen

    rows = [
        {"file": f, "format": "pdf", "split": "held", "maker": f"maker {i}", "basis": "host"}
        for i, f in enumerate(files)
    ]
    grade_frozen.makers_rule().save(tmp_path / "makers", rows)
    return tmp_path / "makers" / "makers.jsonl"


def _frozen_run(*args):
    return subprocess.run(
        [sys.executable, "-I", str(HERE / "grade_frozen.py"), *map(str, args)],
        capture_output=True,
        text=True,
        check=False,
    )


def test_the_frozen_grader_is_run_only_as_frozen_and_writes_what_grade_py_writes_itself(
    tmp_path, monkeypatch
):
    import grade_frozen

    assert judge.grader_hash() == grade_frozen.FROZEN  # grade.py is still the grader frozen on 17 December
    conditions = (HERE.parent / "claims/CONDITIONS-040.md").read_text()
    assert f"hash is now `{grade_frozen.FROZEN}`" in conditions
    monkeypatch.setattr(grade_frozen.judge, "grader_hash", lambda: "0" * 64)
    with pytest.raises(SystemExit, match="not the frozen grader"):
        grade_frozen.frozen()
    # A panel whose every request was sent: grade.py writes it itself, and the runner writes the same bytes.
    replies = [("doctwill", "q1", "Medi-Cal, 1"), ("tika", "q2", "Medicare, 1"), ("xberg", "q1", "無法判定")]
    own, runner = tmp_path / "own", tmp_path / "runner"
    for folder in (own, runner):
        folder.mkdir()
        _panel(folder, replies)
    table = _makers_table(tmp_path)
    subprocess.run(
        [sys.executable, str(HERE / "grade.py"), str(own), "--makers", str(table)],
        check=True,
        capture_output=True,
    )
    assert _frozen_run(runner, "--makers", table).returncode == 0
    tables = sorted(p.name for p in own.glob("*.csv"))
    assert "graded.csv" in tables and tables == sorted(p.name for p in runner.glob("*.csv"))
    for name in tables:
        assert (own / name).read_bytes() == (runner / name).read_bytes(), name


def test_the_frozen_grader_writes_a_panel_with_a_refused_request_and_proves_grade_py_s_own_verdicts(tmp_path):
    """grade.py's save() takes the first row's columns; a request never sent is refused and has no `cited_ok`."""
    replies = [("doctwill", "q1", None), ("tika", "q1", "Medi-Cal, 1"), ("xberg", "q2", "Medicare, 1")]
    itself, runner = tmp_path / "itself", tmp_path / "runner"
    for folder in (itself, runner):
        folder.mkdir()
        _panel(folder, replies)
    alone = subprocess.run(
        [sys.executable, str(HERE / "grade.py"), str(itself)], capture_output=True, text=True, check=False
    )
    assert alone.returncode != 0 and "cited_ok" in alone.stderr  # grade.py alone cannot write this panel
    table = _makers_table(tmp_path)
    assert _frozen_run(runner, "--makers", table).returncode == 0
    graded = _graded(runner)
    assert len(graded) == 3 and {r["arm"] for r in graded} == {"doctwill", "tika", "xberg"}
    assert [r["cited_ok"] for r in graded if r["arm"] == "doctwill"] == [""]
    proved = _frozen_run("--prove", runner, "--makers", table)
    assert proved.returncode == 0, proved.stderr
    assert "graded.csv: 3 rows and summary.csv: " in proved.stdout
    assert "value for value those that grade.py itself computes (its save() stopped)" in proved.stdout
    # The proof has teeth: one verdict changed by hand is found.
    rows = graded
    rows[1]["correct"] = "1" if rows[1]["correct"] != "1" else "0"
    with (runner / "graded.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)
    wrong = _frozen_run("--prove", runner, "--makers", table)
    assert (
        wrong.returncode != 0 and "row 2 of graded.csv differs from grade.py's own in correct" in wrong.stderr
    )
    # And in summary.csv: a count changed by hand is found too.
    assert _frozen_run(runner, "--makers", table).returncode == 0
    with (runner / "summary.csv").open(newline="") as f:
        summary = list(csv.DictReader(f))
    summary[0]["questions"] = str(int(summary[0]["questions"]) + 1)
    with (runner / "summary.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(summary[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(summary)
    wrong = _frozen_run("--prove", runner, "--makers", table)
    assert (
        wrong.returncode != 0
        and "row 1 of summary.csv differs from grade.py's own in questions" in wrong.stderr
    )


def test_the_runner_checks_panel_py_and_judge_py_against_the_bytes_that_the_frozen_grader_uses(monkeypatch):
    """Round 5 of the review (17 December 2026): grade.py takes panel.py's reading of the questions and
    judge.py's reading of the answers and of the public files as it runs; their bytes are frozen with it."""
    import hashlib

    import grade_frozen

    conditions = (HERE.parent / "claims/CONDITIONS.md").read_text()
    for name, sha in grade_frozen.FROZEN_FILES.items():
        assert hashlib.sha256((HERE / name).read_bytes()).hexdigest() == sha and f"`{sha}`" in conditions
    grade_frozen.frozen()
    monkeypatch.setitem(grade_frozen.FROZEN_FILES, "panel.py", "0" * 64)
    with pytest.raises(SystemExit, match="panel.py is not the one that the frozen grader uses"):
        grade_frozen.frozen()


def test_every_panel_is_graded_with_the_one_table_of_makers_that_makers_py_wrote(tmp_path):
    """Round 5 of the review (17 December 2026, before any held-out score): one table of makers for every
    panel; a question about a file that it does not name, or with a maker of its own that says otherwise, stops the
    runner, which says only how many."""
    import grade_frozen

    panel = tmp_path / "panel"
    panel.mkdir()
    _panel(panel, [("doctwill", "q1", "Medi-Cal, 1")])
    table = _makers_table(tmp_path)
    assert grade_frozen.one_table([str(panel), "--makers", str(table)]) == 3
    for argv, why in (
        ([str(panel)], "give --makers once"),
        ([str(panel), "--makers", str(table), str(table)], "give --makers once"),
        ([str(panel), "--makers", str(tmp_path / "other.jsonl")], "give --makers once"),
    ):
        with pytest.raises(SystemExit, match=why):
            grade_frozen.one_table(argv)
    (table.parent / "makers.jsonl").write_text(table.read_text().replace("maker 0", "maker 9"))
    with pytest.raises(SystemExit, match="is not the one that makers.py wrote"):
        grade_frozen.one_table([str(panel), "--makers", str(table)])
    few = _makers_table(tmp_path / "few", [f"{H1}.pdf"])
    with pytest.raises(
        SystemExit, match=r"^1 of the 3 questions ask about a file that .* does not name, and 0 carry"
    ):
        grade_frozen.one_table([str(panel), "--makers", str(few)])
    table = _makers_table(tmp_path / "again")
    natural = tmp_path / "natural.jsonl"
    natural.write_text(json.dumps(_q(id="n1", maker="somebody else")) + "\n")
    with pytest.raises(SystemExit, match="0 of the 4 questions ask .* and 1 carry a maker of their own"):
        grade_frozen.one_table([str(panel), "--natural", str(natural), "--makers", str(table)])
    natural.write_text(
        json.dumps(_q(id="n1", maker="maker 0")) + "\n"
    )  # its own maker, the same as the table's
    assert grade_frozen.one_table([str(panel), "--natural", str(natural), "--makers", str(table)]) == 4


def test_the_runner_takes_each_option_once_and_whole_and_passes_on_only_what_it_read(tmp_path):
    """Round 5 of the review (17 December 2026): grade.py takes the last of an option given twice and a
    prefix for a whole option, so `--makers ONE --makers OLD` or `--mak OLD` graded with the old table."""
    import grade_frozen

    table = str(_makers_table(tmp_path))
    assert grade_frozen.checked(["OUT", "--natural", "a", "b", f"--makers={table}", "--final"]) == [
        "OUT",
        "--natural",
        "a",
        "b",
        "--final",
        "--makers",
        table,
    ]
    for argv, why in (
        (
            ["OUT", "--makers", table, "--makers", "old.jsonl"],
            "none unknown or shortened, --makers given twice",
        ),
        (["OUT", "--makers", table, "--mak", "old.jsonl"], "--mak unknown or shortened, none given twice"),
        (["OUT", "--natural", "a", "--makers", table, "--natural", "b"], "--natural given twice"),
        (["OUT", "--makers", table, "--other"], "--other unknown or shortened"),
    ):
        with pytest.raises(SystemExit, match=why):
            grade_frozen.checked(argv)
    panel = tmp_path / "panel"
    panel.mkdir()
    _panel(panel, [("doctwill", "q1", "Medi-Cal, 1")])
    old = tmp_path / "old.jsonl"
    old.write_text(json.dumps({"file": f"{H1}.pdf", "maker": "somebody else"}) + "\n")
    for args in (("--makers", table, "--makers", old), ("--makers", table, "--mak", old)):
        for prove in ((), ("--prove",)):
            done = _frozen_run(*prove, panel, *args)
            assert (
                done.returncode != 0
                and "once and whole" in done.stderr
                and not (panel / "graded.csv").exists()
            )


def test_the_runner_stops_where_graded_csv_gives_a_file_another_maker_than_the_one_table(
    tmp_path, monkeypatch
):
    """After grading, and after the proof, each row of graded.csv names its file's maker in the one table."""
    import grade_frozen

    panel = tmp_path / "panel"
    panel.mkdir()
    _panel(panel, [("doctwill", "q1", "Medi-Cal, 1"), ("tika", "q2", "Medicare, 1")])
    table = _makers_table(tmp_path)
    assert _frozen_run(panel, "--makers", table).returncode == 0
    argv = [str(panel), "--makers", str(table)]
    grade_frozen.same_makers(argv)  # as graded
    graded = _graded(panel)
    graded[1]["maker"] = "somebody else"
    with (panel / "graded.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(graded[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(graded)
    bad = (panel / "graded.csv").read_bytes()
    with pytest.raises(
        SystemExit, match="row 2 of graded.csv gives its file another maker than makers.py's one table"
    ):
        grade_frozen.same_makers(argv)
    # the runner itself stops after grading: here grade.py is replaced by one that writes that graded.csv
    monkeypatch.setattr(sys, "argv", list(sys.argv))
    monkeypatch.setattr(grade_frozen.grade, "save", grade_frozen.grade.save)
    monkeypatch.setattr(grade_frozen.grade, "main", lambda: (panel / "graded.csv").write_bytes(bad))
    with pytest.raises(SystemExit, match="row 2 of graded.csv gives its file another maker"):
        grade_frozen.run(argv)


def test_the_runner_refuses_a_value_that_begins_with_a_dash_and_another_table_of_makers_for_the_final_panels(
    tmp_path, monkeypatch
):
    """Round 5 of the review (17 December 2026): grade.py could read a value that begins with a dash as an option;
    the final panels are graded with the one table of makers that CONDITIONS.md records, by the hash of its rows."""
    import grade_frozen

    with pytest.raises(SystemExit, match="no value that begins with a dash: 1 given"):
        grade_frozen.checked(["OUT", "--receipts=-r"])
    panel = tmp_path / "panel"
    panel.mkdir()
    _panel(panel, [("doctwill", "q1", "Medi-Cal, 1")])
    table = _makers_table(tmp_path)
    assert grade_frozen.one_table([str(panel), "--makers", str(table)]) == 3
    with pytest.raises(SystemExit, match="is not the table of makers recorded in CONDITIONS.md"):
        grade_frozen.one_table([str(panel), "--makers", str(table), "--final"])
    record, _ = grade_frozen.makers_rule().load(table.parent)
    monkeypatch.setattr(grade_frozen, "MAKERS_ROWS", record["makers"])
    assert grade_frozen.one_table([str(panel), "--makers", str(table), "--final"]) == 3
