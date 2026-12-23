"""Fields for the number of a slide, on decks built here."""

import json
import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_office_text import deck, replaced, shape
from test_ppt_hidden_shapes import build_deck, chars, fopt, outline_ref_shape, text_header, text_shape

NUMBER, DATE, FOOTER = 0x0FD8, 0x0FF7, 0x0FFA


def words(text: str, **places: int) -> bytes:
    """A text with fields: a `*` at each place, and a record that names it."""
    kinds = {"number": NUMBER, "date": DATE, "footer": FOOTER}
    assert all(text[place] == "*" for place in places.values())
    fields = (ppt_record(kinds[kind], struct.pack("<i", place)) for kind, place in places.items())
    return chars(text) + b"".join(fields)


def box(*text: bytes) -> bytes:
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    return ppt_holder(0xF004, fsp, ppt_holder(0xF00D, text_header(4), *text))


def table(*texts: bytes, border: bool) -> bytes:
    """Two columns of cells, with or without a line that is drawn between them."""
    head = ppt_holder(
        0xF004, ppt_record(0xF00A, struct.pack("<II", 2000, 1), version=2), fopt([(0x039F, 1)], 0xF122)
    )
    members = [head]
    for at, text in enumerate(texts):
        x, y = 100 * (at % 2), 50 * (at // 2)
        fsp = ppt_record(0xF00A, struct.pack("<II", 2001 + at, 0xA00), instance=1, version=2)
        place = ppt_record(0xF00F, struct.pack("<4i", x, y, x + 100, y + 50))
        members.append(ppt_holder(0xF004, fsp, place, ppt_holder(0xF00D, text_header(4), text)))
    if border:
        line = ppt_record(0xF00A, struct.pack("<II", 3000, 0xA00), instance=20, version=2)
        members.append(ppt_holder(0xF004, line, ppt_record(0xF00F, struct.pack("<4i", 100, 0, 100, 100))))
    return ppt_holder(0xF003, *members)


def lines(doc) -> list[str]:
    return [line for line in doc.content.splitlines() if line]


@pytest.mark.parametrize("border", [False, True])
def test_a_binary_deck_shows_the_number_of_each_slide(tmp_path, border):
    title = [text_header(0), words("Part *", number=5)]
    first = [
        outline_ref_shape(0),
        box(words("*", number=0)),
        box(words("5 * 3 = 15 on page *, printed *", number=19, date=30)),
    ]
    dated = box(words("*", date=0))
    second = [dated.replace(text_header(4), text_header(0)), dated, box(words("*", footer=0))]
    second.append(text_shape("Only words *"))
    cells = [chars("Page"), chars("Yield"), words("*", number=0), chars("12 *")]
    third = [table(*cells, border=border), box(words("Page *\rtoday *", number=5, date=13))]
    master = [box(words("Congress 2001 (*)", number=15)), box(words("*", number=0))]
    data = build_deck(
        slide_shapes=first,
        outline_entries=title,
        more_slides=(second, third),
        master_shapes=master,
        first_number=9,
    )
    path = tmp_path / "deck.ppt"
    path.write_bytes(data)
    doc = doctwill.load(str(path))
    shown = lines(doc)
    assert shown[:4] == ["## Part 9", "9", "5 * 3 = 15 on page 9, printed", "Only words *"]
    assert sorted(shown[4:-1]) == sorted(
        ["| Page | Yield |", "| --- | --- |", "| 11 | 12 * |", "Page 11", "today"]
    )
    assert shown[-1] == "Congress 2001 (‹#›)"
    passages = json.dumps(doctwill.convert(str(path), to="chunks"), default=str, ensure_ascii=False)
    assert "Page 11" in passages and "page 9, printed" in passages


def test_many_shapes_that_name_one_text_cost_no_more_than_their_size(tmp_path):
    # The marks of a text are read once, however many shapes name it.
    text = "Wheat * " * 20_000
    outline = [text_header(4), words(text, number=6)]
    shapes = [outline_ref_shape(0) for _ in range(5_000)]
    doc = doctwill.load_bytes("many.ppt", build_deck(slide_shapes=shapes, outline_entries=outline))
    assert doc.content.startswith("Wheat 1 Wheat")


def numbered(text: str) -> str:
    return shape("", paragraphs=f'<a:p><a:fld id="{{1}}" type="slidenum"><a:t>{text}</a:t></a:fld></a:p>')


def test_a_slide_shows_its_number_whatever_the_field_keeps():
    # Google writes the sign that stands for any number. The digits of another script are a number too.
    slides = [numbered("‹#›") + shape("‹#›"), numbered("3") + numbered(""), numbered("٦") + numbered("6")]

    def told(data):
        """The text, and the numbers that only say which slide this is."""
        doc = doctwill.load_bytes("a.pptx", data)
        return lines(doc), [(n["slide"], n["text"]) for n in doc.metadata["page_furniture"]]

    shown = ["‹#›", "1", "2", "2", "٦", "3"]
    assert told(deck(*slides)) == (shown, [(1, "1"), (2, "2"), (2, "2"), (3, "3")])
    # The place in the presentation counts, and not the name of the part. It starts where the deck says,
    # and a slide that does not show has a number too.
    data = replaced(
        deck(*slides),
        "ppt/presentation.xml",
        lambda xml: (
            xml.replace("<p:sldIdLst>", "<p:sldIdLst><p:sldId id='300' r:id='s3'/>", 1)
            .replace('<p:sldId id="258" r:id="s3"/>', "")
            .replace("<p:presentation ", '<p:presentation firstSlideNum="4" ', 1)
        ),
    )
    hidden = replaced(
        data, "ppt/slides/slide3.xml", lambda xml: xml.replace("<p:sld ", '<p:sld show="0" ', 1)
    )
    assert told(data) == (["٦", "4", "‹#›", "5", "6", "6"], [(3, "6")])
    assert told(hidden) == (["‹#›", "5", "6", "6"], [(3, "6")])
