"""Synthetic pictures expressed in GDI, WMF and SVG, including hostile records."""

import base64
import gzip
import io
import struct
import zipfile

import doctwill
import docx
import pytest
from PIL import Image


def pack(fmt, *args):
    return struct.pack("<" + fmt, *args)


def emr(kind, data=b""):
    data += bytes(-len(data) % 4)
    return pack("II", kind, 8 + len(data)) + data


def emf(*records):
    body = b"".join(records) + emr(14, pack("III", 0, 16, 20))
    head = pack(
        "4i4i4sIIIHHIII4i",
        0,
        0,
        319,
        159,
        0,
        0,
        8467,
        4233,
        b" EMF",
        0x10000,
        88 + len(body),
        len(records) + 2,
        12,
        0,
        0,
        0,
        0,
        960,
        960,
        254,
        254,
    )
    return emr(1, head) + body


def wmf(*records):
    def record(kind, data=b""):
        return pack("IH", 3 + len(data) // 2, kind) + data

    body = [record(0x103, pack("H", 8)), record(0x20C, pack("hh", 160, 320))]
    body += [record(k, b) for k, b in records]
    body.append(record(0))
    return pack(
        "HHHIHIH", 1, 9, 0x300, 9 + sum(map(len, body)) // 2, 8, max(map(len, body)) // 2, 0
    ) + b"".join(body)


def svg(elements):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" '
        'width="320" height="160">' + elements + "</svg>"
    ).encode()


def stripes():
    return [
        emr(37, pack("I", 0x80000004)),
        *(emr(43, pack("4i", x, 10, x + 13, 60)) for x in range(10, 290, 32)),
    ]


def variants():
    yield "emf", emf(*stripes())
    yield (
        "wmf",
        wmf(
            (0x12D, pack("H", 0x8004)), *((0x41B, pack("4h", 60, x + 13, 10, x)) for x in range(10, 290, 32))
        ),
    )
    yield "svg", svg("".join(f'<rect x="{x}" y="10" width="13" height="50"/>' for x in range(10, 290, 32)))


class Reader:
    def __init__(self):
        self.seen = []

    def recognize(self, picture, neighbors):
        self.seen.append(picture)
        return "OCR answer"


def read(data, **kwargs):
    reader = Reader()
    doc = doctwill.load_bytes("drawing.dat", data, ocr=reader, **kwargs)
    (png,) = reader.seen
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    return doc, png


def at(image, x, y):
    return image.getpixel((int(image.width * x / 320), int(image.height * y / 160)))


def test_both_forms_of_each_drawing_are_the_same_picture():
    for kind, data in variants():
        doc, png = read(data, max_pixels=100_000)
        image = Image.open(io.BytesIO(png)).convert("RGB")
        assert image.width * image.height <= 100_000
        assert at(image, 15, 30) == (0, 0, 0) and at(image, 30, 30) == (255, 255, 255), kind
        assert doc.metadata["format"] == ("xml" if kind == "svg" else kind)
        assert doctwill.to_png(data) == [read(data)[1]] == doctwill.to_png(gzip.compress(data))
        assert read(gzip.compress(data), max_pixels=100_000)[1] == png
        assert not doc.metadata.get("incomplete")


def test_clip_and_world_transform_are_local_to_the_saved_context():
    data = emf(
        *stripes(),
        emr(33),
        emr(30, pack("4i", 20, 80, 80, 145)),
        emr(35, pack("6f", 1, 0, 0, 1, 40, 0)),
        emr(43, pack("4i", 0, 90, 100, 140)),
        emr(34, pack("i", -1)),
        emr(43, pack("4i", 180, 90, 230, 140)),
    )
    im = Image.open(io.BytesIO(read(data)[1])).convert("L")
    assert [at(im, x, 110) for x in (25, 60, 95, 195, 250)] == [255, 0, 255, 0, 255]


