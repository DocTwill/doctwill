"""What ingest() says about pictures: each passage names its reading, and the document holds that reading.

Every file is built here. The recognizer is a stand-in in this process: nothing leaves it.
"""

import io
import json
import struct
import zipfile

import doctwill
import pytest

FORMS = "application/vnd.openxmlformats-officedocument"
RELATIONS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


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
    """Gives its answers in turn and counts the tokens that a hosted model would report."""

    provider = "stand-in"
    model = "in-turn"

    def __init__(self, *answers):
        self.answers = list(answers)

    def recognize(self, picture, neighbors):
        return {"input_tokens": 824, "output_tokens": 91, **self.answers.pop(0)}


def package(parts):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        for name, part in parts.items():
            archive.writestr(name, part)
    return data.getvalue()


def types(**overrides):
    kinds = "".join(
        f'<Default Extension="{ending}" ContentType="{kind}"/>'
        for ending, kind in {
            "rels": "application/vnd.openxmlformats-package.relationships+xml",
            "xml": "application/xml",
            "png": "image/png",
        }.items()
    )
    kinds += "".join(
        f'<Override PartName="/{name.replace("__", "/")}.xml" ContentType="{FORMS}.{kind}+xml"/>'
        for name, kind in overrides.items()
    )
    return f'<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{kinds}</Types>'


def relations(**targets):
    items = "".join(
        f'<Relationship Id="{key}" Type="{RELATIONS}/{kind}" Target="{target}"/>'
        for key, (kind, target) in targets.items()
    )
    return (
        f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}'
        "</Relationships>"
    )


DRAWING = (
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    f'xmlns:r="{RELATIONS}"'
)


def letter(*pictures):
    """A DOCX with a paragraph before each picture and one behind the last."""
    word = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    body = ""
    for n in range(len(pictures)):
        body += f"<w:p><w:r><w:t>Text {n + 1}</w:t></w:r></w:p>"
        body += (
            "<w:p><w:r><w:drawing><wp:inline><wp:extent cx='4000000' cy='1500000'/><a:graphic><a:graphicData>"
            f'<pic:pic><pic:blipFill><a:blip r:embed="p{n}"/></pic:blipFill></pic:pic></a:graphicData>'
            "</a:graphic></wp:inline></w:drawing></w:r></w:p>"
        )
    body += "<w:p><w:r><w:t>The end</w:t></w:r></w:p>"
    links = {f"p{n}": ("image", f"media/{n}.png") for n in range(len(pictures))}
    return package(
        {
            "[Content_Types].xml": types(word__document="wordprocessingml.document.main"),
            "_rels/.rels": relations(d=("officeDocument", "word/document.xml")),
            "word/_rels/document.xml.rels": relations(**links),
            "word/document.xml": (
                f'<w:document xmlns:w="{word}" {DRAWING} xmlns:wp="http://schemas.openxmlformats.org/'
                f'drawingml/2006/wordprocessingDrawing"><w:body>{body}</w:body></w:document>'
            ),
            **{f"word/media/{n}.png": picture for n, picture in enumerate(pictures)},
        }
    )


def workbook(picture):
    """An XLSX with one row of values and a picture in cell B3."""
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    place = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
    edge = "<xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff>"
    return package(
        {
            "[Content_Types].xml": types(
                xl__workbook="spreadsheetml.sheet.main",
                xl__worksheets__sheet1="spreadsheetml.worksheet",
                xl__drawings__drawing1="drawing",
            ),
            "_rels/.rels": relations(d=("officeDocument", "xl/workbook.xml")),
            "xl/_rels/workbook.xml.rels": relations(s=("worksheet", "worksheets/sheet1.xml")),
            "xl/workbook.xml": (
                f'<workbook xmlns="{main}" xmlns:r="{RELATIONS}"><sheets>'
                '<sheet name="Costs" sheetId="1" r:id="s"/></sheets></workbook>'
            ),
            "xl/worksheets/_rels/sheet1.xml.rels": relations(w=("drawing", "../drawings/drawing1.xml")),
            "xl/worksheets/sheet1.xml": (
                f'<worksheet xmlns="{main}" xmlns:r="{RELATIONS}"><sheetData><row r="1">'
                '<c r="A1" t="inlineStr"><is><t>Rent</t></is></c><c r="B1"><v>1200</v></c></row></sheetData>'
                '<drawing r:id="w"/></worksheet>'
            ),
            "xl/drawings/_rels/drawing1.xml.rels": relations(p=("image", "../media/0.png")),
            "xl/drawings/drawing1.xml": (
                f'<xdr:wsDr xmlns:xdr="{place}" {DRAWING}><xdr:twoCellAnchor>'
                f"<xdr:from>{edge.format(1, 2)}</xdr:from><xdr:to>{edge.format(5, 9)}</xdr:to><xdr:pic>"
                '<xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1"/><xdr:cNvPicPr/></xdr:nvPicPr>'
                '<xdr:blipFill><a:blip r:embed="p"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/>'
                "</xdr:twoCellAnchor></xdr:wsDr>"
            ),
            "xl/media/0.png": picture,
        }
    )


