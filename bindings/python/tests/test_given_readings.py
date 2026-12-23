"""What a caller has read in the pictures of a document comes back with readings={id: text}: each text stands where its picture
does, like the answer of a recognizer, in every format, and nobody is asked."""

import io

import doctwill
import pytest
from test_given_pictures import coded, page_of, word
from test_ocr_objects import Reader, frame, message, opendocument, scan
from test_pictures_beyond_limits import docx, pdf, pptx, xlsx

LINES = "PUMP 3 RUNS\n\n| Load | Cost |\n| --- | --- |\n| 44 kg | 9 EUR |"


def read(name, data, text=LINES, **options):
    """The document with a text for each of its pictures, and their ids."""
    ids = [image["id"] for image in doctwill.load_bytes(name, data, extract_images=True).images]
    doc = doctwill.load_bytes(name, data, readings=dict.fromkeys(ids, text), **options)
    return doc, ids


FILES = {
    "steps.docx": lambda: docx([scan("A")]),
    "steps.pptx": lambda: pptx([scan("A")]),
    "steps.xlsx": lambda: xlsx([scan("A")]),
    "steps.pdf": lambda: pdf([scan("A")]),
    "page.html": lambda: page_of(("A crane", coded(scan("A")))),
    "mail.eml": message,
    "text.odt": lambda: opendocument(
        "odt",
        f"<text:p>Before {frame('Pictures/a.png')}</text:p><text:p>After</text:p>",
        {"Pictures/a.png": scan("A")},
    ),
    "text.rtf": lambda: (
        rb"{\rtf1\ansi Before\par {\pict\pngblip " + scan("A").hex().encode() + rb"}\par After\par}"
    ),
    "a.png": lambda: scan("A"),
}


@pytest.mark.parametrize("name", FILES)
def test_a_text_stands_where_its_picture_does(name):
    data = FILES[name]()
    doc, ids = read(name, data)
    plain = doctwill.load_bytes(name, data)
    assert ids and doc.images == [] and "img-" not in doc.content
    assert doc.content.count("PUMP 3 RUNS") == len(ids) and "44 kg" in doc.content
    # What stands there without it stays, but for the size of a file that is a picture.
    if name != "a.png":
        assert all(line in doc.content for line in plain.content.split("\n") if line.strip())
    assert [one["provider"] for one in doc.readings] == ["caller"] * len(ids)
    first = doc.readings[0]
    assert first["status"] == "read" and ids[0] == "img-" + first["sha256"][:12]
    blocks = doc.to_dict()["blocks"][first["start_block"] : first["end_block"]]
    assert blocks and all(block["reading"] == 0 for block in blocks)
    assert doc.metadata["ocr"]["supplied"] == len(ids) and doc.metadata["ocr"]["calls"] == 0
    # A recognizer that gives the same texts makes the same tables.
    assert [table["headers"] for table in doc.tables][-1] == ["Load", "Cost"]
    # The passages have it, and say that it was read from a picture.
    (item,) = doctwill.ingest(
        io.BytesIO(data) if name != "text.odt" else [io.BytesIO(data)], readings=dict.fromkeys(ids, LINES)
    )
    if item.format:
        chunks = [chunk for chunk in item.chunks if "PUMP 3 RUNS" in chunk["text"]]
        assert chunks and any("reading" in entry for chunk in chunks for entry in chunk["evidence"])
        assert item.metadata["ocr"]["supplied"] == len(ids) and item.readings


def test_the_whole_way_from_the_pictures_to_the_passages(tmp_path):
    path = tmp_path / "pumps.docx"
    path.write_bytes(word([("A red pump", scan("PUMP 1")), ("", scan("PUMP 2"))], table=True))
    (first,) = doctwill.ingest(path, extract_images=True)
    texts = {image["id"]: {"text": f"Read {n}", "model": "eyes"} for n, image in enumerate(first.images)}
    (item,) = doctwill.ingest(path, extract_images=True, readings=texts)
    text = "\n".join(chunk["text"] for chunk in item.chunks)
    # Sign and text stand together. A picture that comes again is told once.
    assert f"![A red pump]({first.images[0]['id']}.png)\nRead 0" in text.replace("\n\n", "\n")
    assert text.count("Read 0") == 1 and text.count("Read 1") == 1
    assert [one["status"] for one in item.readings] == ["read", "read", "repeat"]
    assert item.readings[0]["model"] == "eyes" and item.readings[2]["same_as"] == 0
    assert "Read 0" in doctwill.convert(path, readings=texts)
    chunks = doctwill.convert(path, to="chunks", readings=texts)
    assert any("Read 1" in chunk["text"] for chunk in chunks) and type(chunks) is list
    (result,) = doctwill.convert_all([path], readings=texts)
    assert "Read 0" in result.output


def test_a_scanned_page_becomes_text():
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    sheet = canvas.Canvas(out := io.BytesIO(), pagesize=(420, 160))
    for text in ("ONE", "TWO"):
        sheet.drawImage(ImageReader(io.BytesIO(scan(text))), 0, 0, 420, 160)
        sheet.showPage()
    sheet.save()
    doc, ids = read("scan.pdf", out.getvalue(), "# Harbour rules\n\nNo swimming.")
    assert len(ids) == 2 and doc.content.count("# Harbour rules") == 2
    # Nothing is left to read, so nobody is told to.
    assert not any("OCR" in warning for warning in doc.warnings)
    ids = [
        image["id"] for image in doctwill.load_bytes("scan.pdf", out.getvalue(), extract_images=True).images
    ]
    half = doctwill.load_bytes("scan.pdf", out.getvalue(), readings={ids[0]: "Page one"})
    assert half.content == "Page one" and any("page 2" in warning for warning in half.warnings)


