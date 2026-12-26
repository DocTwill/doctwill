"""Only a placement known to be invisible may leave the picture inventory."""

import io
import zipfile

import doctwill
import pytest
from test_hidden_pictures import Reader, drawing, frame, hidden, opendocument, para, run, shown, word
from test_office_text import replaced
from test_slide_sight import BOX, OVER, moved, picture, png, slides


def verify(name, data, expected):
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader, extract_images=True)
    plain = doctwill.load_bytes(name, data)
    assert "HIDDEN" not in doc.content and "LEAK" not in plain.content
    assert reader.seen == ["SHOWN"]
    assert len(doc.images) == len(doc.readings) == 1
    for source in (doc, plain):
        assert source.metadata.get("hidden_content", {}).get("pictures", 0) == expected


def piled(cover=None, timing="", front=None):
    # Store two different images. Verify by colour which bytes reach OCR.
    old = picture(BOX, number=7, blip="<a:blip r:embed='j'/>").replace("name='x'", "name='x' descr='LEAK'")
    data = slides(old + (cover or picture(OVER, number=8)), image=front or shown(), timing=timing)
    rel = '<Relationship Id="j" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/other.png"/>'
    path = "ppt/slides/_rels/slide1.xml.rels"
    data = replaced(data, path, lambda xml: xml.replace("</Relationships>", rel + "</Relationships>"))
    out = io.BytesIO(data)
    with zipfile.ZipFile(out, "a") as archive:
        archive.writestr("ppt/media/other.png", hidden())
    return out.getvalue()


def test_an_opaque_picture_can_cover_an_earlier_picture():
    verify("flat.pptx", piled(), 1)


@pytest.mark.parametrize(
    "cover,timing,front",
    [
        (picture((1001, 2000, 3000, 1000), number=8), "", None),
        (picture(OVER, number=8, more=' rot="1000"'), "", None),
        (None, moved(8), None),
        (None, moved(7), None),
        (None, "", png(255, 255, 254, 255)),
        (picture(OVER, number=8, blip="<a:blip r:embed='i'><a:alphaModFix amt='50000'/></a:blip>"), "", None),
    ],
)
def test_a_picture_that_may_be_seen_is_kept(cover, timing, front):
    reader = Reader()
    doc = doctwill.load_bytes("visible.pptx", piled(cover, timing, front), ocr=reader, extract_images=True)
    assert "HIDDEN" in reader.seen
    assert "pictures" not in doc.metadata.get("hidden_content", {})


@pytest.mark.parametrize("floating", [True, False])
def test_zero_opacity_only_suppresses_its_own_word_picture(floating):
    old = drawing(2, "LEAK", float_=floating).replace(
        '<a:blip r:embed="rId2"/>', '<a:blip r:embed="rId2"><a:alphaModFix amt="0"/></a:blip>'
    )
    visible = drawing(1, "Plan").replace(
        '<a:blip r:embed="rId1"/>', '<a:blip r:embed="rId1"><a:alphaModFix amt="50000"/></a:blip>'
    )
    data = word([para(run(old)), para(run(visible))], {1: shown(), 2: hidden()})
    verify("plan.docx", data, 1)


def test_zero_opacity_hides_a_slide_image_even_without_a_cover():
    old = picture(BOX, blip="<a:blip r:embed='i'><a:alphaModFix amt='0'/></a:blip>")
    data = slides(old, picture(BOX), image=shown())
    verify("reused.pptx", data, 1)


@pytest.mark.parametrize("ext", ["odp", "odt"])
def test_transparent_graphic_styles_are_inherited_but_can_be_overridden(ext):
    body = frame(2, ' draw:style-name="QuietPhoto"') + frame(1, ' draw:style-name="NormalPhoto"')
    wrapper = "draw:page" if ext == "odp" else "text:p"
    data = opendocument(ext, f"<{wrapper}>{body}</{wrapper}>", {1: shown(), 2: hidden()})
    styles = (
        '<style:style style:family="graphic" style:name="Clear"><style:graphic-properties '
        'draw:image-opacity="0%"/></style:style><style:style style:family="graphic" '
        'style:name="QuietPhoto" style:parent-style-name="Clear"/>'
        '<style:style style:family="graphic" style:name="NormalPhoto" style:parent-style-name="Clear">'
        '<style:graphic-properties draw:image-opacity="75%"/></style:style>'
    )
    data = replaced(
        data,
        "content.xml",
        lambda xml: xml.replace("</office:automatic-styles>", styles + "</office:automatic-styles>"),
    )
    verify("frame." + ext, data, 1)


@pytest.mark.parametrize(
    "after,fill,level,extra,skip",
    [
        (True, "100%", "", "", True),
        (False, "100%", "", "", False),
        (True, "99%", "", "", False),
        (True, "100%", "4", ' draw:z-index="3"', False),
        (False, "100%", "2", ' draw:z-index="3"', True),
        (True, "100%", "", ' draw:corner-radius="0.5cm"', False),
        (True, "100%", "", ' draw:transform="rotate(0.5)"', False),
        (True, "100%", "", ' draw:layer="other"', False),
    ],
)
def test_a_solid_rectangle_above_a_picture_on_an_open_document_slide(after, fill, level, extra, skip):
    place = ' svg:x="2cm" svg:y="3cm" svg:width="4cm" svg:height="2cm"'
    top = f'<draw:rect draw:style-name="Solid"{place}{extra}/>'
    underneath = frame(2, place + (f' draw:z-index="{level}"' if level else ""))
    shown_frame = frame(1, place.replace('x="2cm"', 'x="8cm"'))
    sheet = (underneath + top if after else top + underneath) + shown_frame
    data = opendocument("odp", f"<draw:page>{sheet}</draw:page>", {1: shown(), 2: hidden()})
    styles = (
        '<style:style style:family="graphic" style:name="Solid"><style:graphic-properties '
        f'draw:fill="solid" draw:fill-color="#222222" draw:opacity="{fill}"/></style:style>'
    )
    data = replaced(
        data,
        "content.xml",
        lambda xml: xml.replace("</office:automatic-styles>", styles + "</office:automatic-styles>"),
    )
    if skip:
        verify("layers.odp", data, 1)
    else:
        reader = Reader()
        doctwill.load_bytes("layers.odp", data, ocr=reader)
        assert sorted(reader.seen) == ["HIDDEN", "SHOWN"]
