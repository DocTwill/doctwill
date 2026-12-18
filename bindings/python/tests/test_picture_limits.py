"""Small synthetic headers that must fail before any large allocation."""

import base64
import io
import struct

import doctwill
import pytest
from PIL import Image


class Reader:
    def recognize(self, picture, neighbors):
        raise AssertionError("Unexpected OCR request")


def box(kind, data):
    return struct.pack(">I4s", len(data) + 8, kind) + data


def codestream(*, channels=1, layers=1, tile=256, precinct=0xFF, width=256):
    # T.800 A.5 / A.6, one resolution, a single tile part and empty packet.
    size = struct.pack(">H8IH", 0, width, 256, 0, 0, tile, tile, 0, 0, channels) + bytes([7, 1, 1]) * channels
    style = struct.pack(">BBH7B", 1, 0, layers, 0, 0, 4, 4, 0, 1, precinct)

    def segment(n, body):
        return bytes([255, n]) + struct.pack(">H", len(body) + 2) + body

    header = segment(81, size) + segment(82, style) + segment(92, b"\x40\x40")
    return b"\xff\x4f" + header + segment(144, struct.pack(">HIBB", 0, 15, 0, 1)) + b"\xff\x93\0\xff\xd9"


def test_jpeg2000_bound_packets_planes_and_tiles_before_decode():
    for data in (codestream(precinct=0, layers=32), codestream(tile=1), codestream(width=0x7FFFFFFF)):
        with pytest.raises(doctwill.DocumentError):
            doctwill.load_bytes("x.j2k", data)
    palette = box(b"pclr", b"\0\x02\x03" + bytes([7, 7, 7, 0, 0, 0, 255, 255, 255]))
    data = (
        box(b"jP  ", b"\r\n\x87\n")
        + box(b"ftyp", b"jp2 \0\0\0\0jp2 ")
        + box(b"jp2h", palette)
        + box(b"jp2c", codestream(channels=256))
    )
    with pytest.raises(doctwill.DocumentError, match="JPEG 2000"):
        doctwill.load_bytes("x.jp2", data)
    html = b"<p>A visible paragraph</p><img src='data:image/jp2;base64," + base64.b64encode(data) + b"'>"
    d = doctwill.load_bytes("x.html", html, ocr=Reader())
    assert "visible paragraph" in d.content
    assert d.metadata["ocr"]["calls"] == 0 and d.metadata["ocr"]["failed"] == 1


def test_frame_size_is_checked_even_when_the_avif_container_claims_less():
    data = io.BytesIO()
    Image.new("RGB", (400, 160), "white").save(data, "AVIF")
    b = bytearray(data.getvalue())
    start = b.index(b"ispe") + 8
    b[start : start + 8] = struct.pack(">II", 32, 32)
    with pytest.raises(doctwill.LimitError, match="max_pixels"):
        doctwill.load_bytes("small.avif", bytes(b), max_pixels=4096)


def test_jpeg_scan_count_and_dimensions_are_not_unbounded():
    data = io.BytesIO()
    Image.new("RGB", (400, 160), "white").save(data, "JPEG", progressive=True)
    b = data.getvalue()
    assert "400" in doctwill.load_bytes("x.jpg", b).content
    with pytest.raises(doctwill.DocumentError, match="JPEG"):
        doctwill.load_bytes("x.jpg", b[:-2] + b"\xff\xda\0\2" * 101 + b"\xff\xd9")


