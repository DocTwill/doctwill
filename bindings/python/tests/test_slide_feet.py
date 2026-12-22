"""The name of a deck, a date and the number of a slide come behind the text of the slide, and once."""

import struct

import doctwill
from test_hidden_pictures import ppt_record
from test_office_text import deck, group, read, replaced, shape
from test_opendocument import load
from test_ppt_hidden_shapes import build_deck, text_shape


def furniture(doc):
    return [(line["slide"], line["place"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def by_slide(doc):
    lines = {}
    for block in doc.blocks:
        lines.setdefault(block["source"]["slide"], []).append(doc.content[block["start"] : block["end"]])
    return lines


def number(before="", after="", kind="sldNum"):
    field = '<a:fld id="{1}" type="slidenum"><a:rPr lang="en-US"/><a:t>‹#›</a:t></a:fld>'
    words = [f"<a:r><a:t>{text}</a:t></a:r>" if text else "" for text in (before, after)]
    return shape("", kind=kind, paragraphs=f"<a:p>{words[0]}{field}{words[1]}</a:p>")


def test_feet_follow_the_text_of_their_slide_and_come_once(tmp_path):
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
    assert by_slide(doc)[1] == ["First words", "Second words", "Annual meeting", "June 2024"]
    assert by_slide(doc)[2] == ["Annual meeting", "Third words", "July 2024"]
    assert 3 not in by_slide(doc) and "LEAK" not in doc.content
    assert by_slide(doc)[4] == ["Last words", "Closing words"]
    assert furniture(doc) == [
        (1, "footer", "1"),
        (2, "footer", "Annual meeting"),
        (2, "footer", "2"),
        (4, "footer", "4"),
    ]
    said = "\n".join(chunk["text"] for chunk in doctwill.convert(path, to="chunks"))
    assert said.count("Annual meeting") == 2 and said.count("Closing words") == 1 and "July 2024" in said


def test_a_hidden_foot_has_said_nothing():
    first = shape("Annual meeting", kind="ftr", hidden=True) + shape("First words")
    second = shape("Annual meeting", kind="ftr") + shape("Second words")
    doc = read(deck(first, second), "a.pptx")
    assert by_slide(doc) == {1: ["First words"], 2: ["Second words", "Annual meeting"]}
    assert furniture(doc) == []


def test_a_text_box_with_the_number_of_its_slide_is_a_foot():
    # Neither box says that it is a placeholder for the number.
    boxes = [number(kind="") + shape("Words"), group(number(kind="")) + shape("Pumps")]
    doc = read(deck(*boxes, number("See slide ", kind="") + shape("Valves")), "a.pptx")
    assert by_slide(doc) == {1: ["Words"], 2: ["Pumps"], 3: ["See slide 3", "Valves"]}
    assert furniture(doc) == [(1, "footer", "1"), (2, "footer", "2")]


def test_words_beside_the_number_are_said_once():
    slides = [number("Jane Roe | ") + shape(words) for words in ("One", "Two", "Three")]
    slides += [number("Page ", " of 5") + shape("Four"), shape("Part 5", kind="ftr") + shape("Five")]
    doc = read(deck(*slides), "a.pptx")
    lines = by_slide(doc)
    assert lines[1] == ["One", "Jane Roe | 1"] and lines[2] == ["Two"] and lines[3] == ["Three"]
    assert lines[4] == ["Four"] and lines[5] == ["Five", "Part 5"]
    assert furniture(doc) == [
        (2, "footer", "Jane Roe | 2"),
        (3, "footer", "Jane Roe | 3"),
        (4, "footer", "Page 4 of 5"),
    ]


def test_a_number_that_is_not_the_place_of_the_slide_stays_with_it():
    data = deck(number() + shape("Words"), number() + shape("Pumps"))
    counted = read(data, "a.pptx")
    assert by_slide(counted) == {1: ["Words"], 2: ["Pumps"]}
    typed = shape("12", kind="sldNum") + shape("Words")
    doc = read(deck(typed, typed), "a.pptx")
    # A program that typed the number of another deck: the first copy stays.
    assert by_slide(doc) == {1: ["Words", "12"], 2: ["Words"]}


def margins(flags, *texts):
    """HeadersFootersContainer of slides: its flags, then the date, the header and the foot."""
    strings = [ppt_record(0x0FBA, text.encode("utf-16-le"), instance=at) for at, text in texts]
    return ppt_record(
        0x0FD9,
        ppt_record(0x0FDA, struct.pack("<HH", 0, flags)) + b"".join(strings),
        instance=3,
        version=0xF,
    )


def test_the_foot_that_a_binary_deck_sets_comes_once():
    texts = ["Pumps", "Valves", "Pipes"]
    data = build_deck(
        slide_shapes=[text_shape(texts[0])],
        more_slides=tuple([text_shape(text)] for text in texts[1:]),
        margins=margins(0x25, (0, "June 2004"), (2, "Annual meeting")),
    )
    doc = doctwill.load_bytes("a.ppt", data)
    assert by_slide(doc) == {1: ["Pumps", "Annual meeting", "June 2004"], 2: ["Valves"], 3: ["Pipes"]}
    assert furniture(doc) == [
        (2, "footer", "Annual meeting"),
        (2, "footer", "June 2004"),
        (3, "footer", "Annual meeting"),
        (3, "footer", "June 2004"),
    ]
    # Words of a slide that are those of its foot stay where they are.
    same = build_deck(
        slide_shapes=[text_shape("Annual meeting"), text_shape("Pumps")],
        margins=margins(0x20, (0, "LEAK"), (2, "Annual meeting")),
    )
    assert by_slide(doctwill.load_bytes("a.ppt", same)) == {1: ["Annual meeting", "Pumps", "Annual meeting"]}


def test_the_frames_of_an_opendocument_foot_follow_the_text():
    def frame(text, kind=""):
        kind = f' presentation:class="{kind}"' if kind else ""
        return f"<draw:frame{kind}><draw:text-box><text:p>{text}</text:p></draw:text-box></draw:frame>"

    feet = frame("Annual meeting", "footer") + frame("June 2024", "date-time")
    numbers = [frame(f"<text:page-number>{n}</text:page-number>", "page-number") for n in (1, 2)]
    pages = [feet + numbers[0] + frame("Words"), numbers[1] + frame("Pumps") + feet]
    doc = load("odp", "".join(f'<draw:page draw:name="s">{page}</draw:page>' for page in pages))
    assert by_slide(doc) == {1: ["Words", "Annual meeting", "June 2024"], 2: ["Pumps"]}
    assert furniture(doc) == [
        (1, "footer", "1"),
        (2, "footer", "2"),
        (2, "footer", "Annual meeting"),
        (2, "footer", "June 2024"),
    ]
