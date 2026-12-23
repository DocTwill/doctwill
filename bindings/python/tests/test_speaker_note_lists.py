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
from test_ppt_hidden_shapes import build_deck, chars, text_header, text_shape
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
