"""Text that a metafile picture in a Word or PowerPoint file draws itself, read without OCR.

An EMF or WMF holds its characters in its text records, and Office for Mac keeps a PDF of the same picture beside
them. Either is the file's own text, so it needs no recognizer. Runs that do not say which characters they draw,
and runs nobody could see, stay out.
"""

import gzip
import io
import re
import struct
import time
import zipfile

import doctwill
import docx
import pptx
import pytest
from PIL import Image


def pack(fmt, *args):
    return struct.pack("<" + fmt, *args)


def emr(kind, data=b""):
    data += bytes(-len(data) % 4)
    return pack("II", kind, 8 + len(data)) + data


def emf(*records):
    """A drawing of 320 by 160 pixels; its logical units are pixels."""
    body = b"".join(records) + emr(14, pack("III", 0, 16, 20))
    head = pack(
        "4i4i4sIIIHHIII4i",
        *(0, 0, 319, 159, 0, 0, 8467, 4233),
        b" EMF",
        0x10000,
        88 + len(body),
        len(records) + 2,
        12,
        *(0, 0, 0, 0, 960, 960, 254, 254),
    )
    return emr(1, head) + body


def font(handle, height, name="Arial", charset=0):
    face = name.encode("utf-16-le").ljust(64, b"\0")
    logfont = pack("5i8B", -height, 0, 0, 0, 400, 0, 0, 0, charset, 0, 0, 0, 0) + face
    return emr(82, pack("I", handle) + logfont) + emr(37, pack("I", handle))


def run(x, y, text, width=10, options=0):
    """One EMR_EXTTEXTOUTW, each letter `width` pixels wide."""
    raw = text.encode("utf-16-le")
    raw += bytes(-len(raw) % 4)
    advances = pack(f"{len(text)}I", *([width] * len(text)))
    head = pack(
        "4iIffiiIII4iI", 0, 0, 319, 159, 1, 1.0, 1.0, x, y, len(text), 76, options, 0, 0, 0, 0, 76 + len(raw)
    )
    return emr(84, head + raw + advances)


def ink(colour):
    return emr(24, pack("I", colour))


def box(left, top, right, bottom, brush=0x80000004):
    """A rectangle filled with a stock brush: black, or white with 0x80000000."""
    return emr(37, pack("I", brush)) + emr(43, pack("4i", left, top, right, bottom))


def picture(width):
    out = io.BytesIO()
    Image.new("RGB", (width, 3), (width % 256, 9, 9)).save(out, "PNG")
    return out.getvalue()


def swapped(package, drawings, folder):
    """The package with its PNG pictures replaced, in order, by the metafiles `drawings`."""
    out = io.BytesIO()
    names = {}
    with zipfile.ZipFile(io.BytesIO(package)) as old:
        media = sorted(n for n in old.namelist() if n.startswith(f"{folder}/media/") and n.endswith(".png"))
        assert len(media) == len(drawings)
        for name, (suffix, _) in zip(media, drawings, strict=True):
            names[name.rsplit("/", 1)[1]] = name.rsplit("/", 1)[1][:-3] + suffix
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
            for item in old.infolist():
                data = old.read(item)
                if item.filename in media:
                    suffix, data = drawings[media.index(item.filename)]
                    new.writestr(item.filename[:-3] + suffix, data)
                    continue
                if item.filename.endswith(".rels"):
                    for before, after in names.items():
                        data = data.replace(before.encode(), after.encode())
                if item.filename == "[Content_Types].xml":
                    data = data.replace(
                        b"</Types>",
                        b'<Default Extension="emf" ContentType="image/x-emf"/>'
                        b'<Default Extension="wmf" ContentType="image/x-wmf"/></Types>',
                    )
                new.writestr(item, data)
    return out.getvalue()


def word(*drawings):
    file = docx.Document()
    file.add_paragraph("Before the drawing")
    for i, _ in enumerate(drawings):
        file.add_picture(io.BytesIO(picture(5 + i)))
    file.add_paragraph("After the drawing")
    out = io.BytesIO()
    file.save(out)
    return swapped(out.getvalue(), drawings, "word")


class Reader:
    def __init__(self):
        self.seen = []

    def recognize(self, picture, neighbors):
        self.seen.append(picture)
        return "OCR answer"


GROUPS = emf(
    font(1, 20),
    run(10, 20, "Gru"),
    run(40, 20, "ppe"),
    run(80, 20, "1"),
    run(10, 60, "Ida H"),
)


def test_the_text_of_a_metafile_in_a_word_file_is_read_without_ocr():
    data = word(("emf", GROUPS))
    doc = doctwill.load_bytes("plan.docx", data)
    assert "Before the drawing\n\nGruppe 1\nIda H\n\nAfter the drawing" in doc.content
    (reading,) = doc.to_dict()["readings"]
    assert reading["object"] == "picture" and reading["status"] == "read"
    assert (reading["provider"], reading["model"]) == ("file", "EMF text records")
    (block,) = [b for b in doc.to_dict()["blocks"] if b.get("reading") == 0]
    assert doc.content[block["start"] : block["end"]] == "Gruppe 1\nIda H"
    assert not doc.warnings and "incomplete" not in doc.metadata
    # A picture that is extracted still says its text.
    extracted = doctwill.load_bytes("plan.docx", data, extract_images=True)
    assert "Gruppe 1\nIda H" in extracted.content and len(extracted.images) == 1
    # With OCR the picture goes to the recognizer, as before.
    reader = Reader()
    doc = doctwill.load_bytes("plan.docx", data, ocr=reader)
    assert len(reader.seen) == 1 and "Gruppe" not in doc.content and "OCR answer" in doc.content


def test_an_exponent_in_a_drawing_stays_with_its_number(tmp_path):
    # Office draws it in smaller letters right behind the number, two fifths of a letter higher.
    large, small = font(1, 20), font(2, 13)
    drawing = emf(
        emr(22, pack("I", 24)),  # The places of the texts are those of their baselines.
        *(large, run(10, 40, "Load 10"), small, run(80, 32, "-6", 7), large, run(94, 40, " kg CO")),
        *(small, run(154, 43, "2", 7), large, run(161, 40, ", 1"), small, run(191, 32, "st", 7)),
        *(large, run(10, 90, "Costs 1,234"), small, run(120, 82, "2", 7)),
        *(large, run(10, 140, "10"), small, run(30, 127, "3", 7)),  # As on the axis of a chart
    )
    path = tmp_path / "plan.docx"
    path.write_bytes(word(("emf", drawing)))
    doc = doctwill.load(path)
    text = "Load 10<sup>-6</sup> kg CO<sub>2</sub>, 1st\nCosts 1,234<sup>2</sup>\n10<sup>3</sup>"
    (block,) = [b for b in doc.to_dict()["blocks"] if b.get("reading") == 0]
    assert doc.content[block["start"] : block["end"]] == text
    assert "Load 10⁻⁶ kg CO₂, 1st\nCosts 1,234²\n10³" in doctwill.convert(path, to="text")
    (item,) = doctwill.ingest(path)
    assert any("Load 10^-6 kg CO2, 1st" in packet["index_text"] for packet in item.chunks)


def test_a_picture_without_text_records_stays_a_picture():
    doc = doctwill.load_bytes("plan.docx", word(("emf", emf(box(10, 10, 100, 100)))))
    assert doc.content == "Before the drawing\n\nAfter the drawing"
    assert not doc.to_dict().get("readings")
    only = doctwill.load_bytes(
        "only.docx", swapped(only_pictures(), [("emf", emf(box(10, 10, 99, 99)))], "word")
    )
    assert only.warnings == ["No text in the document: only pictures. OCR may be required."]


def only_pictures():
    file = docx.Document()
    file.add_picture(io.BytesIO(picture(7)))
    out = io.BytesIO()
    file.save(out)
    return out.getvalue()


def test_runs_that_do_not_say_their_letters_or_cannot_be_seen_stay_out():
    drawing = emf(
        font(1, 20),
        run(10, 50, "zz", options=0x10),
        run(2000, 60, "secret-outside"),
        font(2, 20, "Symbol", 2),
        run(10, 80, "abc"),
        font(3, 20),
        box(0, 100, 319, 159),
        emr(18, pack("I", 1)),  # a transparent background: white letters on the black box
        ink(0xFFFFFF),
        run(10, 120, "On black"),
    )
    doc = doctwill.load_bytes("plan.docx", word(("emf", drawing)))
    assert "On black" in doc.content and "αβχ" in doc.content
    assert not [word for word in ("secret", "zz", "abc") if word in doc.content]
    assert doc.warnings == [
        "Left out 1 run of text in a picture: a symbol font or glyph numbers do not say which characters they draw."
    ]
    assert doc.metadata["incomplete"]


def test_a_picture_repeated_in_a_file_has_its_text_once():
    data = word(("emf", GROUPS), ("emf", GROUPS))
    doc = doctwill.load_bytes("plan.docx", data)
    assert doc.content.count("Gruppe 1") == 1
    first, again = doc.to_dict()["readings"]
    assert not doc.warnings
    assert first["status"] == "read" and again["status"] == "repeat" and again["same_as"] == 0


