"""The grader on invented replies: right ones must count, wrong ones must not."""

import math
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import grade
import panel


@pytest.mark.parametrize(
    "text, answer, cited, refused",
    [
        ("64.29%, 1", "64.29%", [1], False),
        ("64.29%，1。", "64.29%", [1], False),
        ("無法判定", "", [], True),
        ("无法判定。", "", [], True),
        ("", "", [], True),
        ("0, 34733; 1, 2", "0, 34733", [1, 2], False),
        ("答案：九號，片段2", "九號", [2], False),
        ("Floor 3", "Floor 3", [], False),
        ("3", "3", [], False),
        ("2, 1", "2", [1], False),
        ("Section 2 [2]", "Section 2", [2], False),
        ("Uses and Seasons Screen (1)", "Uses and Seasons Screen", [1], False),
        ("4,271, 1", "4,271", [1], False),
        ("A, B, 3", "A, B", [3], False),
        ("Answer: 12 片段 3", "12", [3], False),
        (
            "UK law enforcement (generally the police) | 1",
            "UK law enforcement (generally the police)",
            [1],
            False,
        ),
        ("Telemetry ｜ 2", "Telemetry", [2], False),
        ("按患者報告數據。 1", "按患者報告數據", [1], False),
        ("etc.)。1", "etc.)", [1], False),
        ("managed care health plans.\n2, 1", "managed care health plans", [2, 1], False),
        ("Fire Station No. 3", "Fire Station No. 3", [], False),
        ("Section 34.1", "Section 34.1", [], False),
    ],
)
def test_reading_a_reply(text, answer, cited, refused):
    assert grade.read_reply(text) == (answer, cited, refused)


RIGHT = [
    ("64.29%", ["64.29%", "64.29"], ""),
    ("64.290 %", ["64.29%"], ""),
    ("4271", ["4,271"], ""),
    ("9 in", ["9 inches"], ""),
    ("228.6 mm", ["9 inches"], ""),
    ("2 feet (24 inches)", ["2 feet"], ""),
    ("33,200,000", ["33.2 million"], ""),
    ("July 20, 2016", ["20 July 2016"], ""),
    ("2016年7月20日", ["20 July 2016"], ""),
    ("142人次", ["142"], ""),
    ("共142人次", ["142 人次"], ""),
    ("The prevalence was 64.29%", ["64.29%"], ""),
    ("ADATUM ELECTRONICS", ["Adatum Electronics"], ""),
    ("國立美和技術學院", ["美和技術學院"], ""),
    ("Yes", ["yes"], ""),
    ("7,106 in 2019", ["7,106"], "How many discharges were there in 2019?"),
    ("0.7", ["≤0.7", "0.7 or less", "0.7"], ""),
    ("$200.93", ["200.93"], ""),
    ("US$3.5 billion", ["3.5 billion US dollars"], ""),
    ("59012 公尺", ["59,012公尺"], ""),
    ("80 per cent", ["80%"], ""),
    ("−4.5 °C", ["-4.5°C"], ""),
]

WRONG = [
    ("64.3%", ["64.29%", "64.29"], ""),
    ("64.29% and 24.14%", ["64.29%"], ""),
    ("9 mm", ["9 inches"], ""),
    ("2013–2014", ["2013"], ""),
    ("June 20, 2016", ["20 July 2016"], ""),
    ("No", ["yes"], ""),
    ("Tent Pad", ["Privy and Tent Pad", "Privy, Tent Pad"], ""),
    ("9", ["9.5%"], ""),
    ("95", ["9.5"], ""),
    ("142", ["1,420"], ""),
    ("3.5 billion", ["3.5 million"], ""),
    ("Adatum", ["Adatum Electronics"], ""),
    ("美和", ["美和技術學院"], ""),
    ("20 July 2015", ["20 July 2016"], ""),
    ("", ["64.29%"], ""),
]


@pytest.mark.parametrize("reply, forms, question", RIGHT)
def test_right_answers_count(reply, forms, question):
    assert grade.matches(reply, forms, question)


@pytest.mark.parametrize("reply, forms, question", WRONG)
def test_wrong_answers_do_not(reply, forms, question):
    assert not grade.matches(reply, forms, question)


def asked(answer, accept=(), question="", unit="", language="en", **more):
    return {
        "id": "q3",
        "file": "a.xlsx",
        "format": "xlsx",
        "type": "table cell",
        "question": question,
        "answer": answer,
        "accept": list(accept),
        "unit": unit,
        "language": language,
        "evidence": [],
        "answerable": True,
        **more,
    }


TOTAL = asked("2,886.39 MB", ["2886.39"], "What was the total traffic of the two hotspots, in MB?", "MB")
FINER = asked("2,886.39 km", ["2886.3856"], "How long is the network?", "km")
SHARE = asked("54.3%", ["54.35%"], "What share of the patients is on Medi-Cal?", "%")

# The last round of repairs, each with the near misses that must stay wrong: a digit changed, a neighbouring row, the
# right number with the wrong unit, the sum instead of the part.
ROUNDED = [
    (TOTAL, "2886.38563251495", True),  # more digits, rounding to the answer
    (TOTAL, "2886.3956", False),  # a digit changed
    (TOTAL, "2868.3856", False),  # a neighbouring row
    (TOTAL, "1443.195", False),  # one hotspot: the part instead of the sum
    (FINER, "2886.3856 mi", False),  # the right number with the wrong unit
    (FINER, "2886.386 km", True),  # fewer digits than a finer form, as many as the answer needs
    (FINER, "2886.4 km", False),  # fewer digits than the answer
    (asked("64.29%", ["64.29"], unit="%"), "64.3%", False),
    (asked("59,012", unit="people"), "59012.4", False),  # a count is exact
    (asked("34.1", question="Which section covers drainage?"), "34.12", False),  # so is a code
    (SHARE, "54.35%", True),
    (SHARE, "54.34%", False),  # rounds to the answer, but a finer form says 54.35
]

LENGTH = "How much longer is the dike than the revetment, in metres?"
WORKING = [
    (asked("59,012 m", ["59012"], LENGTH, "m"), "66175 - 7163 = 59012", True),
    (asked("59,012 m", ["59012"], LENGTH, "m"), "66175 - 7163 = 59002", False),  # a digit changed
    (asked("59,012 m", ["59012"], LENGTH, "m"), "66175 - 7136 = 59039", False),  # a neighbouring row
    (asked("59,012 m", ["59012"], LENGTH, "m"), "66175 - 7163 = 59012 ft", False),  # the wrong unit
    (asked("7,163 m", ["7163"], LENGTH, "m"), "59012 + 7163 = 66175", False),  # the sum instead of the part
    (asked("59,012 m", ["59012"], LENGTH, "m"), "66175 and 59012", False),  # no sum: two numbers
]

QUARTER = asked(
    "Q3 2019",
    ["2019 Q3", "third quarter 2019"],
    "In which quarter of 2019 did the bank expect to raise its rate?",
)
PART = asked("12 of 30 patients", question="Of the 30 patients, how many had pulp stones?")
HEAVIEST = asked(
    "Parcel B, 5 kg in 2019",
    question="Which parcel was the heaviest in 2019, and what did it weigh?",
    unit="kg",
)
SEVERAL = [
    (QUARTER, "Q3", True),  # 2019 is the question's own number
    (QUARTER, "third quarter", True),
    (QUARTER, "Q2", False),  # a neighbouring row
    (QUARTER, "Q3 2018", False),  # a digit changed
    (QUARTER, "2019", False),
    (PART, "12 patients", True),
    (PART, "30 patients", False),  # the whole instead of the part
    (PART, "13 patients", False),
    (asked("12 patients", question="Were there 12 or 13 patients in the trial?"), "13 patients", False),
    (HEAVIEST, "Parcel B, 5 kg", True),
    (HEAVIEST, "Parcel B, 5 lb", False),  # the right number with the wrong unit
    (HEAVIEST, "Parcel C, 5 kg", False),  # a neighbouring row
    # a form of numbers alone keeps them all: the question's own years may be the answer
    (asked("2013–2014", question="Was the programme run in 2013 or in 2014?"), "2013", False),
]

