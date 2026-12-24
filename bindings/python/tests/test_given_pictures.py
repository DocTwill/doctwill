"""The pictures of a document for a caller who reads them in a way of their own: as OCR would get them, in every format,
each once, with all its places and with a sign in the text where it stands. Without the option nothing changes."""

import base64
import hashlib
import io
import json
import re

import doctwill
import pytest
from test_ocr_objects import Reader, frame, message, opendocument, scan

Image = pytest.importorskip("PIL.Image")
SIGN = re.compile(r"!\[([^\]]*)\]\((img-[0-9a-f]{12})\.png\)")


def given(name, data, **options):
    """The document with its pictures. What holds for every format is asked here."""
    doc = doctwill.load_bytes(name, data, extract_images=True, **options)
    plain = doctwill.load_bytes(name, data, **options)
    assert plain.images == [] and "img-" not in plain.content
    text = doc.content.encode()
    blocks = doc.blocks
    for image in doc.images:
        file = base64.b64decode(image["data"])
        picture = Image.open(io.BytesIO(file))
        assert picture.format == "PNG" and picture.mode in ("RGB", "L", "1")
        assert picture.size == (image["width"], image["height"])
        assert hashlib.sha256(file).hexdigest() == image["sha256"] and image["media_type"] == "image/png"
        assert image["source"] == image["places"][0]["source"]
        for place in image["places"]:
            if "skip" not in image:
                block = blocks[place["block"]]
                assert f"({image['id']}.png)" in text[block["start"] : block["end"]].decode()
    # They are what OCR is asked for, by the same names.
    reader = Reader()
    read = doctwill.load_bytes(name, data, ocr=reader, **options).readings
    asked = {"img-" + one["sha256"][:12] for one in read if one["status"] == "read"}
    assert {image["id"] for image in doc.images if "skip" not in image} == asked
    return doc


def signs(text):
    return SIGN.findall(text)


def word(files, table=False):
    document = pytest.importorskip("docx").Document()
    document.add_paragraph("The first pump")
    for words, file in files:
        shape = document.add_picture(io.BytesIO(file), width=914400)
        shape._inline.docPr.set("descr", words)
        document.add_paragraph("Figure 1: A pump in the harbour")
    if table:
        grid = document.add_table(2, 2)
        grid.cell(0, 0).text, grid.cell(0, 1).text, grid.cell(1, 1).text = "Picture", "Name", "Pump 3"
        run = grid.cell(1, 0).paragraphs[0].add_run()
        shape = run.add_picture(io.BytesIO(files[0][1]), width=914400)
        shape._inline.docPr.set("descr", files[0][0])
    document.save(out := io.BytesIO())
    return out.getvalue()


def test_a_word_file_gives_each_picture_once_with_its_places():
    doc = given("pumps.docx", word([("A red pump", scan("PUMP 1")), ("", scan("PUMP 2"))], table=True))
    first, second = doc.images
    assert signs(doc.content) == [
        ("A red pump", first["id"]),
        ("", second["id"]),
        ("A red pump", first["id"]),
    ]
    # The sign has the words that describe it, and stands in the cell of its picture.
    assert f"| ![A red pump]({first['id']}.png) | Pump 3 |" in doc.content
    assert doc.content.count("A red pump") == 2
    assert [place["alt"] for place in first["places"]] == ["A red pump"] * 2 and "alt" not in second[
        "places"
    ][0]
    assert first["places"][0]["caption"] == "Figure 1: A pump in the harbour"
    assert first["object"] == "picture" and (first["width"], first["height"]) == (420, 160)
    # The same picture has the same name in every run and format.
    page = (
        f'<p>Text</p><img alt="Pump" src="data:image/png;base64,{base64.b64encode(scan("PUMP 1")).decode()}">'
    )
    assert [image["id"] for image in given("page.html", page.encode()).images] == [first["id"]]