def test_unpainted_records_and_substituted_fonts_are_reported():
    doc, _ = read(emf(*stripes(), emr(0xFFFF), emr(0xFFFF)))
    assert doc.metadata["incomplete"]
    assert "Omitted 2 records" in " ".join(doc.warnings)
    with pytest.raises(doctwill.DocumentError, match="Omitted 2 records"):
        doctwill.to_png(emf(*stripes(), emr(0xFFFF), emr(0xFFFF)))
    missing = svg(
        '<text x="10" y="90" font-family="Nonexistent-Test-Family" font-size="28">ABC 123</text>'
        '<path stroke="black" stroke-width="4" d="M10 10 L260 75 L140 110"/>'
    )
    doc, _ = read(missing)
    assert "font" in " ".join(doc.warnings) and doc.metadata["incomplete"]


def unsupported_svg(data):
    reader = Reader()
    doc = doctwill.load_bytes("picture.svg", data, ocr=reader)
    assert doc.metadata.get("incomplete") and not reader.seen
    (row,) = doc.to_dict()["readings"]
    assert row["status"] == "failed" and "SVG" in row["reason"]
    with pytest.raises(doctwill.DocumentError, match="SVG"):
        doctwill.to_png(data)
    return doc


@pytest.mark.parametrize(
    "element",
    ["style", "script", "mask", "filter", "pattern", "marker", "clipPath", "foreignObject", "svg", "image"],
)
def test_unsupported_svg_keeps_its_ordinary_xml_and_skips_the_whole_drawing(element):
    data = svg(f"<title>Drawing title</title><text>Readable text</text><{element}/><{element}/>")
    plain = doctwill.load_bytes("a.svg", data)
    assert plain.metadata["format"] == "xml"
    assert "Readable text" in plain.content and "Drawing title" in plain.content
    assert not plain.readings
    assert unsupported_svg(data).content == plain.content


@pytest.mark.parametrize("encoding", ["utf-8-sig", "utf-16", "iso-8859-1"])
def test_standalone_svg_keeps_native_text_and_uses_the_same_pixels_for_ocr(encoding):
    decl = f'<?xml version="1.0" encoding="{encoding.removesuffix("-sig")}"?>'
    head = (
        '<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">'
    )
    body = svg('<text x="20" y="80" font-size="30">SÉRIAL 48213</text>').decode()
    data = (decl + head + body).encode(encoding)
    plain = doctwill.load_bytes("a.svg", data)
    assert plain.metadata["format"] == "xml" and "SÉRIAL 48213" in plain.content
    doc, png = read(data, force_ocr=True)
    assert "SÉRIAL 48213" in doc.content
    assert doctwill.to_png(data) == [png]


def test_svg_does_not_open_local_or_remote_files_or_evaluate_code(tmp_path):
    red = tmp_path / "red.png"
    Image.new("RGB", (100, 100), "red").save(red)
    items = "".join(
        f'<image xlink:href="{name}" x="0" y="80" width="80" height="80"/>'
        for name in (red, "https://example.invalid/image")
    )
    data = svg(
        '<path stroke="blue" stroke-width="3" d="M10 10 L200 50 L260 10"/>'
        + items
        + '<script>throw "not run"</script>'
    )
    unsupported_svg(data)
    inline = svg(
        f'<image xlink:href="data:image/png;base64,{base64.b64encode(red.read_bytes()).decode()}" width="80" height="80"/><path stroke="blue" d="M10 10 L200 50 L260 10"/>'
    )
    unsupported_svg(inline)


def test_cycles_limits_and_short_records_fail_cleanly():
    data = svg('<g id="r"><use xlink:href="#r"/></g>')
    unsupported_svg(data)
    with pytest.raises(doctwill.LimitError, match="max_media_bytes"):
        read(gzip.compress(svg(" " * 10000)), max_media_bytes=300)
    with pytest.raises(doctwill.DocumentError, match="EMF"):
        read(emf(*stripes())[:-4])
    with pytest.raises(doctwill.DocumentError, match="WMF"):
        read(wmf((0x0324, pack("H", 60000))))
    unsupported_svg(b'<!DOCTYPE svg [<!ENTITY test SYSTEM "file:///missing">]>' + svg("<text>&test;</text>"))