FRENCH = [
    (asked("3 355", unit="ventes", language="fr"), "3355", True),
    (asked("3 355", unit="ventes", language="fr"), "3\u00a0355", True),  # no-break space
    (asked("3 355", unit="ventes", language="fr"), "3\u202f355", True),  # narrow no-break space
    (asked("3 355", unit="ventes", language="fr"), "page 3, 355", False),  # two numbers
    (asked("page 3, 355 unités", language="fr"), "3 355", False),  # one number for a list of two
    (asked("3,355 sales", unit="sales"), "3 355", False),  # English groups no thousands with a space
    (asked("33 555", unit="m", language="fr"), "3 3555", False),  # a group has exactly three digits
    (asked("-10,6 %", unit="%", language="fr"), "-10,6 %", True),
    (asked("-10,6 %", unit="%", language="fr"), "-10.6%", True),  # a point stays a decimal point
    (asked("-106 %", unit="%", language="fr"), "-10,6 %", False),
    (asked("-106 %", unit="%"), "-10,6 %", False),
    (asked("1,234", unit="m"), "1234", True),
    (asked("1,234", unit="m"), "1.234", False),
    (asked("1,234", unit="m", language="fr"), "1234", False),  # decided by the question's language
    (asked("1,234", unit="m", language="fr"), "1,234", True),
    (asked("1,234", unit="m", language="fr"), "1.234", True),
    (asked("1 234,5", unit="m", language="de"), "1234,5", True),
]

GERMAN = asked("1.234,56", unit="m", language="de")
MILLION = asked("1.234.567", unit="m", language="de")
GROUPS = [
    # a point groups three digits when a decimal comma or another group follows
    (GERMAN, "1234,56", True),
    (GERMAN, "1 234,56", True),
    (GERMAN, "1.234,56", True),
    (GERMAN, "1234.56", True),  # a point after four digits stays a decimal point
    (GERMAN, "1.234,65", False),  # a digit changed
    (GERMAN, "1.234", False),  # a part of it
    (MILLION, "1234567", True),
    (MILLION, "1 234 567", True),
    (MILLION, "1.234,567", False),
    # "1.234" alone has two readings: a form settles which, else only the same writing agrees
    (asked("1.234", unit="m", language="de"), "1.234", True),
    (asked("1.234", unit="m", language="de"), "1,234", False),
    (asked("1.234", unit="m", language="de"), "1234", False),
    (asked("1.234", ["1234"], unit="m", language="de"), "1.234", True),
    (asked("1.234", ["1234"], unit="m", language="de"), "1234", True),
    (asked("1.234", ["1234"], unit="m", language="de"), "1,234", False),
    (asked("1.234 Patienten", ["1 234"], unit="Patienten", language="de"), "1234 Patienten", True),
    (asked("1.234", ["1,234"], unit="m", language="de"), "1,234", True),
    (asked("1.234", ["1,234"], unit="m", language="de"), "1234", False),
    (asked("1.234", unit="m"), "1234", False),  # in English a point is a decimal point
    # an apostrophe groups three digits in every language
    (asked("1,234", unit="m"), "1'234", True),
    (asked("1,234", unit="m"), "1\u2019234", True),
    (asked("1234.56", unit="m"), "1'234.56", True),
    (asked("1 234,5", unit="m", language="fr"), "1'234,5", True),
    (asked("1.234", unit="m"), "1'234", False),  # the same words, another number
    (asked("510", unit="m"), "5'10\"", False),  # feet and inches
    (asked("12600", unit="m"), "12' 600", False),
    (asked("12600", unit="m"), "12'600", True),
    (asked("-4.5 °C", unit="°C"), "4.5 °C", False),  # the same words without the sign
]

DENIED = asked("18.00%", ["0.18"], "What share of the claims were denied?", "%")
BARE = [
    (DENIED, "0.18", True),  # another way to write the answer, bare as the form gives it
    (DENIED, "18%", True),
    (DENIED, "0.18 %", False),  # that other way with the unit is another value
    (DENIED, "0.18 kg", False),
    (DENIED, "0.81", False),
]

FEE = "What is the entry fee?"
MONEY = [
    (asked("$5", unit="USD", question=FEE), "US$ 5", True),
    (asked("$5", unit="USD", question=FEE), "€5", False),  # another currency
    (asked("$5", unit="USD", question=FEE), "A$5", False),
    (asked("$5", unit="USD", question=FEE), "5", False),  # no unit, and the question names none
    (asked("$5", ["5 dollars"], unit="AUD", question="What is the entry fee in $?"), "5", True),
    (asked("$5", ["5 dollars"], unit="USD", question="What is the entry fee, in €?"), "5", False),
    # a sign of two currencies of the table names neither
    (
        asked(
            "$5",
            ["5 dollars"],
            unit="USD",
            question="What is the entry fee in $?",
            locator="columns CAD and USD",
        ),
        "5",
        False,
    ),
]


@pytest.mark.parametrize("q, text, right", ROUNDED + WORKING + SEVERAL + FRENCH + GROUPS + BARE + MONEY)
def test_the_last_repairs_and_their_near_misses(q, text, right):
    assert bool(grade.rules_verdict(q, text)[0]) is right


def test_a_number_carries_the_digits_it_shows():
    (q,) = grade.quantities("33.2 million")
    assert math.isclose(q.value, 33.2e6) and math.isclose(q.step, 1e5) and (q.decimals, q.shown) == (1, 33.2)
    assert [x.value for x in grade.quantities("3 355 et -10,6 %", comma=True)] == [3355, -10.6]
    assert [x.value for x in grade.quantities("3 355 et -10,6 %")] == [3, 355, -10, 6]
    assert grade.working("66175 - 7163 = 59012") == ("66175 - 7163 ", " 59012")
    assert [x.value for x in grade.quantities("1.234,56 und 1.234.567", comma=True)] == [1234.56, 1234567]
    (two,) = grade.quantities("1.234", comma=True)
    assert two.writing and math.isnan(two.value)  # no form settles it
    assert [x.value for x in grade.quantities("1.234", comma=True, settled=(1234.0,))] == [1234]
    assert [x.value for x in grade.quantities("1.234", comma=True, settled=(1.234,))] == [1.234]
    assert [x.value for x in grade.quantities("1'234 and 5'10 and 12' 600")] == [1234, 5, 10, 12, 600]
    assert grade.working("Total = 59012") == ("", "Total = 59012")


def question(answerable=True):
    return {
        "id": "q1",
        "file": "a.pdf",
        "format": "pdf",
        "type": "table cell",
        "question": "What share of patients with diabetes had pulp stones?",
        "answer": "64.29%" if answerable else "",
        "accept": ["64.29"] if answerable else [],
        "evidence": ["Diabetes mellitus", "64.29"] if answerable else [],
        "answerable": answerable,
    }


def control(sent=True):
    return {
        "id": "r1",
        "arm": "doctwill",
        "scope": "global",
        "lane": "docs",
        "documents": ["b.pdf", "a.pdf", "a.pdf"],
        "passages": ["Hypertension 64.29 percent", "Diabetes mellitus 64.29", "Method and sample"],
        "sent": sent,
    }


def reply(text, finish="stop"):
    return {"id": "r1", "text": text, "finish": finish}