def test_pictures_of_one_length_are_told_apart_by_their_bytes():
    def label(text):
        return ("emf", emf(font(1, 20), run(10, 20, text)))

    assert len(label("Pump 1")[1]) == len(label("Tank 2")[1]) == len(label("      ")[1])
    pictures = (
        label("      "),
        label("Pump 1"),
        label("      "),
        label("Tank 2"),
        label("Pump 1"),
        label("Tank 2"),
    )
    doc = doctwill.load_bytes("plan.docx", word(*pictures))
    assert doc.content.count("Pump 1") == doc.content.count("Tank 2") == 1
    found = [(r["status"], r.get("same_as")) for r in doc.to_dict()["readings"]]
    assert found == [("read", None), ("read", None), ("repeat", 0), ("repeat", 1)]


def test_records_that_break_off_keep_the_text_before_them():
    broken = emr(84, pack("4iIffiiIII4iI", 0, 0, 319, 159, 1, 1.0, 1.0, 10, 90, 400, 76, 0, 0, 0, 0, 0, 0))
    doc = doctwill.load_bytes("plan.docx", word(("emf", emf(font(1, 20), run(10, 20, "Kept"), broken))))
    assert "Kept" in doc.content and doc.metadata["incomplete"]
    assert "The text of a picture ends early: the records could not be read to the end." in doc.warnings
    cut = emf(font(1, 20), run(10, 20, "Gone"))[:-30]
    doc = doctwill.load_bytes("plan.docx", word(("emf", cut)))
    assert "Gone" not in doc.content and not doc.to_dict().get("readings")


def wmf(*records):
    def record(kind, data=b""):
        data += bytes(len(data) % 2)
        return pack("IH", 3 + len(data) // 2, kind) + data

    body = [record(0x103, pack("H", 8)), record(0x20C, pack("hh", 160, 320))]
    body += [record(k, b) for k, b in records]
    body.append(record(0))
    longest = max(map(len, body)) // 2
    return pack("HHHIHIH", 1, 9, 0x300, 9 + sum(map(len, body)) // 2, 8, longest, 0) + b"".join(body)


def test_the_text_of_a_wmf_in_a_word_file_is_read():
    face = b"Arial".ljust(32, b"\0")
    text = b"Angle of Arrival"
    drawing = wmf(
        (0x02FB, pack("5h8B", -20, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0) + face),
        (0x012D, pack("H", 0)),
        (0x0521, pack("H", len(text)) + text + pack("hh", 40, 10)),
    )
    doc = doctwill.load_bytes("plan.docx", word(("wmf", drawing)))
    assert "Before the drawing\n\nAngle of Arrival\n\nAfter the drawing" in doc.content
    (reading,) = doc.to_dict()["readings"]
    assert reading["model"] == "WMF text records"


def one_page_pdf(text="", content=""):
    content = content or f"BT /F 14 Tf 20 60 Td ({text}) Tj ET"
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 100]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        f"<</Length {len(content)}>>stream\n{content}\nendstream",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    ]
    data, table = "%PDF-1.3\n", ""
    for n, body in enumerate(objects, 1):
        table += f"{len(data):010} 00000 n \n"
        data += f"{n} 0 obj\n{body}\nendobj\n"
    end = f"xref\n0 6\n0000000000 65535 f \n{table}trailer\n<</Size 6/Root 1 0 R>>\nstartxref\n{len(data)}\n%%EOF\n"
    return (data + end).encode("latin-1")


def multiformats(pdf):
    """[MS-EMF] EMR_COMMENT_MULTIFORMATS with one PDF, as Office for Mac writes it."""
    formats = pack("4sIII", b" FDP", 1, len(pdf), 44)
    data = b"GDIC" + pack("I", 0x40000004) + pack("4i", 0, 0, 300, 100) + pack("I", 1) + formats + pdf
    return emr(70, pack("I", len(data)) + data)


def test_the_pdf_that_office_for_mac_keeps_in_a_metafile_is_its_text():
    drawing = emf(multiformats(one_page_pdf("Verbreitung mobiler Arbeit")), box(10, 10, 300, 60))
    deck = pptx.Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0)
    out = io.BytesIO()
    deck.save(out)
    doc = doctwill.load_bytes("deck.pptx", swapped(out.getvalue(), [("emf", drawing)], "ppt"))
    assert "Verbreitung mobiler Arbeit" in doc.content
    (reading,) = doc.to_dict()["readings"]
    assert reading["model"] == "PDF in EMF" and "slide" in str(reading["source"])
    assert not [w for w in doc.warnings if "only pictures" in w]
    # A PDF that is no PDF leaves the text records to speak.
    plain = emf(multiformats(b"%PDF-broken"), font(1, 20), run(10, 20, "Records"))
    doc = doctwill.load_bytes("plan.docx", word(("emf", plain)))
    assert "Records" in doc.content
    (reading,) = doc.to_dict()["readings"]
    assert reading["model"] == "EMF text records"


TITLED = (
    "BT /F 24 Tf 20 75 Td (Rainfall) Tj ET "
    "BT /F 9 Tf 20 50 Td (It rains on the hills for nine months of the year.) Tj "
    "0 -11 Td (Most farms keep the water in ponds for the dry months.) Tj ET"
)


def test_the_title_of_a_drawing_is_no_heading_of_the_document():
    pdf = one_page_pdf(content=TITLED)
    assert "# Rainfall" in doctwill.load_bytes("a.pdf", pdf).content
    doc = doctwill.load_bytes("plan.docx", word(("emf", emf(multiformats(pdf), box(10, 10, 300, 60)))))
    assert "Before the drawing\n\n**Rainfall**\n\nIt rains on the hills" in doc.content
    assert not [block for block in doc.blocks if block["kind"] == "heading"]


HIDDEN = "The text of a picture is not read: parts of it may be hidden."


def edited(package, part, pattern, replacement):
    """The package with every match of `pattern` in one part replaced."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(package)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for item in old.infolist():
            data = old.read(item)
            if item.filename == part:
                data, n = re.subn(pattern.encode(), replacement.encode(), data)
                assert n, pattern
            new.writestr(item, data)
    return out.getvalue()


def clip(left, top, right, bottom):
    return emr(30, pack("4i", left, top, right, bottom))


def exclude(left, top, right, bottom):
    return emr(29, pack("4i", left, top, right, bottom))


def wtext(x, y, text):
    return (0x0521, pack("H", len(text)) + text + bytes(len(text) % 2) + pack("hh", y, x))


WFONT = [
    (0x02FB, pack("5h8B", -20, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0) + b"Arial".ljust(32, b"\0")),
    (0x012D, pack("H", 0)),
]


def _costly_drawing(kind):
    # Many nearly vertical edges are cheap to store and expensive to rasterize.
    # The native text sits above the polygon and the white run is invisible.
    points = pack("4h", 0, 80, 310, 150) * 6000
    if kind == "emf":
        shape = emr(86, pack("4iI", 0, 80, 319, 159, len(points) // 4) + points)
        return emf(
            font(1, 18),
            run(16, 10, "Native label"),
            ink(0xFFFFFF),
            run(16, 40, "LEAK"),
            emr(20, pack("I", 7)),
            shape,
        )
    return wmf(
        *WFONT,
        wtext(16, 10, b"Native label"),
        (0x0209, pack("I", 0xFFFFFF)),
        wtext(16, 40, b"LEAK"),
        (0x0104, pack("H", 7)),
        (0x0324, pack("H", len(points) // 4) + points),
    )


@pytest.mark.parametrize("kind", ["emf", "wmf"])
@pytest.mark.parametrize("ext", ["docx", "rtf", "pptx"])
def test_ocr_keeps_native_words_if_a_metafile_exceeds_the_drawing_budget(kind, ext):
    drawing = _costly_drawing(kind)
    if ext == "rtf":
        tag = r"\emfblip" if kind == "emf" else r"\wmetafile8"
        data = (r"{\rtf1\ansi Before {\pict" + tag + " " + drawing.hex() + r"}\par After}").encode()
    elif ext == "docx":
        data = word((kind, drawing))
    else:
        from test_metafile_sight import deck

        data = deck((kind, drawing))
    name = "map." + ext
    native = doctwill.load_bytes(name, data, max_pixels=500_000)
    assert "Native label" in native.content and "LEAK" not in native.content
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader, max_pixels=500_000)
    assert not reader.seen
    assert "drawing work limit" in " ".join(doc.warnings)
    assert doc.content.count("Native label") == 1 and "LEAK" not in doc.content
    failed, records = doc.to_dict()["readings"]
    assert failed["status"] == "failed" and "drawing work" in failed["reason"]
    assert records["status"] == "read" and records["source"] == failed["source"]
    assert records["provider"] == "file" and records["model"] == f"{kind.upper()} text records"


def test_the_fallback_preserves_its_evidence_across_ingestion_and_chunk_conversion(tmp_path):
    drawing = ("emf", _costly_drawing("emf"))
    path = tmp_path / "labels.docx"
    path.write_bytes(word(drawing, drawing))
    reader = Reader()
    (entry,) = doctwill.ingest(path, ocr=reader)
    assert entry.status == "partial"
    assert any("drawing work limit" in w for w in entry.warnings)
    with pytest.warns(doctwill.IncompleteWarning):
        converted = doctwill.convert(path, to="chunks", ocr=reader)
    for chunks in (entry.chunks, converted):
        text = "\n".join(c["text"] for c in chunks)
        assert text.count("Native label") == 1 and "LEAK" not in text
    assert not reader.seen


def test_ocr_drawing_limit_does_not_reveal_a_cropped_metafile():
    image = _costly_drawing("emf").hex()
    data = (
        r"{\rtf1\ansi Before {\pict\emfblip\piccropr600\picwgoal4000\pichgoal2000 " + image + "}}"
    ).encode()
    doc = doctwill.load_bytes("clipped.rtf", data, ocr=Reader(), max_pixels=500_000)
    assert "drawing work limit" in " ".join(doc.warnings)
    assert "Native label" not in doc.content and "LEAK" not in doc.content


def silent(data, name="plan.docx"):
    """The file gives none of the picture's text, and says why once."""
    doc = doctwill.load_bytes(name, data)
    assert "LEAK" not in doc.content and "SEEN" not in doc.content
    assert doc.warnings.count(HIDDEN) == 1 and doc.metadata["incomplete"]
    assert not doc.to_dict().get("readings")
    return doc


