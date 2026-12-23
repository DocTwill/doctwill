"""With OCR, a picture that shows at a place where no reader looks is named, so that nobody takes the text for all.

Every file is built here. The recognizer is a stand-in in this process: nothing leaves it.
"""

import io
import zipfile

import doctwill
import pytest

FORMS = "application/vnd.openxmlformats-officedocument"
RELATIONS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
MAIN = "http://schemas.openxmlformats.org/drawingml/2006/main"
WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
SPACES = (
    f'xmlns:a="{MAIN}" xmlns:r="{RELATIONS}" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'xmlns:v="urn:schemas-microsoft-com:vml" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
)


def scan(text, size=(420, 160)):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    page = image.new("RGB", size, "white")
    draw.Draw(page).text((20, 50), text, fill="black", font=font.load_default(size=32))
    out = io.BytesIO()
    page.save(out, format="PNG")
    return out.getvalue()


class Reader:
    provider = "stand-in"
    model = "counted"

    def __init__(self):
        self.calls = 0

    def recognize(self, picture, neighbors):
        self.calls += 1
        return {"text": f"PICTURE {self.calls}", "confidence": 95.0}


def package(kinds, links, parts):
    """A package from the kinds of its parts, their relationships and their texts."""
    types = "".join(
        f'<Override PartName="/{name}" ContentType="{FORMS}.{kind}+xml"/>' for name, kind in kinds.items()
    )
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" '
            'ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" '
            f'ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>{types}</Types>',
        )
        for owner, targets in links.items():
            folder, _, name = owner.rpartition("/")
            items = "".join(
                f'<Relationship Id="{key}" Type="{RELATIONS}/{kind}" Target="{target}"/>'
                for key, (kind, target) in targets.items()
            )
            archive.writestr(
                f"{folder}/_rels/{name}.rels".lstrip("/"),
                f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}'
                "</Relationships>",
            )
        for name, part in parts.items():
            archive.writestr(name, part)
    return data.getvalue()


FILL = '<a:blipFill><a:blip r:embed="{}"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>'


def picture(link, space="pic"):
    size = '<a:xfrm><a:off x="0" y="0"/><a:ext cx="4000000" cy="1500000"/></a:xfrm>'
    fill = FILL.format(link).replace("a:blipFill", f"{space}:blipFill")
    name = f'<{space}:nvPicPr><{space}:cNvPr id="4" name="P"/><{space}:cNvPicPr/>'
    more = "<p:nvPr/>" if space == "p" else ""
    return (
        f"<{space}:pic>{name}{more}</{space}:nvPicPr>{fill}<{space}:spPr>{size}</{space}:spPr></{space}:pic>"
    )