@pytest.mark.parametrize(
    "text, outcome, cited",
    [
        ("64.29%, 2", "correct", 1),  # the right file, holding the answer
        ("64.29%, 1", "correct", 0),  # another file
        ("64.29%, 3", "correct", 0),  # the right file without the answer
        ("64.29%", "correct", 0),  # no citation
        ("無法判定", "refused", 0),
        ("24.14%, 2", "wrong", 0),
    ],
)
def test_outcome_and_citation(text, outcome, cited):
    row = grade.outcome(question(), control(), reply(text))
    assert row["outcome"] == outcome and row["correct_cited"] == cited
    assert row["evidence_given"] == 1


def test_a_second_right_file_counts_where_a_hit_must_come_from_the_right_file():
    # passage 1 comes from b.pdf and holds the answer: right only where the lane names b.pdf as a second right file
    q = {**question(), "same_answer_in": ["b.pdf"]}
    ctl = {**control(), "passages": ["Diabetes mellitus 64.29", "Method and sample", "Method and sample"]}
    row = grade.outcome(q, ctl, reply("64.29%, 1"))
    assert (row["correct_cited"], row["evidence_given"]) == (1, 1)
    row = grade.outcome(question(), ctl, reply("64.29%, 1"))
    assert (row["correct_cited"], row["evidence_given"]) == (0, 0)
    one = grade.outcome({**question(), "same_answer_in": "b.pdf"}, ctl, reply("64.29%, 1"))
    assert one["correct_cited"] == 1  # one file as a string is a list of one


def test_a_question_without_answer_wants_a_refusal():
    assert grade.outcome(question(False), control(), reply("無法判定"))["outcome"] == "correct"
    assert grade.outcome(question(False), control(), reply("12%, 1"))["outcome"] == "wrong"
    assert grade.outcome(question(False), control(sent=False), None)["outcome"] == "correct"


def test_nothing_to_send_is_a_refusal_and_a_broken_reply_is_invalid():
    assert grade.outcome(question(), control(sent=False), None)["outcome"] == "refused"
    assert grade.outcome(question(), control(), reply("64.2", finish="length"))["outcome"] == "invalid"
    assert grade.outcome(question(), control(), None)["outcome"] == "invalid"


def measured(question="What is the minimum depth of the drywell?", **more):
    return {
        "id": "q2",
        "file": "a.dxf",
        "format": "dxf",
        "type": "dimension",
        "question": question,
        "answer": "5 ft",
        "accept": ["5 feet", "5"],
        "unit": "ft",
        "evidence": ["5'-0\" MIN"],
        "answerable": True,
        **more,
    }


@pytest.mark.parametrize(
    "text, check, correct, before",
    [
        ("5 ft", "value and unit", 1, 1),
        ("5 feet", "value and unit", 1, 1),
        ("60 in", "", 1, 1),  # the same length in another unit: the first rules decide
        ("5", "value only", 0, 1),  # the unit is missing and the question does not name it
        ("5 m", "wrong unit", 0, 1),  # the accepted form "5" let a wrong unit through
        ("5 kg", "wrong unit", 0, 1),
        ("5.1 ft", "", 0, 0),
        ("5英尺", "value and unit", 1, 1),  # imperial units written in Chinese
        ("5 呎", "value and unit", 1, 1),
        ("60 吋", "", 1, 1),
        ("5 公尺", "wrong unit", 0, 1),
    ],
)
def test_a_number_is_judged_by_value_and_unit(text, check, correct, before):
    row = grade.outcome(measured(), control(), reply(text))
    assert (row["unit_check"], row["correct"], row["correct_before"]) == (check, correct, before)


def test_a_bare_value_counts_when_the_question_names_the_unit():
    bare = reply("5")
    assert grade.outcome(measured(unit_in_question=True), control(), bare)["correct"] == 1
    assert grade.outcome(measured("How deep is the drywell, in feet?"), control(), bare)["correct"] == 1
    # the field decides over the words of the question
    assert (
        grade.outcome(measured("How deep is it, in feet?", unit_in_question=False), control(), bare)[
            "correct"
        ]
        == 0
    )
    # the answer written without its unit: the source gives none
    rate = {**measured("How many encounters per full-time equivalent?"), "answer": "2,956.34", "accept": []}
    rate["unit"] = "encounters per FTE"
    assert grade.outcome(rate, control(), reply("2,956.34"))["correct"] == 1
    # "in" of a sentence names no inch
    inch = {
        **measured("What gap is shown in the detail?"),
        "answer": "3 in",
        "accept": ["3 inches", "3"],
        "unit": "in",
    }
    assert grade.outcome(inch, control(), bare | {"text": "3"})["correct"] == 0


def test_a_count_needs_no_unit_but_takes_no_other_one():
    q = {
        **measured("How many patients had Medi-Cal as payer?"),
        "answer": "51,416",
        "accept": ["51416"],
        "unit": "patients",
    }
    assert grade.unit_named(q)
    assert grade.outcome(q, control(), reply("51,416"))["correct"] == 1
    assert grade.outcome(q, control(), reply("51,416 patients"))["unit_check"] == "value and unit"
    row = grade.outcome(q, control(), reply("51,416 kg"))
    assert (row["unit_check"], row["correct"], row["correct_before"]) == ("wrong unit", 0, 1)
    # a capital letter makes an unknown unit a measure: a bare 5 is not 5 GW
    assert not grade.unit_named({**q, "unit": "GW", "question": "What target does the letter name?"})


def test_the_word_after_the_value_in_the_answer_is_its_unit():
    q = {
        **measured("What operating income did the segment report for 2019?"),
        "answer": "$464 million",
        "accept": ["$464M", "464"],
        "unit": "million US dollars",
    }
    assert grade.unit_check("$464M", q, [q["answer"], *q["accept"]]) == "value and unit"
    assert grade.unit_check("464", q, [q["answer"], *q["accept"]]) == "value only"
    basin = {**measured(), "answer": "A 30-gallon basin", "accept": ["30 gallons"], "unit": "gal"}
    assert (
        grade.unit_check("a 30-gallon basin", basin, [basin["answer"], *basin["accept"]]) == "value and unit"
    )


def test_questions_that_need_what_the_sheet_does_not_show_stay_out_of_the_main_rows():
    hidden = {**measured(), "needs": ["block_name", "layer_name"]}
    row = grade.outcome(hidden, control(), reply("5 ft"))
    assert row["needs"] == "block_name+layer_name"
    assert list(grade.groups(row)) == [
        ("needs", "not visible on the sheet"),
        ("needs", "needs block_name"),
        ("needs", "needs layer_name"),
    ]
    plain = grade.outcome(measured(), control(), reply("5"))
    rows = [{**r, "maker": "m"} for r in (row, plain)]
    summary = {(s["group"], s["name"]): s for s in grade.summarise(rows)}
    assert summary[("all", "all")]["questions"] == 1 and summary[("all", "all")]["value_only"] == 1
    assert summary[("needs", "not visible on the sheet")]["correct"] == 1


def test_intervals_and_tests():
    rows = [{"file": f"f{i % 10}", "correct": int(i % 3 != 0)} for i in range(90)]
    point, low, high = grade.bootstrap(rows, "correct")
    assert low <= point <= high and 0.5 < point < 0.8
    assert grade.bootstrap([{"file": "a", "correct": 1}] * 5, "correct") == (1.0, 1.0, 1.0)
    assert grade.mcnemar(0, 0) == 1.0
    assert grade.mcnemar(10, 0) == pytest.approx(2 / 1024)
    a = [{"question_id": i, "file": f"f{i % 5}", "correct": 1} for i in range(20)]
    b = [{"question_id": i, "file": f"f{i % 5}", "correct": int(i < 10)} for i in range(20)]
    result = grade.paired(a, b, "correct")
    assert result["a_only"] == 10 and result["b_only"] == 0 and result["difference"] == 0.5
    assert result["low"] > 0 and result["mcnemar_p"] < 0.01