def page_of(*pictures):
    """A web page with pictures between its paragraphs."""
    image = '<img alt="{}" src="data:image/png;base64,{}">'
    parts = [f"<p>Line {n}</p>" + image.format(*pair) for n, pair in enumerate(pictures)]
    return ("<h1>Harbour</h1>" + "".join(parts) + "<p>Last line</p>").encode()


def coded(file):
    return base64.b64encode(file).decode()


def test_a_web_page_gives_the_pictures_that_are_written_into_it():
    file = coded(scan("PAGE"))
    doc = given("page.html", page_of(("A crane", file), ("", file)))
    (image,) = doc.images
    name = image["id"]
    assert signs(doc.content) == [("A crane", name), ("", name)] and len(image["places"]) == 2
    assert re.sub(r"\s+", " ", doc.content) == (
        f"# Harbour Line 0 ![A crane]({name}.png) Line 1 ![]({name}.png) Last line"
    )
    # One from another address stays where it is, and nobody opens it.
    far = b'<p>Text</p><img alt="Logo" src="http://127.0.0.1:9/logo.png">'
    doc = given("page.html", far)
    assert doc.images == [] and doc.content == doctwill.load_bytes("page.html", far).content


def test_a_text_a_deck_and_a_sheet_of_opendocument_give_theirs():
    box = frame("Pictures/a.png").replace("</draw:frame>", "<svg:title>A crane</svg:title></draw:frame>")
    pictures = {"Pictures/a.png": scan("ODF")}
    doc = given(
        "a.odt", opendocument("odt", f"<text:p>Before {box}</text:p><text:p>After</text:p>", pictures)
    )
    (image,) = doc.images
    assert doc.content == f"Before\n\n![A crane]({image['id']}.png)\n\nAfter"
    pages = f'<draw:page draw:name="One"><draw:frame><draw:text-box><text:p>Title</text:p></draw:text-box></draw:frame></draw:page><draw:page draw:name="Two">{box}</draw:page>'
    doc = given("a.odp", opendocument("odp", pages, pictures))
    assert doc.images[0]["source"] == {"type": "slide", "slide": 2}
    assert doc.content.count("A crane") == 1 and signs(doc.content) == [("A crane", image["id"])]
    rows = f'<table:table table:name="Costs"><table:table-row><table:table-cell><text:p>Item</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell>{box}</table:table-cell></table:table-row></table:table>'
    doc = given("a.ods", opendocument("ods", rows, pictures))
    assert doc.images[0]["source"] == {"type": "sheet", "sheet": "Costs", "row": 2}
    assert signs(doc.content) == [("A crane", image["id"])] and doc.content.count("A crane") == 1
    # One that is written into the file itself
    body = f"<text:p><draw:frame><draw:image><office:binary-data>{coded(scan('ODF'))}</office:binary-data></draw:image></draw:frame></text:p>"
    assert [one["id"] for one in given("a.odt", opendocument("odt", body)).images] == [image["id"]]


def test_an_rtf_file_gives_its_pictures_with_their_words():
    file, old = scan("RTF").hex(), scan("OLD COPY").hex()
    words = r"{\*\picprop{\sp{\sn wzDescription}{\sv A crane}}}"
    rtf = (
        r"{\rtf1\ansi Before\par {\*\shppict{\pict" + words + r"\pngblip " + file + r"}}"
        r"{\nonshppict{\pict\wmetafile8 " + old + r"}}\par After\par}"
    )
    doc = given("a.rtf", rtf.encode())
    (image,) = doc.images
    assert doc.content == f"Before\n\n![A crane]({image['id']}.png)\n\nAfter"


def test_a_mail_gives_the_pictures_in_it_and_attached_to_it():
    doc = given("mail.eml", message())
    assert len(doc.images) == 3 and len(signs(doc.content)) == 3
    assert "See the scan" in doc.content and "Attachments: scan.png, data.bin" in doc.content