def test_an_office_fallback_and_its_svg_are_read_once():
    fallback = read(emf(*stripes()))[1]
    file = docx.Document()
    file.add_picture(io.BytesIO(fallback))
    content = io.BytesIO()
    file.save(content)
    out = io.BytesIO()
    with zipfile.ZipFile(content) as old, zipfile.ZipFile(out, "w") as new:
        for name in old.namelist():
            value = old.read(name)
            if name == "word/document.xml":
                start = value.index(b"<a:blip ")
                end = value.index(b"/>", start)
                value = (
                    value[:end]
                    + (
                        b'><a:extLst><a:ext uri="{96DAC541-7B7A-43D3-8B79-37D633B846F1}">'
                        b'<asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" '
                        b'r:embed="rIdSvg"/></a:ext></a:extLst></a:blip>'
                    )
                    + value[end + 2 :]
                )
            if name == "word/_rels/document.xml.rels":
                value = value.replace(
                    b"</Relationships>",
                    b'<Relationship Id="rIdSvg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image2.svg"/></Relationships>',
                )
            if name == "[Content_Types].xml":
                value = value.replace(
                    b"</Types>", b'<Default Extension="svg" ContentType="image/svg+xml"/></Types>'
                )
            new.writestr(name, value)
        new.writestr("word/media/image2.svg", svg('<text x="25" y="75" font-size="38">Vector copy</text>'))
    reader = Reader()
    doc = doctwill.load_bytes("a.docx", out.getvalue(), ocr=reader)
    assert len(doc.to_dict()["readings"]) == len(reader.seen) == 1


def test_repeated_svg_references_charge_their_expansion():
    leaf = '<g id="leaf">' + '<path d="M0 0 L80 80"/>' * 40 + "</g>"
    copies = '<use xlink:href="#leaf"/>' * 12
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.Loader(max_blocks=120).to_png(svg(leaf + copies))
    unsupported_svg(svg('<g id="self"><g><use href="#self"/></g></g>'))


def test_unresolved_internal_svg_reference_is_counted():
    unsupported_svg(svg('<use xlink:href="#absent"/><path stroke="black" d="M10 10L230 110L100 30"/>'))


def test_svg_nested_image_is_rejected_before_decoding():
    # The GIF logical screen fits. Its first local descriptor does not.
    data = b"GIF89a" + pack("HHBBB", 4, 4, 0, 0, 0) + b"," + pack("HHHHB", 0, 0, 65535, 65535, 0)
    data_url = base64.b64encode(data).decode()
    drawing = svg(f'<image xlink:href="data:image/gif;base64,{data_url}" width="100" height="100"/>')
    unsupported_svg(drawing)


def test_emf_plus_dual_draws_the_standard_alternative_once():
    def plus(record, flags=0, body=b""):
        return pack("HHII", record, flags, len(body) + 12, len(body)) + body

    def comment(dual):
        brushes = pack("II4f", 0xFFFF0000, 1, 20, 90, 180, 40)
        payload = (
            b"EMF+"
            + plus(0x4001, dual, pack("4I", 0xDBC01002, 0, 96, 96))
            + plus(0x400A, 0x8000, brushes)
            + plus(0x4002)
        )
        return emr(70, pack("I", len(payload)) + payload)

    # Dual carries both alternatives. The ordinary rectangles survive
    # and the alternative red region must not appear on top.
    for dual, expected in [(0, (255, 0, 0)), (1, (255, 255, 255))]:
        doc, png = read(emf(comment(dual), *stripes()))
        im = Image.open(io.BytesIO(png)).convert("RGB")
        assert at(im, 100, 110) == expected
        assert at(im, 15, 35) == (0, 0, 0)
        assert not doc.metadata.get("incomplete")


def test_compressed_names_and_header_only_metafiles():
    for (kind, data), ext in zip(variants(), ("emz", "wmz", "svgz"), strict=True):
        reader = Reader()
        doc = doctwill.load_bytes("sample." + ext, gzip.compress(data), ocr=reader)
        assert doc.metadata["format"] == kind
        assert reader.seen == [read(data)[1]]
    empty = pack("HHHIHIHIH", 1, 9, 0x300, 12, 0, 3, 0, 3, 0)
    doc = doctwill.load_bytes("empty.wmf", empty)
    assert doc.metadata.get("incomplete")
    with pytest.raises(doctwill.UnsupportedFormatError, match="WMF"):
        read(empty)