def partly(data, seen):
    """The file gives the picture's text but for one run, which may be hidden, and says so."""
    doc = doctwill.load_bytes("plan.docx", data)
    assert "LEAK" not in doc.content and seen in doc.content
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]
    assert doc.metadata["incomplete"]


def test_a_cropped_picture_gives_the_text_of_the_part_that_is_left():
    drawing = emf(font(1, 20), run(10, 40, "SEENleft"), run(200, 40, "LEAKcropped"))
    partly(
        edited(
            word(("emf", drawing)), "word/document.xml", r"(<a:blip [^>]*/>)", r'\1<a:srcRect r="60000"/>'
        ),
        "Before the drawing\n\nSEENleft\n\nAfter the drawing",
    )


def test_a_picture_drawn_at_no_size_gives_no_text():
    drawing = emf(font(1, 20), run(20, 40, "LEAKnosize"))
    silent(edited(word(("emf", drawing)), "word/document.xml", r'cx="\d+" cy="\d+"', 'cx="0" cy="0"'))


def test_a_cropped_picture_on_a_slide_gives_no_text():
    deck = pptx.Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0)
    out = io.BytesIO()
    deck.save(out)
    data = swapped(out.getvalue(), [("emf", emf(font(1, 20), run(20, 40, "LEAKslide")))], "ppt")
    silent(
        edited(
            data,
            "ppt/slides/slide1.xml",
            r'(<a:blip r:embed="[^"]+"\s*/>)',
            r'\1<a:srcRect l="50000" r="50000"/>',
        ),
        "deck.pptx",
    )


def test_text_outside_the_clip_of_a_picture_stays_out():
    inside = emf(font(1, 20), clip(0, 0, 100, 70), run(20, 40, "SEENin"), run(200, 100, "LEAKoutside"))
    partly(word(("emf", inside)), "SEENin")


def test_text_in_an_excluded_part_of_a_picture_stays_out():
    excluded = emf(
        font(1, 20), exclude(150, 75, 320, 160), run(20, 40, "SEENkept"), run(200, 100, "LEAKexcluded")
    )
    partly(word(("emf", excluded)), "SEENkept")


def test_text_under_a_saved_clip_stays_out():
    saved = emf(
        font(1, 20),
        emr(33),
        clip(0, 0, 10, 10),
        run(200, 100, "LEAKsaved"),
        emr(34, pack("i", -1)),
        run(20, 40, "SEENafter"),
    )
    partly(word(("emf", saved)), "SEENafter")


def test_a_wmf_with_its_own_clip_gives_what_it_shows():
    drawing = wmf(
        *WFONT, (0x0416, pack("4h", 60, 130, 0, 0)), wtext(10, 20, b"SEENin"), wtext(200, 100, b"LEAKwmf")
    )
    partly(word(("wmf", drawing)), "SEENin")


def test_white_letters_on_a_white_fill_stay_out():
    white = emf(
        font(1, 20),
        box(0, 0, 320, 160, 0x80000000),
        ink(0xFFFFFF),
        run(20, 40, "LEAKwhite"),
        ink(0),
        run(20, 100, "SEENblack"),
    )
    partly(word(("emf", white)), "SEENblack")


def test_black_letters_on_a_black_fill_give_no_text():
    black = emf(font(1, 20), box(0, 0, 320, 160), ink(0), run(20, 40, "LEAKblack"))
    silent(word(("emf", black)))


def test_white_letters_before_anything_is_painted_stay_out():
    unpainted = emf(font(1, 20), ink(0xFFFFFF), run(20, 40, "LEAKwhite"), ink(0), run(20, 100, "SEENblack"))
    partly(word(("emf", unpainted)), "SEENblack")


def test_a_clip_of_the_whole_picture_and_letters_on_another_colour_are_read():
    drawing = emf(
        font(1, 20),
        clip(0, 0, 320, 160),
        emr(75, pack("II", 0, 5)),
        box(0, 0, 320, 160, 0x80000000),
        ink(0),
        run(20, 40, "Black on white"),
    )
    doc = doctwill.load_bytes("plan.docx", word(("emf", drawing)))
    assert "Black on white" in doc.content and HIDDEN not in doc.warnings
    wmf_drawing = wmf(*WFONT, (0x0416, pack("4h", 160, 320, 0, 0)), wtext(10, 20, b"Whole"))
    doc = doctwill.load_bytes("plan.docx", word(("wmf", wmf_drawing)))
    assert "Whole" in doc.content and HIDDEN not in doc.warnings


def test_a_vml_picture_drawn_at_no_size_gives_no_text():
    drawing = emf(font(1, 20), run(20, 40, "LEAKvml"))
    vml = (
        r'<w:pict><v:shape id="s1" type="#_x0000_t75" style="width:0;height:0">'
        r'<v:imagedata r:id="\1" o:title=""/></v:shape></w:pict>'
    )
    silent(
        edited(
            word(("emf", drawing)),
            "word/document.xml",
            r'(?s)<w:drawing>.*?r:embed="(rId\d+)".*?</w:drawing>',
            vml,
        )
    )


def test_a_cropped_picture_gives_none_of_the_text_of_its_pdf():
    drawing = emf(multiformats(one_page_pdf("LEAK in the PDF")), box(10, 10, 300, 60))
    silent(
        edited(
            word(("emf", drawing)),
            "word/document.xml",
            r"(<a:blip [^>]*/>)",
            r'\1<a:srcRect l="50000" r="50000"/>',
        )
    )


def test_a_picture_on_a_slide_whose_own_group_says_no_size_is_read():
    # PowerPoint writes the group of the whole slide as 0 by 0; that hides nothing.
    deck = pptx.Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0)
    out = io.BytesIO()
    deck.save(out)
    data = swapped(out.getvalue(), [("emf", emf(font(1, 20), run(20, 40, "Slide picture")))], "ppt")
    group = '<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>'
    doc = doctwill.load_bytes("deck.pptx", edited(data, "ppt/slides/slide1.xml", r"<p:grpSpPr/>", group))
    assert "Slide picture" in doc.content and HIDDEN not in doc.warnings


def test_a_cropped_picture_without_text_says_nothing():
    drawing = emf(box(10, 10, 100, 100))
    doc = doctwill.load_bytes(
        "plan.docx",
        edited(
            word(("emf", drawing)), "word/document.xml", r"(<a:blip [^>]*/>)", r'\1<a:srcRect r="60000"/>'
        ),
    )
    assert doc.content == "Before the drawing\n\nAfter the drawing"
    assert HIDDEN not in doc.warnings and not doc.metadata.get("incomplete")


def test_a_vml_picture_whose_style_says_no_size_in_capitals_gives_no_text():
    drawing = emf(font(1, 20), run(20, 40, "LEAKupper"))
    vml = (
        r'<w:pict><v:shape id="s1" type="#_x0000_t75" style="WIDTH:0;HEIGHT:0">'
        r'<v:imagedata r:id="\1" o:title=""/></v:shape></w:pict>'
    )
    silent(
        edited(
            word(("emf", drawing)),
            "word/document.xml",
            r'(?s)<w:drawing>.*?r:embed="(rId\d+)".*?</w:drawing>',
            vml,
        )
    )


