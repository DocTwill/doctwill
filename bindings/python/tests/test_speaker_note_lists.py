"""The passages give speaker notes with the bullets, numbers and signs that the page of notes shows, on decks
built here."""

import io
import re
import struct
import zipfile

import doctwill
import pytest
from lxml import etree
from pptx import Presentation
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import HIDE, build_deck, chars, group_shape, text_header, text_shape
from test_ppt_lists import LETTER, PERIOD, numbers, tag

SPACES = (
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
)
MATH = 'xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"'
NEW = 'xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"'
CHOICE = 'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"'
BULLET, STEP = '<a:buChar char="•"/>', '<a:buAutoNum type="arabicPeriod"/>'
PART = '<a:buAutoNum type="alphaLcParenR" startAt="3"/>'
SHOWN = [
    "Say hello",
    "- Goals",
    "  of the project",
    "  - Cost → 5 %",
    "An aside",
    "1. Plough",
    "2. Sow",
    "- c) Reap",
]


def line(text, mark="", level=0):
    """A paragraph of notes. Its signs are of Wingdings, and a tab stands for a line break."""
    words = text.split("\t")
    runs = [f'<a:r><a:rPr><a:sym typeface="Wingdings"/></a:rPr><a:t>{part}</a:t></a:r>' for part in words]
    return f'<a:p><a:pPr lvl="{level}">{mark}</a:pPr>{"<a:br/>".join(runs)}</a:p>'


def talk(tmp_path, *lines, page="ppt/notesSlides/notesSlide1.xml", change=str):
    """A PPTX deck of one slide with these notes. `change` rewrites the page of the notes, or another part."""
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[5])
    slide.shapes.title.text = "Zeitplan"
    body = slide.notes_slide.notes_text_frame._txBody
    for paragraph in body.findall("{*}p"):
        body.remove(paragraph)
    body.extend(etree.fromstring(f"<a:x {SPACES}>{''.join(lines)}</a:x>"))
    data = io.BytesIO()
    deck.save(data)
    path = tmp_path / "talk.pptx"
    path.write_bytes(rewritten(data.getvalue(), page, change))
    return path


def rewritten(data, pattern, change):
    """The package with every part of such a name rewritten."""
    out, seen = io.BytesIO(), 0
    with zipfile.ZipFile(io.BytesIO(data)) as source, zipfile.ZipFile(out, "w") as target:
        for name in source.namelist():
            part = source.read(name)
            if re.fullmatch(pattern, name):
                part, seen = change(part.decode()).encode(), seen + 1
            target.writestr(name, part)
    assert seen
    return out.getvalue()


def heard(path):
    """The lines of the notes in the passages, which the text of the document does not have."""
    (item,) = doctwill.ingest(path)
    text = "\n".join(packet["text"] for packet in item.chunks)
    title, _, notes = text.partition("\nNotes\n")
    assert title.removeprefix("## ") == "Zeitplan"
    assert "Notes" not in doctwill.load(path).content
    assert text == "\n".join(packet["text"] for packet in doctwill.convert(path, to="chunks"))
    return notes.splitlines(), item


def test_the_notes_of_a_pptx_deck_keep_their_lists_and_signs(tmp_path):
    lines = [
        line("Say hello"),
        line("Goals\tof the project", BULLET),
        line("Cost \uf0e0 5 %", BULLET, 1),
        # Only a mark makes an item. PowerPoint moves a deeper paragraph to the right.
        line("An aside", "", 1),
        line("Plough", STEP),
        line("Sow", STEP),
        line("Reap", PART),
    ]
    found, item = heard(talk(tmp_path, *lines))
    assert found == SHOWN
    assert item.hidden_content == {"notes": 1} and item.status == "ok" and not item.warnings
    (unit,) = [u for packet in item.chunks for u in packet.units if u["text"].startswith("Notes")]
    assert unit["text"] == "\n".join(["Notes", *SHOWN])


def spoken(*lines, entries):
    """The box of a page of notes: for each paragraph its words, its level, whether it bears a bullet and which
    of the `entries` numbers it. Its signs are of the first font."""
    paragraphs = characters = b""
    for text, level, bullet, name in lines:
        paragraphs += struct.pack("<IHIH", len(text) + 1, level, 1, bullet)
        characters += struct.pack("<IIHH", len(text) + 1, 0x3C00 | 1 << 23, name << 10, 0)
    words = chars("\r".join(text for text, *_ in lines)) + ppt_record(0x0FA1, paragraphs + characters)
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    data = ppt_holder(0xF011, tag(numbers(*entries)))
    return ppt_holder(0xF004, fsp, data, ppt_holder(0xF00D, text_header(2), words))


