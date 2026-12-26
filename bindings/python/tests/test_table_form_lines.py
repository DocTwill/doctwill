"""Rows of an application form around column names remain ordinary data."""

import doctwill
import pytest
from test_header_look import write

FORMATS = ["doc", "docx", "rtf", "xlsx", "xls", "ods"]


def made(path, rows):
    if path.suffix == ".doc":
        from test_table_titles import doc

        path.write_bytes(doc(*([list(map(str, row))] for row in rows))[1])
    elif path.suffix == ".xls":
        from test_framed_rows import xls

        xls(path, rows, [[], []], ())
    elif path.suffix in {".ods", ".xlsx"}:
        from test_sheet_tables import book, ods

        (book if path.suffix == ".xlsx" else ods)(path, dict(enumerate(rows, 1)))
    else:
        write(path, [list(map(str, row)) for row in rows])
    return path


def ledger():
    return [["Ref.", "Fee"], *[[f"Invoice {i}", i + 30] for i in range(24)]]


@pytest.mark.parametrize("kind", FORMATS)
@pytest.mark.parametrize("line", [["12.", "Breakdown of expenses"], ["*", "*"], ["FALSE", "FALSE"]])
def test_a_numbered_title_and_markers_stay_above_the_column_names(tmp_path, kind, line):
    path = made(tmp_path / f"form.{kind}", [line, *ledger()])
    table = doctwill.load(path).tables[-1]
    assert table["headers"] == ["Ref.", "Fee"]
    if table["rows"] == 26:
        assert table["header_rows"] == [2]
    (result,) = doctwill.ingest(path, chunk_size=64)
    text = "\n".join(packet["text"] for packet in result.chunks)
    assert text.count(line[-1]) == line.count(line[-1])
    assert "Invoice 23" in text and "Fee" in result.chunks[-1]["text"]
    assert line[-1] not in result.chunks[-1]["text"]


@pytest.mark.parametrize("kind", FORMATS)
def test_empty_form_fields_are_not_titles_of_the_rows_below(tmp_path, kind):
    fields = ["Surname", "First name", "Home address"]
    path = made(tmp_path / f"form.{kind}", [[field, ""] for field in fields] + ledger())
    (result,) = doctwill.ingest(path, chunk_size=64)
    text = "\n".join(packet["text"] for packet in result.chunks)
    assert len(result.chunks) > 2
    assert all(text.count(field) == 1 for field in fields)
    assert "Fee" in result.chunks[-1]["text"] and "Invoice 23" in text


@pytest.mark.parametrize("kind", ["docx", "rtf", "xlsx", "ods"])
@pytest.mark.parametrize("titles", [["Department", "Annual costs"], ["Country", "District"]])
def test_a_single_word_over_a_heading_can_still_be_a_title(tmp_path, kind, titles):
    path = made(tmp_path / f"ledger.{kind}", [[name, ""] for name in titles] + ledger())
    (result,) = doctwill.ingest(path, chunk_size=100)
    assert all(name in result.chunks[-1]["text"] for name in titles)


def test_declared_names_and_a_pair_of_boolean_alternatives_stay_names(tmp_path):
    path = tmp_path / "choices.html"
    for names in [["FALSE", "FALSE"], ["*", "*"], ["TRUE", "FALSE"]]:
        row = "".join(f"<th>{name}</th>" for name in names)
        path.write_text(f"<table><tr>{row}</tr><tr><td>18</td><td>13</td></tr></table>")
        table = doctwill.load(path).tables[0]
        assert table["header_rows"] == [1] and table["headers"] == names


@pytest.mark.parametrize(("left", "number"), [(0, "3)"), (2, "16.")])
def test_indented_answer_choices_stay_with_the_numbered_prompt(tmp_path, left, number):
    from test_sheet_tables import book

    path = tmp_path / "survey.xlsx"
    prompt = "Choose the nearest station"
    choices = [f"Location {i} on the northern bank" for i in range(48)]
    gap = [None] * left
    data = {1: [*gap, number, prompt]}
    for i, answer in enumerate(choices):
        data[2 + i] = [*gap, None, "ABCD"[i % 4], answer]
    book(path, data)
    (result,) = doctwill.ingest(path, chunk_size=160)
    answers = [part for part in result.chunks if part["kind"] == "row"]
    assert len(answers) > 2
    for part in answers:
        assert f"{number} | {prompt}" in part["text"]
        assert not part["evidence"][0].get("header_rows")
        assert all(f"{number} | {prompt}" in unit["text"] for unit in part.units)
    assert all(sum(answer in part["text"] for part in answers) == 1 for answer in choices)


def test_an_aligned_header_after_a_numbered_form_can_start_in_another_column(tmp_path):
    from test_sheet_tables import book

    path = tmp_path / "expenses.xlsx"
    line = ["16.", "Breakdown of expenses"]
    rows = {n: [None, None, *cells] for n, cells in enumerate([line, *ledger()], 1)}
    book(path, rows)
    (result,) = doctwill.ingest(path, chunk_size=80)
    assert "Invoice 23" in result.chunks[-1]["text"]
    assert "Fee" in result.chunks[-1]["text"]
    assert sum(line[1] in part["text"] for part in result.chunks) == 1