def test_odf_metafiles_read_uncropped_text_and_withhold_cropped_or_zero_size():
    ns = (
        'xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
        'xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
        'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
        'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
        'xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" '
        'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" '
        'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" '
        'xmlns:xlink="http://www.w3.org/1999/xlink"'
    )

    def pack_odf(fmt, body, files, styles=""):
        kind = {"odt": "text", "odp": "presentation"}[fmt]
        mime = f"application/vnd.oasis.opendocument.{kind}"
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("mimetype", mime, zipfile.ZIP_STORED)
            z.writestr(
                "content.xml",
                f"<office:document-content {ns}><office:automatic-styles>{styles}</office:automatic-styles>"
                f"<office:body><office:{kind}>{body}</office:{kind}></office:body></office:document-content>",
            )
            for name, raw in files.items():
                z.writestr(name, raw)
        return buf.getvalue()

    shown = emf(font(1, 20), run(20, 40, "DiagramLabel"))
    cropped = emf(font(1, 20), run(20, 40, "LEAKcropped"))
    zero = emf(font(1, 20), run(20, 40, "LEAKzero"))
    hidden = emf(font(1, 20), run(20, 40, "LEAKhidden"))

    styles = (
        '<style:style style:name="fr_ok" style:family="graphic">'
        '<style:graphic-properties fo:clip="rect(0cm, 0cm, 0cm, 0cm)"/></style:style>'
        '<style:style style:name="fr_cut" style:family="graphic">'
        '<style:graphic-properties fo:clip="rect(1cm, 0cm, 0cm, 0cm)"/></style:style>'
    )
    odt_body = (
        "<text:p>Intro"
        '<draw:frame draw:style-name="fr_ok" svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/ok.emf"/></draw:frame>'
        '<draw:frame draw:display="none" svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/hid.emf"/></draw:frame></text:p>'
    )
    doc = doctwill.load_bytes(
        "diagram.odt",
        pack_odf("odt", odt_body, {"Pictures/ok.emf": shown, "Pictures/hid.emf": hidden}, styles),
    )
    assert "DiagramLabel" in doc.content and "LEAKhidden" not in doc.content
    assert doc.metadata["hidden_content"] == {"pictures": 1}
    assert HIDDEN not in doc.warnings

    # Cropped frame and zero-sized frame both withhold text and emit the standard hidden-picture warning.
    cut_body = (
        '<text:p><draw:frame draw:style-name="fr_cut" svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/cut.emf"/></draw:frame></text:p>'
    )
    silent(pack_odf("odt", cut_body, {"Pictures/cut.emf": cropped}, styles), "cut.odt")

    zero_body = (
        '<text:p><draw:frame draw:style-name="fr_ok" svg:width="0cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/zero.emf"/></draw:frame></text:p>'
    )
    silent(pack_odf("odt", zero_body, {"Pictures/zero.emf": zero}, styles), "zero.odt")

    # Fail-closed ODF gates: unparseable/missing/rel-zero size, default-style crop, unreadable styles.xml.
    for tag, frame_xml in [
        ("badw", '<draw:frame draw:style-name="fr_ok" svg:width="notanum" svg:height="4cm">'),
        ("nodim", '<draw:frame draw:style-name="fr_ok">'),
        (
            "rel0",
            '<draw:frame draw:style-name="fr_ok" svg:width="8cm" svg:height="4cm" style:rel-width="0%">',
        ),
    ]:
        pic = emf(font(1, 20), run(20, 40, f"LEAK{tag}"))
        body = f'<text:p>{frame_xml}<draw:image xlink:href="Pictures/{tag}.emf"/></draw:frame></text:p>'
        silent(pack_odf("odt", body, {f"Pictures/{tag}.emf": pic}, styles), f"{tag}.odt")

    def_crop_styles = (
        '<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
        'xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
        'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0">'
        '<office:styles><style:default-style style:family="graphic">'
        '<style:graphic-properties fo:clip="rect(0cm, 3cm, 0cm, 0cm)"/>'
        "</style:default-style></office:styles></office:document-styles>"
    )
    def_pic = emf(font(1, 20), run(20, 40, "LEAKdefcrop"))
    def_body = (
        '<text:p><draw:frame svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/d.emf"/></draw:frame></text:p>'
    )
    silent(
        pack_odf("odt", def_body, {"Pictures/d.emf": def_pic, "styles.xml": def_crop_styles}),
        "defcrop.odt",
    )

    broken_pic = emf(font(1, 20), run(20, 40, "LEAKbrokenstyles"))
    broken_body = (
        '<text:p>VisibleLead <draw:frame draw:style-name="S" svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/b.emf"/></draw:frame></text:p>'
    )
    broken_doc = doctwill.load_bytes(
        "broken.odt",
        pack_odf(
            "odt",
            broken_body,
            {"Pictures/b.emf": broken_pic, "styles.xml": "<office:document-styles><broken"},
        ),
    )
    assert "VisibleLead" in broken_doc.content and "LEAKbrokenstyles" not in broken_doc.content
    assert HIDDEN in broken_doc.warnings

    # ODP slide keeps slide source on metafile text.
    odp_body = (
        '<draw:page draw:name="s1">'
        '<draw:frame draw:style-name="fr_ok" svg:width="8cm" svg:height="4cm">'
        '<draw:image xlink:href="Pictures/ok.emf"/></draw:frame></draw:page>'
    )
    deck = doctwill.load_bytes(
        "deck.odp",
        pack_odf("odp", odp_body, {"Pictures/ok.emf": shown}, styles),
    )
    assert "DiagramLabel" in deck.content and HIDDEN not in deck.warnings
    assert deck.blocks[0]["source"] == {"type": "slide", "slide": 1}

    # Visible table cell EMF reads while hidden row/column/image-display-none EMFs stay withheld.
    cell_seen = emf(font(1, 20), run(20, 40, "SEENcell"))
    cell_hid_col = emf(font(1, 20), run(20, 40, "LEAKhidcol"))
    cell_hid_row = emf(font(1, 20), run(20, 40, "LEAKhidrow"))
    img_disp_none = emf(font(1, 20), run(20, 40, "LEAKimgdisp"))
    tbl_body = (
        '<table:table table:name="T">'
        '<table:table-column/><table:table-column table:visibility="collapse"/>'
        "<table:table-row>"
        '<table:table-cell><text:p>VisibleCell <draw:frame svg:width="6cm" svg:height="3cm">'
        '<draw:image xlink:href="Pictures/seen.emf"/></draw:frame></text:p></table:table-cell>'
        '<table:table-cell><text:p><draw:frame svg:width="6cm" svg:height="3cm">'
        '<draw:image xlink:href="Pictures/hcol.emf"/></draw:frame></text:p></table:table-cell>'
        "</table:table-row>"
        '<table:table-row table:visibility="collapse">'
        '<table:table-cell><text:p><draw:frame svg:width="6cm" svg:height="3cm">'
        '<draw:image xlink:href="Pictures/hrow.emf"/></draw:frame></text:p></table:table-cell>'
        "<table:table-cell/>"
        "</table:table-row>"
        "</table:table>"
        '<text:p><draw:frame svg:width="6cm" svg:height="3cm">'
        '<draw:image draw:display="none" xlink:href="Pictures/idisp.emf"/></draw:frame></text:p>'
    )
    tbl_doc = doctwill.load_bytes(
        "tbl.odt",
        pack_odf(
            "odt",
            tbl_body,
            {
                "Pictures/seen.emf": cell_seen,
                "Pictures/hcol.emf": cell_hid_col,
                "Pictures/hrow.emf": cell_hid_row,
                "Pictures/idisp.emf": img_disp_none,
            },
        ),
    )
    assert "VisibleCell" in tbl_doc.content and "SEENcell" in tbl_doc.content
    assert "LEAK" not in tbl_doc.content


