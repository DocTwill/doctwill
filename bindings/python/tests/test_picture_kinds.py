"""Pictures of every kind that ffmpeg reads, and of some that it does not, alone and inside of documents."""

import base64
import io
import struct
import zipfile
from email.message import EmailMessage

import doctwill
import pytest
from picture_kinds import files
from PIL import Image

FILES = files()
KINDS = [name for name in FILES if not name.endswith(".png") and not name.startswith("not-")]
#: How far a color may be from the drawing, on average, where the format itself changes it
FAR = {"half.phm": 1, "hold": 3, "lab": 1, "plain.pfm": 1, "steps": 2, "ten-bits": 1, "webp": 6, "whole": 6}


class Reader:
    def __init__(self):
        self.pages = []

    def recognize(self, picture, neighbors):
        self.pages.append(picture)
        return "Read the label"


def pixels(data):
    image = Image.open(io.BytesIO(data))
    if image.mode == "RGBA":
        ground = Image.new("RGBA", image.size, "white")
        image = Image.alpha_composite(ground, image)
    return image.size, image.convert("RGB").tobytes()


def drawing(name):
    """What the picture of this name has to show."""
    if name.startswith(("dots", "strip", "fax")):
        return pixels(FILES["dots.png"])
    if name.startswith("cover"):
        return pixels(FILES["cover.png"])
    if name.startswith("grey"):
        return pixels(FILES["grey.png"])
    return pixels(FILES["drawing.png"])


def distance(one, other):
    assert one[0] == other[0]
    return sum(abs(a - b) for a, b in zip(one[1], other[1], strict=True)) / len(one[1])


@pytest.mark.parametrize("name", KINDS)
def test_a_picture_of_every_kind_shows_the_drawing(name):
    (png,) = doctwill.to_png(FILES[name])
    allowed = next((far for start, far in FAR.items() if name.startswith(start)), 0.6)
    assert distance(pixels(png), drawing(name)) <= allowed


@pytest.mark.parametrize("name", KINDS)
def test_its_name_leads_to_the_same_reader(name):
    reader = Reader()
    doc = doctwill.load_bytes(name, FILES[name], ocr=reader)
    assert "Read the label" in doc.content and doc.warnings == []
    assert reader.pages == doctwill.to_png(FILES[name])
    # Every format has a name that a program can ask for.
    assert doctwill.DocumentFormat(doc.metadata["format"]).value == doc.metadata["format"]


def placed(name, data):
    """The picture in a Word file, on a web page and in a mail."""
    kind = "x-" + name.rsplit(".", 1)[-1]
    word = io.BytesIO()
    with zipfile.ZipFile(word, "w") as package:
        package.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/vnd.openxmlformats-officedocument'
            '.wordprocessingml.document.main+xml"/></Types>',
        )
        rels = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        link = '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        link += f'<Relationship Id="r1" Type="{rels}/%s" Target="%s"/></Relationships>'
        package.writestr("_rels/.rels", link % ("officeDocument", "word/document.xml"))
        package.writestr("word/_rels/document.xml.rels", link % ("image", f"media/{name}"))
        package.writestr(f"word/media/{name}", data)
        package.writestr(
            "word/document.xml",
            '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
            f'xmlns:r="{rels}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
            'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">'
            "<w:body><w:p><w:r><w:t>Before</w:t></w:r></w:p><w:p><w:r><w:drawing><wp:inline>"
            '<wp:extent cx="2000000" cy="1000000"/><a:graphic><a:graphicData><pic:pic '
            'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill>'
            '<a:blip r:embed="r1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline>'
            "</w:drawing></w:r></w:p></w:body></w:document>",
        )
    yield "a.docx", word.getvalue()
    address = base64.b64encode(data).decode()
    yield "a.html", f'<p>Before</p><img src="data:image/{kind};base64,{address}">'.encode()
    mail = EmailMessage()
    mail["Subject"] = "Harbour"
    mail.set_content("Before")
    mail.add_attachment(data, maintype="image", subtype=kind, filename=name)
    yield "a.eml", mail.as_bytes()


@pytest.mark.parametrize("name", KINDS)
def test_documents_hold_pictures_of_every_kind(name):
    alone = doctwill.to_png(FILES[name])
    for place, data in placed(name, FILES[name]):
        reader = Reader()
        doc = doctwill.load_bytes(place, data, ocr=reader, force_ocr=True)
        assert reader.pages == alone, place
        assert "Before" in doc.content and "Read the label" in doc.content


