"""Text that the structure tree of a tagged PDF hides."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

LINES = [
    "The board reviews the annual plan in spring",
    "Members receive the draft two weeks earlier",
    "Every committee sends a written opinion first",
    "The chair collects open questions by email",
    "Minutes are published after the next meeting",
    "Reserves must cover nine months of spending",
    "Branches report their figures each quarter",
    "The auditor confirms the closing balance",
]


def document(path, pages, tags, *, catalog=b"/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>"):
    """Pages of marked lines, and the elements of the tree as (page, entries)."""
    kids = b" ".join(b"%d 0 R" % (20 + 2 * i) for i in range(len(pages)))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R%s>>" % catalog,
        2: b"<</Type/Pages/Kids[%s]/Count %d>>" % (kids, len(pages)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K[%s]>>"
        % b" ".join(b"%d 0 R" % (100 + i) for i in range(len(tags))),
    }
    for i, lines in enumerate(pages):
        content = b"".join(
            b"/P<</MCID %d>>BDC BT /F 11 Tf 72 %d Td (%s) Tj ET EMC\n" % (n, 700 - n * 16, line.encode())
            for n, line in enumerate(lines)
        )
        objects[20 + 2 * i] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/StructParents %d"
            b"/Resources<</Font<</F 5 0 R>>>>>>" % (21 + 2 * i, i)
        )
        objects[21 + 2 * i] = stream(content)
    for i, (page, entries) in enumerate(tags):
        element = b"<</Type/StructElem/S/P/P 11 0 R/Pg %d 0 R%s>>" % (20 + 2 * page, entries)
        objects[100 + i] = element
    return write(path, dict(sorted(objects.items())))


def tags(order, page=0):
    return [(page, b"/K %d" % n) for n in order]


def order(text):
    return sorted(LINES, key=text.index)


@pytest.mark.parametrize("stand_in", [b"[math]", b"Formula"])
def test_a_stand_in_does_not_hide_a_formula(tmp_path: Path, stand_in):
    lines = [*LINES, "rate = 0.85 last + 0.15 target + 0.5 gap"]
    named = [*tags(range(len(LINES))), (0, b"/ActualText(%s)/K %d" % (stand_in, len(LINES)))]
    text = doctwill.load(document(tmp_path / "a.pdf", [lines], named)).content
    assert [text.count(line) for line in lines] == [1] * len(lines)
    assert stand_in.decode() not in text


def test_a_correction_replaces_the_text_drawn(tmp_path: Path):
    lines = [*LINES, "Wkh rxwormhi gvtirgh wkh jvrxq"]
    named = [*tags(range(len(LINES))), (0, b"/ActualText(The outlook depends on the group)/K 8")]
    text = doctwill.load(document(tmp_path / "a.pdf", [lines], named)).content
    assert text.count("The outlook depends on the group") == 1
    assert "Wkh" not in text


def test_complete_tags_decide_the_order(tmp_path: Path):
    last_first = list(reversed(range(len(LINES))))
    text = doctwill.load(document(tmp_path / "a.pdf", [LINES], tags(last_first))).content
    assert order(text) == LINES[::-1]


def test_a_paragraph_over_two_pages_is_not_repeated(tmp_path: Path):
    rest = [f"Line {n} of the second page adds nothing new" for n in range(8)]
    whole = b"/K[%d <</Type/MCR/Pg 22 0 R/MCID 0>>]" % (len(LINES) - 1)
    named = [*tags(range(len(LINES) - 1)), (0, whole), *tags(range(1, 9), page=1)]
    pages = [LINES, ["and signs the report without remarks", *rest]]
    text = doctwill.load(document(tmp_path / "a.pdf", pages, named)).content
    assert text.count("and signs the report without remarks") == 1
    assert [text.count(line) for line in [*LINES, *rest]] == [1] * 16


@pytest.mark.parametrize(
    "catalog",
    [
        b"",
        b"/StructTreeRoot 999 0 R",
        b"/StructTreeRoot null/MarkInfo 5 0 R",
        b"/StructTreeRoot 1 0 R/MarkInfo<</Marked true>>",
    ],
    ids=["none", "missing", "null", "catalog"],
)
def test_broken_trees_do_not_hide_text(tmp_path: Path, catalog):
    path = document(tmp_path / "a.pdf", [LINES], tags([0]), catalog=catalog)
    text = doctwill.load(path).content
    assert [text.count(line) for line in LINES] == [1] * len(LINES)


@pytest.mark.parametrize("depth", [4, 300])
def test_nested_divisions_keep_the_heading_and_paragraph_in_tag_order(tmp_path, depth):
    # Paint in the opposite order so a fallback to page order is observable.
    content = (
        b"/P<</MCID 0>>BDC BT /F 11 Tf 52 600 Td (Rain in spring) Tj ET EMC\n"
        b"/H1<</MCID 1>>BDC BT /F 16 Tf 52 545 Td (Weather) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 520 710]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/StructTreeRoot/K[7 0 R 8 0 R]>>",
        7: b"<</Type/StructElem/S/H1/P 6 0 R/Pg 3 0 R/K 1>>",
    }
    for i in range(8, 8 + depth):
        objects[i] = b"<</Type/StructElem/S/Div/P %d 0 R/K %d 0 R>>" % (6 if i == 8 else i - 1, i + 1)
    objects[8 + depth] = b"<</Type/StructElem/S/P/P %d 0 R/Pg 3 0 R/K 0>>" % (7 + depth)
    doc = doctwill.load(write(tmp_path / "nested.pdf", objects))
    assert doc.content.index("Weather") < doc.content.index("Rain in spring")
    assert any("flattened" in str(w) for w in doc.warnings) == (depth == 300)