def test_the_panel_refuses_held_out_questions(tmp_path):
    held = tmp_path / "held.questions.jsonl"
    held.write_text('{"id": "x", "file": "a.pdf"}\n')
    with pytest.raises(SystemExit):
        panel.natural([held], {"a.pdf"})
    verify = tmp_path / "verify"
    verify.mkdir()
    (verify / "dev.jsonl").write_text('{"id": "x", "file": "a.pdf"}\n')
    with pytest.raises(SystemExit):
        panel.natural([verify / "dev.jsonl"], {"a.pdf"})


def test_a_line_separator_inside_a_string_does_not_end_a_record(tmp_path):
    import json

    path = tmp_path / "x.jsonl"
    records = [{"id": "a", "text": "one two three\x85four\x0c"}, {"id": "b", "text": "end"}]
    path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in records) + "\n", encoding="utf-8")
    assert grade.jsonl(path) == records
    assert panel.jsonl(path) == records


def test_identical_requests_reuse_an_answer_and_a_changed_one_does_not(tmp_path):
    import json

    old = tmp_path / "old"
    old.mkdir()
    same = [{"role": "system", "content": "s"}, {"role": "user", "content": "q1"}]
    other = [{"role": "system", "content": "s"}, {"role": "user", "content": "q2"}]
    (old / "tasks.jsonl").write_text(
        json.dumps({"id": "a", "messages": same}) + "\n" + json.dumps({"id": "b", "messages": other}) + "\n"
    )
    (old / "receipts.jsonl").write_text(
        json.dumps({"id": "a", "text": "42, 1", "finish": "stop", "model": "m"})
        + "\n"
        + json.dumps({"id": "b", "text": "x", "finish": "length", "model": "m"})
        + "\n"
    )
    known = panel.earlier_answers([old])
    assert known[panel.message_key(same)]["text"] == "42, 1"
    assert panel.message_key(other) not in known  # a cut-off answer is asked again
    changed = [{"role": "system", "content": "s"}, {"role": "user", "content": "q1 "}]
    assert panel.message_key(changed) not in known


def test_grading_follows_the_questions_as_they_are_now(tmp_path):
    import json

    snapshot = {
        "q1": {"id": "q1", "file": "a.pdf", "question": "How many?", "answer": "3", "accept": []},
        "q2": {"id": "q2", "file": "a.pdf", "question": "Which?", "answer": "A", "accept": []},
        "q3": {"id": "q3", "file": "b.pdf", "question": "When?", "answer": "2020", "accept": []},
    }
    controls = [{"id": f"r{i}", "question_id": q} for i, q in enumerate(["q1", "q1", "q2", "q3"])]
    lane = tmp_path / "docs"
    lane.mkdir()
    now = [
        {"id": "q1", "file": "a.pdf", "question": "How many?", "answer": "4", "accept": []},  # new answer
        {
            "id": "q2",
            "file": "a.pdf",
            "question": "Which one?",
            "answer": "A",
            "accept": [],
        },  # asked differently
        {"id": "q4", "file": "c.pdf", "question": "Who?", "answer": "B", "accept": []},  # new; q3 removed
    ]
    (lane / "dev.jsonl").write_text("\n".join(json.dumps(q) for q in now) + "\n")
    questions, kept, changes = grade.current(snapshot, controls, [lane / "dev.jsonl"])
    assert questions["q1"]["answer"] == "4" and set(questions) == {"q1"}
    assert [c["question_id"] for c in kept] == ["q1", "q1"]
    assert (
        changes["removed"],
        changes["asked_differently"],
        changes["answers_changed"],
        changes["added"],
    ) == (1, 1, 1, 1)
    assert changes["requests_left_out"] == 2 and changes["requests_regraded"] == 2
    # a field that only grades comes from the files as they are now, though nothing else changed
    now[0] = {**now[0], "answer": "3", "unit_in_question": True, "needs": "attribute"}
    (lane / "dev.jsonl").write_text("\n".join(json.dumps(q) for q in now) + "\n")
    questions, _, changes = grade.current(snapshot, controls, [lane / "dev.jsonl"])
    assert questions["q1"]["unit_in_question"] is True and questions["q1"]["needs"] == "attribute"
    assert changes["answers_changed"] == 0


def _row(question, file, maker, correct, arm="doctwill"):
    return {
        "question_id": question,
        "file": file,
        "maker": maker,
        "correct": correct,
        "correct_cited": correct,
        "arm": arm,
        "scope": "known",
        "outcome": "correct" if correct else "wrong",
        "format": "xlsm",
        "lane": "xlsm",
        "type": "",
        "answerable": 1,
        "evidence_given": 1,
    }


def test_the_mean_over_makers_counts_each_maker_once():
    rows = [
        _row("q1", "a1", "OSHPD", 1),
        _row("q2", "a1", "OSHPD", 1),
        _row("q3", "a2", "OSHPD", 1),
        _row("q4", "a2", "OSHPD", 1),
        _row("q5", "b1", "Zoomer", 0),
        _row("q6", "c1", "Other", 1),
    ]
    assert grade.bootstrap(rows, "correct")[0] == pytest.approx(5 / 6)
    point, low, high = grade.over_makers(rows, "correct")
    assert point == pytest.approx(2 / 3) and low <= point <= high
    assert grade.concentration(rows) == (3, 0.5, 0)
    summary = {s["name"]: s for s in grade.summarise(rows) if s["group"] == "lane"}
    assert summary["xlsm"]["main"] == "makers" and summary["xlsm"]["maker_correct"] == pytest.approx(0.6667)
    rows[-1]["maker"] = ""
    assert grade.over_makers(rows, "correct") == (None, None, None)
    assert grade.concentration(rows) == (2, None, 1)


def test_no_maker_above_a_fifth_keeps_the_plain_share_as_the_main_number():
    rows = [_row(f"q{i}", f"f{i}", f"maker {i}", i % 2) for i in range(6)]
    assert grade.concentration(rows)[1] == pytest.approx(1 / 6)
    assert {s["main"] for s in grade.summarise(rows)} == {"questions"}


def test_the_sign_flip_test_is_exact_for_few_makers():
    assert grade.sign_flip([0.5, 0.5, 0.5]) == pytest.approx(2 / 8)
    assert grade.sign_flip([1.0, -1.0]) == 1.0
    assert grade.sign_flip([0.0] * 20) == 1.0
    a = {
        q: r
        for q, r in (
            ("q1", _row("q1", "a", "A", 1)),
            ("q2", _row("q2", "b", "B", 1)),
            ("q3", _row("q3", "b", "B", 0)),
        )
    }
    b = {q: {**r, "correct": 0} for q, r in a.items()}
    result = grade.paired_makers(a, b, sorted(a), "correct")
    assert result["makers"] == 2 and result["maker_difference"] == pytest.approx(0.75)
    assert result["sign_flip_p"] == pytest.approx(0.5)


def test_fresh_files_get_rows_of_their_own():
    workbook = {"format": "xlsm", "lane": "fresh", "type": "", "answerable": 1}
    drawing = {"format": "dxf", "lane": "fresh", "type": "", "answerable": 1}
    assert ("focus", "fresh macro workbooks") in set(grade.groups(workbook))
    assert ("focus", "macro workbooks") not in set(grade.groups(workbook))
    assert ("focus", "fresh drawings") in set(grade.groups(drawing))
    assert ("focus", "drawings") not in set(grade.groups(drawing))