def test_a_deck_gives_its_pictures_beside_their_text():
    from test_pictures_beyond_limits import pptx

    deck = pptx([scan("SLIDE"), scan("SLIDE")])
    doc = given("deck.pptx", deck)
    (image,) = doc.images
    assert [place["source"]["slide"] for place in image["places"]] == [1, 2]
    (item,) = doctwill.ingest([io.BytesIO(deck)], extract_images=True)
    (image,) = item.images
    # The layout knows where on the slide it stands: one inch from the left, two from the top, one wide.
    assert [place["bbox_pt"] for place in image["places"]] == [[72.0, 144.0, 144.0, 216.0]] * 2


def test_a_worksheet_gives_its_pictures_by_their_cells():
    from test_pictures_beyond_limits import xlsx

    book = xlsx([scan("SHEET"), scan("SHEET 2"), scan("SHEET")])
    doc = given("book.xlsx", book)
    first, second = doc.images
    cells = [(place["source"]["row"], place["source"]["column"]) for place in first["places"]]
    assert cells == [(1, 3), (11, 3)] and second["source"] == {
        "type": "cell",
        "sheet": "Sheet",
        "row": 6,
        "column": 3,
    }
    (item,) = doctwill.ingest([io.BytesIO(book)], extract_images=True)
    assert {image["id"] for image in item.images} == {first["id"], second["id"]}
    # The rows beside a picture say what it shows, so their passage names it too.
    rows = next(chunk for chunk in item.chunks if "Step 1" in chunk["text"])
    assert rows["images"] == [first["id"], second["id"]]
    assert all(image["passages"] for image in item.images)


def test_a_pdf_gives_its_pictures_with_their_boxes_and_a_scan_as_a_page():
    from test_pictures_beyond_limits import pdf

    file = pdf([scan("IN A PDF")])
    doc = given("a.pdf", file)
    (image,) = doc.images
    (place,) = image["places"]
    left, top, right, bottom = place["bbox_pt"]
    assert (round(left), round(right - left), round(bottom - top)) == (100, 200, 200)
    assert place["source"] == {"type": "page", "page": 1} and image["object"] == "picture"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    sheet = canvas.Canvas(out := io.BytesIO(), pagesize=(420, 160))
    sheet.drawImage(ImageReader(io.BytesIO(scan("SCANNED"))), 0, 0, 420, 160)
    sheet.save()
    doc = given("scan.pdf", out.getvalue())
    (image,) = doc.images
    assert image["object"] == "page" and signs(doc.content) == [("", image["id"])]
    assert any("OCR may be required" in warning for warning in doc.warnings)


def test_a_logo_on_a_scan_with_its_text_is_given_where_it_stands_again():
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    logo, sheet = (ImageReader(io.BytesIO(scan(text))) for text in ("LOGO", "SCANNED"))
    page = canvas.Canvas(out := io.BytesIO(), pagesize=(420, 300))
    for number in (1, 2):
        if number == 1:
            page.drawImage(sheet, 0, 0, 420, 300)
        for line in range(8):
            page.drawString(
                20, 200 - 18 * line, f"Page {number}, line {line}: the boats left the harbour early."
            )
        page.drawImage(logo, 20, 230, 126, 48)
        page.showPage()
    page.save()
    doc = given("a.pdf", out.getvalue())
    # The scan is covered by the native lines. The logo above them is
    # independent, so it is read once and cited at both of its placements.
    (shown,) = [image for image in doc.images if "skip" not in image]
    assert [p["source"]["page"] for p in shown["places"]] == [1, 2]
    assert [image["skip"] for image in doc.images if "skip" in image] == ["the text has what it shows"]