def test_round_rectangles_and_elliptic_sectors_in_both_metafiles():
    first = emf(
        emr(37, pack("I", 0x80000004)),
        emr(44, pack("6i", 12, 12, 140, 140, 70, 70)),
        emr(47, pack("8i", 160, 10, 300, 150, 300, 80, 230, 10)),
    )
    second = wmf(
        (0x12D, pack("H", 0x8004)),
        (0x061C, pack("6h", 70, 70, 140, 140, 12, 12)),
        (0x081A, pack("8h", 10, 230, 80, 300, 150, 300, 10, 160)),
    )
    for data in [first, second]:
        doc, png = read(data, force_ocr=True)
        assert not doc.metadata.get("incomplete")
        im = Image.open(io.BytesIO(png)).convert("L")
        assert at(im, 20, 20) > 240
        assert at(im, 75, 20) < 10
        assert at(im, 251, 47) < 10
        assert at(im, 201, 103) > 240


def test_malformed_local_records_do_not_discard_the_rest_of_the_metafile():
    for record in (emr(34, pack("i", -1)), emr(43, pack("i", 1)), emr(61), emr(35, bytes(24))):
        data = emf(record, *stripes())
        doc, png = read(data)
        assert png == read(emf(*stripes()))[1]
        assert doc.metadata.get("incomplete")
        assert "Omitted 1" in " ".join(doc.warnings)
        with pytest.raises(doctwill.DocumentError, match="Omitted 1"):
            doctwill.to_png(data)
    assert doctwill.to_png(emf(*stripes()) + bytes(6)) == doctwill.to_png(emf(*stripes()))


