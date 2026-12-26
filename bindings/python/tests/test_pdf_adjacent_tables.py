"""Separate a word table from the dated table below it."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def two_tables(path, *, first=2, extra=9, shared=False):
    page = canvas(path)
    info = [
        ["Place", "The town and the island"],
        ["Season", "May until October"],
        ["Coverage", "Visitors and members"],
        ["Basis", "Registered arrivals"],
    ][:first]
    rates = [
        ["Dues", "2022", "2023"],
        ["Parking", "108", "92"],
        ["Meals", "418", "326"],
        ["Other", "943", "640"],
        ["Excursions", "57", "178"],
    ]
    page.setFont("Helvetica", 10)
    y = 716
    for name, value in info:
        page.drawString(72, y, name)
        page.drawString(260 if shared else 178, y, value)
        y -= 15
    y -= extra
    for a, b, c in rates:
        page.drawString(72, y, a)
        page.drawString(260, y, b)
        page.drawString(400, y, c)
        y -= 15
    page.save()
    return doctwill.load(path), info, rates


@pytest.mark.parametrize("first", [2, 3, 4])
@pytest.mark.parametrize("shared", [False, True])
def test_a_table_of_words_before_a_dated_table(tmp_path, first, shared):
    doc, info, rates = two_tables(tmp_path / "words.pdf", first=first, shared=shared)
    assert rows(doc.content) == [*info, *rates], doc.content
    assert [(t["rows"], t["columns"]) for t in doc.tables] == [(len(info), 2), (len(rates), 3)]


def test_a_continuous_table_without_a_break_keeps_its_descriptions(tmp_path):
    doc, info, rates = two_tables(tmp_path / "continuous.pdf", first=3, extra=0, shared=True)
    assert len(doc.tables) == 1, doc.content
    assert [[cell for cell in row if cell] for row in rows(doc.content)] == [*info, *rates]


def test_one_pair_of_words_directly_above_dated_columns_is_not_a_table(tmp_path):
    doc, _, rates = two_tables(tmp_path / "single.pdf", first=1, extra=9)
    assert len([part for part in doc.content.split("\n\n") if part.startswith("|")]) == 1, doc.content
    assert all(v in doc.content for row in rates for v in row)
