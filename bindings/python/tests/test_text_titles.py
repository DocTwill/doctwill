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


def middle(*lines):
    width = max(map(len, RFC.split("\n")))
    return "".join(" " * ((width - len(line)) // 2) + line + "\n" for line in lines)


def test_a_title_in_the_middle_of_the_page():
    head, body = RFC.split("\n\n\n", 1)
    title = "Care of Pumps with One Shaft and", "of Their Seals (pumps*)"
    for page in (f"{head}\n\n\n{middle(*title)}\n{body}", f"{middle(*title)}\n\n{body}"):
        doc = load(page)
        assert titles(doc)[:2] == [(1, " ".join(title)), (2, "Status of This Memo")]
        assert titles(doc)[2:] == titles(load(RFC))[1:]
        # It is one heading of two lines, and nothing else changes.
        lines = [line.lstrip() for line in page.split("\n")]
        first = lines.index(title[0])
        block = next(b for b in doc.blocks if b["kind"] == "heading")
        assert (block["source"]["first"], block["source"]["last"]) == (first + 1, first + 2)
        lines[first : first + 2] = [" ".join(title)]
        assert [line.lstrip("# ") for line in doc.content.split("\n")] == lines
        assert doc.metadata["line_count"] == page.count("\n") + 1
    assert titles(load(f"{head}\r\n\r\n{middle('HTTP/3')}\r\n{body}"))[0] == (1, "HTTP/3")


@pytest.mark.parametrize(
    "lines",
    [
        # Beside the middle, a sentence, five lines, and a row of a table
        ("        Care of Pumps",),
        ("The pump of a mill needs care.",),
        ("Care", "of", "all", "the", "Pumps"),
        ("Pump   Seal   Shaft",),
    ],
)
def test_other_lines_in_the_middle_stay(lines):
    head, body = RFC.split("\n\n\n", 1)
    doc = load(f"{head}\n\n{middle(*lines)}\n{body}")
    assert titles(doc) == titles(load(RFC))
    assert all(line.strip() in doc.content for line in lines)


def test_a_line_in_the_middle_is_no_title_above_other_text():
    for page in (
        f"{middle('Care of Pumps')}\nOil the shaft\nevery week.\n",
        f"{middle('Care of Pumps')}\nOil it.\n",
    ):
        assert titles(load(RFC.split("\n\n\n")[0] + "\n\n" + page)) == []


def test_every_passage_of_a_memo_has_its_title(tmp_path):
    path = tmp_path / "memo.txt"
    head, body = RFC.split("\n\n\n", 1)
    text = "   Oil the shaft of the pump every week, and look at the seals.\n" * 60
    path.write_text(f"{head}\n\n{middle('Care of Pumps')}\n{body}\n4.  Rest\n\n{text}", encoding="utf-8")
    (item,) = doctwill.ingest([path], chunk_size=512)
    records = [text for text, _ in item.records()]
    assert len(records) > 3
    assert all("Care of Pumps" in text for text in records)


def test_passages_name_the_section_of_a_text_file(tmp_path):
    path = tmp_path / "pumps.txt"
    body = "   Oil the shaft of the pump every week, and look at the seals.\n" * 40
    path.write_text(f"1.  Introduction\n\n{body}\n2.  Care\n\n2.1.  Seals\n\n{body}{body}", encoding="utf-8")
    (item,) = doctwill.ingest([path], chunk_size=512)
    first, *_, last = [chunk["text"] for chunk in item.chunks]
    assert len(item.chunks) > 3
    assert "1.  Introduction" in first and "2.1.  Seals" not in first
    assert "2.  Care" in last and "2.1.  Seals" in last and "Introduction" not in last


def headings(path):
    return [" ".join(entry["title"].split()) for entry in doctwill.read_layout(path).outline()]


@pytest.mark.parametrize(
    ("lines", "found"),
    [
        # Parts of a wrapped text that begin as titles do
        (
            [
                "The pump runs until the lever is in the position that is shown in",
                "Section 4 of this book. Turn it off before you look at the seals, see",
                "4.2 on seals and what is said there about the oil, and then turn the",
                "PUMP ON AGAIN.",
                "",
                "Section 5 tells how to oil the shaft, and what to do when the shaft is",
                "worn.",
                "",
                "4.1 Seals",
                "",
                "Every week.",
            ],
            ["4.1 Seals"],
        ),
        # Capitals within a list
        (
            [
                "Section 2 Signs",
                "",
                "0041 CAPITAL A",
                "0042 CAPITAL B",
                "0043 CAPITAL C",
                "",
                "READ THIS FIRST",
                "",
                "x",
            ],
            ["Section 2 Signs", "0041 CAPITAL A", "READ THIS FIRST"],
        ),
        # Titles right above their text, also longer ones
        (
            [
                "1.1 Scope",
                "This book is for all who look after a pump.",
                "Section 2 Care of pumps and of seals",
                "Oil it.",
                "HOW TO OIL",
                "Turn it off.",
            ],
            ["1.1 Scope", "Section 2 Care of pumps and of seals", "HOW TO OIL"],
        ),
        # Clauses with one line for each
        (
            [
                "第一章 總則",
                "第一條 本公司依照公司法規定組織之，定名為雙綾幫浦股份有限公司，總公司設於臺北市。",
                "第二條 本公司所營事業如下：",
                "第三條 股份之轉讓依法辦理",
            ],
            [
                "第一章 總則",
                "第一條 本公司依照公司法規定組織之，定名為雙綾幫浦股份有限公司，總公司設於臺北市。",
                "第二條 本公司所營事業如下：",
                "第三條 股份之轉讓依法辦理",
            ],
        ),
        # Marks at the right side, as the help files of Vim have them, and a line of signs
        (
            [
                f"{'*pump-care*':>78}",
                "1.1 Care ~",
                "Oil the shaft of the pump every week.",
                "",
                "=" * 78,
                "1.2 Seals\t\t\t\t\t\t\t*pump-seals*",
                "tag\tcommand",
            ],
            ["1.1 Care ~", "1.2 Seals *pump-seals*"],
        ),
    ],
)
def test_a_part_of_a_wrapped_text_heads_no_passage(tmp_path, lines, found):
    path = tmp_path / "pumps.txt"
    path.write_text("\n".join(lines), encoding="utf-8")
    assert headings(path) == found


def test_a_mark_or_a_line_of_a_program_in_capitals_heads_no_passage(tmp_path):
    path = tmp_path / "pumps.md"
    oil = "Oil the shaft of the pump every week.\n\n" * 30
    for mark in ("> [!WARNING]\n> Turn it off.", "MAX_PUMPS = [", "<!-- PUMPS END -->", "* `PUMP_ONE`"):
        path.write_text(
            f"# Pumps\n\n## Care\n\n{mark}\n\n{oil}\n\nREAD THIS (A-1), TOO\n\nx\n", encoding="utf-8"
        )
        assert headings(path) == ["Pumps", "Care", "READ THIS (A-1), TOO"]
        (item,) = doctwill.ingest([path], chunk_size=128)
        # The passages below keep the title of their section.
        assert len(item.chunks) > 2
        assert "Care" in " ".join([item.chunks[1]["text"], *map(str, item.chunks[1].get("context", ()))])


def test_an_entry_of_a_contents_list_heads_no_passage(tmp_path):
    entries = [
        "Chapter 1: Scope\t3",
        "1.2\tCare of pumps\t12",
        "Annex A: Terms ........ iv",
        "2.1.  Seals  . . . . . . 9",
    ]
    rest = ["Chapter 1: Scope", "All pumps.", "1.3\tThe year 2027"]
    text, rtf = tmp_path / "pumps.txt", tmp_path / "pumps.rtf"
    text.write_text("\n\n".join(entries + rest), encoding="utf-8")
    lines = [line.replace("\t", "\\tab ") for line in entries + rest]
    rtf.write_text("{\\rtf1 " + "".join(f"\\pard {line}\\par\n" for line in lines) + "}", encoding="ascii")
    for path in (text, rtf):
        assert headings(path) == ["Chapter 1: Scope", "1.3 The year 2027"]
        (item,) = doctwill.ingest([path], chunk_size=512)
        # The list itself stays in the text.
        assert all(entry.split()[1] in item.chunks[0]["text"] for entry in entries)