def test_rtf_metafiles_read_uncropped_text_and_withhold_cropped_or_zero_size():
    shown = emf(font(1, 20), run(20, 40, "RtfDiagramLabel")).hex()
    cropped = emf(font(1, 20), run(20, 40, "LEAKcropped")).hex()
    zero = emf(font(1, 20), run(20, 40, "LEAKzero")).hex()
    hidden = emf(font(1, 20), run(20, 40, "LEAKhidden")).hex()
    fallback = emf(font(1, 20), run(20, 40, "LEAKfallback")).hex()

    ok_rtf = (
        r"{\rtf1\ansi\pard Intro {\*\shppict{\pict\emfblip\picwgoal4000\pichgoal2000 "
        + shown
        + r"}}{\nonshppict{\pict\emfblip "
        + fallback
        + r"}}{\v{\pict\emfblip "
        + hidden
        + r"}}\par}"
    ).encode("ascii")
    doc = doctwill.load_bytes("diagram.rtf", ok_rtf)
    assert "RtfDiagramLabel" in doc.content
    for bad in ("LEAKhidden", "LEAKfallback"):
        assert bad not in doc.content
    assert HIDDEN not in doc.warnings

    cut_rtf = (
        r"{\rtf1\ansi\pard{\pict\emfblip\piccropr600\picwgoal4000\pichgoal2000 " + cropped + r"}\par}"
    ).encode("ascii")
    silent(cut_rtf, "cut.rtf")

    zero_rtf = (r"{\rtf1\ansi\pard{\pict\emfblip\picwgoal0\pichgoal2000 " + zero + r"}\par}").encode("ascii")
    silent(zero_rtf, "zero.rtf")

    # Shape fHidden after shptxt, picprop fHidden, and \v inside \pict stay silent.
    hid_rtf = (
        r"{\rtf1\ansi\pard Keep "
        r"{\shp{\*\shpinst{\shptxt \pard{\pict\emfblip\picwgoal4000\pichgoal2000 "
        + hidden
        + r"}\par}{\sp{\sn fHidden}{\sv 1}}}}"
        r"{\pict{\*\picprop{\sp{\sn fHidden}{\sv 1}}}\emfblip\picwgoal4000\pichgoal2000 " + hidden + r"}"
        r"{\pict\v\emfblip\picwgoal4000\pichgoal2000 " + hidden + r"}\par}"
    ).encode("ascii")
    hid_doc = doctwill.load_bytes("hid.rtf", hid_rtf)
    assert "Keep" in hid_doc.content and "LEAKhidden" not in hid_doc.content

    # Zero-sized shape, shape/picprop cropFrom*, and OLE \object zero/crop withhold metafiles.
    for name, body in [
        (
            "shp_zero.rtf",
            r"{\shp{\*\shpinst\shpleft100\shptop100\shpright100\shpbottom500"
            r"{\shptxt \pard{\pict\emfblip\picwgoal4000\pichgoal2000 " + zero + r"}\par}}}",
        ),
        (
            "shp_crop.rtf",
            r"{\shp{\*\shpinst{\sp{\sn cropFromRight}{\sv 39321}}"
            r"{\shptxt \pard{\pict\emfblip\picwgoal4000\pichgoal2000 " + cropped + r"}\par}}}",
        ),
        (
            "picprop_crop.rtf",
            r"{\pict{\*\picprop{\sp{\sn cropFromLeft}{\sv 16384}}}"
            r"\emfblip\picwgoal4000\pichgoal2000 " + cropped + r"}",
        ),
        (
            "ole_w0.rtf",
            r"{\object\objemb\objw0\objh2000{\*\objdata 00}"
            r"{\result{\pict\emfblip\picwgoal4000\pichgoal2000 " + zero + r"}}}",
        ),
        (
            "ole_crop.rtf",
            r"{\object\objemb\objw2000\objh2000\objcropr400{\*\objdata 00}"
            r"{\result{\pict\emfblip\picwgoal4000\pichgoal2000 " + cropped + r"}}}",
        ),
    ]:
        silent((r"{\rtf1\ansi\pard " + body + r"\par}").encode("ascii"), name)

    # Hidden paragraph and character styles in \stylesheet suppress metafiles too.
    sty_rtf = (
        r"{\rtf1\ansi{\stylesheet{\s0 Normal;}{\s1\v HidPara;}{\*\cs2\v HidChar;}}"
        r"\pard Keep {\cs2 {\pict\emfblip\picwgoal4000\pichgoal2000 " + hidden + r"}}\par"
        r"\pard\s1 {\pict\emfblip\picwgoal4000\pichgoal2000 " + hidden + r"}\par}"
    ).encode("ascii")
    sty_doc = doctwill.load_bytes("sty.rtf", sty_rtf)
    assert "Keep" in sty_doc.content and "LEAKhidden" not in sty_doc.content


def ppt_emf_blip(raw, uid=bytes(16)):
    from test_hidden_pictures import ppt_record

    header = pack("I4i2iIBB", len(raw), 0, 0, 320, 160, 320, 160, len(raw), 0xFE, 0xFE)
    return ppt_record(0xF01A, uid + header + raw, instance=0x3D4)


def ppt_picture_shape(pib, crop=None, anchor=(10, 10, 400, 300)):
    from test_hidden_pictures import ppt_holder, ppt_record

    props = [(0x4104, pib)]
    if crop is not None:
        props.append(crop)
    table = b"".join(struct.pack("<HI", k, v) for k, v in props)
    top, left, right, bottom = anchor
    parts = [
        ppt_record(0xF00A, struct.pack("<II", 1024, 0xA00), instance=75, version=2),
        ppt_record(0xF00B, table, instance=len(props), version=3),
        ppt_record(0xF010, struct.pack("<hhhh", top, left, right, bottom)),
    ]
    return ppt_holder(0xF004, *parts)


def test_binary_ppt_reads_metafiles_and_withholds_what_is_cropped_or_drawn_at_no_size():
    from test_hidden_pictures import compound_file, padded, ppt_slide

    drawing = emf(font(1, 20), run(10, 40, "SEENppt"))
    deck_ok = compound_file(
        {
            "PowerPoint Document": padded(ppt_slide("Intro", ppt_picture_shape(1))),
            "Pictures": padded(ppt_emf_blip(drawing)),
        }
    )
    doc = doctwill.load_bytes("chart.ppt", deck_ok)
    assert "Intro" in doc.content and "SEENppt" in doc.content
    assert HIDDEN not in doc.warnings and "incomplete" not in doc.metadata

    # Cropped via cropFromRight (0x0103) -> only what is left.
    cropped_emf = emf(font(1, 20), run(10, 40, "SEENleft"), run(200, 40, "LEAKcrop"))
    deck_crop = compound_file(
        {
            "PowerPoint Document": padded(ppt_slide("Intro", ppt_picture_shape(1, crop=(0x0103, 32768)))),
            "Pictures": padded(ppt_emf_blip(cropped_emf)),
        }
    )
    doc = doctwill.load_bytes("crop.ppt", deck_crop)
    assert "SEENleft" in doc.content and "LEAK" not in doc.content and doc.metadata["incomplete"]
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]

    # Drawn at zero width via ClientAnchor -> withheld.
    zero_emf = emf(font(1, 20), run(10, 40, "LEAKzero"))
    deck_zero = compound_file(
        {
            "PowerPoint Document": padded(ppt_slide("Intro", ppt_picture_shape(1, anchor=(10, 10, 10, 300)))),
            "Pictures": padded(ppt_emf_blip(zero_emf)),
        }
    )
    silent(deck_zero, "zero.ppt")


def test_a_picture_that_many_shapes_show_is_read_once():
    from test_hidden_pictures import compound_file, padded, ppt_slide

    def deck(drawing, count):
        shapes = b"".join([ppt_picture_shape(1)] * count)
        slide = padded(ppt_slide("Intro", shapes))
        return compound_file({"PowerPoint Document": slide, "Pictures": padded(ppt_emf_blip(drawing))})

    # What may be hidden is not told, and nobody looks for it again in the next shape.
    words = (run(20, 20 + n % 100, f"LEAK {n}") for n in range(6000))
    covered = emf(font(1, 8), *words, box(0, 0, 319, 159))
    start = time.process_time()
    silent(deck(covered, 400), "covered.ppt")
    assert time.process_time() - start < 4
    # The runs without letters count once, as those that are read do.
    signs = emf(font(1, 20, "Unknown Signs", 2), run(10, 80, "abc"), run(10, 110, "def"))
    for name, data in (("signs.ppt", deck(signs, 3)), ("signs.docx", word(*[("emf", signs)] * 3))):
        doc = doctwill.load_bytes(name, data)
        assert doc.warnings[0] == (
            "Left out 2 runs of text in a picture: "
            "a symbol font or glyph numbers do not say which characters they draw."
        )
        assert doc.metadata["incomplete"] and not doc.to_dict().get("readings")


def test_binary_ppt_resolves_pib_through_bstore_fbse_offsets():
    from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record, ppt_slide

    cropped_blip = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKfbse")), uid=b"\x01" * 16)
    clean_blip = ppt_emf_blip(emf(font(1, 20), run(10, 40, "SEENfbse")), uid=b"\x02" * 16)

    def fbse(uid, size, fo_delay):
        body = bytearray(36)
        body[0] = 2 if size else 0
        body[2:18] = uid
        struct.pack_into("<III", body, 20, size, 1 if size else 0, fo_delay)
        return ppt_record(0xF007, bytes(body), instance=2 if size else 0, version=2)

    # FBSE #0 is an empty/deleted slot; FBSE #1 (pib=2) points to Pictures[0] (cropped);
    # FBSE #2 (pib=3) points to Pictures[1] (uncropped).
    uid0 = cropped_blip[8:24]
    uid1 = clean_blip[8:24]
    bstore = ppt_holder(
        0xF001,
        fbse(bytes(16), 0, 0),
        fbse(uid0, len(cropped_blip), 0),
        fbse(uid1, len(clean_blip), len(cropped_blip)),
    )
    doc_container = ppt_holder(0x03E8, ppt_holder(0x040B, ppt_holder(0xF000, bstore)))
    slide = ppt_slide(
        "Intro",
        ppt_picture_shape(2, crop=(0x0103, 62259)),
        ppt_picture_shape(3),
    )
    deck = compound_file(
        {
            "PowerPoint Document": padded(doc_container + slide),
            "Pictures": padded(cropped_blip + clean_blip),
        }
    )
    doc = doctwill.load_bytes("fbse.ppt", deck)
    assert "SEENfbse" in doc.content and "LEAKfbse" not in doc.content
    assert HIDDEN in doc.warnings


