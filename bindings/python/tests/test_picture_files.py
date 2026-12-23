"""The recognizer sees one lossless picture format, regardless of the file name."""

import base64
import io
import struct
import zlib

import doctwill
import pillow_heif
import pytest
from PIL import Image, ImageDraw, ImageFont, PngImagePlugin


class Reader:
    def __init__(self):
        self.pages = []

    def recognize(self, picture, neighbors):
        self.pages.append(picture)
        return "Read the label"


def save(im, kind, **options):
    out = io.BytesIO()
    im.save(out, format=kind, **options)
    return out.getvalue()


def scan():
    image = Image.new("RGB", (256, 128), "white")
    ImageDraw.Draw(image).text((15, 25), "Label 350", font=ImageFont.load_default(size=37), fill="black")
    return image


# The only two test formats Pillow cannot write. Encode the same 64 x 32
# drawing of "OF" with imagecodecs.jpegxl_encode(lossless=True) and
# imagecodecs.jpegxr_encode(level=1.0). No external test files or runtime codec.
CODES = {
    "jxl": ("eJwBMwDM//8Kx0FQ3AgIAAEAmABLGIsVIMIZeTF4+AuAAEAWvgfwEPIfuttmrQoNmEKMESKn2xFcA8YgEgA="),
    "jxr": (
        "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"
    ),
}


