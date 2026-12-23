"""Text that the structure tree of a tagged PDF hides."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_page_titles import paragraph, tagged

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
    lines = [*LINES, "The out1ook depends on the group"]
    named = [*tags(range(len(LINES))), (0, b"/ActualText(The outlook depends on the group)/K 8")]
    text = doctwill.load(document(tmp_path / "a.pdf", [lines], named)).content
    assert text.count("The outlook depends on the group") == 1
    assert "out1ook" not in text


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


def test_tagged_ordered_list_and_note_labels_do_not_get_bullet_prefix(tmp_path):
    """Tagged ordered list labels (<LI><Lbl>1.</Lbl>) and note labels (<Note><Lbl>1</Lbl>)
    must not receive a spurious '- ' bullet prefix."""
    content = (
        b"/P<</MCID 0>>BDC BT /F 11 Tf 72 700 Td (Lead paragraph.) Tj ET EMC\n"
        b"/Lbl<</MCID 1>>BDC BT /F 11 Tf 90 676 Td (1.) Tj ET EMC\n"
        b"/LBody<</MCID 2>>BDC BT /F 11 Tf 108 676 Td (First step) Tj ET EMC\n"
        b"/Lbl<</MCID 3>>BDC BT /F 11 Tf 90 658 Td (2.) Tj ET EMC\n"
        b"/LBody<</MCID 4>>BDC BT /F 11 Tf 108 658 Td (Second step) Tj ET EMC\n"
        b"/Lbl<</MCID 5>>BDC BT /F 11 Tf 90 640 Td ((a)) Tj ET EMC\n"
        b"/LBody<</MCID 6>>BDC BT /F 11 Tf 108 640 Td (Lettered step) Tj ET EMC\n"
        b"/Lbl<</MCID 7>>BDC BT /F 11 Tf 90 622 Td (\\225) Tj ET EMC\n"
        b"/LBody<</MCID 8>>BDC BT /F 11 Tf 108 622 Td (Bullet step) Tj ET EMC\n"
        b"/Lbl<</MCID 9>>BDC BT /F 10 Tf 72 100 Td (1) Tj ET EMC\n"
        b"/P<</MCID 10>>BDC BT /F 10 Tf 86 100 Td (Footnote body text.) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K[12 0 R 13 0 R 26 0 R]>>",
        12: b"<</Type/StructElem/S/P/P 11 0 R/Pg 3 0 R/K 0>>",
        13: b"<</Type/StructElem/S/L/P 11 0 R/K[14 0 R 17 0 R 20 0 R 23 0 R]>>",
        14: b"<</Type/StructElem/S/LI/P 13 0 R/K[15 0 R 16 0 R]>>",
        15: b"<</Type/StructElem/S/Lbl/P 14 0 R/Pg 3 0 R/K 1>>",
        16: b"<</Type/StructElem/S/LBody/P 14 0 R/Pg 3 0 R/K 2>>",
        17: b"<</Type/StructElem/S/LI/P 13 0 R/K[18 0 R 19 0 R]>>",
        18: b"<</Type/StructElem/S/Lbl/P 17 0 R/Pg 3 0 R/K 3>>",
        19: b"<</Type/StructElem/S/LBody/P 17 0 R/Pg 3 0 R/K 4>>",
        20: b"<</Type/StructElem/S/LI/P 13 0 R/K[21 0 R 22 0 R]>>",
        21: b"<</Type/StructElem/S/Lbl/P 20 0 R/Pg 3 0 R/K 5>>",
        22: b"<</Type/StructElem/S/LBody/P 20 0 R/Pg 3 0 R/K 6>>",
        23: b"<</Type/StructElem/S/LI/P 13 0 R/K[24 0 R 25 0 R]>>",
        24: b"<</Type/StructElem/S/Lbl/P 23 0 R/Pg 3 0 R/K 7>>",
        25: b"<</Type/StructElem/S/LBody/P 23 0 R/Pg 3 0 R/K 8>>",
        26: b"<</Type/StructElem/S/Note/P 11 0 R/K[27 0 R 28 0 R]>>",
        27: b"<</Type/StructElem/S/Lbl/P 26 0 R/Pg 3 0 R/K 9>>",
        28: b"<</Type/StructElem/S/P/P 26 0 R/Pg 3 0 R/K 10>>",
    }
    doc = doctwill.load(write(tmp_path / "lists_and_note.pdf", objects))
    lines = [line.strip() for line in doc.content.splitlines() if line.strip()]
    assert "1. First step" in lines, doc.content
    assert "2. Second step" in lines, doc.content
    assert "(a) Lettered step" in lines, doc.content
    assert "- Bullet step" in lines, doc.content
    assert "- 1. First step" not in doc.content, doc.content
    assert "- 2. Second step" not in doc.content, doc.content
    assert "- (a)" not in doc.content, doc.content
    assert "- 1" not in lines, doc.content
    assert "Footnote body text." in doc.content, doc.content


def test_a_layer_of_blanks_does_not_cut_items_into_words(tmp_path: Path):
    """Acrobat can write the blanks between the words of a page once more, in a layer of their own.

    Long and short items in turn look like two columns, so that the page is read by its places."""
    texts = [["Ask", "before you", "help the guests"], ["Ask them"]] * 5
    layer, items = b"/Artifact<</Type/Layout>>BDC BT 3 Tr /F 10 Tf\n", b""
    kids = b" ".join(b"%d 0 R" % (20 + 2 * n) for n in range(len(texts)))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        # Every letter is half an em wide.
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
        b"/FirstChar 32/LastChar 126/Widths[%s]>>" % b" ".join([b"500"] * 95),
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K 12 0 R>>",
        12: b"<</Type/StructElem/S/L/P 11 0 R/K[%s]>>" % kids,
    }
    for n, words in enumerate(texts):
        y = 676 - 16 * n
        shown = b"-500".join(b"(%s)" % w.encode() for w in words)
        items += b"/LBody<</MCID %d>>BDC BT 0 Tr /F 10 Tf 90 %d Td [%s] TJ ET EMC\n" % (n, y, shown)
        gaps = [i for i, c in enumerate(" ".join(words)) if c == " "]
        layer += b"".join(b"1 0 0 1 %d %d Tm ( ) Tj\n" % (90 + 5 * i, y) for i in gaps)
        objects[20 + 2 * n] = b"<</Type/StructElem/S/LI/P 12 0 R/K %d 0 R>>" % (21 + 2 * n)
        objects[21 + 2 * n] = b"<</Type/StructElem/S/LBody/P %d 0 R/Pg 3 0 R/K %d>>" % (20 + 2 * n, n)
    objects[4] = stream(layer + b"ET EMC\n" + items)
    text = doctwill.load(write(tmp_path / "blanks.pdf", dict(sorted(objects.items())))).content
    assert text.strip() == "\n".join("- " + " ".join(words) for words in texts), text


def test_scrambled_same_line_mcids_inside_one_tagged_block_read_left_to_right(tmp_path):
    """Acrobat's auto-tagger can list MCIDs of one single horizontal LTR line
    out of visual order inside one `<Span>` (e.g. `/K [ 4 2 0 1 3 5 ]`). When
    all pieces share one tagged block and one horizontal baseline and form a
    contiguous LTR line, they must be sorted left-to-right."""
    # Exact Helvetica advances at 18pt / 14pt:
    # "Range" (14pt): R(722)+a(556)+n(556)+g(556)+e(556) = 2946 -> 41.24pt -> x=72..113.24
    # "R" (14pt): 722 -> 10.11pt -> x=113.24..123.35
    # "s in Class" (14pt): s(500)+ (278)+i(222)+n(556)+ (278)+C(722)+l(222)+a(556)+s(500)+s(500) = 4334 -> 60.68pt -> x=123.35..184.03
    # "R" (14pt): 722 -> 10.11pt -> x=184.03..194.14
    # "oom appli" (14pt): o(556)+o(556)+m(833)+ (278)+a(556)+p(556)+p(556)+l(222)+i(222) = 4335 -> 60.69pt -> x=194.14..254.83
    # "C" (14pt): 722 -> 10.11pt -> x=254.83..264.94
    # "ation" (14pt): x=264.94
    content = (
        b"/Span<</MCID 0>>BDC BT /F 14 Tf 72 700 Td (Range) Tj ET EMC\n"
        b"/Span<</MCID 1>>BDC BT /F 14 Tf 113.24 700 Td (R) Tj ET EMC\n"
        b"/Span<</MCID 2>>BDC BT /F 14 Tf 123.35 700 Td (s in Class) Tj ET EMC\n"
        b"/Span<</MCID 3>>BDC BT /F 14 Tf 184.03 700 Td (R) Tj ET EMC\n"
        b"/Span<</MCID 4>>BDC BT /F 14 Tf 194.14 700 Td (oom appli) Tj ET EMC\n"
        b"/Span<</MCID 5>>BDC BT /F 14 Tf 254.83 700 Td (C) Tj ET EMC\n"
        b"/Span<</MCID 6>>BDC BT /F 14 Tf 264.94 700 Td (ation) Tj ET EMC\n"
        b"/P<</MCID 7>>BDC BT /F 11 Tf 72 660 Td (Submit application by email.) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K[12 0 R 14 0 R]>>",
        12: b"<</Type/StructElem/S/P/P 11 0 R/K 13 0 R>>",
        # Scrambled MCID order inside one <Span>, exactly like Acrobat XFA output:
        13: b"<</Type/StructElem/S/Span/P 12 0 R/Pg 3 0 R/K[5 3 1 0 2 4 6]>>",
        14: b"<</Type/StructElem/S/P/P 11 0 R/Pg 3 0 R/K 7>>",
    }
    doc = doctwill.load(write(tmp_path / "scrambled_span.pdf", objects))
    assert "RangeRs in ClassRoom appliCation" in doc.content, doc.content
    assert "Submit application by email." in doc.content, doc.content


def test_small_caps_across_distinct_mcids_does_not_duplicate_tail(tmp_path):
    """When a multi-char run (21pt 'Class') and a smaller touching run (14.7pt
    'Room') sit in different MCIDs, `merge_spans` must not append 'Room' onto
    'Class' via `small_caps_glue` while also emitting 'Room' as its own span
    ('ClassRoomRoom')."""
    # Helvetica "Class" at 21pt: C(722)+l(222)+a(556)+s(500)+s(500) = 2500 -> 52.5pt -> x=72..124.5
    content = (
        b"/Span<</MCID 0>>BDC BT /F 21 Tf 72 700 Td (Class) Tj ET EMC\n"
        b"/Span<</MCID 1>>BDC BT /F 14.7 Tf 124.5 700 Td (Room) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K 12 0 R>>",
        12: b"<</Type/StructElem/S/P/P 11 0 R/Pg 3 0 R/K[0 1]>>",
    }
    doc = doctwill.load(write(tmp_path / "small_caps_mcid.pdf", objects))
    assert "ClassRoom" in doc.content, doc.content
    assert "ClassRoomRoom" not in doc.content, doc.content


def test_stale_struct_tree_nodes_for_deleted_pages_do_not_alias_onto_page_one(tmp_path):
    """When a single page is extracted from a multi-page tagged PDF, the retained
    `/StructTreeRoot` often still holds `<Table>` / `<TD>` / `<MCR>` elements
    whose `/Pg` points to deleted page objects absent from `/Pages`. Those stale
    nodes must never default to page 0 and duplicate page 1's MCIDs into phantom
    tables."""
    content = (
        b"/P<</MCID 0>>BDC BT /F 12 Tf 72 720 Td (Quarterly Summary) Tj ET EMC\n"
        b"/TD<</MCID 1>>BDC BT /F 10 Tf 72 680 Td (Segment) Tj ET EMC\n"
        b"/TD<</MCID 2>>BDC BT /F 10 Tf 220 680 Td (Revenue) Tj ET EMC\n"
        b"/TD<</MCID 3>>BDC BT /F 10 Tf 72 660 Td (North) Tj ET EMC\n"
        b"/TD<</MCID 4>>BDC BT /F 10 Tf 220 660 Td (420) Tj ET EMC\n"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        # Stale page object 99 is NOT in /Pages /Kids (simulates a deleted page from a split PDF).
        99: b"<</Type/Page/MediaBox[0 0 612 792]>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K[12 0 R 20 0 R 30 0 R 40 0 R]>>",
        # Real page 1 heading + table (Pg = 3 0 R):
        12: b"<</Type/StructElem/S/P/P 11 0 R/Pg 3 0 R/K 0>>",
        20: b"<</Type/StructElem/S/Table/P 11 0 R/K[21 0 R 22 0 R]>>",
        21: b"<</Type/StructElem/S/TR/P 20 0 R/K[23 0 R 24 0 R]>>",
        22: b"<</Type/StructElem/S/TR/P 20 0 R/K[25 0 R 26 0 R]>>",
        23: b"<</Type/StructElem/S/TH/P 21 0 R/Pg 3 0 R/K 1>>",
        24: b"<</Type/StructElem/S/TH/P 21 0 R/Pg 3 0 R/K 2>>",
        25: b"<</Type/StructElem/S/TD/P 22 0 R/Pg 3 0 R/K 3>>",
        26: b"<</Type/StructElem/S/TD/P 22 0 R/Pg 3 0 R/K 4>>",
        # Stale deleted-page table #1 with direct /Pg 99 0 R on TD/TH colliding with MCIDs 1..4:
        30: b"<</Type/StructElem/S/Table/P 11 0 R/K[31 0 R 32 0 R]>>",
        31: b"<</Type/StructElem/S/TR/P 30 0 R/K[33 0 R 34 0 R]>>",
        32: b"<</Type/StructElem/S/TR/P 30 0 R/K[35 0 R 36 0 R]>>",
        33: b"<</Type/StructElem/S/TH/P 31 0 R/Pg 99 0 R/K 4>>",
        34: b"<</Type/StructElem/S/TH/P 31 0 R/Pg 99 0 R/K 3>>",
        35: b"<</Type/StructElem/S/TD/P 32 0 R/Pg 99 0 R/K 2>>",
        36: b"<</Type/StructElem/S/TD/P 32 0 R/Pg 99 0 R/K 1>>",
        # Stale deleted-page table #2 with /Pg 99 0 R on Table + /MCR dict referencing /Pg 99 0 R:
        40: b"<</Type/StructElem/S/Table/P 11 0 R/Pg 99 0 R/K[41 0 R 42 0 R]>>",
        41: b"<</Type/StructElem/S/TR/P 40 0 R/K[43 0 R 44 0 R]>>",
        42: b"<</Type/StructElem/S/TR/P 40 0 R/K[45 0 R 46 0 R]>>",
        43: b"<</Type/StructElem/S/TH/P 41 0 R/K 2>>",
        44: b"<</Type/StructElem/S/TH/P 41 0 R/K 1>>",
        45: b"<</Type/StructElem/S/TD/P 42 0 R/K <</Type/MCR/Pg 99 0 R/MCID 4>>>>",
        46: b"<</Type/StructElem/S/TD/P 42 0 R/K <</Type/MCR/Pg 99 0 R/MCID 3>>>>",
    }
    doc = doctwill.load(write(tmp_path / "stale_pg.pdf", objects))
    assert doc.content.count("Revenue") == 1, doc.content
    assert doc.content.count("North") == 1, doc.content
    assert doc.content.count("420") == 1, doc.content
    assert "Quarterly Summary" in doc.content, doc.content


def lines_of(x, y, words, size=9, font="F"):
    return "".join(
        f"BT /{font} {size} Tf {x} {y - 12 * n} Td ({line}) Tj ET\n" for n, line in enumerate(words)
    )


@pytest.mark.parametrize("name", [b"Note", b"FENote"])
def test_a_foot_note_does_not_stand_inside_the_sentence_that_refers_to_it(tmp_path: Path, name):
    """A writer can put a note right behind its mark in the tree, inside the paragraph, while the page has it at its
    foot. The paragraph is read to its end first."""
    lines = [
        "The convention of 2009 between the two states (1), in",
        "particular its article 8 on the coins, was amended.",
        "The members of the council have adopted this decision (2) in",
        "accordance with the opinion of the bank on the coins.",
        "(1) Journal C 28 of 4 February 2010, page 13.",
        "(2) Journal L 9 of 6 March 2011, page 21.",
    ]
    note = b"<</Type/StructElem/S/%s/Pg 20 0 R/K %d>>"
    named = [(0, b"/K[%d %s %d]" % (first, note % (name, first // 2 + 4), first + 1)) for first in (0, 2)]
    blocks = doctwill.load(document(tmp_path / "a.pdf", [lines], named)).content.strip().split("\n\n")
    assert blocks == [" ".join(lines[:2]), lines[4], " ".join(lines[2:4]), lines[5]]


def test_a_letterhead_without_a_place_in_the_tree_is_read_first(tmp_path):
    # The tree names no headers and footers (ISO 32000-1, 14.8.2.2), but the page begins with one.
    header, footer = (f"/Artifact <</Type/Pagination/Subtype/{kind}>>BDC\n" for kind in ("Header", "Footer"))
    head = header + lines_of(45, 752, ["Harbour Supplies Ltd", "4 Quay Street, Port Town"]) + "EMC\n"
    foot = footer + lines_of(45, 60, ["Registered in Port Town, number 20931"]) + "EMC\n"
    body = [paragraph(690, 6), paragraph(600, 8, start=40)]
    text = doctwill.load(tagged(tmp_path / "letter.pdf", [(foot + head, body)])).content
    parts = ["Harbour Supplies Ltd", "4 Quay Street, Port Town", "the mine at the river", "Registered in"]
    assert [text.count(parts[k]) for k in (0, 1, 3)] == [1, 1, 1]
    assert sorted(parts, key=text.index) == parts


def test_a_box_beside_the_tagged_text_is_read_after_it(tmp_path):
    # It begins above the text and goes on beside it.
    box = [f"Fact {n} of the box at the side" for n in range(9)]
    body = [paragraph(690, 6, room=300), paragraph(600, 8, room=300, start=40)]
    text = doctwill.load(tagged(tmp_path / "box.pdf", [(lines_of(400, 730, box), body)])).content
    assert text.index("the mine at the river") < text.index(box[0])
    assert sorted(box, key=text.index) == box


def test_text_without_a_tag_does_not_go_on_in_tagged_text(tmp_path):
    # The title of the slide, which the file calls a header, stands close above a title of the same size.
    title = "/Artifact <</Type/Pagination/Subtype/Header>>BDC\n" + lines_of(
        45, 752, ["Work is easier to find"], 20
    )
    body = [
        ("P", [[45, 728, 20, False, "Share of people without work"]]),
        ("P", [[45, 690, 10, False, "In all, 242"]]),
    ]
    text = doctwill.load(tagged(tmp_path / "slide.pdf", [(title + "EMC", body)])).content
    lines = [line.strip("# ") for line in text.split("\n") if line.strip()]
    assert lines == ["Work is easier to find", "Share of people without work", "In all, 242"]