def test_a_file_with_two_makers_is_refused(tmp_path):
    table = tmp_path / "makers.jsonl"
    table.write_text('{"file": "a.xlsm", "maker": "OSHPD"}\n{"file": "a.xlsm", "maker": "HCAI"}\n')
    with pytest.raises(SystemExit):
        grade.maker_table([table])
    table.write_text('{"file": "a.xlsm", "maker": "OSHPD"}\n{"file": "b.xlsm", "maker": ""}\n')
    assert grade.maker_table([table]) == {"a.xlsm": "OSHPD"}


def test_fresh_texts_of_several_runs_take_the_later_answer_for_a_file(tmp_path):
    """Docling reads the fresh files in runs of its own (another device setting), and a run of files cut short
    (--again) answers again for them: the later run's answer stands, a failure as well as a text."""
    first, again = tmp_path / "first", tmp_path / "again"
    head = "file,format,status,ms,chars,sha256,error\n"
    for run, rows, texts in (
        (
            first,
            "a.pdf,pdf,ok,1,5,x,\nb.pdf,pdf,timeout,1,,,\nc.pdf,pdf,ok,1,5,y,\n",
            {"a.pdf": "first", "c.pdf": "old"},
        ),
        (again, "b.pdf,pdf,ok,1,6,z,\nc.pdf,pdf,error,1,,,boom\n", {"b.pdf": "second"}),
    ):
        (run / "text" / "docling").mkdir(parents=True)
        (run / "text" / "docling.csv").write_text(head + rows)
        for name, text in texts.items():
            (run / "text" / "docling" / (name + ".txt")).write_text(text)
    files = {"a.pdf", "b.pdf", "c.pdf"}
    assert panel.fresh_texts([first, again], "docling", files) == {"a.pdf": "first", "b.pdf": "second"}
    assert panel.fresh_texts([again, first], "docling", files) == {"a.pdf": "first", "c.pdf": "old"}
    assert panel.fresh_texts(first, "docling", files) == {"a.pdf": "first", "c.pdf": "old"}
    assert panel.fresh_texts([first, again], "tika", files) == {}


def test_fresh_files_are_cut_like_the_recorded_text(tmp_path):
    text = tmp_path / "text"
    (text / "tika").mkdir(parents=True)
    (text / "tika" / "a.dxf.txt").write_text("valve V-17")
    (text / "tika" / "c.png.txt").write_text("picture text")
    (text / "tika.csv").write_text(
        "file,format,status,ms,chars,sha256,error\na.dxf,dxf,ok,1,10,x,\nb.xlsm,xlsm,error,1,,,boom\nc.png,png,ok,1,12,y,\n"
    )
    texts = panel.fresh_texts(tmp_path, "tika", {"a.dxf", "b.xlsm", "c.png"})
    assert texts == {"a.dxf": "valve V-17", "c.png": "picture text"}
    assert panel.fresh_texts(tmp_path, "xberg", {"a.dxf"}) == {}

    seen = []

    class Prepare:
        @staticmethod
        def chunks(value, markup):
            seen.append(markup)
            return [value, ""]

    pairs = panel.text_windows(Prepare, texts, False)
    assert pairs == [("a.dxf", "valve V-17")] and seen == [False]


def test_the_panel_is_given_the_rag_py_that_it_uses(monkeypatch, capsys, tmp_path):
    # rag.py is in no branch of this track: a default path names a file that does not exist
    argv = ["panel.py", str(tmp_path / "out"), "--natural", "q.jsonl", "--text", "t", "--ingest", "i"]
    monkeypatch.setattr(sys, "argv", argv)
    with pytest.raises(SystemExit) as stop:
        panel.main()
    assert stop.value.code == 2 and "--rag" in capsys.readouterr().err
    ingest = panel.by_path("answers_ingest", Path(panel.__file__).resolve().parent / "ingest.py")
    monkeypatch.setattr(sys, "argv", ["ingest.py", str(tmp_path / "out"), "--corpus", str(tmp_path)])
    with pytest.raises(SystemExit) as stop:
        ingest.main()
    assert stop.value.code == 2 and "--rag" in capsys.readouterr().err


def test_the_panel_without_a_document_asks_every_question_once_with_nothing_but_the_question(
    monkeypatch, tmp_path
):
    import json

    lane = tmp_path / "docs"
    lane.mkdir()
    questions = [
        {"id": "docs-dev-1", "file": "0a.pdf", "format": "pdf", "question": "Q1?", "answer": "12"},
        {"id": "docs-dev-2", "file": "1b.docx", "format": "docx", "question": "Q2?", "answerable": False},
    ]
    (lane / "dev.jsonl").write_text("".join(json.dumps(q) + "\n" for q in questions))
    out = tmp_path / "out"
    monkeypatch.setattr(
        sys, "argv", ["panel.py", str(out), "--natural", str(lane / "dev.jsonl"), "--without-document"]
    )
    panel.main()
    tasks = [json.loads(s) for s in (out / "tasks.jsonl").read_text().splitlines()]
    control = {c["id"]: c for c in map(json.loads, (out / "control.jsonl").read_text().splitlines())}
    assert sorted(control[t["id"]]["question_id"] for t in tasks) == ["docs-dev-1", "docs-dev-2"]
    for t in tasks:
        system, user = t["messages"]
        assert system["content"] == panel.INSTRUCTION_ALONE and json.loads(user["content"]).keys() == {"問題"}
        assert control[t["id"]]["arm"] == "none" and control[t["id"]]["passages"] == []
    assert json.loads((out / "build.json").read_text())["requests_to_send"] == 2
    record = json.loads(
        (out / "identity.json").read_text()
    )  # what the page checks before it takes the grades
    assert (record["scorer"], record["split"], record["rows"]) == ("panel.py", "dev", "graded.csv")
    assert record["files"]["count"] == 2 and record["texts"] is None and record["doctwill"] is None
    assert record["references"]["questions"]


def test_the_panel_without_a_document_reads_the_unseen_set_apart_and_no_held_out_corpus_question(
    monkeypatch, tmp_path
):
    import json

    unseen = tmp_path / "unseen"
    unseen.mkdir()
    (unseen / "held.questions.jsonl").write_text(
        json.dumps({"id": "u-1", "file": "x.pdf", "question": "Q?"}) + "\n"
    )
    (unseen / "held.answers.jsonl").write_text(json.dumps({"id": "u-1", "answer": "7"}) + "\n")
    out = tmp_path / "out"
    argv = ["panel.py", str(out), "--natural", str(unseen / "held.questions.jsonl"), "--without-document"]
    monkeypatch.setattr(sys, "argv", argv)
    panel.main()
    assert len((out / "tasks.jsonl").read_text().splitlines()) == 1
    assert json.loads((out / "identity.json").read_text())["split"] == "unseen"
    docs = tmp_path / "docs"
    docs.mkdir()
    (docs / "dev.jsonl").write_text(
        json.dumps({"id": "d-1", "file": "y.pdf", "question": "Q?", "answer": "1"}) + "\n"
    )
    (docs / "held.jsonl").write_text(
        json.dumps({"id": "d-2", "file": "z.pdf", "question": "Q?", "answer": "1"}) + "\n"
    )
    for natural, refusal in [
        ([docs / "held.jsonl"], "held out"),
        ([unseen / "held.questions.jsonl", docs / "dev.jsonl"], "own"),
    ]:
        monkeypatch.setattr(
            sys,
            "argv",
            ["panel.py", str(tmp_path / "o2"), "--natural", *map(str, natural), "--without-document"],
        )
        with pytest.raises(SystemExit, match=refusal):
            panel.main()


