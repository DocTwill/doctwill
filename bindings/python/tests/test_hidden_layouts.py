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
