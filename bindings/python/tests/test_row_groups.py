"""Rows with an empty first cell go on with the last row that has one, as the answers below a question. A cut leaves them
together where it can, and where it cannot, the part behind it says again what they go on with."""

import re

import doctwill
import pytest


def table(path, rows, names=()):
    """A table of HTML. `2*text` covers two columns, `6^text` six rows. `names` are those of the columns."""

    def cell(text, tag):
        down, text = re.fullmatch(r"(?:(\d+)\^)?(.*)", text).groups()
        across, text = re.fullmatch(r"(?:(\d+)\*)?(.*)", text).groups()
        return f'<{tag} colspan="{across or 1}" rowspan="{down or 1}">{text}</{tag}>'

    lines = [("th", names)] * bool(names) + [("td", row) for row in rows]
    lines = ["<tr>" + "".join(cell(text, tag) for text in row) + "</tr>" for tag, row in lines]
    path.write_text(f"<h1>Test of the harbour school</h1><table>{''.join(lines)}</table>")
    return path


def passages(path, size):
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [packet for packet in item.chunks if "|" in packet["text"]]


def question(q, more=""):
    return f"Question {q}: why would you carry the lantern to the gate{more}?"


def answer(q, letter):
    return f"Answer {q}{letter}, measure the kettle and weigh the anchor before the first frost"


def quiz(count, letters="ABCDE", form="across"):
    """Each question has a number before it and its answers below it."""
    rows = []
    for q in range(1, count + 1):
        if form == "down":
            rows += [[f"{len(letters) + 1}^{q}.", f"2*{question(q)}"], *([x, answer(q, x)] for x in letters)]
        else:
            asked = [f"2*{question(q)}"] if form == "across" else [question(q), ""]
            rows += [[f"{q}.", *asked], *(["", x, answer(q, x)] for x in letters)]
    return rows


def where(texts, count, letters="ABCDE"):
    """For each question the texts that hold it, and those that hold one of its answers."""
    found = []
    for q in range(1, count + 1):
        asked = [i for i, text in enumerate(texts) if f"Question {q}:" in text]
        said = [i for i, text in enumerate(texts) if any(f"Answer {q}{x}," in text for x in letters)]
        found.append((asked, said))
    return found


@pytest.mark.parametrize("form", ["across", "alone", "down"])
@pytest.mark.parametrize("names", [(), ("Number", "Letter", "Text")])
@pytest.mark.parametrize("size", [512, 1000, 4096])
def test_a_question_stands_in_one_passage_with_all_its_answers(tmp_path, size, names, form):
    packets = passages(table(tmp_path / "a.html", quiz(60, form=form), names), size)
    assert len(packets) > 1
    for q, (asked, said) in enumerate(where([packet["text"] for packet in packets], 60), 1):
        assert asked == said and len(said) == 1, (q, asked, said)


@pytest.mark.parametrize("form", ["across", "alone"])
@pytest.mark.parametrize("names", [(), ("Number", "Letter", "Text")])
def test_a_question_stands_in_one_search_unit_with_all_its_answers(tmp_path, names, form):
    units = [u for packet in passages(table(tmp_path / "a.html", quiz(60, form=form), names), 4096) for u in packet.units]
    assert len(units) > 10
    for text in ("text", "excerpt"):
        for q, (asked, said) in enumerate(where([unit[text] for unit in units], 60), 1):
            # An excerpt can show lines from around its unit.
            assert set(said) <= set(asked) and (text == "excerpt" or len(said) == 1), (text, q, asked, said)


@pytest.mark.parametrize("form", ["across", "alone", "down"])
@pytest.mark.parametrize("names", [(), ("Number", "Letter", "Text")])
def test_a_question_with_many_answers_stands_above_each_part_of_them(tmp_path, names, form):
    letters = [f"{a}{b}" for a in "AB" for b in "abcdefghijklm"]
    packets = passages(table(tmp_path / "a.html", quiz(12, letters, form), names), 512)
    assert len(packets) > 12
    last = 0
    for packet in packets:
        lines = [line for line in packet["text"].split("\n") if "---" not in line]
        for q in range(1, 13):
            asked = [i for i, line in enumerate(lines) if f"Question {q}:" in line]
            said = [i for i, line in enumerate(lines) if re.search(rf"Answer {q}[AB]", line)]
            assert len(asked) == bool(said), packet["text"]
            assert not said or asked[0] + 1 == said[0]
        # What a passage only says again is none of its rows.
        first, end = packet["data"]["rows"]
        assert first == last + 1
        last = end
    for unit in (unit for packet in packets for unit in packet.units):
        for text in (unit["text"], unit["excerpt"]):
            for asked, said in where([text], 12, letters) if form != "down" else ():
                assert not said or asked, text