def test_expensive_clip_and_xor_are_charged_before_scan_conversion():
    points = pack("4h", 0, 0, 310, 150) * 6000
    polygon = emr(86, pack("4iI", 0, 0, 319, 159, len(points) // 4) + points)
    for data in (
        emf(emr(20, pack("I", 7)), polygon),
        emf(emr(59), polygon, emr(60), emr(67, pack("I", 1)), *stripes()),
    ):
        with pytest.raises(doctwill.DocumentError, match="drawing work"):
            doctwill.to_png(data)


def test_text_and_dash_expansion_are_limited():
    unsupported_svg(svg('<text y="10">' + "<tspan>A</tspan>" * 1100 + "</text>"))
    unsupported_svg(svg('<text y="10">' + "A" * 8500 + "</text>"))
    pen = emr(38, pack("IIiiI", 2, 2, 0, 0, 0))
    move = emr(27, pack("ii", 0, 5))
    line = emr(54, pack("ii", 3000, 5))
    with pytest.raises(doctwill.DocumentError, match="drawing work"):
        doctwill.to_png(emf(pen, emr(37, pack("I", 2)), *([move, line] * 2000)))


def test_an_svg_prefix_keeps_the_enclosing_text_format():
    icon = svg('<rect width="100" height="70"/>')
    for name, kind, data, text in [
        ("guide.md", "md", icon + b"\n\n# Instructions\n", "Instructions"),
        ("page.html", "html", icon + b"<p>After the icon</p>", "After the icon"),
        ("page.xhtml", "html", icon, ""),
        ("notes.txt", "txt", icon + b"\nOrdinary text", "Ordinary text"),
        ("data.csv", "csv", b"<svg>,width\n1,2\n3,4\n", "width"),
        ("query.sql", "txt", b"<svg> is no sql\nselect 1;\n", "select 1"),
    ]:
        for options in ({}, {"ocr": Reader()}):
            doc = doctwill.load_bytes(name, data, **options)
            assert doc.metadata["format"] == kind, name
            assert text in doc.content and not doc.readings, name


@pytest.mark.parametrize(
    ("name", "data"),
    [
        ("a.svg", b"<svg><text>First"),
        ("a.dat", b'<!-- icon --><v:svg xmlns:v="urn:vector"><v:text>First'),
        ("a.svg", b"<svg><text>First</text><g display=broken><text>Secret</text></g></svg>"),
        ("a.svg", b"<svg><text>First</text><defs id=broken><text>Secret</text></defs></svg>"),
        ("a.svg", b"<svg><text>First</text>\n<!-- a -- b -->Secret"),
        ("a.svg", b"<svg><text>First</text>\n]]>Secret"),
    ],
)
def test_damaged_svg_keeps_the_readable_prefix_but_cannot_be_drawn(tmp_path, name, data):
    path = tmp_path / name
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert doc.metadata["format"] == "xml" and doc.metadata["incomplete"]
    assert "First" in doc.content and "<" not in doc.content and "Secret" not in doc.content
    assert len(doc.warnings) == 1 and "Damaged XML" in doc.warnings[0]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and item.chunks
    assert unsupported_svg(data).content == doc.content


def test_cut_svg_keeps_descriptions_without_revealing_hidden_text():
    data = svg(
        "<title>Key</title><desc>Legend</desc><defs><text>Unused</text></defs>"
        '<g display=" none "><text>Secret</text></g><text>Shown</text>'
        '<text style="display:none">Hidden</text>'
    )[:-6]
    doc = doctwill.load_bytes("a.svg", data)
    assert all(word in doc.content for word in ("Key", "Legend", "Shown"))
    assert not any(word in doc.content for word in ("Unused", "Secret", "Hidden"))
    assert doc.metadata["incomplete"] and len(doc.warnings) == 1


@pytest.mark.parametrize(
    "data",
    [
        b'<svg inkscape:version="1"><text>First</text><text>Last</text></svg>',
        b'<svg><use xlink:href="#x"/><text>First</text><text>Last</text></svg>',
        b'<svg><text>First</text><g sodipodi:role="line"><text>Last</text></g></svg>',
        b"<svg><text>First&nbsp;line</text><text>Last</text></svg>",
        b"<svg><text>&nbsp;</text><text>First</text><text>Last</text></svg>",
        b'<svg><"text">First</"text"><"text">Last</"text"></svg>',
        b"<svg><g><text>First</text></a><text>Last</text></g></svg>",
        b"<svg><text x=5>First</text><text>Last</text></svg>",
        b"<svg><text>First</text><text>a\x0bb</text><text>Last</text></svg>",
    ],
)
def test_svg_uses_xml_repairs_before_falling_back_to_the_prefix(data):
    for name in ("drawing.svg", "drawing.bin"):
        doc = doctwill.load_bytes(name, data)
        assert "First" in doc.content and "Last" in doc.content
        assert len(doc.warnings) == 1


def test_a_damaged_svg_does_not_reveal_definitions_or_hidden_labels():
    data = svg(
        "<text>First</text><defs><text>Unused</text></defs><text>\x0b</text>"
        '<g display="none"><text>Secret</text></g><text>Last</text>'
    )
    doc = doctwill.load_bytes("drawing.svg", data)
    assert "First" in doc.content and "Last" in doc.content
    assert "Secret" not in doc.content and "Unused" not in doc.content
    assert len(doc.warnings) == 1


def test_a_completely_repaired_svg_reads_like_the_intact_one():
    # These repairs lose nothing. A symbol can be visible through <use>.
    body = '<symbol id="v"><text>Valve</text></symbol><use href="#v"/><text>Pump</text>'
    for fault in ("", "<g inkscape:label='Main'/>", "<text>&nbsp;</text>"):
        doc = doctwill.load_bytes("drawing.svg", svg(body + fault))
        assert "Valve" in doc.content and "Pump" in doc.content
        assert "incomplete" not in doc.metadata and "hidden_content" not in doc.metadata
        assert len(doc.warnings) == bool(fault)


def test_svg_plain_xml_recovery_skips_definition_text():
    data = svg("<text>First</text><bad = ><defs><text>Unused</text></defs><q:text>Last</q:text>")
    doc = doctwill.load_bytes("drawing.svg", data)
    assert "First" in doc.content and "Last" in doc.content and "Unused" not in doc.content
    assert doc.metadata["incomplete"] and len(doc.warnings) == 1


@pytest.mark.parametrize("name", ["a.svg", "picture.dat"])
def test_svg_cut_inside_the_first_attribute_is_not_text(tmp_path, name):
    path = tmp_path / name
    path.write_bytes(svg("<text>Later</text>")[:21])
    with pytest.raises(doctwill.UnsupportedFormatError, match="plain text"):
        doctwill.to_png(path.read_bytes())
    for ocr in (None, Reader()):
        doc = doctwill.load(path, ocr=ocr)
        assert not doc.content and doc.metadata["incomplete"] and len(doc.warnings) == 1
        (item,) = doctwill.ingest(path, ocr=ocr)
        assert item.status == "partial" and not item.chunks and item.warnings == doc.warnings


def test_drawing_limits_do_not_suppress_the_normal_xml_reader():
    label = "<text>Label 3367</text>"
    attributes = " ".join(f'data-k{i}="1"' for i in range(200))
    for data in [
        svg("<g>" * 70 + label + "</g>" * 70),
        svg(f"<g {attributes}>{label}</g>"),
        svg('<path d="M0 0h1v1z"/>' * 33000 + label),
        b'<!DOCTYPE svg [<!ENTITY co "ACME">]>' + svg("<text>&co; Label 3367</text>"),
    ]:
        plain = doctwill.load_bytes("a.svg", data)
        assert "Label 3367" in plain.content
        assert unsupported_svg(data).content == plain.content


def test_html_keeps_alt_text_when_an_inline_picture_fails():
    failed = base64.b64encode(svg("<filter/>")).decode()
    good = base64.b64encode(emf(*stripes())).decode()
    page = (
        f'<p>First</p><img alt="Pump &amp; pipe" src="data:image/svg+xml;base64,{failed}">'
        '<img alt="Broken base64" src="data:image/png;base64,!?">'
        f'<img alt="Replacement" src="data:image/emf;base64,{good}">'
        f'<img alt="Secret" hidden src="data:image/svg+xml;base64,{failed}"><p>Last</p>'
    ).encode()
    reader = Reader()
    doc = doctwill.load_bytes("page.html", page, ocr=reader)
    assert len(reader.seen) == 1
    assert [r["status"] for r in doc.readings] == ["failed", "failed", "read"]
    assert "Replacement" not in doc.content and "Secret" not in doc.content
    words = ("First", "Pump & pipe", "Broken base64", "OCR answer", "Last")
    positions = [doc.content.index(word) for word in words]
    assert positions == sorted(positions)
    plain = doctwill.load_bytes("page.html", page)
    assert "Pump & pipe" in plain.content and "Replacement" in plain.content
    assert "Secret" not in plain.content


@pytest.mark.parametrize("mark", ['aria-hidden="true"', 'role="presentation"'])
def test_a_decoration_is_read_without_its_alternative_text(mark):
    good = base64.b64encode(emf(*stripes())).decode()
    failed = base64.b64encode(svg("<filter/>")).decode()
    for kind, data, seen in (("emf", good, 1), ("svg+xml", failed, 0)):
        page = f'<p>First</p><img alt="Ornament" {mark} src="data:image/{kind};base64,{data}">'.encode()
        reader = Reader()
        doc = doctwill.load_bytes("page.html", page, ocr=reader)
        assert len(reader.seen) == seen and ("OCR answer" in doc.content) == bool(seen)
        assert "Ornament" not in doc.content
        assert "Ornament" not in doctwill.load_bytes("page.html", page).content


def test_a_long_plot_with_increasing_x_is_not_a_self_crossing_mesh():
    points = [(i // 10, 200 + i % 37) for i in range(8000)]
    drawing = svg(
        '<polyline fill="none" stroke="black" points="' + " ".join(f"{x},{y // 2}" for x, y in points) + '"/>'
    )
    line = emr(
        87, pack("4iI", 0, 0, 800, 400, len(points)) + b"".join(pack("hh", x, y // 2) for x, y in points)
    )
    for data in [emf(line), drawing]:
        (png,) = doctwill.to_png(data)
        image = Image.open(io.BytesIO(png)).convert("L")
        assert image.getextrema()[0] < 64


def test_repeated_rectangular_clips_respect_the_parent_after_restore():
    clip = emr(30, pack("4i", 10, 10, 300, 140))
    first = emr(30, pack("4i", 10, 10, 80, 140))
    second = emr(30, pack("4i", 180, 10, 240, 140))
    fill = emr(43, pack("4i", 5, 5, 310, 145))
    data = emf(
        emr(37, pack("I", 0x80000004)),
        emr(33),
        first,
        *([clip] * 1000),
        fill,
        emr(34, pack("i", -1)),
        second,
        clip,
        fill,
    )
    (png,) = doctwill.to_png(data)
    im = Image.open(io.BytesIO(png)).convert("L")
    assert [at(im, x, 90) for x in (40, 120, 210, 275)] == [0, 255, 0, 255]


def test_tall_zigzag_is_charged_even_if_x_never_turns_back():
    # The overall area and the edge count each fit. Nearly all edges
    # are active on each scanline, including subpixel horizontal spans.
    points = [(i, (i & 1) * 1500) for i in range(3000)]
    polygon = emr(3, pack("4iI", 0, 0, 3000, 1500, len(points)) + b"".join(pack("ii", *p) for p in points))
    data = emf(emr(35, pack("6f", 0.1, 0, 0, 0.1, 0, 0)), emr(37, pack("I", 0x80000008)), polygon)
    line = svg('<polyline points="' + " ".join(f"{x / 10},{y // 10}" for x, y in points[:2000]) + '"/>')
    for drawing in (data, line):
        with pytest.raises(doctwill.DocumentError, match="drawing work"):
            doctwill.Loader(max_pixels=500000).to_png(drawing)


def test_wide_pen_is_charged_even_on_a_flat_bezier():
    points = [(i, 750 + (i & 1) * 10) for i in range(3001)]
    path = emr(2, pack("4iI", 0, 750, 3000, 760, len(points)) + b"".join(pack("ii", *p) for p in points))
    data = emf(
        emr(35, pack("6f", 0.1, 0, 0, 0.1, 0, 0)),
        emr(38, pack("IIiiI", 2, 0, 1400, 0, 0)),
        emr(37, pack("I", 2)),
        path,
    )
    with pytest.raises(doctwill.DocumentError, match="drawing work"):
        doctwill.Loader(max_pixels=500000).to_png(data)


def test_clip_region_beyond_the_page_is_charged_only_for_visible_rows():
    rect = pack("4i", 0, 0, 16383, 16383)
    region = pack("4I", 32, 1, 1, 16) + rect + rect
    copy = emr(75, pack("II", len(region), 5) + region)
    assert doctwill.to_png(emf(copy, *stripes())) == doctwill.to_png(emf(*stripes()))


def test_a_dashed_plot_pays_for_its_segments():
    # Adjacent points are close even though the whole chart is wide.
    points = [(x, 20 + (x % 11)) for x in range(500)]
    line = emr(87, pack("4iI", 0, 0, 500, 50, len(points)) + b"".join(pack("hh", *p) for p in points))
    pen = emr(38, pack("IIiiI", 2, 1, 1, 0, 0))
    (png,) = doctwill.to_png(emf(pen, emr(37, pack("I", 2)), line))
    assert Image.open(io.BytesIO(png)).convert("L").getextrema()[0] < 128


def test_empty_dotted_line_does_not_discard_the_label_beside_it():
    word = b"PRESSURE"
    label = emr(
        84,
        pack("4iIffiiIII4iI", 0, 0, 319, 159, 1, 1.0, 1.0, 30, 35, len(word), 76, 0, 0, 0, 0, 0, 0)
        + word.decode().encode("utf-16le"),
    )
    simple = (0x521, pack("H", len(word)) + word + pack("hh", 35, 30))
    enhanced = [
        emr(38, pack("IIiiI", 2, 2, 1, 0, 0)),
        emr(37, pack("I", 2)),
        emr(27, pack("ii", 10, 10)),
        emr(54, pack("ii", 10, 10)),
    ]
    windows = [
        (0x2FA, pack("HhhI", 2, 1, 0, 0)),
        (0x12D, pack("H", 0)),
        (0x214, pack("hh", 10, 10)),
        (0x213, pack("hh", 10, 10)),
    ]
    for plain, dotted in [(emf(label), emf(*enhanced, label)), (wmf(simple), wmf(*windows, simple))]:
        (png,) = doctwill.to_png(dotted)
        assert [png] == doctwill.to_png(plain)
        assert Image.open(io.BytesIO(png)).convert("L").getextrema()[0] < 128


def test_alpha_blend_draws_only_the_selected_half_of_a_bitmap():
    info = pack("IiiHH6I", 40, 32, 32, 1, 32, 0, 4096, 0, 0, 0, 0)
    bits = (bytes([0, 0, 255, 255]) * 16 + bytes([255, 0, 0, 255]) * 16) * 32
    for origin, expected in [(0, (255, 0, 0)), (16, (0, 0, 255))]:
        body = pack(
            "8iIii6f6I2i",
            0,
            0,
            319,
            159,
            100,
            20,
            100,
            100,
            0x01FF0000,
            origin,
            0,
            1,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            108,
            40,
            148,
            len(bits),
            16,
            32,
        )
        data = emf(emr(114, body + info + bits))
        (png,) = doctwill.to_png(data)
        image = Image.open(io.BytesIO(png)).convert("RGB")
        assert at(image, 150, 60) == expected
        for x in (50, 250):
            assert at(image, x, 60) == (255, 255, 255)


def test_dib_source_y_is_relative_to_the_first_stored_row():
    red = bytes([0, 0, 255, 255]) * 32 * 16
    blue = bytes([255, 0, 0, 255]) * 32 * 16
    for height, bits, expected in [(32, blue + red, (0, 0, 255)), (-32, red + blue, (255, 0, 0))]:
        info = pack("IiiHH6I", 40, 32, height, 1, 32, 0, len(bits), 0, 0, 0, 0)
        base = pack("10i", 0, 0, 319, 159, 100, 20, 0, 0, 32, 16)
        stretch = emf(
            emr(81, base + pack("6I2i", 80, 40, 120, len(bits), 0, 0xCC0020, 100, 100) + info + bits)
        )
        direct = emf(emr(80, base + pack("7I", 76, 40, 116, len(bits), 0, 0, 32) + info + bits))
        windows = wmf((0x0F43, pack("I9h", 0xCC0020, 0, 16, 32, 0, 0, 100, 100, 20, 100) + info + bits))
        for data in (stretch, direct, windows):
            (png,) = doctwill.to_png(data)
            image = Image.open(io.BytesIO(png)).convert("RGB")
            assert at(image, 110, 27) == expected


def test_a_long_canvas_costs_more_than_its_pixel_count():
    data = svg('<rect width="20" height="1"/>').replace(
        b'width="320" height="160"', b'width="100000" height="1"'
    )
    long = bytearray(emf(*stripes()))
    struct.pack_into("<ii", long, 32, 3000000, 25)
    for drawing in (data, bytes(long)):
        (png,) = doctwill.to_png(drawing)
        image = Image.open(io.BytesIO(png))
        assert 65534 <= image.width <= 65535
        assert image.height == 1


def test_subpixel_svg_strokes_are_charged_along_their_length():
    path = '<path stroke="black" stroke-width=".1" fill="none" d="M0 20 H' + "300 0 " * 60 + '300"/>'
    with pytest.raises(doctwill.DocumentError, match="drawing work"):
        doctwill.Loader(max_pixels=500000).to_png(svg(path * 20))


def test_text_can_arrive_one_character_per_record():
    data = emf(
        *(
            emr(
                84,
                pack(
                    "4iIffiiIII4iI",
                    0,
                    0,
                    319,
                    159,
                    1,
                    1.0,
                    1.0,
                    5 + (i % 30) * 10,
                    5 + (i // 30) * 20,
                    1,
                    76,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                )
                + b"R\0",
            )
            for i in range(150)
        )
    )
    (png,) = doctwill.Loader(max_pixels=500000).to_png(data)
    assert Image.open(io.BytesIO(png)).convert("L").getextrema()[0] < 80