def test_pptx_vml_ole_object_preview_reads_uncropped_and_withholds_cropped_hidden_zero_size():
    from test_office_text import OFFICE, package, replaced

    p_ns = "http://schemas.openxmlformats.org/presentationml/2006/main"
    a_ns = "http://schemas.openxmlformats.org/drawingml/2006/main"

    def ole_frame(fid, spid, cx=914400, cy=457200):
        return (
            f'<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{fid}" name="Obj{fid}"/>'
            "<p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"
            f'<p:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></p:xfrm>'
            '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole">'
            f'<p:oleObj spid="{spid}" name="Chart" r:id="rOle{fid}" progId="MSGraph.Chart.8"><p:embed/></p:oleObj>'
            "</a:graphicData></a:graphic></p:graphicFrame>"
        )

    slide = (
        f'<p:sld xmlns:p="{p_ns}" xmlns:a="{a_ns}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>'
        '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
        + ole_frame(2, "_x0000_s1026")
        + ole_frame(3, "_x0000_s1027")
        + ole_frame(4, "_x0000_s1028")
        + ole_frame(5, "_x0000_s1029", cx=0, cy=457200)
        + "</p:spTree></p:cSld></p:sld>"
    )
    vml = (
        '<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">'
        '<v:shape id="_x0000_s1026" style="position:absolute;width:200pt;height:100pt">'
        '<v:imagedata o:relid="rId1"/></v:shape>'
        '<v:shape id="_x0000_s1027" style="position:absolute;width:200pt;height:100pt">'
        '<v:imagedata o:relid="rId2" croptop="10000f"/></v:shape>'
        '<v:shape id="_x0000_s1028" style="position:absolute;width:200pt;height:100pt;visibility:hidden">'
        '<v:imagedata o:relid="rId3"/></v:shape>'
        '<v:shape id="_x0000_s1029" style="position:absolute;width:200pt;height:100pt">'
        '<v:imagedata o:relid="rId4"/></v:shape>'
        "</xml>"
    )
    vml_rels = (
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.emf"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image2.emf"/>'
        '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image3.emf"/>'
        '<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image4.emf"/>'
        "</Relationships>"
    )
    pres = (
        f'<p:presentation xmlns:p="{p_ns}" xmlns:r="{OFFICE}">'
        '<p:sldIdLst><p:sldId id="256" r:id="rSlide1"/></p:sldIdLst></p:presentation>'
    )
    raw = package(
        "ppt/presentation.xml",
        "presentationml.presentation",
        {
            "ppt/presentation.xml": pres,
            "ppt/slides/slide1.xml": slide,
            "ppt/drawings/vmlDrawing1.vml": vml,
            "ppt/drawings/_rels/vmlDrawing1.vml.rels": vml_rels,
            "ppt/media/image1.emf": emf(font(1, 20), ink(0), run(10, 40, "VISIBLE_OLE_EMF")),
            "ppt/media/image2.emf": emf(font(1, 20), ink(0), run(10, 40, "CROPPED_OLE_EMF")),
            "ppt/media/image3.emf": emf(font(1, 20), ink(0), run(10, 40, "HIDDEN_OLE_EMF")),
            "ppt/media/image4.emf": emf(font(1, 20), ink(0), run(10, 40, "ZEROSIZE_OLE_EMF")),
        },
        {
            "ppt/presentation.xml": [("rSlide1", "slide", "slides/slide1.xml")],
            "ppt/slides/slide1.xml": [("rVml", "vmlDrawing", "../drawings/vmlDrawing1.vml")],
        },
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Default Extension="emf" ContentType="image/x-emf"/>'
            '<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
            '<Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>'
            "</Types>",
        ),
    )
    doc = doctwill.load_bytes("ole_vml.pptx", raw)
    assert "VISIBLE_OLE_EMF" in doc.content
    assert "CROPPED_OLE_EMF" not in doc.content
    assert "HIDDEN_OLE_EMF" not in doc.content
    assert "ZEROSIZE_OLE_EMF" not in doc.content
    assert any("parts of them may be hidden" in w or "parts of it may be hidden" in w for w in doc.warnings)


def test_pptx_vml_ole_preview_gates_all_crops_vml_zero_and_hidden_vml_group(tmp_path):
    from test_office_text import OFFICE, package, replaced

    p_ns = "http://schemas.openxmlformats.org/presentationml/2006/main"
    a_ns = "http://schemas.openxmlformats.org/drawingml/2006/main"

    def ole_frame(fid, spid, cx=914400, cy=457200):
        return (
            f'<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{fid}" name="Obj{fid}"/>'
            "<p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"
            f'<p:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></p:xfrm>'
            '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole">'
            f'<p:oleObj spid="{spid}" name="Chart" r:id="rOle{fid}" progId="MSGraph.Chart.8"><p:embed/></p:oleObj>'
            "</a:graphicData></a:graphic></p:graphicFrame>"
        )

    cases = [
        (
            "s1",
            "SEENvmloleok",
            '<v:shape id="s1" style="width:200pt;height:100pt"><v:imagedata o:relid="r1"/></v:shape>',
        ),
        (
            "s2",
            "LEAKcropbot",
            '<v:shape id="s2" style="width:200pt;height:100pt"><v:imagedata o:relid="r2" cropbottom="10000f"/></v:shape>',
        ),
        (
            "s3",
            "LEAKcropleft",
            '<v:shape id="s3" style="width:200pt;height:100pt"><v:imagedata o:relid="r3" cropleft="10000f"/></v:shape>',
        ),
        (
            "s4",
            "LEAKcropright",
            '<v:shape id="s4" style="width:200pt;height:100pt"><v:imagedata o:relid="r4" cropright="10000f"/></v:shape>',
        ),
        (
            "s5",
            "LEAKvmlzero",
            '<v:shape id="s5" style="WIDTH: 0; HEIGHT: 0"><v:imagedata o:relid="r5"/></v:shape>',
        ),
        (
            "s6",
            "LEAKvmlgrpvis",
            '<v:group style="visibility:hidden"><v:shape id="s6" style="width:200pt;height:100pt"><v:imagedata o:relid="r6"/></v:shape></v:group>',
        ),
        (
            "s7",
            "LEAKvmlgrpzero",
            '<v:group style="width:0;height:0"><v:shape id="s7" style="width:200pt;height:100pt"><v:imagedata o:relid="r7"/></v:shape></v:group>',
        ),
    ]
    frames = "".join(ole_frame(i + 2, spid) for i, (spid, _, _) in enumerate(cases))
    slide = (
        f'<p:sld xmlns:p="{p_ns}" xmlns:a="{a_ns}" xmlns:r="{OFFICE}"><p:cSld><p:spTree>'
        '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
        + frames
        + "</p:spTree></p:cSld></p:sld>"
    )
    vml = (
        '<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">'
        + "".join(snippet for _, _, snippet in cases)
        + "</xml>"
    )
    vml_rels = (
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        + "".join(
            f'<Relationship Id="r{i + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/img{i + 1}.emf"/>'
            for i in range(len(cases))
        )
        + "</Relationships>"
    )
    pres = (
        f'<p:presentation xmlns:p="{p_ns}" xmlns:r="{OFFICE}">'
        '<p:sldIdLst><p:sldId id="256" r:id="rSlide1"/></p:sldIdLst></p:presentation>'
    )
    parts = {
        "ppt/presentation.xml": pres,
        "ppt/slides/slide1.xml": slide,
        "ppt/drawings/vmlDrawing1.vml": vml,
        "ppt/drawings/_rels/vmlDrawing1.vml.rels": vml_rels,
    }
    for i, (_, label, _) in enumerate(cases):
        parts[f"ppt/media/img{i + 1}.emf"] = emf(font(1, 20), ink(0), run(10, 40, label))
    raw = package(
        "ppt/presentation.xml",
        "presentationml.presentation",
        parts,
        {
            "ppt/presentation.xml": [("rSlide1", "slide", "slides/slide1.xml")],
            "ppt/slides/slide1.xml": [("rVml", "vmlDrawing", "../drawings/vmlDrawing1.vml")],
        },
    )
    raw = replaced(
        raw,
        "[Content_Types].xml",
        lambda x: x.replace(
            "</Types>",
            '<Default Extension="emf" ContentType="image/x-emf"/>'
            '<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
            '<Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>'
            "</Types>",
        ),
    )
    out_file = tmp_path / "ole_vml_gates.pptx"
    out_file.write_bytes(raw)
    doc = doctwill.load(str(out_file))
    assert "SEENvmloleok" in doc.content
    r = next(iter(doctwill.ingest(str(out_file))))
    ing_all = "\n".join(p.get("text", "") for p in r.chunks)
    units_all = "\n".join(str(dict(u)) for p in r.chunks for u in p.units)
    assert "SEENvmloleok" in ing_all
    for _, label, _ in cases[1:]:
        assert label not in doc.content, f"leaked {label} in load()"
        assert label not in ing_all and label not in units_all, f"leaked {label} in ingest()"


