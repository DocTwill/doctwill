"""A title inside a figure is the title of the figure, and no section of the document that shows it.

Every file is built here. The answer is one that a hosted model gave for a picture of a bar chart; the
recognizer that repeats it is a stand-in in this process: nothing leaves it.
"""

import io
import zipfile
import zlib

import doctwill
import pytest

CHART = (
    "# Water use by quarter, 2025\n\nThousand cubic metres\n\n80\n60\n40\n20\n0\n\n"
    "| Quarter | Thousand cubic metres |\n|---|---|\n| Q1 | 42 |\n| Q2 | 57 |\n| Q3 | 73 |\n| Q4 | 38 |"
)
TITLE = "Water use by quarter, 2025"


class Reader:
    provider = "stand-in"
    model = "recorded"
    markdown = True

    def __init__(self, text=CHART):
        self.text = text

    def recognize(self, picture, neighbors):
        return {"text": self.text}


def picture(size=(420, 160)):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    page = image.new("RGB", size, "white")
    draw.Draw(page).text((20, 50), "WATER USE", fill="black", font=font.load_default(size=32))
    return page


def png():
    out = io.BytesIO()
    picture().save(out, format="PNG")
    return out.getvalue()


SPACES = " ".join(
    f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"'
    for k, v in {"draw": "drawing", **{k: k for k in ("office", "table", "text")}}.items()
)
FRAME = '<draw:frame><draw:image xlink:href="Pictures/a.png"/></draw:frame>'


def opendocument(kind, body):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "content.xml",
            f'<office:document-content {SPACES} xmlns:xlink="http://www.w3.org/1999/xlink"><office:body>'
            f"<office:{kind}>{body}</office:{kind}></office:body></office:document-content>",
        )
        archive.writestr("Pictures/a.png", png())
    return data.getvalue()


def report():
    """Two chapters. The figure stands in the first one, between two paragraphs."""
    return opendocument(
        "text",
        '<text:h text:outline-level="1">Waterworks</text:h><text:p>Demand rose in summer.</text:p>'
        f"<text:p>{FRAME}</text:p><text:p>The council decides in March.</text:p>"
        '<text:h text:outline-level="2">Costs</text:h><text:p>The valve costs little.</text:p>',
    )


def pdf(pages):
    """A PDF whose pages have a heading, a paragraph and, where asked, a figure below them."""
    image = picture((600, 240))
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"",
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        b"<</Type/XObject/Subtype/Image/Width 600/Height 240/ColorSpace/DeviceRGB/BitsPerComponent 8"
        b"/Filter/FlateDecode/Length %d>>stream\n%s\nendstream"
        % (len(data := zlib.compress(image.tobytes())), data),
    ]
    kids = []
    for title, words, shown in pages:
        content = f"BT /B 18 Tf 72 740 Td ({title}) Tj ET\n"
        for n, line in enumerate(words):
            content += f"BT /R 11 Tf 72 {700 - 14 * n} Td ({line}) Tj ET\n"
        if shown:
            content += "q 300 0 0 120 72 400 cm /I Do Q\n"
        kids.append(f"{len(objects) + 1} 0 R")
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {len(objects) + 2} 0 R/Resources"
            "<</Font<</B 3 0 R/R 4 0 R>>/XObject<</I 5 0 R>>>>>>".encode()
        )
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(content), content.encode()))
    objects[1] = f"<</Type/Pages/Kids[{' '.join(kids)}]/Count {len(kids)}>>".encode()
    out, places = bytearray(b"%PDF-1.7\n"), []
    for n, body in enumerate(objects, 1):
        places.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % place for place in places)
    out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, start)
    return bytes(out)


WORDS = (
    "The waterworks supplied four districts in the year. Demand rose in summer, when the",
    "pumps in the northern hall ran without a break for nine weeks, and fell in autumn.",
    "The council will decide in March whether a second main valve is built.",
)


def headings(doc):
    blocks = doc.to_dict()["blocks"]
    return [
        (b["level"], doc.content[b["start"] : b["end"]].lstrip("# "))
        for b in blocks
        if b["kind"] == "heading"
    ]


def test_the_title_of_a_figure_heads_nothing_but_its_figure():
    doc = doctwill.load_bytes("report.odt", report(), ocr=Reader())
    assert headings(doc) == [(1, "Waterworks"), (2, "Costs")]
    # The words of the title stay, first in the text of the figure, and no line of the text is a heading.
    shown = [b for b in doc.to_dict()["blocks"] if b.get("reading") == 0]
    assert doc.content[shown[0]["start"] : shown[0]["end"]] == f"**{TITLE}**" and shown[0]["kind"] == "text"
    assert f"# {TITLE}" not in doc.content
    assert doc.to_dict()["tables"][0]["headers"] == ["Quarter", "Thousand cubic metres"]


LONG = (
    "# Water use by station, 2025\n\nCubic metres\n\n| Station | January | February |\n|---|---|---|\n"
    + "\n".join(f"| Station {n} | {n * 7} | {n * 9} |" for n in range(1, 31))
    + "\n\nSource: town works"
)