def test_a_heic_grid_cannot_repeat_a_tile_outside_the_canvas():
    import pillow_heif

    pillow_heif.register_heif_opener()
    f = io.BytesIO()
    Image.new("RGB", (256, 256), "black").save(f, "HEIF")
    b = f.getvalue()
    pos = b.index(b"hvcC") - 4
    hvcc = b[pos : pos + int.from_bytes(b[pos : pos + 4], "big")]
    properties = box(
        b"ipco",
        box(b"ispe", struct.pack(">III", 0, 64, 64)) + box(b"ispe", struct.pack(">III", 0, 256, 256)) + hvcc,
    )
    associations = box(b"ipma", struct.pack(">II", 0, 2) + b"\0\x01\x01\x01\0\x02\x02\x02\x03")
    refs = box(b"iref", bytes(4) + box(b"dimg", struct.pack(">HH", 1, 1024) + b"\0\2" * 1024))
    items = box(
        b"iinf",
        bytes(4)
        + b"\0\2"
        + b"".join(
            box(b"infe", struct.pack(">IHH4sB", 2 << 24, i, 0, kind, 0))
            for i, kind in enumerate([b"grid", b"hvc1"], 1)
        ),
    )
    sizes = box(b"iloc", struct.pack(">IHHHHHII", 0, 0x4400, 1, 1, 0, 1, 0, 8))
    grid = struct.pack(">BBBBHH", 0, 0, 31, 31, 64, 64)
    head = box(b"ftyp", b"heic\0\0\0\0heicmif1")
    sizes = sizes[:-8] + struct.pack(">II", len(head) + 8, 8)
    body = (
        box(b"hdlr", bytes(8) + b"pict" + bytes(13))
        + box(b"pitm", bytes(4) + b"\0\1")
        + items
        + refs
        + sizes
        + box(b"iprp", properties + associations)
    )
    file = head + box(b"mdat", grid) + box(b"meta", bytes(4) + body)
    with pytest.raises(doctwill.DocumentError, match="layout"):
        doctwill.load_bytes("x.heic", file)


def test_heic_gain_map_and_depth_do_not_have_to_match_the_photo():
    import pillow_heif

    pillow_heif.register_heif_opener()

    def coded(size):
        im = Image.new("RGB", (size, size), "white")
        im.paste("black", (12, 20, 44, 52))
        stream = io.BytesIO()
        im.save(stream, "HEIF")
        b = stream.getvalue()

        def field(name):
            start = b.index(name) - 4
            return b[start : start + int.from_bytes(b[start : start + 4], "big")]

        return field(b"hvcC"), field(b"mdat")[8:]

    main, photo = coded(128)
    small, plane = coded(64)

    def file(kind, width):
        header = box(b"ftyp", b"heic\0\0\0\0heicmif1")
        payload = box(b"mdat", photo + plane)
        offsets = b"".join(
            struct.pack(">HHHII", i, 0, 1, len(header) + 8 + pos, n)
            for i, pos, n in [(1, 0, len(photo)), (2, len(photo), len(plane))]
        )
        items = b"".join(box(b"infe", struct.pack(">IHH4sB", 2 << 24, i, 0, b"hvc1", 0)) for i in (1, 2))
        props = box(b"ispe", struct.pack(">III", 0, 128, 128)) + main
        props += (
            box(b"ispe", struct.pack(">III", 0, width, width)) + small + box(b"auxC", bytes(4) + kind + b"\0")
        )
        assoc = box(b"ipma", struct.pack(">II", 0, 2) + b"\0\1\2\1\2\0\2\3\3\4\5")
        meta = (
            bytes(4)
            + box(b"hdlr", bytes(8) + b"pict" + bytes(13))
            + box(b"pitm", bytes(4) + b"\0\1")
            + box(b"iloc", struct.pack(">IHH", 0, 0x4400, 2) + offsets)
            + box(b"iinf", bytes(4) + b"\0\2" + items)
            + box(b"iprp", box(b"ipco", props) + assoc)
        )
        if kind:
            meta += box(b"iref", bytes(4) + box(b"auxl", struct.pack(">HHH", 2, 1, 1)))
        return header + payload + box(b"meta", meta)

    def pixels(kind):
        doc = doctwill.load_bytes("a.heic", file(kind, 64), extract_images=True)
        return doc.images

    expected = pixels(b"")
    assert expected
    for kind in (b"urn:com:apple:photo:2020:aux:hdrgainmap", b"urn:mpeg:hevc:2015:auxid:2"):
        assert pixels(kind) == expected
    with pytest.raises(doctwill.DocumentError, match="layout"):
        pixels(b"urn:mpeg:hevc:2015:auxid:1")
