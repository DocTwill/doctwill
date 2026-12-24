"""The name of a deck, a date and the number of a slide come behind the text of the slide. The text has each copy,
and the passages have the first."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_office_text import deck, group, read, replaced, shape
from test_opendocument import package
from test_ppt_hidden_shapes import (
    FHIDDEN,
    FLAGS,
    build_deck,
    chars,
    fopt,
    group_shape,
    text_header,
    text_shape,
)


def furniture(doc):
    """The slide, place and text of each line that passages leave out. Its blocks hold these words."""
    lines = doc.metadata.get("page_furniture", [])
    for line in lines:
        blocks = doc.blocks[line["start_block"] : line["end_block"]]
        assert {block["source"]["slide"] for block in blocks} == {line["slide"]}
        text = " ".join(doc.content[block["start"] : block["end"]] for block in blocks)
        assert text.split() == line["text"].split()
    return [(line["slide"], line["place"], line["text"]) for line in lines]


def by_slide(doc):
    lines = {}
    for block in doc.blocks:
        lines.setdefault(block["source"]["slide"], []).append(doc.content[block["start"] : block["end"]])
    return lines


def said(path):
    """The lines of the passages, which each way to them gives, and which the search units have too. An empty line
    stands between two slides."""
    (item,) = doctwill.ingest(path)
    lines = "\n".join(chunk["text"] for chunk in item.chunks).splitlines()
    assert lines == "\n".join(chunk["text"] for chunk in doctwill.convert(path, to="chunks")).splitlines()
    assert set(lines) <= set("\n".join(text for text, _ in item.records()).splitlines())
    return [line for line in lines if line]


def number(before="", after="", kind="sldNum"):
    field = '<a:fld id="{1}" type="slidenum"><a:rPr lang="en-US"/><a:t>‹#›</a:t></a:fld>'
    words = [f"<a:r><a:t>{text}</a:t></a:r>" if text else "" for text in (before, after)]
    return shape("", kind=kind, paragraphs=f"<a:p>{words[0]}{field}{words[1]}</a:p>")


def test_feet_follow_the_text_of_their_slide_and_passages_have_them_once(tmp_path):
    first = number() + shape("Annual meeting", kind="ftr") + shape("First words", kind="body")
    first += shape("June 2024", kind="dt") + shape("Second words")
    second = shape("Annual  meeting", kind="ftr") + shape("July 2024", kind="dt") + number()
    second += shape("Annual meeting") + shape("Third words", kind="body")
    # A slide that does not show has said nothing.
    unseen = shape("Closing words", kind="ftr") + shape("LEAK", kind="body")
    last = shape("Closing words", kind="ftr") + shape("Last words", kind="body") + number()
    data = deck(first, second, unseen, last)
    data = replaced(data, "ppt/slides/slide3.xml", lambda x: x.replace("<p:sld ", '<p:sld show="0" ', 1))
    path = tmp_path / "a.pptx"
    path.write_bytes(data)
    doc = doctwill.load(path)
    # The text has all that the slides show.
    assert by_slide(doc) == {
        1: ["First words", "Second words", "1", "Annual meeting", "June 2024"],
        2: ["Annual meeting", "Third words", "Annual  meeting", "July 2024", "2"],
        4: ["Last words", "Closing words", "4"],
    }
    assert doctwill.convert(path, to="text").count("Annual") == 3
    assert furniture(doc) == [
        (1, "footer", "1"),
        (2, "footer", "Annual meeting"),
        (2, "footer", "2"),
        (4, "footer", "4"),
    ]
    assert said(path) == [
        *("First words", "Second words", "Annual meeting", "June 2024"),
        *("Annual meeting", "Third words", "July 2024"),
        *("Last words", "Closing words"),
    ]
    joined = [line for passage in doc.passages() for line in passage["text"].splitlines()]
    assert joined == said(path)


def test_a_hidden_foot_has_said_nothing():
    first = shape("Annual meeting", kind="ftr", hidden=True) + shape("First words")
    second = shape("Annual meeting", kind="ftr") + shape("Second words")
    doc = read(deck(first, second), "a.pptx")
    assert by_slide(doc) == {1: ["First words"], 2: ["Second words", "Annual meeting"]}
    assert furniture(doc) == []


def test_a_text_box_with_the_number_of_its_slide_is_a_foot(tmp_path):
    # Neither box says that it is a placeholder for the number.
    boxes = [number(kind="") + shape("Words"), group(number(kind="")) + shape("Pumps")]
    path = tmp_path / "a.pptx"
    path.write_bytes(deck(*boxes, number("See slide ", kind="") + shape("Valves")))
    doc = doctwill.load(path)
    assert by_slide(doc) == {1: ["Words", "1"], 2: ["Pumps", "2"], 3: ["See slide 3", "Valves"]}
    assert furniture(doc) == [(1, "footer", "1"), (2, "footer", "2")]
    assert said(path) == ["Words", "Pumps", "See slide 3", "Valves"]


def test_words_beside_the_number_are_said_once(tmp_path):
    slides = [number("Jane Roe | ") + shape(words) for words in ("One", "Two", "Three")]
    slides += [number("Page ", " of 5") + shape("Four"), shape("Part 5", kind="ftr") + shape("Five")]
    path = tmp_path / "a.pptx"
    path.write_bytes(deck(*slides))
    doc = doctwill.load(path)
    feet = ["Jane Roe | 1", "Jane Roe | 2", "Jane Roe | 3", "Page 4 of 5", "Part 5"]
    words = ["One", "Two", "Three", "Four", "Five"]
    assert by_slide(doc) == {
        n: [word, foot] for n, (word, foot) in enumerate(zip(words, feet, strict=True), 1)
    }
    assert furniture(doc) == [(n, "footer", feet[n - 1]) for n in (2, 3, 4)]
    assert said(path) == ["One", "Jane Roe | 1", "Two", "Three", "Four", "Five", "Part 5"]


def test_a_number_that_is_not_the_place_of_the_slide_stays_in_the_passages(tmp_path):
    path = tmp_path / "a.pptx"
    typed = shape("12", kind="sldNum") + shape("Words")
    path.write_bytes(deck(typed, shape("7", kind="sldNum") + shape("Pumps")))
    # People cite the slide by the number that it shows.
    assert said(path) == ["Words", "12", "Pumps", "7"]
    assert furniture(doctwill.load(path)) == []


def test_a_slide_with_nothing_of_its_own_is_told(tmp_path):
    path = tmp_path / "a.pptx"
    foot = shape("Annual meeting", kind="ftr") + number()
    path.write_bytes(deck(foot + shape("Words"), foot))
    doc = doctwill.load(path)
    assert by_slide(doc)[2] == ["Annual meeting", "2"]
    assert doc.warnings == ["No text or picture in slide 2."]
    assert said(path) == ["Words", "Annual meeting"]


def margins(flags, *texts):
    """HeadersFootersContainer of slides: its flags, then the date, the header and the foot."""
    strings = [ppt_record(0x0FBA, text.encode("utf-16-le"), instance=at) for at, text in texts]
    return ppt_record(
        0x0FD9,
        ppt_record(0x0FDA, struct.pack("<HH", 0, flags)) + b"".join(strings),
        instance=3,
        version=0xF,
    )


DATE, FOOT = 7, 9


def held(kind, props=()):
    """The place that a master has for the date or the foot of its slides."""
    form = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    holder = ppt_holder(0xF011, ppt_record(0x0BC3, struct.pack("<iBBH", -1, kind, 0, 0)))
    return ppt_holder(0xF004, form, *([fopt(props)] if props else ()), holder)


def sign(kind):
    """A text box with the sign for which the words of the date or the foot come."""
    form = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    words = text_header(4), chars("*"), ppt_record(kind, struct.pack("<i", 0))
    return ppt_holder(0xF004, form, ppt_holder(0xF00D, *words))


def test_the_foot_that_a_binary_deck_sets_comes_once_in_passages(tmp_path):
    texts = ["Pumps", "Valves", "Pipes"]
    path = tmp_path / "a.ppt"
    path.write_bytes(
        build_deck(
            slide_shapes=[text_shape(texts[0])],
            more_slides=tuple([text_shape(text)] for text in texts[1:]),
            master_shapes=[held(DATE), held(FOOT)],
            margins=margins(0x25, (0, "June 2004"), (2, "Annual meeting")),
        )
    )
    doc = doctwill.load(path)
    assert by_slide(doc) == {n: [text, "Annual meeting", "June 2004"] for n, text in enumerate(texts, 1)}
    assert furniture(doc) == [(n, "footer", text) for n in (2, 3) for text in ("Annual meeting", "June 2004")]
    assert said(path) == ["Pumps", "Annual meeting", "June 2004", "Valves", "Pipes"]
    # Words of a slide that are those of its foot stay where they are.
    same = build_deck(
        slide_shapes=[text_shape("Annual meeting"), text_shape("Pumps")],
        master_shapes=[held(FOOT)],
        margins=margins(0x20, (0, "LEAK"), (2, "Annual meeting")),
    )
    assert by_slide(doctwill.load_bytes("a.ppt", same)) == {1: ["Annual meeting", "Pumps", "Annual meeting"]}


@pytest.mark.parametrize(
    ("places", "more", "seen"),
    [
        ([held(DATE), held(FOOT)], {}, ["SEEN foot", "SEEN date"]),
        ([held(FOOT)], {}, ["SEEN foot"]),
        ([group_shape(held(DATE))], {}, ["SEEN date"]),
        # A sign in a text of the master stands for the words as well.
        ([sign(0x0FFA), sign(0x0FF8)], {}, ["SEEN foot", "SEEN date"]),
        ([], {}, []),
        ([held(FOOT, [(FLAGS, FHIDDEN)]), group_shape(held(DATE), props=[(FLAGS, FHIDDEN)])], {}, []),
        ([held(DATE), held(FOOT)], {"follows_master": False}, []),
        # A deck can leave them off its title slides, and this is one.
        ([held(DATE), held(FOOT)], {"bare_titles": True}, []),
    ],
)
def test_a_foot_that_no_place_of_the_master_shows_is_left_out(places, more, seen):
    data = build_deck(
        slide_shapes=[text_shape("Pumps")],
        master_shapes=places,
        margins=margins(0x25, (0, "SEEN date"), (2, "SEEN foot")),
        **more,
    )
    doc = doctwill.load_bytes("a.ppt", data)
    assert by_slide(doc) == {1: ["Pumps", *seen]}
    left = 2 - len(seen)
    assert doc.metadata.get("hidden_content", {}) == ({"text": left} if left else {})


def test_the_frames_of_an_opendocument_foot_follow_the_text(tmp_path):
    def frame(text, kind=""):
        kind = f' presentation:class="{kind}"' if kind else ""
        return f"<draw:frame{kind}><draw:text-box><text:p>{text}</text:p></draw:text-box></draw:frame>"

    feet = frame("Annual meeting", "footer") + frame("June 2024", "date-time")
    numbers = [frame(f"<text:page-number>{n}</text:page-number>", "page-number") for n in (1, 2)]
    pages = [feet + numbers[0] + frame("Words"), numbers[1] + frame("Pumps") + feet]
    path = tmp_path / "a.odp"
    path.write_bytes(
        package("odp", "".join(f'<draw:page draw:name="s">{page}</draw:page>' for page in pages))
    )
    doc = doctwill.load(path)
    assert by_slide(doc) == {
        1: ["Words", "Annual meeting", "June 2024", "1"],
        2: ["Pumps", "2", "Annual meeting", "June 2024"],
    }
    assert furniture(doc) == [
        (1, "footer", "1"),
        (2, "footer", "2"),
        (2, "footer", "Annual meeting"),
        (2, "footer", "June 2024"),
    ]
    assert said(path) == ["Words", "Annual meeting", "June 2024", "Pumps"]


@pytest.mark.parametrize("size", [96, 4096])
def test_passages_keep_visible_words_of_every_shape_beside_repeated_feet(tmp_path, size):
    from test_slide_sight import table

    # The same amount occurs in a table on each slide. Its repetitions are
    # evidence, even when the same words in a footer need only one copy.
    slides = []
    for title, depot, month in [("West", "Lake", "June"), ("East", "Hill", "June"), ("South", "Bay", "July")]:
        slides.append(
            shape(title, kind="title")
            + group(shape(depot), shape("Review &lt;reference&gt; before shipment"))
            + table((100, 1500, 3000, 500), ["Quantity", "7529"])
            + shape("Private", hidden=True)
            + shape("Inspection bulletin", kind="ftr")
            + shape(month, kind="dt")
            + number("Page ")
        )
    path = tmp_path / "inspection.pptx"
    path.write_bytes(deck(*slides))
    loaded = doctwill.load(path)
    assert loaded.content.count("Inspection bulletin") == 3
    assert loaded.content.count("June") == 2
    (item,) = doctwill.ingest(path, chunk_size=size)
    passages = "\n".join(packet["text"] for packet in item.chunks)
    for word in ("West", "East", "South", "Lake", "Hill", "Bay", "July"):
        assert word in loaded.content and word in passages
    for word in ("reference", "shipment", "7529"):
        assert loaded.content.count(word) == passages.count(word) == 3
    assert passages.count("Inspection bulletin") == passages.count("June") == 1
    assert "Page " not in passages and "Private" not in repr(item)
    indexed = "\n".join(text for text, _ in item.records())
    assert "Inspection bulletin" in indexed and "June" in indexed and "July" in indexed
    assert "Private" not in indexed
