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