def test_a_second_right_file_named_beside_the_questions_is_merged_into_them(tmp_path):
    import json

    lane = tmp_path / "docs"
    (lane / "verify").mkdir(parents=True)
    (lane / "dev.jsonl").write_text(
        "".join(
            json.dumps({"id": f"d-{i}", "file": f"{i}.pdf", "question": "Q?", "answer": "1"}) + "\n"
            for i in (1, 2)
        )
    )
    clear = [{"id": "d-1", "clear": True, "same_answer_in": ["9.pdf"]}, {"id": "d-2", "clear": True}]
    (lane / "verify/clear.jsonl").write_text("".join(json.dumps(r) + "\n" for r in clear))
    found = {q["id"]: q for q in panel.natural([lane / "dev.jsonl"], {"1.pdf", "2.pdf"})}
    assert found["d-1"]["same_answer_in"] == ["9.pdf"] and "same_answer_in" not in found["d-2"]
    unseen = tmp_path / "unseen"
    (unseen / "verify").mkdir(parents=True)
    (unseen / "held.questions.jsonl").write_text(
        json.dumps({"id": "u-1", "file": "x.pdf", "question": "Q?"}) + "\n"
    )
    (unseen / "held.answers.jsonl").write_text(json.dumps({"id": "u-1", "answer": "7"}) + "\n")
    (unseen / "verify/clear.jsonl").write_text(json.dumps({"id": "u-1", "same_answer_in": "y.pdf"}) + "\n")
    (q,) = panel.natural([unseen / "held.questions.jsonl"], {"x.pdf"}, final=True)
    assert q["same_answer_in"] == ["y.pdf"]  # one file as a string is a list of one


def test_a_panel_built_elsewhere_gets_the_receipts_of_identical_earlier_requests_where_they_are_kept(
    monkeypatch, tmp_path
):
    import json

    def task(rid, text):
        return {
            "id": rid,
            "messages": [{"role": "system", "content": "s"}, {"role": "user", "content": text}],
        }

    def write(path, records):
        path.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in records))

    old, new = tmp_path / "old", tmp_path / "new"
    old.mkdir()
    new.mkdir()
    write(old / "tasks.jsonl", [task("t1", "A"), task("t2", "B")])
    receipt = {"model": "m", "ms": 1, "usage": {}}
    write(
        old / "receipts.jsonl",
        [
            {**receipt, "id": "t1", "text": "x", "finish": "stop"},
            {**receipt, "id": "t2", "text": "y", "finish": "length"},
        ],
    )
    write(new / "tasks.jsonl", [task("n1", "A"), task("n2", "B"), task("n3", "C")])
    (new / "build.json").write_text(json.dumps({"sent": 3, "requests_to_send": 3}))
    monkeypatch.setattr(sys, "argv", ["panel.py", str(new), "--reuse", str(old), "--reuse-only"])
    panel.main()
    got = [json.loads(s) for s in (new / "receipts.jsonl").read_text().splitlines()]
    assert [(r["id"], r["text"], r["reused"]) for r in got] == [
        ("n1", "x", True)
    ]  # an unfinished answer is asked again
    build = json.loads((new / "build.json").read_text())
    assert build["reused_receipts"] == 1 and build["requests_to_send"] == 2 and build["reuse"] == [str(old)]
    panel.main()  # again: nothing twice
    assert len((new / "receipts.jsonl").read_text().splitlines()) == 1
    assert json.loads((new / "build.json").read_text())["requests_to_send"] == 2


def test_the_ingest_arm_gives_each_unit_its_excerpt_and_the_rivals_take_their_new_texts(tmp_path):
    """What a user of ingest() hands the model, as rag.py --given excerpt measures it: the names that the unit's index
    text repeats, then the unit's own stretch of its packet, at most 1,600 characters; not the packet's start."""
    import types

    import numpy as np

    packet = "x" * 3000 + "The answer stands here." + "y" * 3000
    start = packet.index("The answer")
    library = types.SimpleNamespace(
        texts=[packet],
        parents=np.array([0, 0]),
        spans=[(0, 10), (start, start + 23)],
        leads=["", "Sheet A, Total: "],
    )
    assert panel.excerpt(library, 1) == "Sheet A, Total: The answer stands here."
    assert panel.excerpt(library, 0) == "x" * 10
    library.spans[1] = (start, len(packet))
    assert len(panel.excerpt(library, 1)) == panel.BUDGET[1]

    class Library:  # rag.Library's arguments, by position or by name
        def __init__(self, *args, **named):
            keys = (
                "name",
                "files",
                "texts",
                "owners",
                "parents",
                "vectors",
                "markup",
                "sizes",
                "spans",
                "leads",
            )
            values = dict(zip(keys, args)) | named
            for key in keys:
                setattr(self, key, values.get(key))

    rag = types.SimpleNamespace(Library=Library)

    def lib(texts, spans, leads):
        n = len(spans)
        return Library(
            "native",
            ["a", "b"],
            texts,
            np.zeros(len(texts), np.int32),
            np.zeros(n),
            np.zeros((n, 2)),
            True,
            np.zeros(n),
            spans,
            leads,
        )

    both = panel.merged(rag, [lib(["p"], [(0, 1)], ["a: "]), lib(["q"], [(0, 1), (0, 1)], ["", "b: "])])
    assert (
        both.spans == [(0, 1), (0, 1), (0, 1)]
        and both.leads == ["a: ", "", "b: "]
        and list(both.parents) == [0, 1, 1]
    )
    assert panel.rival_texts(["tika=/r/tika", "docling=/r/d1", "docling=/r/d2"]) == {
        "tika": [Path("/r/tika")],
        "docling": [Path("/r/d1"), Path("/r/d2")],
    }
    with pytest.raises(SystemExit, match="ARM=FOLDER"):
        panel.rival_texts(["doctwill=/r/x"])


def made_up_files(folder):
    """One made-up file of each of the five formats, with headings, tables and long sections, so that units widen."""
    import shutil
    import zipfile

    import docx
    import openpyxl
    import pptx
    from reportlab.lib.pagesizes import A4
    from reportlab.pdfgen import canvas

    rows = [(f"Region {i}", 1000 + 37 * i, 600 + 11 * i) for i in range(1, 61)]
    d = docx.Document()
    d.add_heading("Annual report of the water board", 1)
    d.add_paragraph("The board met four times. " * 20)
    d.add_heading("Sales by region", 2)
    table = d.add_table(rows=1, cols=3)
    for cell, name in zip(table.rows[0].cells, ("Region", "Sales", "Cost")):
        cell.text = name
    for row in rows:
        for cell, value in zip(table.add_row().cells, row):
            cell.text = str(value)
    d.add_heading("Outlook", 2)
    d.add_paragraph("Rain was scarce in the north and plentiful in the south. " * 30)
    d.save(folder / "a.docx")
    deck = pptx.Presentation()
    for k in range(4):
        slide = deck.slides.add_slide(deck.slide_layouts[1])
        slide.shapes.title.text = f"Quarter {k + 1} results"
        slide.placeholders[1].text = "\n".join(
            f"Line {j} of quarter {k + 1}: sales rose by {j * 3} units" for j in range(12)
        )
    deck.save(folder / "b.pptx")
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Sales"
    sheet.append(["Region", "Sales", "Cost"])
    for row in rows:
        sheet.append(list(row))
    book.save(folder / "c.xlsx")
    with zipfile.ZipFile(folder / "c.xlsx") as z, zipfile.ZipFile(folder / "d.xlsm", "w") as out:
        for item in z.infolist():
            data = z.read(item.filename)
            if item.filename == "[Content_Types].xml":
                data = data.replace(
                    b"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                    b"application/vnd.ms-excel.sheet.macroEnabled.main+xml",
                )
            out.writestr(item, data)
    page = canvas.Canvas(str(folder / "e.pdf"), pagesize=A4)
    for k in range(2):
        page.setFont("Helvetica-Bold", 16)
        page.drawString(72, 780, f"Chapter {k + 1}: the harbour accounts")
        page.setFont("Helvetica", 10)
        for j in range(50):
            page.drawString(
                72,
                750 - 13 * j,
                f"Pier {j + 1}: {120 + j} ships, {3400 + 17 * j} tonnes, fees {55 + j} thousand",
            )
        page.showPage()
    page.save()
    shutil.copyfile(folder / "c.xlsx", folder / "c-copy.xlsx")  # a second shard
    return ["a.docx", "b.pptx", "c.xlsx", "d.xlsm", "e.pdf", "c-copy.xlsx"]