def cases():
    im = scan()
    mono = im.convert("1", dither=Image.Dither.NONE)
    palette = im.convert("P", palette=Image.Palette.ADAPTIVE)
    for kind in ["PNG", "GIF", "BMP", "PCX", "TGA", "PPM", "JPEG2000"]:
        yield kind, save(im, kind), im
    for kind in ["JPEG", "AVIF"]:
        yield kind, save(im, kind, quality=95), None
    pillow_heif.register_heif_opener()
    yield "heic", save(im, "HEIF", quality=95), None
    yield "cmyk", save(im.convert("CMYK"), "JPEG", quality=95), None
    yield "webp", save(im, "WEBP", lossless=True), im
    yield "dib", save(im, "BMP")[14:], im
    yield "palette", save(palette, "PNG"), palette
    yield "mono", save(mono, "PNG"), mono
    yield "16-bit", save(im.convert("L").convert("I;16").point(lambda x: x * 257), "PNG"), im
    yield "tga-rle", save(im, "TGA", compression="tga_rle"), im
    for kind in ["tiff_lzw", "jpeg", "group3", "group4", "tiff_ccitt", "packbits"]:
        source = mono if kind in ("group3", "group4", "tiff_ccitt") else palette if kind == "packbits" else im
        yield kind, save(source, "TIFF", compression=kind), None if kind == "jpeg" else source
    icon = im.crop((0, 0, 256, 256))
    yield "ico", save(icon, "ICO", sizes=[(16, 16), (256, 256)]), icon
    tiff = save(im, "TIFF")
    yield "eps", struct.pack("<7IH", 0xC6D3D0C5, 30, 0, 0, 0, 30, len(tiff), 0xFFFF) + tiff, im
    head = b"8BPS" + struct.pack(">H6xHIIHHIIIH", 1, 3, im.height, im.width, 8, 3, 0, 0, 0, 2)
    yield "psd", head + zlib.compress(b"".join(p.tobytes() for p in im.split())), im
    rect = struct.pack(">4H", 0, 0, im.height, im.width)
    bitmap = struct.pack(">4H", 17, 0x2FF, 0x90, im.width // 8) + rect * 3 + b"\0\0"
    pixels = bytes(255 - x for x in mono.tobytes())
    yield "pict", b"\0" * 514 + rect + bitmap + pixels + b"\0\xff", mono
    for key, encoded in CODES.items():
        yield key, zlib.decompress(base64.b64decode(encoded)), None


def read(data):
    reader = Reader()
    doc = doctwill.load_bytes("file.dat", data, ocr=reader)
    assert "Read the label" in doc.content
    (png,) = reader.pages
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    return png


def test_picture_signatures_and_pixels():
    for kind, data, expected in cases():
        png = read(data)
        assert doctwill.to_png(data) == [png], kind
        if expected is not None:
            actual = Image.open(io.BytesIO(png))
            assert actual.size == expected.size, kind
            assert actual.convert("RGB").tobytes() == expected.convert("RGB").tobytes(), kind
        with pytest.raises(doctwill.LimitError, match="max_pixels"):
            doctwill.load_bytes("wrong.jpg", data, ocr=Reader(), max_pixels=32)


def test_existing_png_loses_metadata_and_animation_skips_the_poster():
    im = scan()
    metadata = PngImagePlugin.PngInfo()
    metadata.add_text("secret", "private")
    assert b"private" not in read(save(im, "PNG", pnginfo=metadata))
    poster = Image.new("RGB", im.size, "white")
    data = save(poster, "PNG", save_all=True, default_image=True, append_images=[im, poster])
    assert Image.open(io.BytesIO(read(data))).convert("RGB").tobytes() == im.tobytes()


def test_a_damaged_directory_does_not_lose_the_following_page():
    im = scan()
    data = bytearray(save(im, "TIFF", save_all=True, append_images=[im]))
    start = struct.unpack_from("<I", data, 4)[0]
    for i in range(struct.unpack_from("<H", data, start)[0]):
        pos = start + 2 + 12 * i
        if struct.unpack_from("<H", data, pos)[0] == 259:
            struct.pack_into("<H", data, pos + 8, 65534)
    reader = Reader()
    doc = doctwill.load_bytes("wrong.jpg", bytes(data), ocr=reader)
    assert [x["status"] for x in doc.to_dict()["readings"]] == ["failed", "read"]
    assert len(reader.pages) == 1


def test_bad_runs_and_sizes_are_named_and_bounded():
    im = scan()
    pcx = save(im, "PCX")
    with pytest.raises(doctwill.DocumentError, match="PCX"):
        read(pcx[:128] + b"\xc0\0" + pcx[128:])
    with pytest.raises(doctwill.DocumentError, match="EPS"):
        read(b"%!PS-Adobe-3.0 EPSF-3.0\n%%BeginPreview: 32 16 8 1\n%00\n")
    assert "showpage" in doctwill.load_bytes("letter.eps", b"%!PS-Adobe-3.0 EPSF-3.0\nshowpage").content
    with pytest.raises(doctwill.LimitError, match="max_media_bytes"):
        doctwill.load_bytes("x.jpg", pcx, ocr=Reader(), max_media_bytes=100)
    with pytest.raises(doctwill.DocumentError, match="TIFF"):
        read(b"II+\0\x08\0\0\0" + struct.pack("<QQ", 16, 2**64 - 1))


def chunk(name, data):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))


def test_only_visible_rows_cross_the_recognizer_boundary():
    image = scan()
    pixels = image.tobytes()
    width, height = image.size
    stride = 3 * width
    rows = b"".join(b"\0" + pixels[n : n + stride] for n in range(0, len(pixels), stride))
    head = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    encoded = zlib.compress(rows)
    extra = b"PRIVATE" * 16
    expected = read(save(image, "PNG"))
    for streams in [
        [encoded + extra],
        [encoded, extra],
        [zlib.compress(rows * 2)],
        [encoded, zlib.compress(extra)],
    ]:
        data = head + b"".join(chunk(b"IDAT", b) for b in streams) + chunk(b"IEND", b"")
        assert read(data) == expected
    profile = chunk(b"iCCP", b"large\0\0" + zlib.compress(bytes(2 << 20)))
    assert read(head + profile + chunk(b"IDAT", encoded) + chunk(b"IEND", b"")) == expected


