"""Titles of plain text files: underlined ones, and those that begin at the left while other text is indented."""

import doctwill
import pytest


def load(text, name="notes.txt"):
    return doctwill.load_bytes(name, text.encode())


def titles(doc):
    found = [b for b in doc.blocks if b["kind"] == "heading"]
    texts = [doc.content.encode()[b["start"] : b["end"]].decode() for b in found]
    assert all(t.startswith("#" * b["level"] + " ") for t, b in zip(texts, found, strict=True))
    return [(b["level"], t.lstrip("# ")) for t, b in zip(texts, found, strict=True)]


def test_lines_of_signs_underline_titles():
    doc = load(
        "=======\nPumps 2\n=======\n\nIntro\n=====\n\nOil the shaft.\n\nCare\n----\nEvery week.\n\n"
        "Seals\n~~~~~\n\nRest\n====\n\nEnd"
    )
    assert titles(doc) == [(1, "Pumps 2"), (2, "Intro"), (3, "Care"), (4, "Seals"), (2, "Rest")]
    # The marks of a heading take the place of the signs, and no other line changes.
    assert doc.content == (
        "# Pumps 2\n\n## Intro\n\nOil the shaft.\n\n### Care\nEvery week.\n\n#### Seals\n\n## Rest\n\nEnd"
    )
    assert [b["source"]["first"] for b in doc.blocks] == [2, 5, 8, 10, 12, 14, 17, 20]
    assert doc.metadata["line_count"] == 20


@pytest.mark.parametrize(
    ("text", "found"),
    [
        ("安裝\n====\n\nx", [(1, "安裝")]),
        ("安裝\n==\n\nx", []),
        ("安裝\n===\n\nx", [(1, "安裝")]),
        # One sign too few or a few too many
        ("Setup\n----\n\nx\n\nUse it\n---------\n\nx", [(1, "Setup"), (1, "Use it")]),
        # A title with room on both sides between two lines
        ("===========\n Care\n===========\n\nx", [(1, "Care")]),
        ("INTRODUCTION\n------------\n\nx", [(1, "INTRODUCTION")]),
        ("Setup\r\n-----\r\n\r\nx", [(1, "Setup")]),
    ],
)
def test_the_signs_are_about_as_many_as_those_of_the_title(text, found):
    assert titles(load(text)) == found


@pytest.mark.parametrize(
    "text",
    [
        # Lines that part the text, tables, entries, code, and text above
        "Regards, Ann\n--------------------------------\nOn Monday Bob wrote:",
        "Name        Price\n-----------------\nSeal          3.50",
        "| Name |\n--------\n| Seal |",
        "- entry\n-------\n",
        "    Setup\n    -----\n",
        "The last line\nof a paragraph\n--------------\n\nx",
        "=====\n=====\n=====\n",
        "Setup\n\n-----\n\nx",
        "Name   Price\n----   -----\nSeal   3.50",
        "ab\n--\n\nx",
    ],
)
def test_other_lines_of_signs_stay(text):
    doc = load(text)
    assert titles(doc) == []
    assert doc.content == text


RFC = """Network Working Group                                      A. Lin
Request for Comments: 9999                               May 2026


Status of This Memo

   This memo is about pumps and says how to care for them.  It has
   no other aim.

Table of Contents

   1.  Introduction . . . . . . . . . . . . . . . . . . . . .   1
   2.  Care . . . . . . . . . . . . . . . . . . . . . . . . .   1
     2.1.  max-age  . . . . . . . . . . . . . . . . . . . . .   1

1.  Introduction

   A pump moves water from one tank to another.  It has a shaft.

2.  Care

2.1.  max-age

   Oil the shaft every week:

      pump oil --all

2.1.1.  Seals and the Shaft

   A seal lasts for a year.

pumpTable OBJECT-TYPE

   SYNTAX SEQUENCE OF Pump

PumpEntry

   The entry of one pump.

3.  Open the valve, then

   wait for an hour.

This line is a sentence

   and it goes on here.

Appendix A.  Terms

   Tank: holds water.

A.1.  Old Terms

   None.

Authors' Addresses

   Ann Lin
"""


def test_titles_at_the_left_of_indented_text():
    doc = load(RFC)
    assert titles(doc) == [
        (2, "Status of This Memo"),
        (2, "Table of Contents"),
        (2, "1.  Introduction"),
        (2, "2.  Care"),
        (3, "2.1.  max-age"),
        (4, "2.1.1.  Seals and the Shaft"),
        (2, "3.  Open the valve, then"),
        (2, "Appendix A.  Terms"),
        (3, "A.1.  Old Terms"),
        (2, "Authors' Addresses"),
    ]
    # Nothing but the marks comes in.
    assert [line.lstrip("# ") for line in doc.content.split("\n")] == [
        line.lstrip() for line in RFC.split("\n")
    ]


@pytest.mark.parametrize(
    "text",
    [
        # Text that begins at the left itself, entries one after another, and entries of several lines
        "1. Introduction\n\nA pump moves water.\n\n2. Care\n\nOil the shaft.\n",
        "   Steps\n   of the day:\n   three\n   four\n\n1. Open the valve\n\n2. Close the valve\n\n3. Rest\n",
        "1. Open the valve\n   with both hands\n   and wait\n\n2. Close the valve\n   with both hands\n   and go\n",
    ],
)
def test_other_numbered_lines_stay(text):
    assert titles(load(text)) == []


def test_passages_name_the_section_of_a_text_file(tmp_path):
    path = tmp_path / "pumps.txt"
    body = "   Oil the shaft of the pump every week, and look at the seals.\n" * 40
    path.write_text(f"1.  Introduction\n\n{body}\n2.  Care\n\n2.1.  Seals\n\n{body}{body}", encoding="utf-8")
    (item,) = doctwill.ingest([path], chunk_size=512)
    first, *_, last = [chunk["text"] for chunk in item.chunks]
    assert len(item.chunks) > 3
    assert "1.  Introduction" in first and "2.1.  Seals" not in first
    assert "2.  Care" in last and "2.1.  Seals" in last and "Introduction" not in last