@pytest.mark.parametrize("ext", ["ppt", "pps"])
def test_the_notes_of_a_binary_deck_keep_their_lists_and_signs(tmp_path, ext):
    lines = [
        ("Say hello", 0, False, 0),
        ("Goals\vof the project", 0, True, 0),
        ("Cost \uf0e0 5 %", 1, True, 0),
        ("An aside", 1, False, 0),
        ("Plough", 0, True, 1),
        ("Sow", 0, True, 1),
        ("Reap", 0, True, 2),
    ]
    notes = spoken(*lines, entries=[None, (PERIOD, 1), (LETTER, 3)])
    path = tmp_path / f"talk.{ext}"
    path.write_bytes(
        build_deck(slide_shapes=[text_shape("Zeitplan")], notes_shapes=[notes], fonts=("Wingdings",))
    )
    found, item = heard(path)
    assert found == SHOWN
    assert item.hidden_content == {"notes": 1} and item.status == "ok" and not item.warnings


def test_a_paragraph_that_names_no_bullet_has_that_of_the_notes_master(tmp_path):
    # Google writes such a master, and turns its bullets off in the notes that show none.
    levels = f"<a:lvl1pPr>{BULLET}</a:lvl1pPr><a:lvl2pPr><a:buNone/></a:lvl2pPr><a:lvl3pPr/>"

    def change(xml):
        at = xml.index('type="body"')
        styles = re.compile(r"<a:lstStyle\s*/>|<a:lstStyle>.*?</a:lstStyle>", re.DOTALL)
        found = styles.search(xml, at)
        return xml[: found.start()] + f"<a:lstStyle>{levels}</a:lstStyle>" + xml[found.end() :]

    lines = [line("Goals"), line("Aside", "<a:buNone/>"), line("Deeper", "", 1), line("Deepest", "", 2)]
    master = r"ppt/notesMasters/notesMaster1\.xml"
    found, _ = heard(talk(tmp_path, *lines, page=master, change=change))
    assert found == ["- Goals", "Aside", "Deeper", "Deepest"]


def body_of(xml):
    """The shape of the notes on their page."""
    (shape,) = [s for s in re.findall(r"<p:sp>.*?</p:sp>", xml, re.DOTALL) if 'type="body"' in s]
    return shape


def test_a_hidden_shape_of_a_page_of_notes_says_nothing(tmp_path):
    def beside(xml):
        shape = body_of(xml)
        hidden = re.sub(r"<p:cNvPr ", '<p:cNvPr hidden="1" ', shape, count=1).replace("SEEN", "LEAK")
        return xml.replace(shape, hidden + shape)

    found, item = heard(talk(tmp_path, line("SEEN", BULLET), change=beside))
    assert found == ["- SEEN"] and item.hidden_content == {"notes": 1, "shapes": 1}

    path = talk(tmp_path, line("SEEN", BULLET), change=lambda xml: beside(xml).replace("SEEN", ""))
    (item,) = doctwill.ingest(path)
    assert [packet["text"] for packet in item.chunks] == ["## Zeitplan"]
    assert item.hidden_content == doctwill.load(path).metadata["hidden_content"] == {"shapes": 1}

    # Two trees of shapes leave open which of them the page shows.
    def twice(xml):
        tree = xml[xml.index("<p:spTree>") : xml.index("</p:spTree>") + len("</p:spTree>")]
        return beside(xml).replace("</p:spTree>", "</p:spTree>" + tree).replace("SEEN", "LEAK")

    (item,) = doctwill.ingest(talk(tmp_path, line("SEEN", BULLET), change=twice))
    assert [packet["text"] for packet in item.chunks] == ["## Zeitplan"]
    assert any("notesSlide1.xml: it hides something" in warning for warning in item.warnings)


def test_notes_with_an_equation_are_not_lost(tmp_path):
    def change(xml):
        shape = body_of(xml)
        formula = f"<a14:m {NEW}><m:oMath {MATH}><m:r><m:t>x=5</m:t></m:r></m:oMath></a14:m>"
        new = shape.replace("</a:p>", formula + "</a:p>", 1)
        old = shape.replace("Solve", "Picture")
        both = f'<mc:AlternateContent {CHOICE}><mc:Choice {NEW} Requires="a14">{new}</mc:Choice>'
        return xml.replace(shape, f"{both}<mc:Fallback>{old}</mc:Fallback></mc:AlternateContent>")

    found, _ = heard(talk(tmp_path, line("Solve "), line("Then stop"), change=change))
    assert len(found) == 2 and found[0].startswith("Solve") and "x=5" in found[0].replace(" ", "")
    assert found[1] == "Then stop"