def ingested(folder, name, data, **options):
    (folder / name).write_bytes(data)
    (document,) = doctwill.ingest(folder / name, **options)
    return document


def named(document):
    """The readings that the evidence of all passages names, as numbers."""
    evidence = [e for packet in document.chunks for e in packet["evidence"]]
    return {e["reading"] for e in evidence if "reading" in e}


def test_the_reading_that_a_passage_names_is_in_the_document(tmp_path):
    answers = (
        {"text": "Boats in the harbour", "confidence": 95.0},
        {"text": "", "refused": True},
        {"text": "Boats at", "cut": True},
    )
    data = letter(scan("BOATS"), scan("PERSON"), scan("LONG"))
    document = ingested(tmp_path, "letter.docx", data, ocr=Reader(*answers))
    # The passage of the first picture names reading 0, and the document says what that is.
    assert named(document) == {0}
    assert [r["status"] for r in document.readings] == ["read", "refused", "cut"]
    first = document.readings[0]
    assert (first["object"], first["provider"], first["model"]) == ("picture", "stand-in", "in-turn")
    # The list is the one of the loaded document, and the counts stand beside it.
    loaded = doctwill.load_bytes("letter.docx", data, ocr=Reader(*answers))
    assert document.readings == loaded.readings
    assert document.metadata == {
        "ocr": loaded.metadata["ocr"],
        "pictures": [{"name": f"{n}.png", "element": 3 * (n + 1)} for n in range(3)],
        "token_usage": {"input_tokens": 3 * 824, "output_tokens": 3 * 91, "total_tokens": 3 * 915},
    }
    assert json.loads(json.dumps(document.readings)) == document.readings


def test_a_workbook_and_a_picture_file_hold_their_readings_too(tmp_path):
    answer = {"text": "Boats in the harbour", "confidence": 95.0}
    book = ingested(tmp_path, "costs.xlsx", workbook(scan("BOATS")), ocr=Reader(answer))
    assert [(r["status"], r["source"]["sheet"]) for r in book.readings] == [("read", "Costs")]
    assert named(book) == {0} and book.metadata["ocr"]["calls"] == 1
    picture = ingested(tmp_path, "boats.png", scan("BOATS"), ocr=Reader(answer))
    assert [(r["status"], r["object"]) for r in picture.readings] == [("read", "file")]
    # A picture that gives no text has no passage, and its reading says why.
    refused = ingested(tmp_path, "boats.png", scan("BOATS"), ocr=Reader({"text": "", "refused": True}))
    assert refused.status == "needs_ocr" and not refused.chunks
    assert [r["status"] for r in refused.readings] == ["refused"] and refused.metadata["ocr"]["refused"] == 1


def test_without_ocr_the_picture_has_a_name_but_no_reading(tmp_path):
    for name, data, place in (
        ("letter.docx", letter(scan("BOATS")), {"element": 3}),
        ("costs.xlsx", workbook(scan("BOATS")), {"sheet": "Costs", "cell": "B3"}),
    ):
        document = ingested(tmp_path, name, data)
        assert document.chunks and document.readings == []
        assert document.metadata == {"pictures": [{"name": "0.png", **place}]}


def metafile(text):
    """A WMF that draws one line of text."""
    words = text.encode("latin-1")
    pad = words + b"\0" * (len(words) % 2)
    records = [
        struct.pack("<IHhh", 5, 0x020B, 0, 0),
        struct.pack("<IHhh", 5, 0x020C, 200, 600),
        struct.pack("<IHhhhh", 7, 0x0A32, 60, 20, len(words), 0) + pad,
        struct.pack("<IH", 3, 0),
    ]
    records[2] = struct.pack("<I", len(records[2]) // 2) + records[2][4:]
    size = 9 + sum(map(len, records)) // 2
    head = struct.pack("<HHHIHIH", 1, 9, 0x300, size, 0, max(map(len, records)) // 2, 0)
    place = struct.pack("<IHhhhhHI", 0x9AC6CDD7, 0, 0, 0, 600, 200, 96, 0)
    check = 0
    for (word,) in struct.iter_unpack("<H", place):
        check ^= word
    return place + struct.pack("<H", check) + head + b"".join(records)


def test_text_that_a_drawing_gives_itself_names_its_reading_without_ocr(tmp_path):
    data = letter(metafile("Boats in the harbour"))
    loaded = doctwill.load_bytes("letter.docx", data)
    document = ingested(tmp_path, "letter.docx", data)
    assert document.readings == loaded.readings
    assert document.metadata == {"pictures": [{"name": "0.png", "element": 3}]}
    assert named(document) == {0} and document.readings[0]["model"] == "WMF text records"
