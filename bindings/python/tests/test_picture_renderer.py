"""Paint damaged and compressed PDF stencils on a real page."""

import io
import zlib

import doctwill
import pytest
from PIL import Image, ImageDraw


def stream(header, data):
    return b"<<" + header + b"/Length %d>>stream\n" % len(data) + data + b"\nendstream"


def document(image, mask):
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 320 160]/Resources<</XObject<</I 5 0 R>>>>/Contents 4 0 R>>",
        stream(b"", b"q 320 0 0 160 0 0 cm /I Do Q"),
        image,
        mask,
    ]
    data = b"%PDF-1.7\n"
    offsets = []
    for i, obj in enumerate(objects):
        offsets.append(len(data))
        data += b"%d 0 obj\n" % (i + 1) + obj + b"\nendobj\n"
    xref = len(data)
    data += b"xref\n0 7\n0000000000 65535 f \n"
    data += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    return data + b"trailer\n<</Size 7/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % xref


def masked(filt, data, flags=b""):
    common = b"/Type/XObject/Subtype/Image/Width 320/Height 160"
    base = Image.new("RGB", (320, 160), "white")
    draw = ImageDraw.Draw(base)
    for x in range(10, 320, 25):
        draw.ellipse((x, 20 + x % 17, x + 12, 130), fill="red")
    return document(
        stream(
            common + b"/ColorSpace/DeviceRGB/BitsPerComponent 8/Mask 6 0 R/Filter/FlateDecode",
            zlib.compress(base.tobytes()),
        ),
        stream(common + b"/BitsPerComponent 1/ImageMask true" + filt + flags, data),
    )


class Reader:
    def __init__(self):
        self.pages = []

    def recognize(self, picture, neighbors):
        self.pages.append(Image.open(io.BytesIO(picture)).convert("RGB"))
        return "visible"


@pytest.mark.parametrize("compression,k", [("group4", -1), ("group3", 0)])
@pytest.mark.parametrize("flip", [False, True])
@pytest.mark.parametrize("rows,columns,depth", [(160, 320, 1), (0, 0, 8), (140, 320, 1), (180, 320, 1)])
def test_fax_mask_with_filter_and_decodeparms_arrays(compression, k, flip, rows, columns, depth):
    im = Image.new("1", (320, 160), int(flip))
    im.paste(int(not flip), (0, 0, 160, 160))
    buf = io.BytesIO()
    im.save(buf, "TIFF", compression=compression, tiffinfo={278: 160})
    tiff = Image.open(buf)
    (offset,) = tiff.tag_v2[273]
    (count,) = tiff.tag_v2[279]
    coded = buf.getvalue()[offset : offset + count]
    filters = (
        b"/Filter[/FlateDecode/CCITTFaxDecode]/DecodeParms[null<</K %d/Rows %d/Columns %d/BlackIs1 %s>>]"
        % (
            k,
            rows,
            columns,
            b"true" if flip else b"false",
        )
    )
    reader = Reader()
    pdf = masked(filters, zlib.compress(coded)).replace(
        b"/BitsPerComponent 1/ImageMask", f"/BitsPerComponent {depth}/ImageMask".encode()
    )
    doctwill.load_bytes("x.pdf", pdf, ocr=reader, force_ocr=True)
    (page,) = reader.pages
    mid = page.width // 2
    assert page.crop((0, 0, mid - 4, page.height)).getextrema()[1][0] < 40
    assert page.crop((mid + 4, 0, page.width, page.height)).getextrema()[1][0] > 240


def test_empty_fax_mask_fails_without_exposing_the_base():
    reader = Reader()
    doc = doctwill.load_bytes(
        "x.pdf", masked(b"/Filter/CCITTFaxDecode/DecodeParms<</K -1/Columns 320>>", b""), ocr=reader
    )
    assert doc.metadata["incomplete"]
    assert reader.pages == []


@pytest.mark.parametrize("invert", [False, True])
def test_incomplete_soft_mask_never_reveals_the_missing_rows(invert):
    common = b"/Type/XObject/Subtype/Image/Width 320/Height 160/BitsPerComponent 8"
    base = Image.new("RGB", (320, 160), "white")
    draw = ImageDraw.Draw(base)
    for x in range(10, 320, 25):
        draw.ellipse((x, 10, x + 16, 150), fill="black")
    image = stream(
        common + b"/ColorSpace/DeviceRGB/SMask 6 0 R/Filter/FlateDecode", zlib.compress(base.tobytes())
    )
    flags = b"/Decode[1 0]" if invert else b""
    header = common + b"/ColorSpace/DeviceGray/Filter/FlateDecode" + flags
    half = zlib.compress(bytes([0 if invert else 255]) * 320 * 80)
    reader = Reader()
    doctwill.load_bytes("x.pdf", document(image, stream(header, half)), ocr=reader, force_ocr=True)
    (page,) = reader.pages
    mid = page.height // 2
    assert page.crop((0, 0, page.width, mid - 5)).getextrema()[0][0] < 40
    assert page.crop((0, mid + 5, page.width, page.height)).getextrema()[0][0] > 240
    broken = Reader()
    doc = doctwill.load_bytes("x.pdf", document(image, stream(header, b"broken")), ocr=broken)
    assert doc.metadata["incomplete"] and not broken.pages