def test_slides_that_share_a_page_of_notes_stay_within_the_output_limit(tmp_path):
    deck = Presentation()
    for i in range(1, 5):
        slide = deck.slides.add_slide(deck.slide_layouts[5])
        slide.shapes.title.text = f"Part {i}"
        slide.notes_slide.notes_text_frame.text = "Pump " * 100
    data = io.BytesIO()
    deck.save(data)
    links = r"ppt/slides/_rels/slide\d\.xml\.rels"
    shared = rewritten(data.getvalue(), links, lambda xml: re.sub(r"notesSlide\d", "notesSlide1", xml))
    _, notes = doctwill.Loader(max_output_bytes=2100)._noted("a.pptx", shared)
    assert notes == [(i, "Pump " * 100) for i in range(1, 5)]
    with pytest.raises(doctwill.LimitError, match="max_output_bytes"):
        doctwill.Loader(max_output_bytes=1900)._noted("a.pptx", shared)


@pytest.mark.parametrize("ext", ["pptx", "ppt", "pps"])
@pytest.mark.parametrize("with_body", [False, True])
def test_plain_boxes_on_a_notes_page_are_read_in_order_and_counted_once(tmp_path, ext, with_body):
    if ext == "pptx":

        def box(text, kind=None, hidden=False):
            holder = f'<p:ph type="{kind}"/>' if kind else ""
            return (
                f'<p:sp><p:nvSpPr><p:cNvPr hidden="{int(hidden)}"/><p:nvPr>{holder}</p:nvPr>'
                f"</p:nvSpPr><p:txBody>{line(text)}</p:txBody></p:sp>"
            )

        def on_page(xml):
            original = body_of(xml)
            aside = "<p:grpSp>" + box("Ask about costs") + "</p:grpSp>"
            margins = "".join(box("Margin", k) for k in ("sldImg", "dt", "sldNum", "hdr", "ftr"))
            number = box("42").replace("<a:r>", '<a:fld type="slidenum">').replace("</a:r>", "</a:fld>")
            boxes = box("Open with a question") + margins + number + (original if with_body else "")
            return xml.replace(original, boxes + box("Secret", hidden=True) + aside)

        path = talk(tmp_path, line("Read the chart", BULLET), change=on_page)
    else:

        def placeholder(role):
            holder = ppt_record(0x0BC3, struct.pack("<iBBH", -1, role, 0, 0))
            return ppt_holder(
                0xF004, ppt_holder(0xF011, holder), ppt_holder(0xF00D, text_header(4), chars("Margin"))
            )

        notes = [text_shape("Open with a question"), *map(placeholder, [5, 7, 8, 9, 10, 11])]
        number = ppt_holder(0xF00D, text_header(4), chars("*"), ppt_record(0x0FD8, bytes(4)))
        notes.append(ppt_holder(0xF004, number))
        if with_body:
            notes.append(spoken(("Read the chart", 0, True, 0), entries=[None]))
        notes += [text_shape("Secret", HIDE), group_shape(text_shape("Ask about costs"))]
        path = tmp_path / f"talk.{ext}"
        path.write_bytes(build_deck(slide_shapes=[text_shape("Zeitplan")], notes_shapes=notes))

    found, item = heard(path)
    assert found == ["Open with a question", *(["- Read the chart"] if with_body else []), "Ask about costs"]
    doc = doctwill.load(path)
    assert doc.metadata["hidden_content"]["notes"] == item.hidden_content["notes"] == 1
    assert "Open with" not in doc.content and "Secret" not in repr(item)
    (note,) = [e for packet in item.chunks for e in packet["evidence"] if e["type"] == "notes"]
    assert note["slide"] == 1
    with pytest.raises(doctwill.LimitError, match="max_output_bytes"):
        doctwill.Loader(max_output_bytes=24)._noted(path.name, path.read_bytes())


def test_blank_and_hidden_boxes_and_margin_placeholders_alone_give_no_notes(tmp_path):
    def on_page(xml):
        original = body_of(xml)
        hidden = re.sub(r"<p:cNvPr ", '<p:cNvPr hidden="1" ', original).replace('<p:ph type="body"', "<p:ph")
        margin = original.replace('type="body"', 'type="ftr"')
        empty = original.replace("Private", "   ").replace('type="body"', 'type="obj"')
        return xml.replace(original, hidden + empty + margin)

    found, item = heard(talk(tmp_path, line("Private"), change=on_page))
    assert not found and "notes" not in item.hidden_content and "Private" not in repr(item)