@pytest.mark.parametrize("full", [False, True])
@pytest.mark.parametrize("overlap", [False, True])
def test_a_pdf_background_only_skips_pictures_with_a_text_layer(full, overlap):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    sheet = ImageReader(io.BytesIO(scan("PAPER", (400, 320))))
    chart = ImageReader(io.BytesIO(scan("DEPTH 52", (250, 100))))
    page = canvas.Canvas(out := io.BytesIO(), pagesize=(420, 400))
    if full:
        page.drawImage(sheet, 0, 0, 420, 400)
    page.drawImage(chart, 35, 280, 150, 60)
    for line in range(9):
        page.drawString(20, 225 - 18 * line, f"Line {line} gives the depth of the water near the dock.")
    if overlap:
        page.setFont("Helvetica", 8)
        page.drawString(40, 310, "Depth in metres at low tide")
    page.save()
    data = out.getvalue()
    reader = Reader()
    doc = doctwill.load_bytes("plot.pdf", data, ocr=reader)
    # The special case only applies when there is a page-sized background.
    count = int(not (full and overlap))
    assert len(reader.seen) == count and doc.content.count("PICTURE 1") == count
    if count:
        assert Image.open(io.BytesIO(reader.seen[0])).size == (250, 100)
    assert "near the dock" in doc.content
    estimate = doctwill.load_bytes("plot.pdf", data, estimate_ocr=True)
    assert estimate.metadata["ocr_candidates"] == count
    (item,) = doctwill.ingest([io.BytesIO(data)], ocr=Reader(), extract_images=True)
    assert sum("PICTURE 1" in c["text"] for c in item.chunks) == count


def test_a_scan_in_multiple_strips_keeps_its_single_text_layer():
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    page = canvas.Canvas(out := io.BytesIO(), pagesize=(420, 400))
    for i in range(4):
        band = ImageReader(io.BytesIO(scan(f"SCAN {i}", (420, 100))))
        page.drawImage(band, 0, 100 * i, 420, 100)
    for i in range(9):
        page.drawString(12, 370 - 18 * i, f"Line {i} is the readable text of the original image.")
    page.save()
    reader = Reader()
    doc = doctwill.load_bytes("strips.pdf", out.getvalue(), ocr=reader)
    assert not reader.seen and "Line 8" in doc.content
    assert (
        doctwill.load_bytes("strips.pdf", out.getvalue(), estimate_ocr=True).metadata["ocr_candidates"] == 0
    )


def test_a_file_that_is_a_picture_gives_itself():
    doc = given("a.png", scan("FILE"))
    (image,) = doc.images
    assert image["object"] == "file" and doc.content == f"![]({image['id']}.png)"
    pages = [Image.new("RGB", (300, 200), "white") for _ in range(3)]
    for number, picture in enumerate(pages):
        pytest.importorskip("PIL.ImageDraw").Draw(picture).text(
            (9, 9), f"SHEET {number}", fill="black", font_size=40
        )
    pages[0].save(out := io.BytesIO(), "TIFF", save_all=True, append_images=pages[1:])
    doc = given("a.tif", out.getvalue())
    assert [image["places"][0]["frame"] for image in doc.images] == [1, 2, 3]


def test_a_picture_in_which_nothing_can_be_text_has_no_sign():
    small = Image.new("RGB", (20, 20), "red")
    small.save(out := io.BytesIO(), "PNG")
    doc = given("page.html", page_of(("Bullet", coded(out.getvalue()))))
    (image,) = doc.images
    assert (
        "narrower than 48 pixels" in image["skip"] and "img-" not in doc.content and "Bullet" in doc.content
    )
    # As with OCR, somebody can ask for small ones too.
    small = Image.new("RGB", (40, 30), "white")
    pytest.importorskip("PIL.ImageDraw").Draw(small).text((4, 8), "No 7", fill="black")
    small.save(out := io.BytesIO(), "PNG")
    page = page_of(("Bullet", coded(out.getvalue())))
    assert "skip" in given("page.html", page).images[0]
    doc = given("page.html", page, force_ocr=True)
    assert "skip" not in doc.images[0] and signs(doc.content) == [("Bullet", doc.images[0]["id"])]