def test_binary_ppt_withholds_hidden_group_notes_unused_master_tiny_and_stale_metafiles(tmp_path):
    from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record

    def slide_atom(master_id, flags=0x0007):
        body = struct.pack("<i8sIIH2s", 0, bytes(8), master_id, 0, flags, bytes(2))
        return ppt_record(0x03EF, body, instance=0, version=2)

    def slide_show_info(hidden=False):
        body = bytearray(16)
        body[10] = 0x04 if hidden else 0x01
        return ppt_record(0x03F9, bytes(body), instance=0, version=0)

    def persist_atom(persist_id, slide_id):
        return ppt_record(0x03F3, struct.pack("<IIIII", persist_id, 0, 0, slide_id, 0), instance=0, version=0)

    def user_edit(last_edit, persist_dir_off, doc_pid):
        return ppt_record(0x0FF5, struct.pack("<IIIIIII", 256, 0, last_edit, persist_dir_off, doc_pid, 10, 1))

    def persist_dir(entries):
        body = b"".join(struct.pack("<II", (1 << 20) | pid, off) for pid, off in entries)
        return ppt_record(0x1772, body)

    def current_user(edit_off):
        body = struct.pack("<IIIIHHBB", 20, 0xE391C05F, edit_off, 1, 0x03F4, 0, 3, 0) + b"a"
        return ppt_record(0x0FF6, body)

    def fbse(uid, size, fo_delay):
        body = bytearray(36)
        body[0] = 2
        body[2:18] = uid
        struct.pack_into("<III", body, 20, size, 1, fo_delay)
        return ppt_record(0xF007, bytes(body), instance=2, version=2)

    def group_hidden_shape(pib):
        grp_head = ppt_holder(
            0xF004,
            ppt_record(0xF00A, struct.pack("<II", 2000, 0x01), instance=0, version=2),
            ppt_record(0xF00B, struct.pack("<HI", 0x03BF, 0x20002), instance=1, version=3),
            ppt_record(0xF010, struct.pack("<hhhh", 10, 10, 400, 300)),
        )
        child = ppt_holder(
            0xF004,
            ppt_record(0xF00A, struct.pack("<II", 2001, 0xA02), instance=75, version=2),
            ppt_record(0xF00B, struct.pack("<HI", 0x4104, pib), instance=1, version=3),
            ppt_record(0xF00F, struct.pack("<iiii", 0, 0, 300, 200)),
        )
        return ppt_holder(0xF003, grp_head, child)

    def drawing_of(*shapes):
        patriarch = ppt_holder(0xF004, ppt_record(0xF00A, struct.pack("<II", 1, 0x05), instance=0, version=2))
        return ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, patriarch, *shapes)))

    # 1. Tiny (<1 pt) ClientAnchor + hidden group shape on visible slide -> both withheld
    b_vis = ppt_emf_blip(emf(font(1, 20), run(10, 40, "SEENpptok")), uid=b"\x11" * 16)
    b_tiny = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKppttiny")), uid=b"\x12" * 16)
    b_grp = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKpptgrp")), uid=b"\x13" * 16)
    b_notes = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKpptnotes")), uid=b"\x14" * 16)
    b_umaster = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKpptunusedmaster")), uid=b"\x15" * 16)
    b_amaster = ppt_emf_blip(emf(font(1, 20), run(10, 40, "SEENpptactivemaster")), uid=b"\x16" * 16)
    b_stale = ppt_emf_blip(emf(font(1, 20), run(10, 40, "LEAKpptstale")), uid=b"\x17" * 16)

    blips = [b_vis, b_tiny, b_grp, b_notes, b_umaster, b_amaster, b_stale]
    pics = b"".join(blips)
    fbses = []
    off = 0
    for b in blips:
        fbses.append(fbse(b[8:24], len(b), off))
        off += len(b)
    bstore = ppt_holder(0xF001, *fbses)

    # Active master (slide_id=0x80000001) has visible pic (pib=6)
    active_master = ppt_holder(0x03F8, slide_atom(0, 0), drawing_of(ppt_picture_shape(6)))
    # Unused master (slide_id=0x80000002, used only by hidden slide 2) has pic (pib=5)
    unused_master = ppt_holder(0x03F8, slide_atom(0, 0), drawing_of(ppt_picture_shape(5)))
    # Notes container (0x03F0) for hidden slide 2 has pic (pib=4)
    notes_hidden = ppt_holder(0x03F0, drawing_of(ppt_picture_shape(4)))
    # Visible slide 1 (uses active_master 0x80000001) with visible (1), tiny (2), hidden group (3)
    s1 = ppt_holder(
        0x03EE,
        slide_atom(0x80000001, 0x0007),
        slide_show_info(False),
        drawing_of(
            ppt_picture_shape(1),
            ppt_picture_shape(2, anchor=(10, 10, 14, 14)),
            group_hidden_shape(3),
        ),
    )
    # Stale Save 1 copy of slide 2 (WAS visible with pib=7!) superseded by Save 2 hidden slide 2!
    s2_stale = ppt_holder(
        0x03EE,
        slide_atom(0x80000002, 0x0007),
        slide_show_info(False),
        drawing_of(ppt_picture_shape(7)),
    )
    s2_live_hidden = ppt_holder(
        0x03EE,
        slide_atom(0x80000002, 0x0007),
        slide_show_info(True),
        drawing_of(ppt_picture_shape(7)),
    )
    doc_rec = ppt_holder(
        0x03E8,
        ppt_holder(0x040B, ppt_holder(0xF000, bstore)),
        ppt_record(
            0x0FF0, persist_atom(2, 0x80000001) + persist_atom(3, 0x80000002), instance=1, version=0xF
        ),
        ppt_record(0x0FF0, persist_atom(4, 256) + persist_atom(5, 257), instance=0, version=0xF),
        ppt_record(0x0FF0, persist_atom(6, 257), instance=2, version=0xF),
    )
    stream = bytearray()

    def put_rec(rec):
        pos = len(stream)
        stream.extend(rec)
        return pos

    off_doc = put_rec(doc_rec)
    off_am = put_rec(active_master)
    off_um = put_rec(unused_master)
    off_s1 = put_rec(s1)
    _off_s2_stale = put_rec(s2_stale)
    off_s2_live = put_rec(s2_live_hidden)
    off_notes = put_rec(notes_hidden)
    off_pd = put_rec(
        persist_dir([(1, off_doc), (2, off_am), (3, off_um), (4, off_s1), (5, off_s2_live), (6, off_notes)])
    )
    off_ue = put_rec(user_edit(0, off_pd, 1))

    deck = compound_file(
        {
            "PowerPoint Document": padded(bytes(stream)),
            "Pictures": padded(pics),
            "Current User": padded(current_user(off_ue)),
        }
    )
    doc = doctwill.load_bytes("gates.ppt", deck)
    assert "SEENpptok" in doc.content
    assert "SEENpptactivemaster" in doc.content
    for leak in ("LEAKppttiny", "LEAKpptgrp", "LEAKpptnotes", "LEAKpptunusedmaster", "LEAKpptstale"):
        assert leak not in doc.content, f"leaked {leak} in load(): {doc.content!r}"
    out_file = tmp_path / "gates.ppt"
    out_file.write_bytes(deck)
    r = next(iter(doctwill.ingest(str(out_file))))
    ing_all = "\n".join(p.get("text", "") for p in r.chunks)
    units_all = "\n".join(str(dict(u)) for p in r.chunks for u in p.units)
    assert "SEENpptok" in ing_all and "SEENpptactivemaster" in ing_all
    for leak in ("LEAKppttiny", "LEAKpptgrp", "LEAKpptnotes", "LEAKpptunusedmaster", "LEAKpptstale"):
        assert leak not in ing_all and leak not in units_all, f"leaked {leak} in ingest()"


def ruled(rows):
    """A PDF page with a table between lines."""
    down, right = 20 * len(rows), 90 * len(rows[0])
    lines = [f"5 {5 + 20 * n} m {5 + right} {5 + 20 * n} l S" for n in range(len(rows) + 1)]
    lines += [f"{5 + 90 * n} 5 m {5 + 90 * n} {5 + down} l S" for n in range(len(rows[0]) + 1)]
    for r, row in enumerate(rows):
        for c, text in enumerate(row):
            lines.append(f"BT /F 10 Tf {10 + 90 * c} {down - 9 - 20 * r} Td ({text}) Tj ET")
    return one_page_pdf(content="\n".join(lines))