def test_the_pages_of_a_fax_program_and_of_a_jbig2_file_are_all_read():
    def fax(planes, shade):
        head = b"\x0a\x05\x01\x08" + struct.pack("<6H", 0, 0, 7, 3, 72, 72) + bytes(49)
        head += bytes([planes]) + struct.pack("<H", 8) + bytes(60)
        return head + bytes([192 + 8, shade]) * planes * 4

    page = [fax(1, 10), fax(3, 200)]
    # The first page has colors of its own at its end, where the second one begins.
    page[0] += b"\x0c" + bytes(range(100, 133)) + bytes(735)
    head = b"\xb1\x68\xde\x3a" + struct.pack("<3I", 16, 16 + len(page[0]), 0)
    found = [pixels(png) for png in doctwill.to_png(head + b"".join(page))]
    assert found == [((8, 4), bytes([130, 131, 132]) * 32), ((8, 4), bytes([200]) * 96)]
    doc = doctwill.load_bytes("fax.dcx", head + b"".join(page), ocr=Reader())
    assert doc.metadata["page_count"] == 2


def test_a_small_file_cannot_ask_for_the_same_pixels_again_and_again():
    """Pages that share a strip have a small budget together. A fax page that is named twice comes once."""
    strip = bytes(100 * 150)
    file = b"II*\0" + struct.pack("<I", 8 + len(strip)) + strip
    for number in range(50):
        fields = [(256, 100), (257, 100), (258, 12), (259, 1), (262, 1), (273, 8), (277, 1), (278, 100)]
        fields.append((279, len(strip)))
        after = len(file) + 6 + 12 * len(fields)
        file += struct.pack("<H", len(fields))
        file += b"".join(struct.pack("<HHII", tag, 4, 1, value) for tag, value in fields)
        file += struct.pack("<I", 0 if number == 49 else after)
    with pytest.raises(doctwill.DocumentError, match="repeated strip"):
        doctwill.Loader(max_pixels=10_000).to_png(file)
    assert len(doctwill.to_png(file)) == 50
    page = (
        b"\x0a\x05\x01\x08" + struct.pack("<6H", 0, 0, 7, 3, 72, 72) + bytes(49) + b"\x01\x08\0" + bytes(60)
    )
    assert (
        len(doctwill.to_png(b"\xb1\x68\xde\x3a" + struct.pack("<4I", 20, 20, 20, 0) + page + bytes(32))) == 1
    )


def test_a_picture_brighter_than_white_keeps_its_steps():
    """Light from 0.05 to 500 is brought together. Up to white nothing changes."""
    bright = b"".join(struct.pack("<3f", *[0.05 * 10**x] * 3) for x in range(5) for _ in range(20))
    size, steps = pixels(doctwill.to_png(b"PF\n100 1\n-1.0\n" + bright)[0])
    steps = [steps[60 * i] for i in range(5)]
    assert size == (100, 1) and steps == sorted(set(steps)) and steps[-1] == 255
    # One lamp does not darken the rest: only it is cut.
    light = [0.2, 0.5, 1.0] * 66 + [0.2, 90.0]
    rows = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 200\n"
    for v in light:
        exponent = 0
        while v >= 1:
            v, exponent = v / 2, exponent + 1
        while v < 0.5:
            v, exponent = v * 2, exponent - 1
        rows += bytes([int(v * 256)] * 3 + [exponent + 128])
    shown = pixels(doctwill.to_png(rows)[0])[1][::3]
    assert [shown[0], shown[1], shown[2], shown[-1]] == [123, 188, 255, 255]


def test_what_is_not_read_is_named_with_its_place():
    for data, name in [
        (b"AT&TFORM\0\0\0\x20DJVUINFO" + bytes(40), "a DjVu document"),
        (b"gimp xcf file\0" + bytes(60), "an XCF picture of GIMP"),
        (FILES["not-dwa.exr"], "an OpenEXR picture with dwaa compression"),
        (b"\xff\xd8\xff\xe8\0\x07mrfx\x01" + FILES["near.jls"][2:], "JPEG-LS with mixed colours"),
        (b"II\x1a\0\0\0HEAPCCDR" + bytes(60), "the raw data of a camera"),
        (
            FILES["zstd.tif"].replace(
                struct.pack("<HHIH", 259, 3, 1, 50000), struct.pack("<HHIH", 259, 3, 1, 34887)
            ),
            "a TIFF picture with LERC compression",
        ),
        (
            b"\xff\xd8\xff\xc5\0\x0b\x08\0\x08\0\x08\x01\x01\x11\0" + bytes(40),
            "a JPEG picture of the hierarchical kind",
        ),
    ]:
        with pytest.raises(doctwill.UnsupportedFormatError, match=name):
            doctwill.to_png(data)
        for place, document in placed("x.bin", data):
            doc = doctwill.load_bytes(place, document, ocr=Reader(), force_ocr=True)
            assert any(name in warning for warning in doc.warnings), (place, doc.warnings)


def test_a_program_that_holds_an_icon_stays_a_text():
    source = FILES["dots.xbm"]
    assert "static" in doctwill.load_bytes("icon.c", source).content
    assert "static" in doctwill.load_bytes("icon.txt", source).content
    assert doctwill.load_bytes("icon.xbm", source).metadata["format"] == "xbm"
    # Words that only begin like a picture are words.
    for text in [
        b"PF 3 open faults\n",
        b"SIMPLE  =  yes\n",
        b"#?RADIANCE of the lamps\n\nNorth: 12\n",
        b"PG MLK 1968\n",
        b"qoif 12\n",
        b"FORM 7 ILBM\n",
    ]:
        assert text.decode().strip() in doctwill.load_bytes("note.txt", text).content


