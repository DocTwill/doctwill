"""Pictures inside documents are read where they stand when OCR is asked for, and only then.

Every file is built here. The recognizer is a stand-in that names each picture it gets, so the
tests see where the text of a picture lands and which pictures were never sent.
"""

import base64
import io
import struct
import zipfile
import zlib
from email.mime.application import MIMEApplication
from email.mime.image import MIMEImage
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText

import doctwill
import pytest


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
    """Answers with the number of the picture, in the order the pictures come."""

    provider = "stand-in"
    model = "numbers"
    markdown = False

    def __init__(self):
        self.seen = []

    def recognize(self, picture, neighbors):
        self.seen.append(picture)
        return {"text": f"PICTURE {len(self.seen)}", "confidence": 95.0}


def read(name, data, **options):
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader, **options)
    return doc, doc.to_dict(), reader


def texts(doc):
    return [doc.content[b["start"] : b["end"]] for b in doc.to_dict()["blocks"]]


# OpenDocument

SPACES = " ".join(
    f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"'
    for k, v in {
        "draw": "drawing",
        "svg": "svg-compatible",
        **{k: k for k in ("office", "presentation", "style", "table", "text")},
    }.items()
)
SPACES += ' xmlns:xlink="http://www.w3.org/1999/xlink"'
PARTS = {"ods": "spreadsheet", "odt": "text", "odp": "presentation"}


def opendocument(fmt, body, pictures=None):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "content.xml",
            f"<office:document-content {SPACES}><office:body><office:{PARTS[fmt]}>{body}"
            f"</office:{PARTS[fmt]}></office:body></office:document-content>",
        )
        for name, picture in (pictures or {}).items():
            archive.writestr(name, picture)
    return data.getvalue()


def frame(href):
    return f'<draw:frame><draw:image xlink:href="{href}"/></draw:frame>'


def test_a_text_reads_its_picture_after_the_paragraph_that_holds_it():
    body = f"<text:p>Before {frame('Pictures/a.png')}</text:p><text:p>After</text:p>"
    data = opendocument("odt", body, {"Pictures/a.png": scan("ODT PICTURE")})
    doc, d, _reader = read("file.odt", data)
    assert texts(doc) == ["Before", "PICTURE 1", "After"]
    (reading,) = d["readings"]
    assert reading["status"] == "read" and reading["model"] == "numbers"
    assert d["blocks"][1]["reading"] == 0 and "reading" not in d["blocks"][0]
    # Without OCR, the same file reads as it always did.
    plain = doctwill.load_bytes("file.odt", data)
    assert texts(plain) == ["Before", "After"] and not plain.to_dict().get("readings")


def test_a_slide_and_a_sheet_name_the_place_of_their_pictures():
    slides = (
        '<draw:page draw:name="One"><draw:frame><draw:text-box><text:p>Title</text:p></draw:text-box>'
        "</draw:frame></draw:page>"
        f'<draw:page draw:name="Two">{frame("Pictures/b.png")}</draw:page>'
    )
    doc, d, _ = read("file.odp", opendocument("odp", slides, {"Pictures/b.png": scan("SLIDE PICTURE")}))
    assert texts(doc) == ["Title", "PICTURE 1"]
    assert d["readings"][0]["source"] == {"type": "slide", "slide": 2}

    sheet = (
        '<table:table table:name="Costs">'
        "<table:table-row><table:table-cell><text:p>Item</text:p></table:table-cell></table:table-row>"
        "<table:table-row><table:table-cell><text:p>Rent</text:p></table:table-cell></table:table-row>"
        f"<table:table-row><table:table-cell>{frame('Pictures/c.png')}</table:table-cell></table:table-row>"
        "</table:table>"
    )
    doc, d, _ = read("file.ods", opendocument("ods", sheet, {"Pictures/c.png": scan("SHEET PICTURE")}))
    assert "PICTURE 1" in doc.content
    assert d["readings"][0]["source"] == {"type": "sheet", "sheet": "Costs", "row": 3}


def test_a_link_to_a_file_outside_of_the_package_is_named_and_never_opened():
    body = f"<text:p>Plan</text:p><text:p>{frame('http://127.0.0.1:9/plan.png')}</text:p>"
    data = opendocument("odt", body)
    doc, d, reader = read("file.odt", data)
    assert reader.seen == [] and texts(doc) == ["Plan"]
    (reading,) = d["readings"]
    assert reading["status"] == "skipped" and "http://127.0.0.1:9/plan.png" in reading["reason"]
    assert any(w.startswith("OCR did not read") for w in d["warnings"])