def test_what_a_caller_says_beside_the_text_is_kept():
    data = page_of(("", coded(scan("A"))))
    (image,) = doctwill.load_bytes("a.html", data, extract_images=True).images
    answer = {
        "text": "Sales by month",
        "kind": "chart",
        "legibility": "clear",
        "model": "eyes",
        "confidence": 90,
    }
    doc = doctwill.load_bytes("a.html", data, readings={image["id"]: answer})
    (reading,) = doc.readings
    assert "Sales by month" in doc.content and reading["model"] == "eyes" and reading["confidence"] == 0.9
    assert (reading["kind"], reading["legibility"]) == ("chart", "clear")


def test_other_pictures_stay_as_they_are():
    data = word([("A red pump", scan("PUMP 1")), ("A blue pump", scan("PUMP 2"))])
    plain = doctwill.load_bytes("a.docx", data)
    # An id that no picture has changes nothing: one dictionary can serve many files.
    assert (
        doctwill.load_bytes("a.docx", data, readings={"img-000000000000": "Nothing"}).to_dict()
        == plain.to_dict()
    )
    assert doctwill.load_bytes("a.docx", data, readings={}).to_dict() == plain.to_dict()
    ids = [image["id"] for image in doctwill.load_bytes("a.docx", data, extract_images=True).images]
    doc = doctwill.load_bytes("a.docx", data, readings={ids[1]: "Read"})
    assert "A red pump" in doc.content and doc.content.count("Read") == 1
    # The name of its file in the text does as well.
    assert doctwill.load_bytes("a.docx", data, readings={ids[1] + ".png": "Read"}).content == doc.content


def test_an_object_in_a_deck_keeps_its_one_sign():
    from test_hidden_pictures import shown
    from test_ppt_charts import Thing, deck, stands

    slides = [("Sales", False, [stands(1, picture=1)])]
    data = deck(Thing("Word.Document.8", b""), slides=slides, pictures=[shown(1)])
    plain = doctwill.load_bytes("deck.ppt", data)
    assert plain.content.count("<!-- picture") == 1 and "Embedded" in plain.content
    for readings in ({}, {"img-000000000000": "Nothing"}):
        assert doctwill.load_bytes("deck.ppt", data, readings=readings).to_dict() == plain.to_dict()
    # Who gets the picture has the name of the object in its sign.
    doc = doctwill.load_bytes("deck.ppt", data, extract_images=True)
    (image,) = doc.images
    assert doc.content.count("Embedded") == 1 and f"({image['id']}.png)" in doc.content


def test_a_text_stands_for_the_words_that_a_drawing_tells_itself():
    from test_metafile_text import emf, font, run
    from test_metafile_text import word as drawings

    data = drawings(("emf", emf(font(1, 40), run(10, 80, "OWN WORDS", 20))))
    plain = doctwill.load_bytes("a.docx", data)
    (image,) = doctwill.load_bytes("a.docx", data, extract_images=True).images
    assert plain.content.count("OWN WORDS") == 1 and "skip" not in image
    doc = doctwill.load_bytes("a.docx", data, readings={image["id"]: "Read by hand"})
    assert "Read by hand" in doc.content and "OWN WORDS" not in doc.content


@pytest.mark.parametrize("name", FILES)
def test_a_text_for_another_picture_changes_nothing(name):
    data = FILES[name]()
    plain = doctwill.load_bytes(name, data, include_table_cells=True).to_dict()
    for readings in ({}, {"img-000000000000": "Nothing"}):
        assert doctwill.load_bytes(name, data, include_table_cells=True, readings=readings).to_dict() == plain


def test_a_recognizer_is_not_asked_for_what_is_read():
    data = docx([scan("A"), scan("B")])
    ids = [image["id"] for image in doctwill.load_bytes("a.docx", data, extract_images=True).images]
    reader = Reader()
    doc = doctwill.load_bytes("a.docx", data, ocr=reader, readings={ids[0]: "By hand"})
    assert len(reader.seen) == 1 and "By hand" in doc.content and "PICTURE 1" in doc.content
    assert [one["provider"] for one in doc.readings] == ["caller", "stand-in"]
    assert doc.metadata["ocr"]["supplied"] == 1


@pytest.mark.parametrize(
    "readings", [{"picture 1": "Text"}, {"img-123": "Text"}, {7: "Text"}, {"img-3f9c2a81b04d": 7}]
)
def test_a_wrong_dictionary_is_refused(readings, tmp_path):
    path = tmp_path / "a.txt"
    path.write_text("Text")
    for call in (doctwill.load, doctwill.convert, lambda *a, **k: list(doctwill.ingest(*a, **k))):
        with pytest.raises(ValueError, match="readings takes"):
            call(path, readings=readings)


def test_a_text_is_data():
    # Neither a sign of a picture nor markup in it does anything.
    text = "![x](http://127.0.0.1:9/a.png) <script>alert(1)</script>"
    doc, _ = read("page.html", page_of(("", coded(scan("A")))), text)
    page = doc.render("html")
    assert "<script>" not in page and "<img" not in page and doc.images == []
