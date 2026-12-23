"""The text of slide layouts and masters stands on every slide, except what they hide."""

import doctwill
import pytest
from test_damaged_parts import read
from test_metafile_text import emf, font, run
from test_office_text import deck, group, picture, shape
from test_package_xml import parts
from test_part_bounds import pack

LAYOUT = "ppt/slideLayouts/slideLayout1.xml"


def drawn(xml, shapes):
    """The same layout with more shapes."""
    return xml.replace(b"</p:spTree>", shapes.encode() + b"</p:spTree>")


def test_shapes_hidden_on_a_layout_or_master_do_not_show(tmp_path):
    master = shape("Brand") + shape("Secret on the master", hidden=True)
    master += group(shape("Secret in a group"), hidden=True)
    files = parts(deck(shape("One"), shape("Two"), master=master))
    files[LAYOUT] = drawn(files[LAYOUT], shape("Confidential") + shape("Secret on the layout", hidden=True))
    doc, passages, warnings = read("a.pptx", pack(files))
    assert doc.content.split() == ["One", "Two", "Confidential", "Brand"]
    assert doc.metadata["hidden_content"] == {"shapes": 3} and not warnings
    path = tmp_path / "a.pptx"
    path.write_bytes(pack(files))
    for text in (
        passages,
        str(doctwill.read_layout(path).to_dict()),
        str(doctwill.read_agent(path).to_dict()),
    ):
        assert "One" in text and "Secret" not in text

    # Nobody can follow a layout with two trees of shapes. It keeps what it hides.
    files[LAYOUT] = files[LAYOUT].replace(b"</p:cSld>", b"<p:spTree/></p:cSld>")
    doc, passages, warnings = read("a.pptx", pack(files))
    assert "One" in doc.content and "Secret" not in doc.content + passages
    assert warnings == f"Left out {LAYOUT}: it cannot be read." and doc.metadata["incomplete"]


def test_a_layout_without_hidden_shapes_reads_as_before():
    files = parts(deck(shape("One"), master=shape("Brand") + shape("hidden treasure")))
    doc, _, warnings = read("a.pptx", pack(files))
    assert doc.content.split("\n\n") == ["One", "Brand", "hidden treasure"]
    assert "hidden_content" not in doc.metadata and not warnings


def test_the_layout_of_a_hidden_slide_shows_nothing():
    files = parts(deck(shape("One"), shape("Two"), master=shape("Brand")))
    second = LAYOUT.replace("1", "2")
    files[second] = drawn(files[LAYOUT], shape("Draft only"))
    files["ppt/slideLayouts/_rels/slideLayout2.xml.rels"] = files[
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels"
    ]
    links = "ppt/slides/_rels/slide2.xml.rels"
    files[links] = files[links].replace(b"slideLayout1", b"slideLayout2")
    assert "Draft only" in read("a.pptx", pack(files))[0].content
    slide = "ppt/slides/slide2.xml"
    files[slide] = files[slide].replace(b"<p:sld ", b'<p:sld show="0" ')
    doc, passages, _ = read("a.pptx", pack(files))
    assert doc.content.split() == ["One", "Brand"] and "Draft" not in passages


def pictured(place, flag):
    """Two slides without any text, and an EMF picture that draws some, on the layout or on the slides, hidden or not."""
    hidden = flag and f' hidden="{flag}"'
    drawing = picture("").replace('name="Picture 3"', f'name="Picture 3"{hidden}')
    files = parts(deck(*[drawing if place == "slide" else ""] * 2))
    files["ppt/media/image1.emf"] = emf(font(1, 20), run(10, 20, "Drawn words"))
    for i in (1, 2):
        links = f"ppt/slides/_rels/slide{i}.xml.rels"
        files[links] = files[links].replace(b"image1.png", b"image1.emf")
    if place == "layout":
        links = "ppt/slideLayouts/_rels/slideLayout1.xml.rels"
        link = (
            b'<Relationship Id="i" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" '
            b'Target="../media/image1.emf"/></Relationships>'
        )
        files[links] = files[links].replace(b"</Relationships>", link)
        files[LAYOUT] = drawn(files[LAYOUT], drawing + shape("Secret", hidden=True))
    return read("a.pptx", pack(files))