def test_a_picture_missing_from_the_package_is_named_by_place():
    body = f"<text:p>Text</text:p><text:p>{frame('Pictures/gone.png')}</text:p>"
    _doc, d, reader = read("file.odt", opendocument("odt", body))
    assert reader.seen == []
    assert d["readings"][0]["status"] == "failed"
    assert any("Pictures/gone.png" in w for w in d["warnings"])


# HTML and e-mail


def test_a_page_reads_its_written_pictures_and_never_downloads_one():
    picture = base64.b64encode(scan("PAGE PICTURE")).decode()
    page = (
        "<html><body><p>Intro</p>"
        f'<p><img src="data:image/png;base64,{picture}" alt="chart"></p>'
        '<p>Outro</p><p><img src="http://127.0.0.1:9/logo.png" alt="logo"></p></body></html>'
    )
    doc, d, reader = read("page.html", page.encode())
    assert len(reader.seen) == 1
    assert texts(doc)[:3] == ["Intro", "PICTURE 1", "Outro"]
    assert d["metadata"]["ocr"]["linked"] == 1
    assert any("never downloaded" in w for w in d["warnings"])
    plain = doctwill.load_bytes("page.html", page.encode())
    assert "PICTURE" not in plain.content and not plain.to_dict().get("readings")


def message():
    root = MIMEMultipart("mixed")
    root["Subject"] = "Scans"
    root["From"] = "a@example.com"
    root["To"] = "b@example.com"
    related = MIMEMultipart("related")
    related.attach(MIMEText('<p>See the scan</p><img src="cid:pic1">', "html"))
    inline = MIMEImage(scan("INLINE PICTURE"), "png")
    inline.add_header("Content-ID", "<pic1>")
    inline.add_header("Content-Disposition", "inline")
    related.attach(inline)
    root.attach(related)
    attached = MIMEImage(scan("ATTACHED PICTURE"), "png")
    attached.add_header("Content-Disposition", "attachment", filename="scan.png")
    root.attach(attached)
    # A picture sent as plain data is known by its first bytes.
    data = MIMEApplication(scan("DATA PICTURE"), "octet-stream")
    data.add_header("Content-Disposition", "attachment", filename="data.bin")
    root.attach(data)
    return root.as_bytes()


def test_pictures_in_and_attached_to_a_message_are_read_where_their_part_stands():
    doc, d, reader = read("mail.eml", message())
    assert len(reader.seen) == 3
    assert [r["status"] for r in d["readings"]] == ["read"] * 3
    assert "See the scan" in doc.content and "Attachments: scan.png, data.bin" in doc.content
    # A picture the page shows from its own message is no download.
    assert d["metadata"]["ocr"]["linked"] == 0
    plain = doctwill.load_bytes("mail.eml", message())
    assert "PICTURE" not in plain.content and not plain.to_dict().get("readings")


# RTF


def test_a_picture_in_rtf_is_read_once_and_its_copy_for_old_readers_is_left_out():
    first, second = scan("RTF PICTURE").hex(), scan("OLD COPY").hex()
    rtf = (
        r"{\rtf1\ansi Before\par {\*\shppict{\pict\pngblip " + first + r"}}"
        r"{\nonshppict{\pict\wmetafile8 " + second + r"}}\par After\par}"
    )
    doc, d, reader = read("file.rtf", rtf.encode())
    assert len(reader.seen) == 1 and d["readings"][0]["status"] == "read"
    assert texts(doc) == ["Before", "PICTURE 1", "After"]
    plain = doctwill.load_bytes("file.rtf", rtf.encode())
    assert texts(plain) == ["Before", "After"]


# Drawings


def drawing():
    groups = [
        (0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1015"), (0, "ENDSEC"),
        (0, "SECTION"), (2, "ENTITIES"),
        (0, "TEXT"), (5, "2E"), (8, "0"), (10, 0), (20, 0), (30, 0), (40, 2.5), (1, "PLAN NOTE"),
        (0, "IMAGE"), (5, "2F"), (8, "0"), (100, "AcDbEntity"), (100, "AcDbRasterImage"), (90, 0),
        (10, 0), (20, 0), (30, 0), (11, 1), (21, 0), (31, 0), (12, 0), (22, 1), (32, 0),
        (13, 640), (23, 480), (340, "30"), (70, 7), (280, 0),
        (0, "ENDSEC"), (0, "SECTION"), (2, "OBJECTS"), (0, "DICTIONARY"), (5, "C"),
        (0, "IMAGEDEF"), (5, "30"), (100, "AcDbRasterImageDef"), (90, 0), (1, "scans/plan.png"),
        (10, 640), (20, 480), (11, 1), (21, 1), (280, 1), (281, 0), (0, "ENDSEC"), (0, "EOF"),
    ]  # fmt: skip
    return "".join(f"{code}\n{value}\n" for code, value in groups).encode()


def test_a_raster_picture_of_a_drawing_is_named_by_layout_and_handle():
    doc, d, reader = read("plan.dxf", drawing())
    assert reader.seen == []
    (reading,) = d["readings"]
    assert reading["status"] == "skipped" and "scans/plan.png" in reading["reason"]
    assert reading["source"]["handle"] == "2F" and reading["source"]["layout"] == "Model"
    assert any("layout Model, handle 2F" in w for w in d["warnings"])
    assert doc.content == doctwill.load_bytes("plan.dxf", drawing()).content


# Hostile pictures


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def huge_png(side=60_000):
    header = struct.pack(">IIBBBBB", side, side, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(b"\0" * 64))
        + chunk(b"IEND", b"")
    )