def test_picture_lookalikes_do_not_take_text_or_archives():
    for name, data in [
        ("a.tsv", b"P1\t08:00\tEnglish"),
        ("a.txt", b"P1 2 3 010010"),
        ("a", b"P1 Washer M8"),
        ("a.md", b"P2 #4 bolt is loose"),
        ("a.dat", b"P7 Warehouse"),
        ("a", b"%!PS-Adobe-3.0\nshowpage"),
    ]:
        assert doctwill.load_bytes(name, data).metadata["format"] not in ("pnm", "eps")
    tar = bytearray(1024)
    tar[257:262] = b"ustar"
    tar[522:524] = b"\x11\x01"
    with pytest.raises(doctwill.UnsupportedFormatError, match="TAR"):
        doctwill.load_bytes("a.tar", bytes(tar))
    bmp = bytearray(save(scan(), "BMP"))
    bmp[6:10] = b"abcd"
    assert read(bytes(bmp)) == read(save(scan(), "PNG"))


def test_a_picture_is_given_as_ocr_gets_it():
    # Upright, 8 bits for each colour, and white behind transparent parts
    base = scan()
    for im in [base.convert("RGBA"), base.convert("L").convert("I;16").point(lambda x: x * 257)]:
        if im.mode == "RGBA":
            im.putpixel((0, 0), (9, 2, 18, 0))
        exif = Image.Exif()
        exif[274] = 6
        file = save(im, "PNG", exif=exif)
        (record,) = doctwill.load_bytes("a.png", file, extract_images=True).images
        given = base64.b64decode(record["data"])
        assert (record["width"], record["height"]) == im.size[::-1]
        reader = Reader()
        (reading,) = doctwill.load_bytes("a.png", file, ocr=reader).readings
        (asked,) = reader.pages
        assert (
            Image.open(io.BytesIO(given)).convert("RGB").tobytes()
            == Image.open(io.BytesIO(asked)).convert("RGB").tobytes()
        )
        assert record["id"] == "img-" + reading["sha256"][:12]


def test_tiff_keeps_the_per_page_limit_separate_from_total_work():
    im = scan()
    data = save(im, "TIFF", save_all=True, append_images=[im] * 3)
    reader = Reader()
    doc = doctwill.load_bytes("a.tif", data, ocr=reader, max_pixels=im.width * im.height * 2)
    assert [entry["status"] for entry in doc.to_dict()["readings"]] == ["read", "repeat", "repeat", "repeat"]
    assert len(reader.pages) == 1


def test_gif_and_webp_bound_the_inner_frame_before_allocation():
    data = bytearray(save(scan(), "GIF"))
    data[6:10] = struct.pack("<HH", 4, 5)
    with pytest.raises(doctwill.LimitError, match="max_pixels"):
        doctwill.load_bytes("x.gif", bytes(data), max_pixels=100, ocr=Reader())
    data = bytearray(save(scan(), "WEBP", lossless=True))
    # A bogus EXIF or image chunk length must not be trusted for a Vec.
    data[16:20] = struct.pack("<I", 2**32 - 2)
    with pytest.raises(doctwill.DocumentError, match="WebP"):
        doctwill.load_bytes("x.webp", bytes(data), ocr=Reader())


def test_partial_scan_and_an_overstated_final_strip_retain_the_picture():
    im = scan()
    jpeg = save(im, "JPEG")
    # The final byte of EOI is missing. The decoder still recovers the
    # entire scan. A malformed Huffman table may fail in the codec itself.
    assert read(jpeg[:-1]) == read(jpeg)
    tiff = bytearray(save(im, "TIFF"))
    start = struct.unpack_from("<I", tiff, 4)[0]
    for i in range(struct.unpack_from("<H", tiff, start)[0]):
        pos = start + 2 + 12 * i
        if struct.unpack_from("<H", tiff, pos)[0] == 279:
            struct.pack_into("<I", tiff, pos + 8, len(tiff) + 100)
            break
    else:
        pytest.fail("No StripByteCounts")
    assert Image.open(io.BytesIO(read(bytes(tiff)))).convert("RGB").tobytes() == im.tobytes()


