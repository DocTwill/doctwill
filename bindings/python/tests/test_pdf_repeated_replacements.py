"""An ActualText replacement belongs to the element that carries it."""

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_order import FONTS, t, width
from test_pdf_tags import document


@pytest.mark.parametrize("name", ["Oak", "A", "35", "Q7", "Frost"])
def test_identical_replacements_in_distinct_elements(tmp_path, name):
    text = b"<FEFF" + name.encode("utf-16-be").hex().encode() + b">"
    entries = [
        (0, b"/ActualText" + text + b"/K 0"),
        (0, b"/K 1"),
        (0, b"/ActualText" + text + b"/K 2"),
        (0, b"/ActualText" + text + b"/K 3"),
    ]
    source = document(tmp_path / "items.pdf", [[name, "middle", name, name]], entries)
    content = doctwill.load(source).content
    assert content.count(name) == 3
    assert content.count("middle") == 1


def test_one_replacement_across_several_content_items(tmp_path):
    entries = [(0, b"/ActualText(Winter)/K[0 1 2]")]
    source = document(tmp_path / "one.pdf", [["Wi", "mt", "er"]], entries)
    assert doctwill.load(source).content.strip() == "Winter"


HEADING = ["The Declaration of Human Rights. T", "he Declaration sets out our duties"]
# Two columns, and lines that are drawn in two pieces each.
COLUMNS = [
    [(45, 100 + 14 * i, f"The north wing of house {i} was built late") for i in range(12)],
    [(320, 106 + 14 * i, f"All rooms of floor {i} look at the river") for i in range(12)],
]
PIECES = [
    [
        (x, 100 + 14 * i, f"{a} {i} {b}")
        for i in range(20)
        for x, a, b in (
            (45, "The north wing of house", "was built late in"),
            (
                45 + width("The north wing of house 10 was built late in ", 10),
                "the year and floor",
                "stands empty now",
            ),
        )
    ]
]


def cut(path, title, size, texts, blocks, *, gap=0, times=1):
    """Read a page with a title in elements of their own and with some paragraphs. The tags can tell a text for each
    piece of the title. Its blanks can be wider by a gap, each piece can be drawn some times, and a bar parts what two
    operators draw with three points between them."""
    data, elements, x = b"", {}, 45
    for i, (piece, text) in enumerate(zip(title, texts, strict=True)):
        letters, own = b"", x
        for part in piece.split("|"):
            words = t(own, 60, part, size)
            if gap:
                # Word writes such a gap between the strings of one array.
                head, tail = words.split(b"(")
                tail = tail.split(b")")[0].replace(b" ", b" )-%d(" % (1000 * gap / size))
                words = b"%s[(%s)] TJ ET " % (head, tail)
            letters += words
            own += width(part, size) + 3
        data += b"/Span<</MCID %d>>BDC %s EMC " % (i, letters * times)
        x = own - 3 + gap * piece.count(" ")
        text = b"/ActualText(%s)" % text.encode() if text else b""
        elements[10 + i] = b"<</Type/StructElem/S/Span/P 9 0 R/Pg 3 0 R/K %d%s>>" % (i, text)
    pieces = b"".join(b" %d 0 R" % n for n in elements)
    for i, block in enumerate(blocks, len(title)):
        data += b"/P<</MCID %d>>BDC %s EMC " % (i, b"".join(t(*line, 10) for line in block))
        elements[10 + i] = b"<</Type/StructElem/S/P/P 7 0 R/Pg 3 0 R/K %d>>" % i
    paragraphs = b"".join(b" %d 0 R" % (10 + len(title) + i) for i in range(len(blocks)))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>/StructParents 0>>",
        4: stream(data),
        **FONTS,
        7: b"<</Type/StructTreeRoot/K[9 0 R%s]>>" % paragraphs,
        9: b"<</Type/StructElem/S/H1/P 7 0 R/K[%s]>>" % pieces,
        **elements,
    }
    return doctwill.load(write(path, dict(sorted(objects.items())))).content