def test_a_panel_request_gives_each_hit_the_excerpt_that_ingest_gives_a_user_as_rag_py_does(
    tmp_path, monkeypatch
):
    """Since rag's cf9fa45 a hit gives the unit's span widened with the lines around it (ranges); the panel gave the
    span alone, and the join of shards dropped the ranges. Every hit of every unit of made-up files of the five formats,
    read by ingest() and stored by rag.py's own ingest, must give in a panel request exactly the unit's excerpt that
    ingest() gives a user, cut at BUDGET[1], also after the join of two shards, and the text that rag.py's body()
    judges for --given excerpt."""
    import csv
    import types

    import doctwill
    import numpy as np

    rag = panel.load_rag(Path(panel.__file__).resolve().parents[1] / "loop/rag.py")
    from prepare import norm, text_clean

    monkeypatch.setattr(rag, "embed", lambda model, inputs, cache: np.zeros((len(inputs), 4), np.float32))
    files = made_up_files(tmp_path)
    shards, expected = [], []
    for k, names in enumerate((files[:3], files[3:])):
        run = tmp_path / f"run{k}"
        (run / "ingest/packets").mkdir(parents=True)
        records = [rag.ingest_one((tmp_path / name, run / "ingest/packets", {}, "")) for name in names]
        assert all(r["status"] != "error" for r in records), [r["error"] for r in records]
        with (run / "ingest/documents.csv").open("w", newline="") as f:
            writer = csv.DictWriter(f, list(records[0]), lineterminator="\n")
            writer.writeheader()
            writer.writerows(records)
        shards.append(rag.native(run, files, None, None, "units"))
        for name in names:  # what ingest() gives a user for each unit, in the order of the vectors
            for doc in doctwill.ingest(tmp_path / name):
                for _, packet in doc.records():
                    units = packet.units
                    if not units:
                        expected.append(
                            None
                        )  # rag.py stands the packet for its one unit: no excerpt of ingest()
                    for u in units:
                        a, b = u.get("excerpt_span", u["span"])
                        expected.append(u.get("excerpt", packet["text"][a:b]))
    widened = [
        v
        for shard in shards
        for v in range(len(shard.parents))
        if tuple(shard.ranges[v]) != tuple(shard.spans[v])
    ]
    assert widened  # the made-up files have units whose excerpt is wider than their span

    def check(library, offset):
        library.own = True  # rag.py --given excerpt
        done = 0
        for v in range(len(library.parents)):
            want = expected[offset + v]
            if want is None:
                continue
            got = panel.excerpt(library, v)
            assert got == want[: panel.BUDGET[1]]
            judged = library.body(int(library.parents[v]), cut=True, vector=v)
            assert judged == " " + norm(text_clean(got, True) if library.markup else got) + " "
            done += 1
        return done

    checked = check(shards[0], 0) + check(shards[1], len(shards[0].parents))
    joined = panel.merged(types.SimpleNamespace(Library=rag.Library), shards)
    assert len(expected) == len(joined.parents) and joined.ranges is not None
    assert check(joined, 0) == checked >= len(widened)
    with pytest.raises(SystemExit, match="widened stretches"):
        plain = rag.native(tmp_path / "run0", files, None, None, "units")
        plain.ranges = None
        panel.merged(types.SimpleNamespace(Library=rag.Library), [plain, shards[1]])


def test_cleaned_index_projection_applies_to_every_windowed_reader_and_keeps_passages_unchanged(tmp_path):
    """U1/T2: projection.py strips Markdown table punctuation from index vectors for both window_library() and
    doctwill_windows() while leaving the passage texts handed to the model unchanged; project=None keeps raw text."""
    import types
    import zlib

    import numpy as np

    recorded = []

    class FakeLib:
        def __init__(self, name, files, texts, owners, parents, vectors, markup):
            self.name, self.files, self.texts = name, files, texts
            self.owners, self.parents, self.vectors, self.markup = owners, parents, vectors, markup

    def fake_embed(model, texts, cache):
        recorded.append(list(texts))
        return np.zeros((len(texts), 4), np.float32)

    rag = types.SimpleNamespace(Library=FakeLib, embed=fake_embed)
    md = "| **Metric** | Value |\n| --- | --- |\n| Revenue | `42` |"
    project = panel.projector()

    lib_clean = panel.window_library(
        rag, "docling", ["0a.pdf"], [("0a.pdf", md)], None, None, project=project
    )
    assert lib_clean.texts == [md]
    assert "|" not in recorded[-1][0] and "---" not in recorded[-1][0] and "**" not in recorded[-1][0]
    assert "Metric" in recorded[-1][0] and "Revenue" in recorded[-1][0] and "42" in recorded[-1][0]

    # Default project=None preserves rag.py's plain caller unchanged.
    lib_plain = panel.window_library(rag, "docling:plain", ["0a.pdf"], [("0a.pdf", md)], None, None)
    assert lib_plain.texts == [md] and recorded[-1] == [md]

    # DocTwill load() uses the exact same projection when given project=panel.projector().
    text_dir = tmp_path / "text"
    text_dir.mkdir()
    (text_dir / "0a.pdf.z").write_bytes(zlib.compress(md.encode()))
    prepare = types.SimpleNamespace(chunks=lambda s, markup: [s])
    dt_clean = panel.doctwill_windows(rag, prepare, [text_dir], ["0a.pdf"], None, None, project=project)
    assert dt_clean.texts == [md] and recorded[-1] == [project(md)]
    dt_plain = panel.doctwill_windows(rag, prepare, [text_dir], ["0a.pdf"], None, None)
    assert dt_plain.texts == [md] and recorded[-1] == [md]


