"""The title of a slide of a binary deck (.ppt, .pps): one in a plain text box or in WordArt, the lines of one in a
placeholder, and what somebody wrote about a picture. The rules are those of PPTX slides."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import CUT_TABLE, FHIDDEN, FLAGS, build_deck, chars, fopt, text_header
from test_ppt_order import FLOW, HEAD, OTHER, SIZE, TITLE, UPRIGHT, anchor, form, group, picture, wordart
from test_ppt_picture_places import png

BODY = 1
ROTATION, DESCRIPTION = 0x0004, 0xC381
TEXT = (300, 1200, 5000, 2200)
LEFT, RIGHT = (300, 200, 2400, 500), (3000, 200, 2400, 500)
BESIDE = (-6000, 200, 5000, 500)


def line(words, size=18, bold=None, bullet=None):
    return words, size, bold, bullet


def look(size, bold):
    """What a run of characters says of their size and weight, if anything."""
    masks = (bold is not None) | (size is not None) << 17
    return struct.pack("<I", masks) + b"".join(
        struct.pack("<H", value) for value in (bold, size) if value is not None
    )


def style(*lines):
    """StyleTextPropAtom of these paragraphs."""
    lengths = [len(words.encode("utf-16-le")) // 2 + 1 for words, *_ in lines]
    body = b""
    for length, (*_, bullet) in zip(lengths, lines, strict=True):
        body += struct.pack("<IHI", length, 0, bullet is not None)
        body += b"" if bullet is None else struct.pack("<H", bullet)
    for length, (_, size, bold, _) in zip(lengths, lines, strict=True):
        body += struct.pack("<I", length) + look(size, bold)
    return ppt_record(0x0FA1, body)


def text(place, *lines, kind=OTHER, props=(), inside=False):
    words = chars("\r".join(words for words, *_ in lines))
    box = ppt_holder(0xF00D, text_header(kind), words, style(*lines))
    return ppt_holder(0xF004, form(), *([fopt(props)] if props else ()), anchor(place, inside), box)


def master(kind, size, bold=None):
    """TextMasterStyleAtom with one level."""
    level = struct.pack("<H", 0) if kind >= 5 else b""
    return ppt_record(
        0x0FA3, struct.pack("<H", 1) + level + struct.pack("<I", 0) + look(size, bold), instance=kind
    )


def deck(*shapes, **more):
    return build_deck(slide_shapes=list(shapes), size=SIZE, **more)


def content(*shapes, **more):
    lines = doctwill.load_bytes("a.ppt", deck(*shapes, **more)).content.splitlines()
    return [line.rstrip() for line in lines if line]


SAID = ["Sales grew by a tenth.", "Costs fell."]
GREW = text(TEXT, *map(line, SAID))
TITLES = {
    "the largest letters": text(HEAD, line("Results", 28)),
    "bold where the others are not": text(HEAD, line("Results", 18, True)),
    "two lines alike": text(HEAD, line("Results", 28), line("of the year", 28)),
    "a member of a group": group(
        HEAD, (0, 0, 100, 100), text((0, 0, 100, 100), line("Results", 28), inside=True)
    ),
    "WordArt": wordart("Results", HEAD),
}


@pytest.mark.parametrize("case", sorted(TITLES))
def test_a_plain_text_that_looks_like_the_title(case):
    title = "## Results of the year" if "two lines" in case else "## Results"
    # Whether it is drawn first or last.
    for shapes in ((GREW, TITLES[case]), (TITLES[case], GREW)):
        assert content(*shapes) == [title, *SAID]


OTHERS = {
    "letters as large as the others": [text(HEAD, line("Results"))],
    "heads of two columns": [text(LEFT, line("Sales", 28)), text(RIGHT, line("Costs", 28))],
    "a number": [text(HEAD, line("2026", 28))],
    "in the lower half": [text((300, 3700, 5000, 400), line("Results", 28))],
    "turned": [text(HEAD, line("Results", 28), props=[(ROTATION, 90 << 16)])],
    "lines that run down": [text(HEAD, line("Results", 28), props=[(FLOW, UPRIGHT)])],
    "points of a list": [text(HEAD, line("Sales", 28, bullet=True), line("Costs", 28, bullet=True))],
    "beside the slide": [text(BESIDE, line("Results", 28))],
    "low WordArt": [wordart("Results", (300, 200, 5000, 100))],
}


@pytest.mark.parametrize("case", sorted(OTHERS))
def test_a_text_that_nobody_would_call_the_title(case):
    for shapes in ((GREW, *OTHERS[case]), (*OTHERS[case], GREW)):
        assert not [line for line in content(*shapes) if line.startswith("#")]
    # Nor does any on a deck that does not say how large its slides are.
    data = build_deck(slide_shapes=[text(HEAD, line("Results", 28)), GREW])
    assert "#" not in doctwill.load_bytes("a.ppt", data).content


def test_letters_take_their_size_from_the_master():
    plain = [text(HEAD, line("Results", None)), GREW]
    assert content(*plain) == ["Results", *SAID]
    assert content(*plain, styles=(master(OTHER, 28),)) == ["## Results", *SAID]
    thin = text(TEXT, *(line(words, bold=False) for words in SAID))
    assert content(plain[0], thin, styles=(master(OTHER, None, True),)) == ["## Results", *SAID]
    # Half a body takes it from the style of a body.
    half = text(TEXT, *(line(words, None) for words in SAID), kind=7)
    assert content(text(HEAD, line("Results", 28)), half, styles=(master(BODY, 32),)) == ["Results", *SAID]


def test_the_first_lines_of_a_text_can_be_the_title():
    source = text((300, 3700, 5000, 400), line("Source: the board"))
    whole = text(TEXT, line("Results", 40), line(""), *map(line, SAID))
    for shapes in ((whole, source), (source, whole)):
        assert content(*shapes) == ["## Results", *SAID, "Source: the board"]
    # What follows in the text keeps its marks and their numbers.
    marks = [line(words, bullet=True) for words in SAID]
    assert content(text(TEXT, line("Results", 40), *marks), source) == [
        "## Results",
        *(f"- {words}" for words in SAID),
        "Source: the board",
    ]


def test_the_lines_of_a_title_in_its_placeholder():
    def titled(*lines):
        return content(GREW, text(HEAD, *lines, kind=TITLE))

    # Lines alike are one title, and smaller ones below are text, also behind a break within a paragraph.
    assert titled(line("Results", 40), line("of the year", 40)) == ["## Results of the year", *SAID]
    assert titled(line("Results", 40), line("Board of the year", 20)) == [
        "## Results",
        "Board of the year",
        *SAID,
    ]
    broken = ppt_holder(
        0xF00D,
        text_header(TITLE),
        chars("  Our\vresults\vBoard of the year"),
        ppt_record(
            0x0FA1,
            struct.pack("<IHI", 32, 0, 0)
            + struct.pack("<I", 14)
            + look(40, None)
            + struct.pack("<I", 18)
            + look(20, None),
        ),
    )
    broken = ppt_holder(0xF004, form(), anchor(HEAD), broken)
    assert content(GREW, broken) == ["## Our results", "Board of the year", *SAID]
    # A long text stays as it is: its first paragraph is the title.
    long = ["one two three four five six seven eight nine ten"] * 3
    assert titled(*(line(words, 20) for words in long)) == [f"## {long[0]}", *long[1:], *SAID]


def test_the_found_title_heads_the_passages_of_its_slide(tmp_path):
    path = tmp_path / "a.ppt"
    second = [text(TEXT, line("Costs rose.")), text(HEAD, line("Outlook", 28))]
    path.write_bytes(deck(GREW, text(HEAD, line("Results", 28)), more_slides=(second,)))
    (item,) = doctwill.ingest(path, chunk_size=15)
    assert [chunk["context"] for chunk in item.chunks] == [["Results"], ["Outlook"]]
    assert item.chunks[1]["text"] == "## Outlook\nCosts rose."


def test_a_hidden_text_is_not_the_title(tmp_path):
    hidden = [(FLAGS, FHIDDEN)]
    shapes = [
        text(HEAD, line("LEAK", 60), props=hidden),
        text(HEAD, line("LEAK", 60), kind=TITLE, props=hidden),
        wordart("LEAK", HEAD, hidden),
        text(HEAD, line("Results", 28)),
        GREW,
    ]
    assert content(*shapes) == ["## Results", *SAID]


def described(words, place=(300, 2700, 2400, 1200), number=1, *more):
    """The shape of a picture with what somebody wrote about it."""
    # Another property that has its words behind the table comes first.
    words = [(each + "\0").encode("utf-16-le") for each in ("Picture 2", words)]
    table = b"".join(struct.pack("<HI", *each) for each in zip((0xC380, DESCRIPTION), map(len, words)))
    table = ppt_record(0xF122, table + b"".join(words), instance=2, version=3)
    return ppt_holder(0xF004, picture(place, number)[8:], table, *more)


PICTURES = (png(0), png(1))


def test_what_somebody_wrote_about_a_picture_stands_in_its_sign():
    def signs(*shapes):
        title = text(HEAD, line("Results", 28), kind=TITLE)
        lines = content(title, GREW, *shapes, pictures=PICTURES)
        assert lines[:3] == ["## Results", *SAID]
        return lines[3:]

    for words in ("Map of the routes", "Größe der Pumpe"):
        assert signs(described(words)) == [f"<!-- picture: {words} -->"]
    # The name of its file says nothing.
    assert signs(described("routes.png")) == ["<!-- picture -->"]
    # A small one has a sign only for the sake of its words.
    small = (5300, 3900, 200, 200)
    assert signs(described("Our logo", small)) == ["<!-- picture: Our logo -->"]
    assert signs(described("logo.png", small)) == []


def test_words_about_a_picture_that_nobody_sees_stay_out():
    hidden = [(FLAGS, FHIDDEN)]
    leaks = [
        described("LEAK", LEFT, 1, fopt(hidden, 0xF121)),
        # Its flags are cut, so it can be hidden.
        described("LEAK", LEFT, 1, CUT_TABLE),
        described("LEAK", BESIDE),
        group(LEFT, LEFT, described("LEAK", LEFT), props=hidden),
    ]
    shown = [described("A pump", RIGHT, 2), described("A valve")]
    signs = ["<!-- picture: A pump -->", "<!-- picture: A valve -->"]
    assert content(GREW, *leaks, *shown, pictures=PICTURES) == [signs[0], *SAID, signs[1]]
