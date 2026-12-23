"""Which lines above a table are the title of its sheet, for the tables further down: not an approval or a date at the
right, and not the title of the part before."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")
xlwt = pytest.importorskip("xlwt")

BOATS = [
    ["Boat", "Length", "Crew", "Year"],
    ["Heron", 12.5, 4, 1998],
    ["Gull", 9.5, 3, 2004],
    ["Tern", 7.25, 2, 2011],
]
BERTHS = [["Berth", "Depth", "Fee", "Free"], ["North 1", 4.5, 310, 2], ["North 2", 3.75, 280, 0]]
TITLE = "Harbour of Whitby"
APPROVED = "Approved by the harbour master"


def book(path, cells, tables, merged=()):
    """A sheet with these texts in bold type, `(row, column, text)`, and tables that begin in these rows. Titles in
    `merged` reach over two rows and four columns."""
    if path.suffix == ".xls":
        workbook = xlwt.Workbook()
        sheet = workbook.add_sheet("Quay")
        bold = xlwt.easyxf("font: bold on")
        merge = sheet.write_merge
        look = (bold,)
    else:
        workbook = writer.Workbook(path)
        sheet = workbook.add_worksheet("Quay")
        bold = workbook.add_format({"bold": True})
        look = (bold,)

        def merge(top, bottom, left, right, text, form):
            sheet.merge_range(top, left, bottom, right, text, form)

    for row, column, text in cells:
        if (row, column) in merged:
            merge(row, row + 1, column, column + 3, text, bold)
        else:
            sheet.write(row, column, text, bold)
    for top, rows in tables:
        for r, values in enumerate(rows):
            for c, value in enumerate(values):
                sheet.write(top + r, c, value, *(look if r == 0 else ()))
    workbook.save(path) if path.suffix == ".xls" else workbook.close()
    (item,) = doctwill.ingest(path, chunk_size=60)
    return [chunk["text"] for chunk in item.chunks]


def with_word(texts, word):
    found = [text for text in texts if word in text]
    assert found, texts
    return found


@pytest.mark.parametrize("kind", ["xls", "xlsx"])
def test_an_approval_at_the_right_is_no_title_of_the_sheet(tmp_path, kind):
    cells = [(0, 3, APPROVED), (1, 3, "on 4 May 2026")]
    texts = book(tmp_path / f"a.{kind}", cells, [(3, BOATS), (12, BERTHS)])
    assert APPROVED in " ".join(texts)
    assert all(APPROVED not in text for text in with_word(texts, "North 2") if "Heron" not in text)


@pytest.mark.parametrize("kind", ["xls", "xlsx"])
@pytest.mark.parametrize("column", [0, 1, 2])
def test_a_title_at_the_left_or_in_the_middle_is_said_with_every_table(tmp_path, kind, column):
    texts = book(tmp_path / f"a.{kind}", [(0, column, TITLE)], [(2, BOATS), (12, BERTHS)])
    assert all(TITLE in text for word in ("Gull", "North 2") for text in with_word(texts, word))


@pytest.mark.parametrize("kind", ["xls", "xlsx"])
def test_a_title_over_two_rows_is_said_once(tmp_path, kind):
    texts = book(tmp_path / f"a.{kind}", [(0, 0, TITLE)], [(2, BOATS)], merged={(0, 0)})
    assert [text.count(TITLE) for text in with_word(texts, "Heron")] == [1]


def test_a_title_alone_takes_over_from_the_one_before(tmp_path):
    cells = [(0, 0, "I. General part"), (7, 0, "II. Special part")]
    texts = book(tmp_path / "a.xlsx", cells, [(2, BOATS), (14, BERTHS)])
    assert all("I. General part" in text for text in with_word(texts, "Gull"))
    for text in with_word(texts, "North 2"):
        assert "II. Special part" in text and ("I. General part" not in text or "Gull" in text)


def test_another_text_alone_ends_the_title_and_is_none(tmp_path):
    cells = [(0, 0, TITLE), (7, 0, "Signed:")]
    texts = book(tmp_path / "a.xlsx", cells, [(2, BOATS), (14, BERTHS)])
    for text in with_word(texts, "North 2"):
        head = next(part for part in text.split("\n\n") if "North 2" in part).splitlines()[0]
        assert "Signed" not in head and TITLE not in head


@pytest.mark.parametrize(("cell", "heavy"), [("A8", False), ("H8", True)])
def test_a_note_or_the_name_of_a_chart_does_not_end_the_title(tmp_path, cell, heavy):
    path = tmp_path / "a.xlsx"
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Quay")
        bold = workbook.add_format({"bold": True})
        sheet.write("A1", TITLE, bold)
        for top, rows in ((2, BOATS), (14, BERTHS)):
            for r, values in enumerate(rows):
                sheet.write_row(top + r, 0, values, None if r else bold)
        sheet.write(cell, "Counted by the harbour master", bold if heavy else None)
    (item,) = doctwill.ingest(path, chunk_size=60)
    assert all(TITLE in text for text in with_word([c["text"] for c in item.chunks], "North 2"))


def test_titles_that_a_passage_says_are_not_said_again(tmp_path):
    """The version stands at the right and belongs to the first table alone."""
    cells = [(0, 0, TITLE), (0, 3, "Version 8.1"), (1, 0, "Boats and berths")]
    path = tmp_path / "a.xlsx"
    book(path, cells, [(3, BOATS), (9, BERTHS)])
    (item,) = doctwill.ingest(path)
    (chunk,) = item.chunks
    assert chunk["text"].count(TITLE) == chunk["text"].count("Boats and berths") == 1