@pytest.mark.parametrize("names", [(), ("Yard", "Goods", "Stock")])
def test_a_row_with_a_value_in_each_column_is_named_by_its_label_alone(tmp_path, names):
    rows = [
        [yard if not n else "", f"{yard} timber of the kind {n}", f"stacked in the shed number {n}"]
        for yard in ("North", "South")
        for n in range(80)
    ]
    packets = passages(table(tmp_path / "a.html", rows, names), 512)
    assert len(packets) > 4
    for text in [packet["text"] for packet in packets] + [u["excerpt"] for packet in packets for u in packet.units]:
        lines = [line for line in text.split("\n") if line.startswith("|") and "---" not in line]
        lines = lines[1:] if names else lines
        for yard in ("North", "South"):
            own = [i for i, line in enumerate(lines) if f"{yard} timber" in line]
            if own:
                above = lines[own[0]] if lines[own[0]].startswith(f"| {yard} |") else lines[own[0] - 1]
                assert re.match(rf"\| {yard} \|(  \|)?$|\| {yard} \| {yard} timber of the kind 0 \|", above), text


def test_a_sum_below_other_rows_has_no_label(tmp_path):
    rows = [[f"Yard {n}", f"{n} crates of nails and screws", f"{n}5"] if n % 3 else ["", "", f"{n}7"] for n in range(1, 200)]
    packets = passages(table(tmp_path / "a.html", rows), 128)
    starts = [packet["text"].split("\n") for packet in packets]
    sums = [lines for lines in starts if re.match(r"\|  \|", lines[1])]
    assert len(sums) > 3 and all(lines[0].startswith("# ") for lines in sums)


def test_a_question_that_would_fill_the_passage_is_told_by_its_number(tmp_path):
    letters = "ABCDEFGHIJKLMNOPQRST"
    rows = quiz(4, letters)
    for q in range(1, 5):
        rows[(q - 1) * 21][1] = f"2*{question(q, ' and back again' * 80)}"
    found = 0
    for text in [packet["text"] for packet in passages(table(tmp_path / "a.html", rows), 512)]:
        for q, (asked, said) in enumerate(where([text], 4, letters), 1):
            if said and not asked:
                assert re.search(rf"^\| {q}\. \|(  \|)?\n\|  \|", text, re.M), text[:300]
                found += 1
    assert found > 3


def test_a_passage_does_not_end_with_the_title_of_the_rows_below_it(tmp_path):
    rows = []
    for n in range(40):
        rows += [[f"3*Stock of the yard {n}"], *([f"Crate {n}-{k}", f"{k}1", f"{k}2"] for k in range(n % 4 + 2))]
    for size in (128, 200, 512):
        packets = passages(table(tmp_path / "a.html", rows, ("Crate", "Spring", "Autumn")), size)
        assert len(packets) > 2
        for packet in packets:
            assert "Stock of the yard" not in packet["text"].split("\n")[-1], packet["text"][-200:]


def test_a_title_below_a_label_stands_once_above_the_rows_of_a_passage(tmp_path):
    rows = []
    for n in range(40):
        rows += [[f"Quay {n}", "", ""], [f"3*Stock of the yard {n}"]]
        rows += [[f"Crate {n}-{k}", f"{k}1", f"{k}2"] for k in range(n % 4 + 2)]
    for size in range(120, 200, 8):
        for packet in passages(table(tmp_path / "a.html", rows, ("Crate", "Spring", "Autumn")), size):
            titles = [line for line in packet["text"].split("\n") if "Stock of the yard" in line]
            assert len(titles) == len(set(titles)), packet["text"]