def test_a_medical_picture_tells_nothing_about_the_patient():
    data = FILES["plain.dcm"]
    named = data[:132] + data[132:].replace(b"PN\0\0", b"PN\x0c\0Muster^Maria", 1)
    assert b"Muster" in named
    doc = doctwill.load_bytes("scan.dcm", named, ocr=Reader())
    assert (
        "Muster" not in str(doc.to_dict()) and distance(pixels(doctwill.to_png(named)[0]), drawing("")) < 0.6
    )


def test_a_picture_without_any_cover_is_no_empty_page():
    """Some programs leave zeros in the fourth part of each pixel."""
    color = pixels(FILES["drawing.png"])[1]
    codes = b"".join(b"\xff" + color[i : i + 3] + b"\0" for i in range(0, len(color), 3))
    empty = b"qoif" + struct.pack(">IIBB", 32, 20, 4, 0) + codes + bytes(7) + b"\x01"
    assert pixels(doctwill.to_png(empty)[0]) == drawing("")
    # One white pixel with a cover says that the others mean theirs.
    (png,) = doctwill.to_png(empty[:18] + b"\xff" + empty[19:])
    assert set(pixels(png)[1]) == {255}


def test_a_medical_picture_that_ends_early_says_so():
    data = FILES["lossless.dcm"]
    # The packed frame is cut in its middle. The size of its item still says how long it was.
    start = data.index(b"\xff\xd8\xff")
    cut = data[: start + (len(data) - start) * 2 // 3]
    with pytest.raises(doctwill.DocumentError, match="ends early"):
        doctwill.to_png(cut)
    doc = doctwill.load_bytes("scan.dcm", cut, ocr=Reader())
    assert any("ends early" in warning for warning in doc.warnings)


@pytest.mark.parametrize("signed", [False, True])
def test_the_window_of_a_medical_picture_counts_all_its_bits(signed):
    """A JPEG 2000 frame of 12 bits, shown from the first to the last value and through a narrow window."""

    def value(group, element, kind, data):
        data += b"\0" * (len(data) & 1)
        return struct.pack("<HH2sH", group, element, kind, len(data)) + data

    def scan(middle, width):
        frame = FILES["grey-twelve-bits.j2k"]
        if signed:
            # The same codes stand for values that begin at -2048.
            frame, middle = frame[:42] + bytes([frame[42] | 128]) + frame[43:], middle - 2048
        frame += b"\0" * (len(frame) & 1)
        sizes = [(2, 1), (0x10, 20), (0x11, 32), (0x100, 16), (0x101, 12), (0x102, 11), (0x103, int(signed))]
        head = value(2, 0x10, b"UI", b"1.2.840.10008.1.2.4.91")
        head += b"".join(value(0x28, element, b"US", struct.pack("<H", v)) for element, v in sizes)
        head += value(0x28, 0x1050, b"DS", b"%d" % middle) + value(0x28, 0x1051, b"DS", b"%d" % width)
        head += struct.pack("<HH2sHI", 0x7FE0, 0x10, b"OB", 0, 0xFFFFFFFF)
        items = struct.pack("<HHIHHI", 0xFFFE, 0xE000, 0, 0xFFFE, 0xE000, len(frame)) + frame
        (png,) = doctwill.to_png(bytes(128) + b"DICM" + head + items + struct.pack("<HHI", 0xFFFE, 0xE0DD, 0))
        return pixels(png)

    assert distance(scan(2048, 4096), drawing("grey")) < 0.6
    # Half of the values: the darker steps are twice as far apart, and all above are white.
    steps = [min(255, 2 * v) for v in drawing("grey")[1]]
    assert distance(scan(1024, 2048), ((32, 20), steps)) < 1.5


@pytest.mark.parametrize("name", KINDS)
def test_a_damaged_picture_is_refused_or_shown_and_nothing_else(name):
    data = FILES[name]
    broken = [data[: len(data) * i // 16] for i in range(1, 16)]
    broken += [data[:i] + b"\xff\xff\xff\xff" + data[i + 4 :] for i in range(0, min(len(data) - 4, 160), 3)]
    for copy in broken:
        try:
            pages = doctwill.to_png(copy, dpi=None)
        except (doctwill.DocumentError, doctwill.UnsupportedFormatError, doctwill.LimitError) as error:
            assert "internal" not in str(error)
        else:
            assert all(page.startswith(b"\x89PNG") for page in pages)


def test_a_size_beyond_the_limit_is_refused_before_memory_is_taken():
    for name in KINDS:
        with pytest.raises(doctwill.DocumentError):
            doctwill.Loader(max_pixels=600).to_png(FILES[name])
