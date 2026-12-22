"""Words that the end of a line divides with a hyphen are joined, and compounds keep their hyphen."""

from __future__ import annotations

import doctwill
import pytest


def page(path, lines, x=72, top=700, lead=13, size=11):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    canvas.setFont("Times-Roman", size)
    for i, line in enumerate(lines):
        canvas.drawString(x, top - lead * i, line)
    canvas.save()
    return doctwill.load(path)


def test_a_word_divided_at_the_end_of_a_line(tmp_path):
    doc = page(
        tmp_path / "divided.pdf",
        [
            "At the same time, the decompo-",
            "sition gases such as hydrogen and nitrogen",
            "leave the vessel, and the propor-",
            "tion of the solid grows with each hour.",
        ],
    )
    assert "the decomposition gases" in doc.content
    assert "the proportion of the solid" in doc.content
    assert "decompo-" not in doc.content


def test_a_compound_divided_at_the_end_of_a_line(tmp_path):
    doc = page(
        tmp_path / "compound.pdf",
        [
            "The plan names a term and is long, and the long-",
            "term goals of the board are set out in it.",
            "The well-known rules of the board are well-",
            "known to all of the members of the club.",
        ],
    )
    # Both parts stand alone elsewhere.
    assert "the long-term goals" in doc.content
    # The word is written with its hyphen inside a line.
    assert "are well-known to all" in doc.content


def test_the_word_in_one_piece_decides(tmp_path):
    doc = page(
        tmp_path / "piece.pdf",
        [
            "The overall cost is over the plan, all told, and over-",
            "all it is high for the year.",
        ],
    )
    assert "and overall it is high" in doc.content


def test_names_and_addresses_keep_their_hyphens(tmp_path):
    doc = page(
        tmp_path / "names.pdf",
        [
            "The house of Saxe-",
            "Coburg stood near the river, see example.org/decompo-",
            "sition for the details of the plan.",
        ],
    )
    assert "Saxe-Coburg" in doc.content
    assert "example.org/decompo-sition" in doc.content


def test_words_divided_in_the_cells_of_a_table(tmp_path):
    path = tmp_path / "cells.pdf"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    canvas.setFont("Times-Roman", 11)
    rows = [
        [["Part"], ["Use"], ["Remark"]],
        [["Valve"], ["closes the vessel after the decompo-", "sition of the gas"], ["well-known"]],
        [["Gauge"], ["shows the pressure and the tempera-", "ture of the vessel"], ["a well-", "known part"]],
    ]
    edges, top = [72, 150, 350, 470], 700
    for row in rows:
        low = top - 13 * max(map(len, row)) - 6
        for left, right, lines in zip(edges[:-1], edges[1:], row, strict=True):
            canvas.rect(left, low, right - left, top - low)
            for i, line in enumerate(lines):
                canvas.drawString(left + 4, top - 13 * (i + 1), line)
        top = low
    canvas.save()
    doc = doctwill.load(path, include_table_cells=True)
    assert "after the decomposition of the gas" in doc.content, doc.content
    assert "the temperature of the vessel" in doc.content, doc.content
    assert "a well-known part" in doc.content, doc.content
    (table,) = doc.tables
    cells = [cell["text"] for cell in table["cells"]]
    assert "closes the vessel after the decomposition of the gas" in cells, cells
    (item,) = doctwill.ingest(path)
    units = [unit["text"] for chunk in item.chunks for unit in chunk.units]
    text = "\n".join(units + [chunk["text"] for chunk in item.chunks])
    assert "decompo-" not in text and "tempera-" not in text, text


def bold(path, lines, top=700, lead=13, size=11):
    """Lines of runs, each a text in bold or not."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for i, runs in enumerate(lines):
        x = 72
        for text, heavy in runs:
            font = "Times-Bold" if heavy else "Times-Roman"
            canvas.setFont(font, size)
            canvas.drawString(x, top - lead * i, text)
            x += canvas.stringWidth(text, font, size)
    canvas.save()
    return doctwill.load(path).content


BEFORE = "The members met in the hall of the town at nine in the morning and"
AFTER = "All of them went home in the evening, when the lamps of the town were lit."


def test_a_bold_sentence_over_several_lines_is_one_run(tmp_path):
    text = bold(
        tmp_path / "bold.pdf",
        [
            [(BEFORE, False)],
            [("voted, ", False), ("that no gas of the decompo-", True)],
            [("sition may leave the vessel before the end of the experi-", True)],
            [("ment", True), (", and wrote it down in the book of the town.", False)],
            [(AFTER, False)],
        ],
    )
    run = "**that no gas of the decomposition may leave the vessel before the end of the experiment**"
    assert run in text, text


def test_a_plain_blank_between_bold_words_ends_no_run(tmp_path):
    words = ["none", "of", "the", "rules", "of", "the", "house", "may", "change", "this", "year"]
    runs = [part for word in words for part in ((word, True), (" ", False))]
    text = bold(tmp_path / "blank.pdf", [[(BEFORE, False)], runs, [(AFTER, False)]])
    assert "**none of the rules of the house may change this year**" in text, text


def test_a_run_that_changes_its_style_at_the_end_of_a_line_ends_there(tmp_path):
    text = bold(
        tmp_path / "ends.pdf",
        [
            [("The first rule of the house is the one that all of them know by heart", True)],
            [("and nobody has to read it out loud, " + "when the members meet again.", False)],
            [(AFTER, False)],
        ],
    )
    assert "know by heart**" in text, text
    assert "**and nobody" not in text, text