def test_apng_keeps_its_default_picture_when_animation_is_unreadable():
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    for im in (scan(), scan().convert("L").convert("I;16").point(lambda x: x * 257)):
        png = save(im, "PNG")
        control = chunk(b"acTL", struct.pack(">II", 1, 0))
        for sequence in (0, 7):
            frame = chunk(b"fcTL", struct.pack(">5IHHBB", sequence, *im.size, 0, 0, 1, 10, 0, 0))
            animated = png[:33] + control + frame + png[33:]
            assert read(animated) == read(png)


def test_motion_photo_stops_at_the_real_jpeg_end():
    jpeg = save(scan(), "JPEG", progressive=True)
    assert read(jpeg + b"\xff\xda" * 200) == read(jpeg)
    assert read(jpeg * 30) == read(jpeg)


@pytest.mark.parametrize("bits", [1, 2, 4, 8])
def test_reversed_uncompressed_tiff_samples(bits):
    width, height = 256, 128
    row_bytes = width * bits // 8
    pixels = scan().convert("1", dither=Image.Dither.NONE)
    # A 2/4-bit white sample has all bits set. Repeating each pixel bit
    # yields the same pattern irrespective of the sample depth.
    packed = bytearray(row_bytes * height)
    for y in range(height):
        for x in range(width):
            if pixels.getpixel((x, y)):
                packed[y * row_bytes + x * bits // 8] |= ((1 << bits) - 1) << (x * bits % 8)
    tags = [
        (256, 4, width),
        (257, 4, height),
        (258, 3, bits),
        (259, 3, 1),
        (262, 3, 1),
        (266, 3, 2),
        (273, 4, 8 + 2 + 10 * 12 + 4),
        (277, 3, 1),
        (278, 4, height),
        (279, 4, len(packed)),
    ]
    header = b"II*\0" + struct.pack("<IH", 8, len(tags))
    entries = b"".join(struct.pack("<HHII", key, kind, 1, value) for key, kind, value in tags)
    data = header + entries + bytes(4) + packed
    assert Image.open(io.BytesIO(read(data))).convert("L").tobytes() == pixels.convert("L").tobytes()


def test_jpeg_tiff_owns_its_bit_order():
    for im in [scan(), scan().convert("L")]:
        data = bytearray(save(im, "TIFF", compression="jpeg", tiffinfo={266: 1}))
        expected = read(bytes(data))
        order = "<" if data[:2] == b"II" else ">"
        start = struct.unpack_from(order + "I", data, 4)[0]
        for i in range(struct.unpack_from(order + "H", data, start)[0]):
            pos = start + 2 + i * 12
            if struct.unpack_from(order + "H", data, pos)[0] == 266:
                struct.pack_into(order + "H", data, pos + 8, 2)
                break
        else:
            pytest.fail("No FillOrder")
        assert read(bytes(data)) == expected


def test_bmp_may_leave_the_file_offset_zero():
    for image in (scan(), scan().convert("P"), scan().convert("1")):
        data = save(image, "BMP")
        assert read(data[:10] + bytes(4) + data[14:]) == read(data)


def test_cmyk_pam_with_eight_or_sixteen_bit_samples():
    for scale in [255, 65535]:
        width = 1 if scale == 255 else 2
        header = f"P7\nWIDTH 3\nHEIGHT 1\nDEPTH 4\nMAXVAL {scale}\nTUPLTYPE CMYK\nENDHDR\n".encode()
        data = header + b"".join(
            (x * scale).to_bytes(width, "big") for x in [1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]
        )
        doc = doctwill.load_bytes("x.pam", data, extract_images=True)
        im = Image.open(io.BytesIO(base64.b64decode(doc.images[0]["data"]))).convert("RGB")
        assert im.tobytes() == bytes([0, 255, 255, 0, 0, 0, 255, 255, 255])


@pytest.mark.parametrize("compression", ["raw", "packbits", "tiff_lzw", "tiff_adobe_deflate"])
@pytest.mark.parametrize("mode", ["RGB", "L", "1", "I;16"])
def test_fill_order_applies_to_each_encoded_strip_before_decompression(compression, mode):
    im = (
        scan().convert(mode)
        if mode != "I;16"
        else scan().convert("L").convert("I;16").point(lambda x: x * 257)
    )
    data = bytearray(save(im, "TIFF", compression=compression, tiffinfo={266: 1}))
    expected = doctwill.to_png(bytes(data))
    with Image.open(io.BytesIO(data)) as source:
        strips = tuple(zip(source.tag_v2[273], source.tag_v2[279], strict=True))
    reverse = bytes(int(f"{i:08b}"[::-1], 2) for i in range(256))
    for offset, length in strips:
        data[offset : offset + length] = data[offset : offset + length].translate(reverse)
    order = "<" if data[:2] == b"II" else ">"
    start = struct.unpack_from(order + "I", data, 4)[0]
    for i in range(struct.unpack_from(order + "H", data, start)[0]):
        at = start + 2 + 12 * i
        if struct.unpack_from(order + "H", data, at)[0] == 266:
            struct.pack_into(order + "H", data, at + 8, 2)
            break
    else:
        pytest.fail("No FillOrder")
    assert doctwill.to_png(bytes(data)) == expected


def test_planar_tiff_restarts_partial_tile_edges_on_each_plane():
    im = scan().crop((0, 0, 225, 111))
    w, h = im.size
    side = 64
    tiles = [
        channel.crop((x, y, x + side, y + side)).tobytes()
        for channel in im.split()
        for y in range(0, h, side)
        for x in range(0, w, side)
    ]
    n = len(tiles)
    offsets = 8 + 2 + 11 * 12 + 4 + 6
    lengths = offsets + n * 4
    start = lengths + n * 4
    entries = [
        (256, 4, 1, w),
        (257, 4, 1, h),
        (258, 3, 3, offsets - 6),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (277, 3, 1, 3),
        (284, 3, 1, 2),
        (322, 4, 1, side),
        (323, 4, 1, side),
        (324, 4, n, offsets),
        (325, 4, n, lengths),
    ]
    header = b"II*\0" + struct.pack("<IH", 8, len(entries))
    body = b"".join(struct.pack("<HHII", *e) for e in entries) + bytes(4) + struct.pack("<3H", 8, 8, 8)
    positions = b"".join(struct.pack("<I", start + i * side * side) for i in range(n))
    sizes = struct.pack("<I", side * side) * n
    data = header + body + positions + sizes + b"".join(tiles)
    assert doctwill.to_png(data) == [read(data)] == doctwill.to_png(save(im, "PNG"))
    # The last tile is padded at the right and bottom. Its unused
    # padding may be truncated, but never a visible sample.
    assert doctwill.to_png(data[:-15]) == doctwill.to_png(data)
    with pytest.raises(doctwill.DocumentError, match="TIFF"):
        doctwill.to_png(data[: -side * (side - h % side + 1)])


def test_eps_preview_with_carriage_returns():
    im = scan().convert("1", dither=Image.Dither.NONE)
    rows = [
        bytes(255 - v for v in row).hex().encode()
        for row in (im.crop((0, y, im.width, y + 1)).tobytes() for y in range(im.height))
    ]
    preview = b"%!PS-Adobe-3.0 EPSF-3.0\r%%BeginPreview: 256 128 1 128\r"
    preview += b"".join(b"% " + row + b"\r" for row in rows) + b"%%EndPreview\rshowpage"
    assert doctwill.to_png(preview) == [read(preview)] == doctwill.to_png(save(im, "PNG"))


@pytest.mark.parametrize("mode", ["LA", "RGBA"])
@pytest.mark.parametrize("associated", [False, True])
def test_tiff_alpha_is_applied_once_and_extracted_straight(mode, associated):
    # Include both opaque and transparent samples beside half coverage.
    image = Image.new(mode, (3, 1))
    colour = (64, 128, 255) if mode == "RGBA" else (128,)
    for i, alpha in enumerate((0, 128, 255)):
        ink = tuple((c * alpha + 127) // 255 for c in colour) if associated else colour
        image.putpixel((i, 0), (*ink, alpha))
    # Pillow writes unassociated alpha for LA/RGBA regardless of the
    # caller's tiffinfo. Put the actual convention in the SHORT tag.
    data = bytearray(save(image, "TIFF"))
    order = "<" if data[:2] == b"II" else ">"
    start = struct.unpack_from(order + "I", data, 4)[0]
    for i in range(struct.unpack_from(order + "H", data, start)[0]):
        offset = start + 2 + 12 * i
        if struct.unpack_from(order + "H", data, offset)[0] == 338:
            struct.pack_into(order + "H", data, offset + 8, 1 if associated else 2)
            break
    else:
        pytest.fail("TIFF writer omitted ExtraSamples")
    data = bytes(data)
    (png,) = doctwill.to_png(data)
    got = Image.open(io.BytesIO(png)).convert("RGB")
    assert got.getpixel((0, 0)) == (255, 255, 255)
    expected = tuple(127 + (c * 128 + 127) // 255 for c in colour)
    assert got.getpixel((1, 0)) == (expected if mode == "RGBA" else expected * 3)
    doc = doctwill.load_bytes("x.tif", data, extract_images=True)
    assert (
        Image.open(io.BytesIO(base64.b64decode(doc.images[0]["data"]))).convert("RGB").tobytes()
        == got.tobytes()
    )


def test_sixteen_bit_animation_skips_the_poster_and_places_the_first_frame():
    # Red poster, followed by a smaller green frame at (1, 1).
    width, height = 5, 4
    poster = (b"\0" + b"\xff\xff\0\0\0\0" * width) * height
    first = (b"\0" + b"\0\0\xff\xff\0\0" * 3) * 2
    data = b"\x89PNG\r\n\x1a\n"
    data += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 16, 2, 0, 0, 0))
    data += chunk(b"acTL", struct.pack(">II", 1, 0))
    data += chunk(b"IDAT", zlib.compress(poster))
    data += chunk(b"fcTL", struct.pack(">5IHHBB", 0, 3, 2, 1, 1, 1, 10, 0, 0))
    data += chunk(b"fdAT", struct.pack(">I", 1) + zlib.compress(first))
    data += chunk(b"IEND", b"")
    image = Image.new("RGB", (width, height), "white")
    image.paste((0, 255, 0), (1, 1, 4, 3))
    assert doctwill.to_png(data) == doctwill.to_png(save(image, "PNG"))


def test_icon_tie_keeps_the_first_directory_entry():
    first = save(scan(), "PNG")
    second = save(Image.new("RGB", scan().size, "black"), "PNG")
    directory = struct.pack("<3H", 0, 1, 2)
    for offset, png in [(38, first), (38 + len(first), second)]:
        directory += struct.pack("<4B2H2I", 0, 128, 0, 0, 1, 32, len(png), offset)
    assert doctwill.to_png(directory + first + second) == [read(first)]


def predicted_tiff(photo, samples, extra, bits=8):
    """A strip with one more row of compressed padding after the image."""
    channels = len(samples[0])
    maximum = (1 << bits) - 1
    previous = [0] * channels
    row = bytearray()
    for pixel in samples:
        for i, value in enumerate(pixel):
            scaled = value * (maximum // 255)
            row.extend(((scaled - previous[i]) & maximum).to_bytes(bits // 8, "little"))
            previous[i] = scaled
    stream = zlib.compress(bytes(row) * 2) + b"padding"
    tags = {
        256: (4, [len(samples)]),
        257: (4, [1]),
        258: (3, [bits] * channels),
        259: (3, [8]),
        262: (3, [photo]),
        273: (4, [8]),
        277: (3, [channels]),
        278: (4, [2]),
        279: (4, [len(stream)]),
        317: (3, [2]),
    }
    if extra is not None:
        tags[338] = (3, extra)
    stream += bytes(len(stream) % 2)
    ifd = 8 + len(stream)
    at = ifd + 2 + 12 * len(tags) + 4
    records, arrays = bytearray(), bytearray()
    for key, (kind, values) in sorted(tags.items()):
        raw = struct.pack("<" + ("H" if kind == 3 else "I") * len(values), *values)
        if len(raw) > 4:
            offset = at + len(arrays)
            arrays.extend(raw)
            raw = struct.pack("<I", offset)
        records.extend(struct.pack("<HHI", key, kind, len(values)) + raw.ljust(4, b"\0"))
    return (
        b"II*\0"
        + struct.pack("<I", ifd)
        + stream
        + struct.pack("<H", len(tags))
        + records
        + bytes(4)
        + arrays
    )


@pytest.mark.parametrize("bits", [8, 16, 32])
def test_tiff_predictor_uses_the_full_rgbx_stride_and_ignores_unspecified_samples(bits):
    rgb = [(60, 75, 100), (7, 255, 80), (255, 1, 0), (4, 32, 20)]
    unused = [0, 255, 120, 81]
    for count in [1] if bits == 32 else [1, 2]:
        pixels = [(*colour, *([x] * count)) for colour, x in zip(rgb, unused, strict=True)]
        data = predicted_tiff(2, pixels, [0] * count, bits)
        image = Image.open(io.BytesIO(doctwill.to_png(data)[0])).convert("RGB")
        assert image.tobytes() == bytes(v for colour in rgb for v in colour)


def test_tiff_spot_and_alpha_channels_have_different_meanings():
    for data, expected in [
        (predicted_tiff(1, [(42, 0), (173, 200)], [0]), (42, 42, 42, 173, 173, 173)),
        (predicted_tiff(5, [(0, 255, 255, 0, 0), (255, 0, 255, 0, 255)], [0]), (255, 0, 0, 0, 255, 0)),
        (predicted_tiff(2, [(0, 0, 255, 255, 0), (0, 0, 255, 0, 255)], [0, 2]), (255, 255, 255, 0, 0, 255)),
    ]:
        im = Image.open(io.BytesIO(doctwill.to_png(data)[0])).convert("RGB")
        assert im.tobytes() == bytes(expected)


@pytest.mark.parametrize("associated", [False, True])
def test_float_tiff_keeps_its_colour_and_declared_alpha(associated):
    # A one-pixel RGBA strip with an explicit IEEE floating sample type.
    pixel = struct.pack("<4f", 0.5 if associated else 1.0, 0, 0, 0.5)
    at = 8 + len(pixel)
    arrays = at + 2 + 11 * 12 + 4
    tags = [
        (256, 4, 1, 1),
        (257, 4, 1, 1),
        (258, 3, 4, arrays),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, 8),
        (277, 3, 1, 4),
        (278, 4, 1, 1),
        (279, 4, 1, len(pixel)),
        (338, 3, 1, 1 if associated else 2),
        (339, 3, 4, arrays + 8),
    ]
    data = b"II*\0" + struct.pack("<I", at) + pixel + struct.pack("<H", len(tags))
    data += (
        b"".join(struct.pack("<HHII", *row) for row in tags)
        + bytes(4)
        + struct.pack("<8H", 32, 32, 32, 32, 3, 3, 3, 3)
    )
    (png,) = doctwill.to_png(data)
    assert Image.open(io.BytesIO(png)).convert("RGB").getpixel((0, 0)) == (255, 127, 127)
