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


def letter(body="", background="", note="", comment="", link=""):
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
        "link": drawing(picture("f").replace("r:embed", "r:link")),
        "copy": drawing(picture("s").replace('r:embed="s"', 'r:embed="s" r:link="f"')),
    }
    if background:
        background = '<w:background w:color="FFFFFF"><v:background><v:fill r:id="f" type="frame"/></v:background></w:background>'
    text = "<w:p><w:r><w:t>Before</w:t></w:r>{}</w:p>".format(
        '<w:r><w:footnoteReference w:id="2"/></w:r>' * bool(note)
        + '<w:r><w:commentReference w:id="3"/></w:r>' * bool(comment)
    )
    links = {"d": ("officeDocument", "word/document.xml")}
    own = {"s": ("image", "media/s.png"), "f": ("image", "media/f.png")}
    if link:
        own["f"] = ("image", 'file:///C:/plans/pump.png" TargetMode="External')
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


def deck(slide="", background="", layout="", master="", show="", names="", notes="", aside=False):
    """A PPTX with one slide that has a picture of its own, `s`, and the given places for the picture `f`."""
    tree = "<p:nvGrpSpPr><p:cNvPr id='1' name=''/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"
    # Place the shape beside the picture when both need to be visible.
    x = 4200000 if aside else 0
    box = f"<a:xfrm><a:off x='{x}' y='0'/><a:ext cx='4000000' cy='1500000'/></a:xfrm>"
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
            **({"ppt/notesSlides/notesSlide1.xml": form.format("notesSlide")} if notes else {}),
        },
        {
            "": {"d": ("officeDocument", "ppt/presentation.xml")},
            "ppt/presentation.xml": {
                "m": ("slideMaster", "slideMasters/slideMaster1.xml"),
                "one": ("slide", "slides/slide1.xml"),
            },
            "ppt/slides/slide1.xml": {
                "l": ("slideLayout", "../slideLayouts/slideLayout1.xml"),
                **({"n": ("notesSlide", "../notesSlides/notesSlide1.xml")} if notes else {}),
                **pictures,
            },
            **({"ppt/notesSlides/notesSlide1.xml": pictures} if notes else {}),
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
            **({"ppt/notesSlides/notesSlide1.xml": part("notes", places[notes])} if notes else {}),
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
        ({"slide": "shape", "aside": True}, "it fills a shape"),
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


def test_a_picture_fill_prevents_reading_the_picture_it_completely_covers():
    reader = Reader()
    doc = doctwill.load_bytes("deck.pptx", deck(slide="shape"), ocr=reader)
    assert reader.calls == 0 and "PICTURE" not in doc.content
    assert doc.metadata["hidden_content"] == {"pictures": 1}
    assert doc.metadata["ocr"]["skipped"] == 1
    assert [(r["status"], r["reason"]) for r in doc.readings] == [("skipped", "it fills a shape")]
    assert doc.warnings == ["OCR did not read a picture on slide 1 (it fills a shape)."]


def test_a_link_to_a_picture_outside_is_named_and_never_opened():
    skipped, told = read("letter.docx", letter(body="link", link="yes"))
    why = "it is the separate file file:///C:/plans/pump.png, which is not opened"
    assert [r["reason"] for r in skipped] == [why] and told == [f"OCR did not read a picture ({why})."]
    # Word can keep the address beside the picture itself.
    assert read("letter.docx", letter(body="copy", link="yes")) == ([], [])


def test_the_page_of_the_notes_is_named():
    data = deck(notes="picture")
    skipped, told = read("deck.pptx", data)
    assert [(r["reason"], r["source"]["slide"]) for r in skipped] == [
        ("it stands on the page of the notes", 1)
    ]
    assert told == ["OCR did not read a picture on slide 1 (it stands on the page of the notes)."]


OFFICE = "urn:schemas-microsoft-com:office"


def book(backdrop="", header="", note="", state=""):
    """An XLSX whose second sheet has a picture of its own, `s`, and the given places for the picture `f`."""
    sheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    place = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    edge = "<x:{0}><x:col>{1}</x:col><x:colOff>0</x:colOff><x:row>{1}</x:row><x:rowOff>0</x:rowOff></x:{0}>"
    anchor = (
        f'<x:wsDr xmlns:x="{place}" {SPACES}><x:twoCellAnchor>{edge.format("from", 1)}{edge.format("to", 9)}'
        f"{picture('s', 'x')}<x:clientData/></x:twoCellAnchor></x:wsDr>"
    )

    def old(inner):
        return (
            f'<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="{OFFICE}:office"><v:shape id="LH" '
            f'style="width:300pt;height:90pt">{inner}</v:shape></xml>'
        )

    links = {"w": ("drawing", "../drawings/drawing1.xml")}
    tail, parts, near = '<drawing r:id="w"/>', {}, {}
    if header:
        links["h"] = ("vmlDrawing", "../drawings/head.vml")
        tail += '<legacyDrawingHF r:id="h"/>'
        parts["xl/drawings/head.vml"] = old('<v:imagedata o:relid="f" o:title="plan"/>')
        near["xl/drawings/head.vml"] = {"f": ("image", "../media/f.png")}
    if note:
        links["n"] = ("vmlDrawing", "../drawings/notes.vml")
        tail = tail.replace('"w"/>', '"w"/><legacyDrawing r:id="n"/>')
        parts["xl/drawings/notes.vml"] = old('<v:fill o:relid="f" type="frame"/>')
        near["xl/drawings/notes.vml"] = {"f": ("image", "../media/f.png")}
    if backdrop:
        links["b"] = ("image", "../media/f.png")
        tail += '<picture r:id="b"/>'
    text = '<row r="1"><c r="A1" t="inlineStr"><is><t>Rent</t></is></c></row>'
    form = "spreadsheetml.{}"
    return package(
        {
            "xl/workbook.xml": form.format("sheet.main"),
            "xl/worksheets/sheet1.xml": form.format("worksheet"),
            "xl/worksheets/sheet2.xml": form.format("worksheet"),
            "xl/worksheets/sheet3.xml": form.format("worksheet"),
            "xl/drawings/drawing1.xml": "drawing",
        },
        {
            "": {"d": ("officeDocument", "xl/workbook.xml")},
            "xl/workbook.xml": {n: ("worksheet", f"worksheets/sheet{i}.xml") for i, n in enumerate("abc", 1)},
            "xl/worksheets/sheet2.xml": links,
            "xl/worksheets/sheet3.xml": {"b": ("image", "../media/f.png")} if state else {},
            "xl/drawings/drawing1.xml": {"s": ("image", "../media/s.png")},
            **near,
        },
        {
            "xl/workbook.xml": f'<workbook xmlns="{sheet}" {SPACES}><sheets><sheet name="One" sheetId="1" r:id="a"/>'
            f'<sheet name="Plans" sheetId="2" r:id="b"/><sheet name="Old" sheetId="3" state="hidden" r:id="c"/>'
            "</sheets></workbook>",
            "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{sheet}"><sheetData>{text}</sheetData></worksheet>',
            "xl/worksheets/sheet2.xml": f'<worksheet xmlns="{sheet}" {SPACES}><sheetData>{text}</sheetData>{tail}</worksheet>',
            "xl/worksheets/sheet3.xml": f'<worksheet xmlns="{sheet}" {SPACES}><sheetData>{text}</sheetData>'
            f"{'<picture r:id=chr/>'.replace('chr', chr(34) + 'b' + chr(34)) if state else ''}</worksheet>",
            "xl/drawings/drawing1.xml": anchor,
            "xl/media/s.png": scan("SHOWN"),
            "xl/media/f.png": scan("FILL"),
            **parts,
        },
    )


@pytest.mark.parametrize(
    ("places", "why"),
    [
        ({"backdrop": "yes"}, "it is the backdrop of the sheet"),
        ({"header": "yes"}, "it stands in the header or footer of the printed page"),
        ({"note": "yes"}, "it fills the box of a comment"),
    ],
)
def test_a_workbook_names_the_picture_that_nobody_read_and_its_sheet(places, why):
    skipped, told = read("book.xlsx", book(**places))
    assert [(r["reason"], r["source"]) for r in skipped] == [
        (why, {"type": "sheet", "sheet": "Plans", "row": None})
    ]
    assert told == [f"OCR did not read a picture on sheet Plans ({why})."]


def test_nothing_is_said_of_a_hidden_sheet():
    assert read("book.xlsx", book()) == ([], []) and read("book.xlsx", book(state="hidden")) == ([], [])


NAMES = " ".join(
    f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"'
    for k, v in {
        "draw": "drawing",
        "fo": "xsl-fo-compatible",
        **{k: k for k in ("office", "presentation", "style", "table", "text")},
    }.items()
)
FRAME = '<draw:frame><draw:image xlink:href="Pictures/{}.png"/></draw:frame>'


def opendocument(kind, body, automatic="", styles="", masters="", named=""):
    def part(name, inner):
        return f'<office:document-{name} {NAMES} xmlns:xlink="http://www.w3.org/1999/xlink">{inner}</office:document-{name}>'

    fill = '<draw:fill-image draw:name="Plan" xlink:href="Pictures/f.png"/>'
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        text = f"<office:automatic-styles>{automatic}</office:automatic-styles>"
        archive.writestr(
            "content.xml",
            part("content", f"{text}<office:body><office:{kind}>{body}</office:{kind}></office:body>"),
        )
        archive.writestr(
            "styles.xml",
            part(
                "styles",
                f"<office:styles>{fill}{named}</office:styles><office:automatic-styles>{styles}</office:automatic-styles>"
                f"<office:master-styles>{masters}</office:master-styles>",
            ),
        )
        archive.writestr("Pictures/s.png", scan("SHOWN"))
        archive.writestr("Pictures/f.png", scan("FILL"))
    return data.getvalue()


def style(family, properties):
    return f'<style:style style:name="a" style:family="{family}"><style:{properties} /></style:style>'


BITMAP = 'draw:fill="bitmap" draw:fill-image-name="Plan"'
SLIDE = f'<draw:page draw:master-page-name="M"><draw:frame><draw:text-box><text:p>Words</text:p></draw:text-box></draw:frame>{FRAME.format("s")}{{}}</draw:page>'
MASTER = '<style:master-page style:name="{}">' + FRAME.format("f") + "</style:master-page>"
COPY = (
    "<draw:frame><table:table><table:table-row><table:table-cell><text:p>Cell</text:p></table:table-cell></table:table-row>"
    '</table:table><draw:image xlink:href="Pictures/f.png"/></draw:frame>'
)


@pytest.mark.parametrize(
    ("name", "data", "why"),
    [
        (
            "letter.odt",
            lambda: opendocument(
                "text",
                f"<text:p>A {FRAME.format('s')}</text:p>",
                style("graphic", f"graphic-properties {BITMAP}"),
            ),
            "it fills a shape",
        ),
        (
            "letter.odt",
            lambda: opendocument(
                "text",
                f"<text:p>A {FRAME.format('s')}</text:p>",
                styles='<style:page-layout><style:page-layout-properties><style:background-image xlink:href="Pictures/f.png"/>'
                "</style:page-layout-properties></style:page-layout>",
            ),
            "it is the background",
        ),
        (
            "deck.odp",
            lambda: opendocument(
                "presentation", SLIDE.format(""), style("drawing-page", f"drawing-page-properties {BITMAP}")
            ),
            "it is the background",
        ),
        (
            "deck.odp",
            lambda: opendocument("presentation", SLIDE.format(""), masters=MASTER.format("M")),
            "it stands on the master of the slides",
        ),
        (
            "deck.odp",
            lambda: opendocument(
                "presentation", SLIDE.format(f"<presentation:notes>{FRAME.format('f')}</presentation:notes>")
            ),
            "it stands on the page of the notes",
        ),
    ],
)
def test_an_opendocument_file_names_the_picture_that_nobody_read(name, data, why):
    skipped, told = read(name, data())
    assert [(r["reason"], r["source"]) for r in skipped] == [(why, {"type": "document"})]
    assert told == [f"OCR did not read a picture ({why})."]


@pytest.mark.parametrize(
    "data",
    [
        # A fill that no style uses, one of a named style, a master of no slide, and the copy of a table.
        lambda: opendocument("presentation", SLIDE.format("")),
        lambda: opendocument(
            "presentation", SLIDE.format(""), named=style("graphic", f"graphic-properties {BITMAP}")
        ),
        lambda: opendocument("presentation", SLIDE.format(""), masters=MASTER.format("Other")),
        lambda: opendocument("presentation", SLIDE.format(COPY)),
    ],
)
def test_an_opendocument_file_says_nothing_of_what_does_not_show(data):
    assert read("deck.odp", data()) == ([], [])
