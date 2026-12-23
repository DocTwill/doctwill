"""A text of a binary deck in which the letters change their look very often. The shared reader goes over all
of its runs for each line, which took minutes."""

import struct

import doctwill
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import chars, text_header
from test_ppt_order import HEAD, OTHER, anchor, form
from test_ppt_titles import TEXT, deck, line, text

NOTICE = "Links and raised letters in {} were not read: the letters there change too often."
SHORT = [[("Results", 28, False)], [("10", 18, False), ("3", 18, True), (" m", 18, False)]]


def written(place, lines):
    """A text of these lines, each of runs with their words, their size and whether they are raised. All
    lines but the first are points of a list."""
    paragraphs = characters = b""
    for at, runs in enumerate(lines):
        length = sum(len(words) for words, *_ in runs)
        paragraphs += struct.pack("<IHIH", length + 1, 0, 1, at > 0)
        for n, (words, size, raised) in enumerate(runs, 1):
            looks = 1 << 17 | raised << 19
            characters += struct.pack("<IIH", len(words) + (n == len(runs)), looks, size)
            characters += struct.pack("<h", 30) if raised else b""
    words = chars("\r".join("".join(words for words, *_ in runs) for runs in lines))
    box = ppt_holder(0xF00D, text_header(OTHER), words, ppt_record(0x0FA1, paragraphs + characters))
    return ppt_holder(0xF004, form(), anchor(place), box)


def test_a_text_with_very_many_runs_keeps_its_words_its_title_and_its_list():
    points = [[(f"w{i}", 18, False)] for i in range(60_000)]
    short = doctwill.load_bytes("a.ppt", deck(written(TEXT, SHORT)))
    assert (short.content, short.warnings) == ("## Results\n\n- 10<sup>3</sup> m", [])
    long = doctwill.load_bytes("a.ppt", deck(written(TEXT, [*SHORT, *points])))
    told = ["## Results\n", "- 103 m", *(f"- w{i}" for i in range(60_000))]
    assert long.content == "\n".join(told)
    assert long.warnings == [NOTICE.format("1 text")]


def test_other_texts_of_the_deck_keep_what_they_have():
    points = [[(f"w{i}", 18, False)] for i in range(30_000)]
    small = written(HEAD, SHORT[1:])
    doc = doctwill.load_bytes("a.ppt", deck(small, written(TEXT, points), text(HEAD, line("Costs"))))
    assert "10<sup>3</sup> m" in doc.content and "w29999" in doc.content
    twice = doctwill.load_bytes("a.ppt", deck(small, written(TEXT, points), written(TEXT, points)))
    assert "10<sup>3</sup> m" in twice.content
    assert (doc.warnings, twice.warnings) == ([NOTICE.format("1 text")], [NOTICE.format("2 texts")])