def letter(body="", background="", note="", comment=""):
    """A DOCX with a picture of its own, `s`, and the given places for the picture `f`."""

    def drawing(inner, hidden=""):
        return (
            f'<w:p><w:r><w:drawing><wp:inline><wp:extent cx="4000000" cy="1500000"/><wp:docPr id="9" name="D"{hidden}/>'
            f"<a:graphic><a:graphicData>{inner}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
        )

    shape = f"<wps:wsp><wps:cNvSpPr/><wps:spPr>{FILL.format('f')}</wps:spPr><wps:bodyPr/></wps:wsp>"
    places = {
        "": "",
        "shape": drawing(shape),
        "hidden": drawing(shape, ' hidden="1"'),
        "deleted": drawing(shape)
        .replace("<w:r>", '<w:del w:id="1" w:author="A"><w:r>')
        .replace("</w:r>", "</w:r></w:del>"),
        "old": '<w:p><w:r><w:pict><v:rect style="width:300pt;height:90pt"><v:fill r:id="f" type="frame"/></v:rect>'
        "</w:pict></w:r></w:p>",
        "same": drawing(shape.replace('"f"', '"s"')),
    }
    if background:
        background = '<w:background w:color="FFFFFF"><v:background><v:fill r:id="f" type="frame"/></v:background></w:background>'
    text = "<w:p><w:r><w:t>Before</w:t></w:r>{}</w:p>".format(
        '<w:r><w:footnoteReference w:id="2"/></w:r>' * bool(note)
        + '<w:r><w:commentReference w:id="3"/></w:r>' * bool(comment)
    )
    links = {"d": ("officeDocument", "word/document.xml")}
    own = {"s": ("image", "media/s.png"), "f": ("image", "media/f.png")}
    parts, kinds, notes = {}, {"word/document.xml": "wordprocessingml.document.main"}, {}
    for name, inner, wanted in (
        ("footnotes", f'<w:footnote w:id="2">{drawing(picture("f"))}</w:footnote>', note),
        ("comments", f'<w:comment w:id="3" w:author="A">{drawing(picture("f"))}</w:comment>', comment),
    ):
        if wanted:
            own[name] = (name, f"{name}.xml")
            kinds[f"word/{name}.xml"] = f"wordprocessingml.{name}"
            parts[f"word/{name}.xml"] = f'<w:{name} xmlns:w="{WORD}" {SPACES}>{inner}</w:{name}>'
            notes[f"word/{name}.xml"] = {"f": ("image", "media/f.png")}
    document = (
        f'<w:document xmlns:w="{WORD}" {SPACES}>{background}<w:body>{text}{drawing(picture("s"))}{places[body]}'
        "<w:p><w:r><w:t>After</w:t></w:r></w:p></w:body></w:document>"
    )
    media = {"word/media/s.png": scan("SHOWN"), "word/media/f.png": scan("FILL")}
    return package(
        kinds,
        {"": links, "word/document.xml": own, **notes},
        {"word/document.xml": document, **parts, **media},
    )


def deck(slide="", background="", layout="", master="", show="", names=""):
    """A PPTX with one slide that has a picture of its own, `s`, and the given places for the picture `f`."""
    tree = "<p:nvGrpSpPr><p:cNvPr id='1' name=''/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"
    box = "<a:xfrm><a:off x='0' y='0'/><a:ext cx='4000000' cy='1500000'/></a:xfrm>"
    shape = (
        f"<p:sp><p:nvSpPr><p:cNvPr id='5' name='S'{names}/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{box}"
        f"<a:prstGeom prst='rect'/>{FILL.format('f')}</p:spPr></p:sp>"
    )
    cell = (
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id='6' name='T'/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"
        "<p:xfrm><a:off x='0' y='0'/><a:ext cx='4000000' cy='1500000'/></p:xfrm><a:graphic><a:graphicData "
        "uri='http://schemas.openxmlformats.org/drawingml/2006/table'><a:tbl><a:tblGrid><a:gridCol w='4000000'/></a:tblGrid>"
        "<a:tr h='1500000'><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Cell</a:t></a:r></a:p></a:txBody>"
        f"<a:tcPr>{FILL.format('f')}</a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    )
    places = {"": "", "shape": shape, "cell": cell, "picture": picture("f", "p")}
    ground = f"<p:bg><p:bgPr>{FILL.format('f')}<a:effectLst/></p:bgPr></p:bg>" if background else ""

    def part(kind, inner, more="", root=""):
        return (
            f"<p:{kind} {SPACES}{root}><p:cSld>{more}<p:spTree>{tree}{inner}</p:spTree></p:cSld></p:{kind}>"
        )

    title = "<p:sp><p:nvSpPr><p:cNvPr id='2' name='T'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>Words</a:t></a:r></a:p></p:txBody></p:sp>"
    pictures = {"s": ("image", "../media/s.png"), "f": ("image", "../media/f.png")}
    form = "presentationml.{}"
    return package(
        {
            "ppt/presentation.xml": form.format("presentation.main"),
            "ppt/slides/slide1.xml": form.format("slide"),
            "ppt/slideLayouts/slideLayout1.xml": form.format("slideLayout"),
            "ppt/slideMasters/slideMaster1.xml": form.format("slideMaster"),
        },
        {
            "": {"d": ("officeDocument", "ppt/presentation.xml")},
            "ppt/presentation.xml": {
                "m": ("slideMaster", "slideMasters/slideMaster1.xml"),
                "one": ("slide", "slides/slide1.xml"),
            },
            "ppt/slides/slide1.xml": {"l": ("slideLayout", "../slideLayouts/slideLayout1.xml"), **pictures},
            "ppt/slideLayouts/slideLayout1.xml": {
                "m": ("slideMaster", "../slideMasters/slideMaster1.xml"),
                **pictures,
            },
            "ppt/slideMasters/slideMaster1.xml": {
                "l": ("slideLayout", "../slideLayouts/slideLayout1.xml"),
                **pictures,
            },
        },
        {
            "ppt/presentation.xml": f"<p:presentation {SPACES}><p:sldMasterIdLst><p:sldMasterId id='2147483648' r:id='m'/>"
            "</p:sldMasterIdLst><p:sldIdLst><p:sldId id='256' r:id='one'/></p:sldIdLst><p:sldSz cx='9144000' cy='6858000'/>"
            "</p:presentation>",
            "ppt/slides/slide1.xml": part("sld", title + picture("s", "p") + places[slide], ground, show),
            "ppt/slideLayouts/slideLayout1.xml": part("sldLayout", places[layout]),
            "ppt/slideMasters/slideMaster1.xml": part("sldMaster", places[master]),
            "ppt/media/s.png": scan("SHOWN"),
            "ppt/media/f.png": scan("FILL"),
        },
    )


def read(name, data):
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader)
    skipped = [r for r in doc.to_dict()["readings"] if r["status"] == "skipped"]
    told = [w for w in doc.warnings if w.startswith("OCR did not read")]
    assert reader.calls == 1 and doc.content.count("PICTURE") == 1
    assert doc.metadata["ocr"]["skipped"] == len(skipped)
    return skipped, told