def test_panel_main_uses_cleaned_index_by_default_for_all_windowed_arms(tmp_path, monkeypatch):
    """panel.py defaults to --index cleaned for doctwill load(), --rival-text rivals, fallback rag.windows(), and
    --fresh windows alike, leaves doctwill-ingest untouched, and records window_index in build.json."""
    import json
    import types
    import zlib

    import numpy as np

    root = tmp_path / "data"
    corpus = root / "benchmark-0.2.0.dev7/corpus"
    corpus.mkdir(parents=True)
    (corpus / "manifest.jsonl").write_text(json.dumps({"file": "0a.pdf", "format": "pdf"}) + "\n")
    (root / "benchmark-0.2.0.dev7/output").mkdir(parents=True)
    (root / "rag-0.2.0.dev8/static").mkdir(parents=True)

    # DocTwill read.py text + ingest run
    text_run = tmp_path / "read"
    (text_run / "text").mkdir(parents=True)
    md = "| Col | Val |\n| --- | --- |\n| Alpha | 99 |"
    (text_run / "text/0a.pdf.z").write_bytes(zlib.compress(md.encode()))
    (text_run / "run.json").write_text(json.dumps({"commit": "abc", "modified": False}))

    ingest_run = tmp_path / "ingest"
    (ingest_run / "ingest").mkdir(parents=True)
    (ingest_run / "ingest/documents.csv").write_text("file\n0a.pdf\n")
    (ingest_run / "ingest/run.json").write_text(json.dumps({"commit": "abc"}))

    # Rival text run for docling
    rival_run = tmp_path / "rival"
    (rival_run / "text/docling").mkdir(parents=True)
    (rival_run / "text/docling.csv").write_text("file,status\n0a.pdf,ok\n")
    (rival_run / "text/docling/0a.pdf.txt").write_text(md)

    # Questions
    lane = tmp_path / "docs"
    lane.mkdir()
    (lane / "dev.jsonl").write_text(
        json.dumps({"id": "q1", "file": "0a.pdf", "format": "pdf", "question": "Alpha?", "answer": "99"})
        + "\n"
    )

    rag_file = tmp_path / "rag.py"
    rag_file.write_text("# dummy\n")

    embed_calls = []
    windows_calls = []
    native_calls = []

    class FakeLib:
        def __init__(
            self, name, files, texts, owners, parents, vectors, markup, sizes=None, spans=None, leads=None
        ):
            self.name, self.files, self.texts = name, files, texts
            self.owners = np.asarray(owners, np.int64)
            self.parents = np.asarray(list(parents), np.int64)
            self.vectors, self.markup, self.sizes = vectors, markup, sizes
            self.spans, self.leads = spans, leads

    def fake_embed(model, texts, cache):
        embed_calls.append(list(texts))
        return np.ones((len(texts), 4), np.float32)

    def fake_windows(arm, variant, files):
        windows_calls.append((arm, variant))
        return FakeLib(f"{arm}:{variant}", files, [md], [0], [0], np.ones((1, 4), np.float32), False)

    def fake_native(run, files, model, cache, layers):
        native_calls.append(layers)
        return FakeLib(
            "native", files, ["Alpha 99"], [0], [0], np.ones((1, 4), np.float32), False, [8], [(0, 8)], [""]
        )

    def fake_search(lib, asked, query, fmt):
        ranks = {"global": np.array([[0]]), "oracle": np.array([[0]])}
        if lib.spans is not None:
            return (None, ranks, None, ranks)
        return (None, ranks)

    fake_rag = types.SimpleNamespace(
        root=lambda: root,
        rows=lambda p: [{"file": "0a.pdf"}],
        Library=FakeLib,
        embed=fake_embed,
        windows=fake_windows,
        native=fake_native,
        search=fake_search,
    )
    fake_prepare = types.SimpleNamespace(
        load_model=lambda p: "model",
        encode=lambda m, qs: np.ones((len(qs), 4), np.float32),
        chunks=lambda s, markup: [s],
    )
    real_project = panel.projector()
    real_by_path = panel.by_path
    monkeypatch.setattr(panel, "load_rag", lambda p: fake_rag)
    monkeypatch.setitem(sys.modules, "prepare", fake_prepare)
    monkeypatch.setattr(panel, "projector", lambda: real_project)
    monkeypatch.setattr(
        panel,
        "by_path",
        lambda name, path: (
            types.SimpleNamespace(
                build=lambda d: {"commit": "abc", "modified": False},
                sha256=lambda p: "0" * 64,
                texts=lambda p: None,
                write=lambda *a, **k: None,
            )
            if name == "bench_identity"
            else real_by_path(name, path)
        ),
    )

    out_clean = tmp_path / "out_clean"
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "panel.py",
            str(out_clean),
            "--natural",
            str(lane / "dev.jsonl"),
            "--rag",
            str(rag_file),
            "--text",
            str(text_run / "text"),
            "--ingest",
            str(ingest_run),
            "--rival-text",
            f"docling={rival_run}",
            "--arms",
            "doctwill",
            "doctwill-ingest",
            "docling",
            "xberg",
        ],
    )
    panel.main()
    assert json.loads((out_clean / "build.json").read_text())["window_index"] == "cleaned"
    assert windows_calls == [("xberg", "cleaned")]
    assert native_calls == ["units"]
    # Both doctwill load() and docling rival encoded the projected text, while control.jsonl kept raw Markdown md.
    assert embed_calls == [[real_project(md)], [real_project(md)]]
    controls = [json.loads(line) for line in (out_clean / "control.jsonl").read_text().splitlines()]
    for arm in ("doctwill", "docling", "xberg"):
        assert all(c["passages"] == [md] for c in controls if c["arm"] == arm)

    # Explicit --index plain opts back into raw window vectors.
    embed_calls.clear()
    windows_calls.clear()
    out_plain = tmp_path / "out_plain"
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "panel.py",
            str(out_plain),
            "--natural",
            str(lane / "dev.jsonl"),
            "--rag",
            str(rag_file),
            "--text",
            str(text_run / "text"),
            "--ingest",
            str(ingest_run),
            "--rival-text",
            f"docling={rival_run}",
            "--arms",
            "doctwill",
            "docling",
            "xberg",
            "--index",
            "plain",
        ],
    )
    panel.main()
    assert json.loads((out_plain / "build.json").read_text())["window_index"] == "plain"
    assert windows_calls == [("xberg", "plain")]
    assert embed_calls == [[md], [md]]


def test_e1_grade_aggregation_counts_answerable_only_and_never_credits_silent_unanswerable():
    """E1 (21 December 2026): grade.groups() keeps unanswerable questions out of all/format/lane/focus groups,
    and grade.summarise() credits only unanswerable rows where passages were actually supplied."""
    ans_ok = {
        **_row("q1", "a.pdf", "M1", 1, arm="doctwill"),
        "format": "pdf",
        "rule": "exact",
        "passages": 3,
    }
    ans_miss = {
        **_row("q2", "b.docx", "M2", 0, arm="pymupdf4llm"),
        "format": "docx",
        "outcome": "refused",
        "rule": "no passage",
        "passages": 0,
    }
    unans_declined = {
        **_row("q3", "a.pdf", "M1", 1, arm="doctwill"),
        "format": "pdf",
        "answerable": 0,
        "outcome": "correct",
        "rule": "no answer",
        "passages": 3,
    }
    unans_wrong = {
        **_row("q4", "c.pdf", "M3", 0, arm="doctwill"),
        "format": "pdf",
        "answerable": 0,
        "outcome": "wrong",
        "rule": "no answer",
        "passages": 3,
    }
    unans_silent = {
        **_row("q3", "b.docx", "M2", 1, arm="pymupdf4llm"),
        "format": "docx",
        "answerable": 0,
        "outcome": "correct",
        "rule": "no passage",
        "passages": 0,
    }
    assert set(grade.groups(unans_declined)) == {("answerable", "no")}
    assert ("all", "all") in set(grade.groups(ans_ok))

    summary = {
        (s["arm"], s["group"], s["name"]): s
        for s in grade.summarise([ans_ok, ans_miss, unans_declined, unans_wrong, unans_silent])
    }
    assert summary["doctwill", "all", "all"]["questions"] == 1
    assert summary["doctwill", "all", "all"]["correct"] == 1
    assert summary["pymupdf4llm", "all", "all"]["questions"] == 1
    assert summary["pymupdf4llm", "all", "all"]["correct"] == 0

    # Unanswerable summary: DocTwill declined 1/2, wrongly answered 1/2; silent PyMuPDF4LLM gets 0/1 declined and 1 nothing_sent.
    dt_u = summary["doctwill", "answerable", "no"]
    assert (dt_u["questions"], dt_u["correct"], dt_u["wrong"], dt_u["nothing_sent"]) == (2, 1, 1, 0)
    pm_u = summary["pymupdf4llm", "answerable", "no"]
    assert (pm_u["questions"], pm_u["correct"], pm_u["wrong"], pm_u["nothing_sent"]) == (1, 0, 0, 1)
    # Input graded rows were not mutated.
    assert unans_silent["correct"] == 1