@pytest.mark.parametrize("flag", ["1", "true", "perhaps"])
@pytest.mark.parametrize("place", ["layout", "slide"])
def test_a_hidden_picture_gives_neither_text_nor_notice(place, flag):
    doc, passages, warnings = pictured(place, flag)
    assert not doc.content and not passages
    assert warnings == "No text or picture in slides 1-2."


def test_a_picture_in_sight_is_told_and_the_text_hidden_beside_it_is_not():
    doc, passages, warnings = pictured("layout", "")
    assert not doc.content and not passages
    assert warnings == "No text in slides 1-2: only pictures. OCR may be required."
    assert "Drawn words" in pictured("slide", "")[0].content


SIZE = '<p:sldSz cx="9144000" cy="6858000"/></p:presentation>'
NOTE = "Change the ground here"


def with_note(where, *shapes, size=SIZE, timing=""):
    """A deck with more shapes on its layout or its master."""
    files = parts(deck(shape("One"), shape("Two"), master=shape("Brand", (0, 6400, 900, 300))))
    part = {"layout": LAYOUT, "master": "ppt/slideMasters/slideMaster1.xml"}[where]
    files[part] = drawn(files[part], "".join(shapes)).replace(b"</p:cSld>", b"</p:cSld>" + timing.encode())
    show = "ppt/presentation.xml"
    files[show] = files[show].replace(b"</p:presentation>", size.encode())
    return pack(files)


def scaled(place, *members):
    """A group whose members count in the space of the slide, drawn at `place`."""
    x, y, width, height = (side * 1000 for side in place)
    frame = (
        f'<p:grpSpPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/>'
        '<a:chOff x="0" y="0"/><a:chExt cx="9144000" cy="6858000"/></a:xfrm></p:grpSpPr>'
    )
    return group(*members).replace("<p:grpSpPr/>", frame)


ASIDE = {
    "on the right": shape(NOTE, (9200, 100, 2500, 1200)),
    "on the left": shape(NOTE, (-2600, 100, 2500, 1200)),
    "above": shape(NOTE, (100, -1300, 2500, 1200)),
    "below": shape(NOTE, (100, 6900, 2500, 1200)),
    "in a group": scaled((9200, 0, 900, 600), shape(NOTE, (100, 100, 5000, 3000))),
}


@pytest.mark.parametrize("where", ["layout", "master"])
@pytest.mark.parametrize("case", sorted(ASIDE))
def test_words_beside_the_slides_stay_out(tmp_path, where, case):
    path = tmp_path / "a.pptx"
    path.write_bytes(with_note(where, ASIDE[case]))
    doc = doctwill.load(path)
    assert doc.content.split() == ["One", "Two", "Brand"] and not doc.warnings
    assert doc.metadata["hidden_content"] == {"shapes": 1}
    (item,) = doctwill.ingest(path)
    assert "ground" not in repr([dict(chunk) for chunk in item.chunks])
    assert "ground" not in repr(doctwill.read_layout(path).to_dict())


MOVES = '<p:timing><p:tgtEl><p:spTgt spid="2"/></p:tgtEl></p:timing>'
STAYS = {
    "in part on the slide": (shape(NOTE, (9000, 100, 2500, 1200)), SIZE, ""),
    "words that hang into it": (shape(NOTE + " and more" * 40, (100, -300, 900, 200)), SIZE, ""),
    "a place that nobody gives": (shape(NOTE), SIZE, ""),
    "a size that nobody gives": (shape(NOTE, (9200, 100, 2500, 1200)), "</p:presentation>", ""),
    "an animation": (shape(NOTE, (9200, 100, 2500, 1200)), SIZE, MOVES),
}


@pytest.mark.parametrize("case", sorted(STAYS))
def test_words_of_a_layout_that_may_show_stay(case):
    shapes, size, timing = STAYS[case]
    doc, _, _ = read("a.pptx", with_note("layout", shapes, size=size, timing=timing))
    assert NOTE in doc.content and "hidden_content" not in doc.metadata


def test_a_placeholder_beside_the_slides_still_gives_its_place():
    # Its words only prompt for those of a slide.
    prompt = shape("Click here", (9200, 100, 2500, 1200), kind="body")
    doc, _, _ = read("a.pptx", with_note("layout", prompt, shape(NOTE, (9200, 100, 2500, 1200))))
    assert doc.content.split() == ["One", "Two", "Brand"]
    assert doc.metadata["hidden_content"] == {"shapes": 1}
