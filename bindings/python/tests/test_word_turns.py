"""DOC files with a paragraph in which the letters change their look very often, or with very many fields. For each
line and each look of a paragraph, the shared reader goes over all looks and links of the paragraph, which took
minutes."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file
from test_word_6 import word_6
from test_word_binary import BODY, HIDDEN, SPECIAL, SUPERSCRIPT, paragraph_page, style_sheet

LOOKS = "Raised letters and other looks in {} were not read: the letters there change too often."
LINKS = "Links were not read: too many fields stand in one paragraph or inside each other."
BOLD = struct.pack("<HB", 0x0835, 1)
POWER, RAISED = [("10", b""), ("3", SUPERSCRIPT), (" m", BOLD)], "10<sup>3</sup> **m**"
MANY = 20_000


def written(*paragraphs, times=1, styles=((0, "Normal"),), marks=()):
    """A file of these paragraphs, each of runs with their words and properties, on as many pages as it takes. A fast
    save can use the same bytes several `times`. `marks` has the number of the style of each paragraph."""
    runs = [run for runs in paragraphs for run in [*runs, ("\r", b"")]]
    text = "".join(words for words, _ in runs)
    head, body = bytearray(2048), text.encode("cp1252")
    pages, firsts, at = [], [], len(head)
    for first in range(0, len(runs), 25):
        some, ends, places, free = runs[first : first + 25], [at], {b"": 0}, 510
        page = bytearray(512)
        for i, (words, look) in enumerate(some):
            ends.append(ends[-1] + len(words))
            if look not in places:
                free = (free - len(look) - 1) & ~1
                page[free : free + len(look) + 1] = bytes([len(look)]) + look
                places[look] = free // 2
            page[4 * len(some) + 4 + i] = places[look]
        struct.pack_into(f"<{len(ends)}I", page, 0, *ends)
        page[511] = len(some)
        pages.append(bytes(page))
        firsts.append(at)
        at = ends[-1]
    stops = [len(head), *(len(head) + i for i, sign in enumerate(text, 1) if sign == "\r")]
    body += bytes(-len(body) % 512)
    number = (len(head) + len(body)) // 512
    struct.pack_into("<HH", head, 0, 0xA5EC, 0x00C1)
    struct.pack_into("<I", head, BODY, times * len(text))
    table = bytearray(8)
    cuts = struct.pack(f"<{times + 1}I", *(i * len(text) for i in range(times + 1)))
    cuts += struct.pack("<HIH", 0, 2 * len(head) | 0x40000000, 0) * times
    for pair, record in [
        (0xA2, style_sheet(styles)),
        (0xFA, struct.pack(f"<{2 * len(pages) + 1}I", *firsts, at, *range(number, number + len(pages)))),
        (0x102, struct.pack("<III", stops[0], stops[-1], number + len(pages))),
        (0x1A2, struct.pack("<BI", 2, len(cuts)) + cuts),
    ]:
        struct.pack_into("<II", head, pair, len(table), len(record))
        table += record
    pages.append(paragraph_page(stops, [(style, b"") for style in marks or [0] * (len(stops) - 1)]))
    stream = bytes(head) + body + b"".join(pages)
    return compound_file({"WordDocument": stream, "0Table": bytes(table).ljust(4096, b"\0")})


def link(words, address="https://example.org"):
    return f'\x13 HYPERLINK "{address}" \x14{words}\x15'


def test_a_paragraph_with_very_many_looks_keeps_them_and_hides_what_word_hides():
    looks = [(f"w{i} ", BOLD if i % 2 else b"") for i in range(MANY)]
    at = MANY // 2
    looks[at:at] = [("LEAK ", HIDDEN), *POWER, (" ", b"")]
    doc = doctwill.load_bytes("a.doc", written(POWER, looks, POWER))
    words = [f"**w{i}**" if i % 2 else f"w{i}" for i in range(MANY)]
    words[at:at] = [RAISED]
    assert doc.content.split("\n\n") == [RAISED, " ".join(words), RAISED]
    assert not any("were not read" in warning for warning in doc.warnings)


@pytest.mark.parametrize(("look", "mark"), [(0x0835, "**"), (0x0836, "*"), (0x0837, "~~"), (0x2A53, "~~")])
def test_letters_that_change_their_look_very_often_keep_it(look, mark):
    looks = [(f"w{i} ", struct.pack("<HB", look, 1) if i % 2 else b"") for i in range(MANY)]
    doc = doctwill.load_bytes("a.doc", written(looks))
    assert doc.content.split() == [f"{mark}w{i}{mark}" if i % 2 else f"w{i}" for i in range(MANY)]
    assert doc.warnings == []


def test_runs_that_show_no_other_look_are_no_change_of_it():
    # Word begins a new run for each change of the language, and one for each picture.
    language = [struct.pack("<HH", 0x486D, 0x0400 | i % 2 + 7) for i in range(2)]
    runs = [(f"w{i} ", language[i % 2]) for i in range(MANY)]
    pictures = [("\x01", SPECIAL + struct.pack("<HI", 0x6A03, 4 * i)) for i in range(MANY)]
    doc = doctwill.load_bytes("a.doc", written(runs, [*pictures, ("w", BOLD)], POWER))
    assert not any("were not read" in warning for warning in doc.warnings)
    assert doc.content.split("\n\n") == [" ".join(f"w{i}" for i in range(MANY)), "**w**", RAISED]


def test_very_many_lines_are_read_as_they_are_but_not_with_very_many_looks():
    lines = ("".join(f"w{i}\x0b" for i in range(4 * MANY)), b"")
    alone = doctwill.load_bytes("a.doc", written([lines], POWER))
    told = "  \n".join(f"w{i}" for i in range(4 * MANY))
    assert (alone.content, alone.warnings) == (f"{told}\n\n{RAISED}", [])
    looks = [(f"v{i} ", BOLD if i % 2 else b"") for i in range(MANY // 4)]
    both = doctwill.load_bytes("a.doc", written([lines, *looks], [*looks, lines], POWER))
    more = " ".join(f"**{words.strip()}**" if look else words.strip() for words, look in looks)
    assert both.content == f"{told}  \n{more}\n\n{more} {told}\n\n{RAISED}"
    assert both.warnings == []


def test_very_many_links_give_their_words():
    links = "".join(link(f"w{i} ") for i in range(MANY))
    doc = doctwill.load_bytes("a.doc", written([(link("one "), b""), (links, b"")], POWER))
    # Adjacent linked words with the same target form one link.
    phrase = "one " + " ".join(f"w{i}" for i in range(MANY))
    assert doc.content == f"[{phrase}](https://example.org)\n\n{RAISED}"
    assert doc.warnings == []
    few = doctwill.load_bytes("a.doc", written([(link("one"), b"")], POWER))
    assert few.content.startswith("[one](https://example.org") and few.warnings == []
    # Other fields are no links.
    pages = [(link("one"), b""), ("".join(f"\x13 PAGE \x14{i}\x15 " for i in range(MANY)), b"")]
    doc = doctwill.load_bytes("a.doc", written(pages))
    assert doc.content.split() == ["[one](https://example.org)0", *map(str, range(1, MANY))]
    assert doc.warnings == []


@pytest.mark.parametrize("results", [True, False])
def test_fields_inside_each_other_show_their_results(results):
    # Each stands in the result of the one before, or in its code. The last paragraph is no part of them.
    opened = "".join(f"\x13 LEAK {i} " + "\x14" * results for i in range(MANY))
    text = f"Before {opened}inner" + "\x15" * MANY + " after"
    shown = "Before inner after" if results else "Before  after"
    for file in (
        written([(text, b"")], [("The end", b"")]),
        word_6([(0, [(text, b"")]), (0, [("The end", b"")])]),
    ):
        doc = doctwill.load_bytes("a.doc", file)
        assert doc.content.split("\n\n") == [shown, "The end"]


def test_letters_that_stand_in_several_places():
    # Here they are the code of a field and there they could be words, so they cannot leave the file.
    links = "".join(link(f"w{i} ") for i in range(MANY))
    with pytest.raises(doctwill.LimitError, match="looks in the paragraphs of a DOC file"):
        doctwill.load_bytes("a.doc", written([(links, b"")], times=2))
    looks = [(f"w{i} ", BOLD if i % 2 else b"") for i in range(MANY)]
    doc = doctwill.load_bytes("a.doc", written(looks, times=2))
    assert doc.content.split() == [f"**w{i}**" if i % 2 else f"w{i}" for i in range(MANY)] * 2
    assert doc.warnings == []


@pytest.mark.parametrize("interruption", ["link", "deletion", "both"])
def test_many_looks_are_aligned_across_links_and_deleted_words(interruption):
    from test_word_binary import DELETED

    looks = [(f"w{i} ", BOLD if i % 2 else b"") for i in range(MANY)]
    middle = []
    if interruption != "link":
        middle.append(("LEAK ", DELETED))
    if interruption != "deletion":
        middle += [(link("Details", "https://example.org/rules"), b""), (" ", b"")]
    looks[MANY // 2 : MANY // 2] = [*POWER, (" ", b""), *middle]
    doc = doctwill.load_bytes("styles.doc", written(looks))
    assert "LEAK" not in doc.content
    assert RAISED in doc.content
    assert doc.content.startswith("w0 **w1**") and doc.content.endswith("**w19999**")
    if interruption != "deletion":
        assert "[Details](https://example.org/rules)" in doc.content
    assert not any("were not read" in warning for warning in doc.warnings)


def test_many_distinct_destinations_survive_with_hidden_and_other_fields():
    fields = [(link(f"Part{i}", f"https://example.org/{i}") + " ", b"") for i in range(MANY)]
    fields[100:100] = [
        (link("LEAK", "https://example.org/LEAK"), HIDDEN),
        (link("Unsafe", "javascript:bad()") + " ", b""),
        ("\x13 PAGE \x146\x15 ", b""),
    ]
    doc = doctwill.load_bytes("parts.doc", written(fields, [("Plain.", b"")]))
    assert doc.content.startswith("[Part0](https://example.org/0)")
    assert "[Part19999](https://example.org/19999)" in doc.content
    assert doc.content.count("](https://example.org/") == MANY
    assert "LEAK" not in doc.content and "javascript:" not in doc.content
    assert "Unsafe 6 " in doc.content and doc.content.endswith("Plain.")
    assert LINKS not in doc.warnings


def test_repeated_link_labels_keep_their_own_addresses():
    original = "".join(link("Read", f"https://example.org/view/{i}") + " " for i in range(MANY))
    doc = doctwill.load_bytes("manual.doc", written([(original, b"")]))
    assert doc.content.split() == [f"[Read](https://example.org/view/{i})" for i in range(MANY)]
    assert doc.warnings == []


def test_ambiguous_copies_of_a_line_do_not_receive_each_others_links():
    large = "".join(link(f"w{i} ") for i in range(MANY))
    paragraphs = [[(link("Report", f"https://example.org/revision/{n}"), b"")] for n in range(2)]
    doc = doctwill.load_bytes("versions.doc", written([("Start " + large, b"")], *paragraphs))
    assert doc.content.endswith("Report\n\nReport")
    assert "revision" not in doc.content
    assert "https://example.org" in doc.content and LINKS in doc.warnings


def test_many_looks_do_not_multiply_a_long_link_past_the_available_room():
    address = "https://example.org/" + "x" * 1024
    looks = [(f"w{i} ", BOLD if i % 2 else b"") for i in range(MANY)]
    runs = [(f'\x13 HYPERLINK "{address}" \x14', b""), *looks, ("\x15", b"")]
    doc = doctwill.load_bytes("long.doc", written(runs), max_output_bytes=400_000)
    assert address in doc.content and "w0" in doc.content and f"w{MANY - 1}" in doc.content
    assert LOOKS.format("1 paragraph") in doc.warnings