def test_each_passage_names_its_pictures_and_holds_none(tmp_path):
    path = tmp_path / "pumps.docx"
    path.write_bytes(word([("A red pump", scan("PUMP 1")), ("", scan("PUMP 2"))]))
    (item,) = doctwill.ingest(path, extract_images=True)
    known = {image["id"]: image for image in item.images}
    assert len(known) == 2 and item.status == "ok"
    for chunk in item.chunks:
        assert chunk.get("images", []) == [name for _, name in signs(chunk["text"])]
        for name in chunk.get("images", ()):
            assert chunk["id"] in known[name]["passages"]
        assert "iVBOR" not in json.dumps(chunk)
        # No question asks for an id, and what describes a picture is a word to search for.
        assert not any("img-" in unit["text"] for unit in chunk.units)
        assert not any("img-" in text for text, _ in item.records())
    assert any("A red pump" in unit["text"] for chunk in item.chunks for unit in chunk.units)
    assert any("img-" in unit["excerpt"] for chunk in item.chunks for unit in chunk.units)


def test_convert_gives_them_in_json_and_beside_the_chunks(tmp_path):
    path = tmp_path / "pumps.docx"
    path.write_bytes(word([("A red pump", scan("PUMP 1"))]))
    (image,) = doctwill.load(path, extract_images=True).images
    assert json.loads(doctwill.convert(path, to="json", extract_images=True))["images"] == [image]
    chunks = doctwill.convert(path, to="chunks", extract_images=True)
    assert [one["id"] for one in chunks.images] == [image["id"]] and isinstance(chunks, list)
    assert chunks[0]["packet"]["images"] == [image["id"]] and "iVBOR" not in json.dumps(chunks)
    (result,) = doctwill.convert_all([path], to="chunks", extract_images=True)
    assert [one["id"] for one in result.output.images] == [image["id"]]
    for output in ("markdown", "html"):
        with pytest.raises(ValueError, match="extract_images needs"):
            doctwill.convert(path, to=output, extract_images=True)
    # A page made of the document asks for the picture by its name.
    html = doctwill.load(path, extract_images=True).render("html")
    assert f'src="{image["id"]}.png"' in html and 'alt="A red pump"' in html


def test_a_picture_that_nobody_gets_is_named():
    body = f"<text:p>Plan</text:p><text:p>{frame('http://127.0.0.1:9/plan.png')}</text:p>"
    doc = doctwill.load_bytes("a.odt", opendocument("odt", body), extract_images=True)
    (warning,) = doc.warnings
    assert warning.startswith("Left out 1 picture: element ") and "http://127.0.0.1:9/plan.png" in warning
    assert doc.content == "Plan" and doc.images == []


def test_with_ocr_the_pictures_and_their_text_stand_together():
    reader = Reader()
    data = opendocument(
        "odt", f"<text:p>Before {frame('Pictures/a.png')}</text:p>", {"Pictures/a.png": scan("ODF")}
    )
    doc = doctwill.load_bytes("a.odt", data, extract_images=True, ocr=reader)
    ((_, name),) = signs(doc.content)
    assert doc.content == f"Before\n\n![]({name}.png)\n\nPICTURE 1" and len(reader.seen) == 1
    assert doc.images[0]["id"] == name == "img-" + doc.readings[0]["sha256"][:12]


def test_the_option_off_changes_nothing(tmp_path):
    path = tmp_path / "pumps.docx"
    path.write_bytes(word([("A red pump", scan("PUMP 1"))], table=True))
    plain = doctwill.load(path)
    assert "A red pump" in plain.content and "img-" not in json.dumps(plain.to_dict())
    (item,) = doctwill.ingest(path)
    assert item.images == [] and not any("images" in chunk for chunk in item.chunks)
    assert type(doctwill.convert(path, to="chunks")) is list