@pytest.mark.parametrize(
    ("places", "why"),
    [
        ({"body": "shape"}, "it fills a shape"),
        ({"body": "old"}, "it fills a shape"),
        ({"background": "yes"}, "it is the background"),
        ({"note": "yes"}, "it stands in a footnote"),
        ({"comment": "yes"}, "it stands in a comment"),
    ],
)
def test_a_letter_names_the_picture_that_nobody_read(places, why):
    data = letter(**places)
    skipped, told = read("letter.docx", data)
    assert [(r["reason"], r["source"]) for r in skipped] == [(why, {"type": "document"})]
    assert told == [f"OCR did not read a picture ({why})."]
    # Without OCR the file reads as it always did.
    assert not any("OCR did not read" in w for w in doctwill.load_bytes("letter.docx", data).warnings)


@pytest.mark.parametrize(
    ("places", "why"),
    [
        ({"slide": "shape"}, "it fills a shape"),
        ({"slide": "cell"}, "it fills a cell of a table"),
        ({"background": "yes"}, "it is the background"),
        ({"layout": "picture"}, "it stands on the layout of the slide"),
        ({"master": "picture"}, "it stands on the master of the slides"),
    ],
)
def test_a_deck_names_the_picture_that_nobody_read_and_its_slide(places, why):
    skipped, told = read("deck.pptx", deck(**places))
    assert [(r["reason"], r["source"]) for r in skipped] == [(why, {"type": "slide", "slide": 1})]
    assert told == [f"OCR did not read a picture on slide 1 ({why})."]


@pytest.mark.parametrize(
    ("name", "data"),
    [
        # Nobody sees it.
        ("letter.docx", lambda: letter(body="hidden")),
        ("letter.docx", lambda: letter(body="deleted")),
        ("deck.pptx", lambda: deck(slide="shape", names=" hidden='1'")),
        ("deck.pptx", lambda: deck(master="picture", layout="picture", show=" showMasterSp='0'")),
        # The same picture was read at another place.
        ("letter.docx", lambda: letter(body="same")),
        ("letter.docx", letter),
        ("deck.pptx", deck),
    ],
)
def test_nothing_is_said_of_a_picture_that_is_hidden_or_was_read(name, data):
    assert read(name, data()) == ([], [])