@pytest.mark.parametrize("told", [False, True])
@pytest.mark.parametrize(
    ("title", "size", "blocks"),
    [(HEADING, 12, COLUMNS), (HEADING, 12, PIECES), (["U", "RWICK"], 30, COLUMNS)],
    ids=["columns", "pieces", "initial"],
)
def test_a_word_cut_by_the_tags_keeps_all_its_letters(tmp_path, told, title, size, blocks):
    content = cut(tmp_path / "cut.pdf", title, size, title if told else [None, None], blocks)
    assert "".join(title) in content
    assert all(line[2] in content for block in blocks for line in block)


@pytest.mark.parametrize("times", [1, 2])
@pytest.mark.parametrize("told", [False, True])
def test_a_line_that_is_drawn_out_to_the_margin(tmp_path, told, times):
    # The blanks are so wide that each word is a run of its own, and one tag tells several of them.
    title = ["T", "he public office of the harb", "o", "ur and the ferr", "ies"]
    texts = title if told else [None] * len(title)
    content = cut(tmp_path / "wide.pdf", title, 14, texts, COLUMNS, gap=9, times=times)
    assert content.startswith("# The public office of the harbour and the ferries\n")


def test_a_word_with_a_gap_that_its_tag_does_not_tell(tmp_path):
    # The letters are parted by the width of a blank, and the tag tells that they are one word.
    title = ["The public o|ffice of the har", "bour"]
    content = cut(tmp_path / "gap.pdf", title, 14, ["The public office of the har", "bour"], COLUMNS)
    assert content.startswith("# The public office of the harbour\n")


def test_a_blank_that_only_the_tags_tell(tmp_path):
    # The letters of the two elements touch each other.
    content = cut(
        tmp_path / "blank.pdf", ["more than", "120 rooms"], 12, ["more than ", "120 rooms "], PIECES
    )
    assert "more than 120 rooms\n" in content


def test_a_blank_with_a_tag_of_its_own_keeps_the_letters_beside_it(tmp_path):
    content = cut(tmp_path / "beside.pdf", [" ", *HEADING], 12, [" ", None, None], COLUMNS)
    assert "".join(HEADING) in content


def test_a_row_of_strokes_that_the_tags_call_a_blank(tmp_path):
    content = cut(tmp_path / "strokes.pdf", ["The harbour in winter ", "______ "], 12, [None, " "], COLUMNS)
    assert "The harbour in winter" in content and "__" not in content


STORY = [
    "He came to us at the end of the winter, when the snow",
    "was still lying on the hills and the road was closed,",
    "and he stayed until the first boats went out again in",
    "the week after the feast, as all of them had hoped.",
]


@pytest.mark.parametrize(
    "shown, named, text",
    [
        # Word gives a run the first words of its line.
        (STORY[2], "and he stayed", STORY[2]),
        # The letters of a shadow say the same again.
        ("sailed" * 2, "sailed", "sailed"),
        ("and he stayed until the first boats", "and she stayed until", "and she stayed until"),
    ],
    ids=["a part", "a shadow", "other words"],
)
def test_a_replacement_leaves_no_words_out(tmp_path, shown, named, text):
    span = b"<</Type/StructElem/S/Span/P 100 0 R/Pg 20 0 R/ActualText(%s)/K 2>>" % named.encode()
    lines = [*STORY[:2], shown, STORY[3], *(f"{line} Year {i}." for i in range(9) for line in STORY)]
    entries = [(0, b"/K[0 1%s 3]" % span), *((0, b"/K %d" % i) for i in range(4, len(lines)))]
    content = doctwill.load(document(tmp_path / "part.pdf", [lines], entries)).content
    assert content.split("\n\n")[0] == " ".join([*STORY[:2], text, STORY[3]])