@pytest.mark.parametrize("fmt", ["odt", "pdf"])
def test_the_text_behind_a_figure_stays_in_its_own_section(tmp_path, fmt):
    path = tmp_path / f"report.{fmt}"
    words = ("The council decides in March.", "The valve costs little.")
    pages = [("Waterworks", WORDS, True), ("Costs", words, False)]
    path.write_bytes(report() if fmt == "odt" else pdf(pages))
    (document,) = doctwill.ingest(path, ocr=Reader(LONG), chunk_size=150)
    rows = 0
    for passage, packet in document.records():
        # The title of the figure heads no text of the document,
        assert packet["context"] and set(packet["context"]) <= {"Waterworks", "Costs"}
        if "The council decides" in passage or "The valve costs" in passage:
            assert "Water use" not in passage and "Costs" in passage
        # and each part of the table in the figure says what it is about.
        if "| Station " in packet["text"]:
            rows += 1
            assert "Water use by station, 2025" in passage
            (title,) = (node for node in packet["context_nodes"] if node["signal"] == "caption")
            assert title["title"] == "**Water use by station, 2025**" and title["source"]["reading"] == 0
    assert rows > 2


def test_a_figure_at_the_end_of_a_pdf_page_does_not_head_the_next_page():
    data = pdf([("Waterworks", WORDS, True), ("Costs", WORDS[::-1], False)])
    doc = doctwill.load_bytes("report.pdf", data, ocr=Reader())
    assert [words for _, words in headings(doc)] == ["Waterworks", "Costs"]
    assert f"**{TITLE}**" in doc.content
    plain = doctwill.load_bytes("report.pdf", data)
    assert headings(plain) == headings(doc)


def test_a_figure_in_a_sheet_leaves_the_rows_below_it_to_their_sheet():
    row = "<table:table-row><table:table-cell><text:p>{}</text:p></table:table-cell></table:table-row>"
    shown = f"<table:table-row><table:table-cell>{FRAME}</table:table-cell></table:table-row>"
    sheets = "".join(
        f'<table:table table:name="{name}">{row.format(words)}{figure}</table:table>'
        for name, words, figure in (("Use", "Rent", shown), ("Cost", "Heat", ""))
    )
    data = opendocument("spreadsheet", sheets)
    doc, plain = (doctwill.load_bytes("book.ods", data, ocr=ocr) for ocr in (Reader(), None))
    assert headings(doc) == headings(plain) and f"**{TITLE}**" in doc.content


def test_a_page_that_is_a_scan_and_a_picture_file_keep_their_headings():
    # Here the picture is the document, or a page of it: its headings are those of the document.
    scan = doctwill.load_bytes("page.png", png(), ocr=Reader())
    assert headings(scan) == [(1, TITLE)]
    w, h = picture().size
    content = f"q {w} 0 0 {h} 0 0 cm /I Do Q".encode()
    data = zlib.compress(picture().tobytes())
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 {w} {h}]/Contents 4 0 R/Resources<</XObject<</I 5 0 R>>>>>>".encode(),
        b"<</Length %d>>stream\n%s\nendstream" % (len(content), content),
        b"<</Type/XObject/Subtype/Image/Width %d/Height %d/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter"
        b"/FlateDecode/Length %d>>stream\n%s\nendstream" % (w, h, len(data), data),
    ]
    out = bytearray(b"%PDF-1.7\n")
    for n, body in enumerate(objects, 1):
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    out += b"trailer\n<</Size 6/Root 1 0 R>>\n%%EOF\n"
    page = doctwill.load_bytes("scan.pdf", bytes(out), ocr=Reader())
    assert page.to_dict()["readings"][0]["object"] == "page" and headings(page) == [(1, TITLE)]


@pytest.mark.parametrize(
    ("line", "shown"),
    [
        ("## **Water** use ##", "**Water use**"),
        ("# Costs of C# and F#", "**Costs of C# and F#**"),
        ("#", None),
        ("### ", None),
        ("#5 bolts", "#5 bolts"),
    ],
)
def test_marks_around_a_title_do_not_double(line, shown):
    doc = doctwill.load_bytes("report.odt", report(), ocr=Reader(f"{line}\n\nEnd of the figure"))
    texts = [doc.content[b["start"] : b["end"]] for b in doc.to_dict()["blocks"] if b.get("reading") == 0]
    assert texts == [*([shown] if shown else []), "End of the figure"]


@pytest.mark.parametrize("size", [12, 16, 24])
def test_words_printed_over_a_picture_make_no_heading_of_the_title_in_it(size):
    data = zlib.compress(picture((600, 240)).tobytes())
    lines = [(18, 740, "Waterworks"), *((11, 700 - 14 * k, line) for k, line in enumerate(WORDS))]
    lines += [(size, 405, "Harbour"), *((11, 340 - 14 * k, line) for k, line in enumerate(WORDS))]
    content = "q 300 0 0 120 72 400 cm /I Do Q\n" + "".join(
        f"BT /{'R' if points == 11 else 'B'} {points} Tf 90 {y} Td ({line}) Tj ET\n"
        for points, y, line in lines
    )
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources"
            b"<</Font<</B 5 0 R/R 6 0 R>>/XObject<</I 7 0 R>>>>>>"
        ),
        b"<</Length %d>>stream\n%s\nendstream" % (len(content), content.encode()),
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        b"<</Type/XObject/Subtype/Image/Width 600/Height 240/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter"
        b"/FlateDecode/Length %d>>stream\n%s\nendstream" % (len(data), data),
    ]
    file = bytearray(b"%PDF-1.7\n")
    for n, body in enumerate(objects, 1):
        file += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    file += b"trailer\n<</Size 8/Root 1 0 R>>\n%%EOF\n"
    doc = doctwill.load_bytes("page.pdf", bytes(file), ocr=Reader("# Water use\n\nTwo pumps"))
    plain = doctwill.load_bytes("page.pdf", bytes(file))
    assert "**Water use**" in doc.content and headings(doc) == headings(plain)