def test_a_table_in_the_pdf_of_a_metafile_is_one_of_the_tables(tmp_path):
    rows = [["Station", "Trains", "Late"], ["Harbour", "214", "9"], ["Mill Road", "180", "4"]]
    drawing = emf(multiformats(ruled(rows)), box(10, 10, 300, 60))
    deck = pptx.Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0)
    slide = deck.slides.add_slide(deck.slide_layouts[5])
    slide.shapes.title.text = "What comes next"
    costs = slide.shapes.add_table(2, 2, 0, 0, 3_000_000, 900_000).table
    costs.cell(0, 0).merge(costs.cell(0, 1))
    costs.cell(0, 0).text, costs.cell(1, 0).text = "Costs", "Pump"
    out = io.BytesIO()
    deck.save(out)
    page = docx.Document()
    page.add_paragraph().add_run().add_picture(io.BytesIO(picture(9)))
    costs = page.add_table(2, 2)
    costs.cell(0, 0).merge(costs.cell(0, 1)).text = "Costs"
    costs.cell(1, 0).text = "Pump"
    text = io.BytesIO()
    page.save(text)
    for name, data, folder in (("deck.pptx", out, "ppt"), ("page.docx", text, "word")):
        path = tmp_path / name
        path.write_bytes(swapped(data.getvalue(), [("emf", drawing)], folder))
        doc = doctwill.load(path)
        grid = (
            "| Station | Trains | Late |\n| --- | --- | --- |\n| Harbour | 214 | 9 |\n| Mill Road | 180 | 4 |"
        )
        assert grid in doc.content
        assert [(table["rows"], table["columns"]) for table in doc.tables] == [(3, 3), (2, 2)]
        first = doc.tables[0]
        kinds = [block["kind"] for block in doc.blocks[first["start_block"] : first["end_block"]]]
        assert kinds == ["table_header", "table_row", "table_row"]
        # One picture never costs the rest of a file its passages, and each table keeps its number.
        (item,) = doctwill.ingest(path)
        assert item.status == "ok" and not item.warnings
        assert "| Mill Road | 180 | 4 |" in "\n".join(chunk["text"] for chunk in item.chunks)
        (packet,) = [chunk for chunk in item.chunks if "Costs" in chunk["text"]]
        places = [place for place in packet["evidence"] if "table_index" in place]
        costs = [p for p in places if "Costs" in packet["text"][slice(*p.get("span", (0, None)))]]
        assert [place["table_index"] for place in costs] == [1]


def test_a_table_without_names_behind_a_picture_with_a_table_keeps_its_own_record(tmp_path):
    drawing = emf(multiformats(ruled([["Station", "Trains"], ["Harbour", "214"]])), box(10, 10, 300, 60))
    rows = [(f"{n}.25", f"{700 + n}") for n in range(1, 91)]
    deck = pptx.Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0)
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    table = slide.shapes.add_table(len(rows), 2, 0, 0, 3_000_000, 900_000).table
    page = docx.Document()
    page.add_paragraph().add_run().add_picture(io.BytesIO(picture(9)))
    copy = page.add_table(len(rows), 2)
    for r, row in enumerate(rows):
        for c, text in enumerate(row):
            table.cell(r, c).text = copy.cell(r, c).text = text
    for name, file, folder in (("deck.pptx", deck, "ppt"), ("page.docx", page, "word")):
        out = io.BytesIO()
        file.save(out)
        path = tmp_path / name
        path.write_bytes(swapped(out.getvalue(), [("emf", drawing)], folder))
        assert [table["header_rows"] for table in doctwill.load(path).tables] == [[1], []]
        (item,) = doctwill.ingest(path, chunk_size=200)
        assert item.status == "ok"
        # The first row is a row like all others. As the names of the columns it would stand in every part.
        parts = [chunk for chunk in item.chunks if ".25 |" in chunk["text"]]
        assert len(parts) > 3 and sum("| 1.25 | 701 |" in part["text"] for part in parts) == 1
        cited = {place.get("table_index") for part in parts for place in part["evidence"]}
        assert 1 in cited and 0 not in cited


def test_what_upsets_the_passages_does_not_cost_the_words(tmp_path, monkeypatch):
    from doctwill import ingestion

    def upset(*_):
        raise IndexError("list index out of range")

    monkeypatch.setattr(ingestion, "_native_graph", upset)
    monkeypatch.setattr(ingestion, "_pages", upset)
    path = tmp_path / "page.docx"
    path.write_bytes(word(("emf", GROUPS)))
    (item,) = doctwill.ingest(path)
    text = "\n".join(chunk["text"] for chunk in item.chunks)
    assert "Before the drawing" in text and "After the drawing" in text
    assert item.status == "partial" and "IndexError" in item.warnings[0]


def moved(package):
    """The same file with its pictures in a folder of another name, where nobody reads their words ahead."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(package)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for item in old.infolist():
            data = old.read(item)
            if item.filename.endswith(".rels"):
                data = data.replace(b"media/", b"other/")
            new.writestr(item.filename.replace("/media/", "/other/"), data)
    return out.getvalue()


def spoiled(package, ending):
    """The package with one wrong bit behind the first bytes of the first picture with this ending."""
    with zipfile.ZipFile(io.BytesIO(package)) as old:
        item = next(i for i in old.infolist() if i.filename.endswith(ending))
    head = item.header_offset
    names = struct.unpack("<HH", package[head + 26 : head + 30])
    at = head + 30 + sum(names) + item.compress_size * 2 // 3
    return package[:at] + bytes([package[at] ^ 0x10]) + package[at + 1 :]


def told(name, data, path):
    """All that somebody gets who reads the file, but what names its own bytes."""
    path.write_bytes(data)
    doc = doctwill.load(path)
    whole = doc.to_dict()
    metadata = {k: v for k, v in whole["metadata"].items() if k not in ("sha256", "size_bytes")}
    (item,) = doctwill.ingest(path)
    passages = [chunk["text"] for chunk in item.chunks]
    return [doc.content, {**whole, "metadata": metadata}, doc.warnings, passages, item.status, item.warnings]


def test_words_that_are_read_ahead_are_those_of_the_drawing_itself(tmp_path):
    many = [run(10, 10 + 14 * i, f"Quay {i * 7919 % 1009} takes {i}") for i in range(10)]
    drawings = [
        ("emf", GROUPS),
        ("emf", emf(font(1, 20), run(10, 40, "SEENleft"), run(200, 40, "LEAKcropped"))),
        ("emf", emf(multiformats(one_page_pdf("Mobile work")), box(10, 10, 300, 60))),
        ("emf", emf(box(10, 10, 300, 60))),
        ("emf", emf(font(1, 10), *many)),
        ("emf", GROUPS),
        ("emf", emf(font(1, 20), run(10, 40, "A sign"), run(10, 80, "\x07\x08", options=0x10))),
    ]
    odd = [
        ("wmf", wmf((0x0521, pack("H", 4) + b"Mole" + pack("hh", 40, 10)))),
        ("wmf", emf(font(1, 20), run(10, 40, "Called by another name"))),
        ("emf", gzip.compress(emf(font(1, 20), run(10, 40, "Packed twice")))),
        ("emf", picture(30)),
        ("png", emf(font(1, 20), run(10, 40, "Not a photo"))),
        ("emf", GROUPS[: len(GROUPS) - 30]),
        ("png", picture(40)),
    ]
    files = {}
    for name, group in (("usual", drawings), ("odd", odd)):
        deck = pptx.Presentation()
        for i, _ in enumerate(group):
            slide = deck.slides.add_slide(deck.slide_layouts[6])
            shape = slide.shapes.add_picture(io.BytesIO(picture(5 + i)), 0, 0)
            if i == 1:
                shape.crop_right = 0.6
            else:
                slide.shapes.add_picture(io.BytesIO(picture(5 + i)), 0, 0)
        out = io.BytesIO()
        deck.save(out)
        files[f"{name}.pptx"] = swapped(out.getvalue(), group, "ppt")
        files[f"{name}.docx"] = word(*group)
    second = r'(<a:blip r:embed="rId10"/>)'
    files["usual.docx"] = edited(
        files["usual.docx"], "word/document.xml", second, r'\1<a:srcRect r="60000"/>'
    )
    words = {
        "usual": ("Ida H", "SEENleft", "Mobile work", "Quay 856 takes 1", "A sign"),
        "odd": ("Mole", "Called", "Packed twice", "Not a photo"),
    }
    for name, data in files.items():
        new, old = (told(name, file, tmp_path / name) for file in (data, moved(data)))
        assert new == old
        for said in words[name.split(".")[0]]:
            assert said in new[0], said
        assert "LEAK" not in new[0]
        # What is wrong with a damaged drawing, or with a photo beside the drawings, is told as before.
        for ending in ("1.emf", "3.emf", "1.wmf", "7.png"):
            if f"image{ending}" not in str(zipfile.ZipFile(io.BytesIO(data)).namelist()):
                continue
            new, old = (spoiled(file, ending) for file in (data, moved(data)))
            new, old = (told(name, file, tmp_path / name) for file in (new, old))
            assert str(new).replace("media/", "other/") == str(old)