def test_plain_notes_on_a_hidden_slide_are_counted_but_stay_private(tmp_path):
    from test_speaker_notes import HIDDEN, PRIVATE, pptx

    path = tmp_path / "boxes.pptx"
    data = rewritten(pptx(), r"ppt/notesSlides/notesSlide\d.xml", lambda xml: xml.replace('type="body"', ""))
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    assert item.hidden_content == {"slides": 1, "notes": 2}
    assert PRIVATE in item.chunks[0]["text"] and HIDDEN not in repr(item)
    assert PRIVATE not in doctwill.load(path).content


def test_margins_among_the_words_of_a_box_and_empty_body_before_the_real_one(tmp_path):
    def on_page(xml):
        body = body_of(xml)
        empty = body.replace("Main words", " ")
        before = '<p:sp xmlns:x="http://schemas.openxmlformats.org/drawingml/2006/main"><p:txBody>'
        before += '<x:p><x:fld type="slidenum"><x:t>44</x:t></x:fld><x:r><x:t>Greeting</x:t></x:r>'
        before += '<x:fld type="datetime1"><x:t>Yesterday</x:t></x:fld></x:p></p:txBody></p:sp>'
        return xml.replace(body, empty + before + body)

    found, _ = heard(talk(tmp_path, line("Main words"), change=on_page))
    assert found == ["Greeting", "Main words"]


def test_a_binary_note_loses_only_the_signs_that_name_fields(tmp_path):
    text = ppt_holder(
        0xF00D,
        text_header(4),
        chars("*Price * 3*"),
        ppt_record(0x0FD8, struct.pack("<I", 0)),
        ppt_record(0x0FF7, struct.pack("<I", 10)),
    )
    path = tmp_path / "talk.ppt"
    path.write_bytes(
        build_deck(slide_shapes=[text_shape("Zeitplan")], notes_shapes=[ppt_holder(0xF004, text)])
    )
    found, _ = heard(path)
    assert found == ["Price * 3"]


def test_notes_include_table_cells_in_order_without_hidden_shapes(tmp_path):
    def on_page(xml):
        body = body_of(xml)
        cells = "".join(f"<a:tc><a:txBody>{line(word)}</a:txBody></a:tc>" for word in ("Sunrise", "Lakeside"))
        table = (
            "<p:graphicFrame><a:graphic><a:graphicData><a:tbl>"
            f"<a:tr>{cells}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
        )
        hidden = '<p:sp><p:nvSpPr><p:cNvPr hidden="1"/></p:nvSpPr>'
        hidden += f"<p:txBody>{line('ReviewOnly')}</p:txBody></p:sp>"
        return xml.replace(body, body + table + hidden)

    path = talk(tmp_path, line("Opening"), change=on_page)
    found, item = heard(path)
    assert found == ["Opening", "Sunrise", "Lakeside"]
    assert "ReviewOnly" not in repr(item)
    assert "Lakeside" not in doctwill.load(path).content


@pytest.mark.parametrize("wide", [False, True])
def test_binary_note_page_numbers_need_a_margin_and_no_explicit_role(tmp_path, wide):
    def box(text, top, role=4, right=4600):
        anchor = ppt_record(0xF010, struct.pack("<4h", top, 3000, right, top + 230))
        data = chars(text) if wide else ppt_record(0x0FA8, text.encode())
        return ppt_holder(0xF004, anchor, ppt_holder(0xF00D, text_header(role), data))

    shapes = [
        box("17", 5720),
        box("18", 5790, right=4620),
        box("73", 3000),
        box("98", 5720, 2),
        box("Check 4", 5720),
    ]
    data = build_deck(slide_shapes=[text_shape("Zeitplan")], notes_shapes=shapes, size=(6400, 3600))
    # DocumentAtom has the slide size and the independent notes page size.
    slides = struct.pack("<ii", 6400, 3600)
    path = tmp_path / "margin.ppt"
    path.write_bytes(data.replace(slides + bytes(8), slides + struct.pack("<ii", 4600, 6000), 1))
    found, _ = heard(path)
    assert found == ["73", "98", "Check 4"]
    path.write_bytes(data)
    assert heard(path)[0] == ["17", "18", "73", "98", "Check 4"]


@pytest.mark.parametrize(
    "words", ["Say that the north hall is closed.", "Say that the north hall is closed. " * 40]
)
def test_the_short_output_says_that_words_are_speaker_notes(tmp_path, words):
    """The slide does not show them, so its number alone would name a wrong place."""
    path = talk(tmp_path, line(words.strip()))
    lines = doctwill.convert(path, to="explain").splitlines()
    place = lines[next(i for i, text in enumerate(lines) if text.startswith("Say that")) - 1]
    assert place in ("s1 notes", "slide 1, notes", "talk.pptx, slide 1, notes")
    assert not any("notes" in text for text in lines[: lines.index(place)])