def attached(picture, name, kind=("image", "png")):
    root = MIMEMultipart("mixed")
    root["Subject"] = "Hostile"
    root.attach(MIMEText("Body", "plain"))
    part = MIMEApplication(picture, kind[1]) if kind[0] == "application" else MIMEImage(picture, kind[1])
    part.add_header("Content-Disposition", "attachment", filename=name)
    root.attach(part)
    return root.as_bytes()


def test_a_picture_of_sixty_thousand_pixels_a_side_is_refused_before_it_is_decoded():
    with pytest.raises(doctwill.LimitError):
        doctwill.load_bytes("huge.png", huge_png(), ocr=Reader())
    _doc, d, reader = read("mail.eml", attached(huge_png(), "huge.png"))
    assert reader.seen == []
    (reading,) = d["readings"]
    assert reading["status"] == "failed" and "max_pixels" in reading["reason"]


def tiff(pages):
    """A TIFF whose `pages` directories all show the same 4 x 4 grey strip."""
    count = 8
    out = bytearray(b"II*\0" + struct.pack("<I", 8))
    strip = 8 + pages * (2 + count * 12 + 4)
    for page in range(pages):
        start = len(out)
        entries = [
            (256, 3, 4),
            (257, 3, 4),
            (258, 3, 8),
            (259, 3, 1),
            (262, 3, 1),
            (273, 4, strip),
            (278, 3, 4),
            (279, 4, 16),
        ]
        out += struct.pack("<H", count)
        for tag, kind, value in entries:
            out += struct.pack("<HHI", tag, kind, 1) + struct.pack("<I", value)
        out += struct.pack("<I", start + 2 + count * 12 + 4 if page + 1 < pages else 0)
    return bytes(out) + b"\x80" * 16


def test_a_tiff_of_ten_thousand_pages_is_read_up_to_the_entry_limit():
    _doc, d, reader = read("pages.tiff", tiff(10_000), max_entries=50)
    assert len(d["readings"]) == 50 and reader.seen == []
    # The pages are alike: the first is looked at, the others name it.
    first, *others = d["readings"]
    assert first["status"] == "no_text" and {r["status"] for r in others} == {"repeat"}
    assert {r["same_as"] for r in others} == {0} and [r["frame"] for r in d["readings"]] == list(range(1, 51))
    assert any(w.startswith("Pages after 50 were not read") for w in d["warnings"])


def gif(frames):
    """An animation of `frames` frames of one pixel each."""
    head = b"GIF89a" + struct.pack("<HHBBB", 1, 1, 0, 0, 0)
    one = b"\x2c" + struct.pack("<HHHHB", 0, 0, 1, 1, 0x80) + b"\0\0\0\xff\xff\xff" + b"\x02\x02\x44\x01\x00"
    return head + one * frames + b"\x3b"


def test_an_animation_of_a_million_frames_is_read_by_its_first_frame():
    _doc, d, reader = read("moving.gif", gif(1_000_000))
    (reading,) = d["readings"]
    assert reading["status"] == "no_text" and reader.seen == []


def emf(depth):
    """An EMF whose comment holds an EMF, `depth` times over: a drawing that nests itself."""
    inner = b""
    for _ in range(depth):
        comment = struct.pack("<II", 70, 12 + len(inner) + 4) + struct.pack("<I", len(inner)) + inner
        end = struct.pack("<II", 14, 20) + struct.pack("<III", 0, 16, 20)
        size = 108 + len(comment) + len(end)
        header = (
            struct.pack("<II", 1, 108) + b"\0" * 32 + b" EMF" + struct.pack("<IIIHH", 0x10000, size, 3, 0, 0)
        )
        header += b"\0" * (108 - len(header))
        inner = header + comment + end
    return inner


def test_a_drawing_that_nests_itself_is_named_without_being_followed():
    _doc, d, reader = read("mail.eml", attached(emf(400), "drawing.emf", ("image", "x-emf")))
    assert reader.seen == []
    (reading,) = d["readings"]
    assert (
        reading["status"] == "failed" and reading["reason"] == "it is an EMF drawing, which is not rendered"
    )
