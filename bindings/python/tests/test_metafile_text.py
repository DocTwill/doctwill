"""Text that a metafile picture in a Word or PowerPoint file draws itself, read without OCR.

An EMF or WMF holds its characters in its text records, and Office for Mac keeps a PDF of the same picture beside
them. Either is the file's own text, so it needs no recognizer. Runs that do not say which characters they draw,
and runs nobody could see, stay out.
"""

import io
import re
import struct
import zipfile

import doctwill
import docx
import pptx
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
    assert "On black" in doc.content
    assert not [word for word in ("secret", "zz", "abc") if word in doc.content]
    assert doc.warnings == [
        "Left out 2 runs of text in a picture: a symbol font or glyph numbers do not say which characters they draw."
    ]
    assert doc.metadata["incomplete"]


def test_a_picture_repeated_in_a_file_has_its_text_once():
    data = word(("emf", GROUPS), ("emf", GROUPS))
    doc = doctwill.load_bytes("plan.docx", data)
    assert doc.content.count("Gruppe 1") == 1
    first, again = doc.to_dict()["readings"]
    assert not doc.warnings
    assert first["status"] == "read" and again["status"] == "repeat" and again["same_as"] == 0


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


def one_page_pdf(text):
    content = f"BT /F 14 Tf 20 60 Td ({text}) Tj ET"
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


def silent(data, name="plan.docx"):
    """The file gives none of the picture's text, and says why once."""
    doc = doctwill.load_bytes(name, data)
    assert "LEAK" not in doc.content and "SEEN" not in doc.content
    assert doc.warnings.count(HIDDEN) == 1 and doc.metadata["incomplete"]
    assert not doc.to_dict().get("readings")
    return doc


def test_a_cropped_picture_gives_no_text():
    drawing = emf(font(1, 20), run(10, 40, "SEENleft"), run(200, 40, "LEAKcropped"))
    doc = silent(
        edited(word(("emf", drawing)), "word/document.xml", r"(<a:blip [^>]*/>)", r'\1<a:srcRect r="60000"/>')
    )
    assert "Before the drawing" in doc.content and "After the drawing" in doc.content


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


def test_text_outside_the_clip_of_a_picture_gives_no_text():
    inside = emf(font(1, 20), clip(0, 0, 100, 50), run(20, 40, "SEENin"), run(200, 100, "LEAKoutside"))
    silent(word(("emf", inside)))


def test_text_in_an_excluded_part_of_a_picture_gives_no_text():
    excluded = emf(
        font(1, 20), exclude(150, 75, 320, 160), run(20, 40, "SEENkept"), run(200, 100, "LEAKexcluded")
    )
    silent(word(("emf", excluded)))


def test_text_under_a_saved_clip_gives_no_text():
    saved = emf(
        font(1, 20),
        emr(33),
        clip(0, 0, 10, 10),
        run(200, 100, "LEAKsaved"),
        emr(34, pack("i", -1)),
        run(20, 40, "SEENafter"),
    )
    silent(word(("emf", saved)))


def test_a_wmf_with_its_own_clip_gives_no_text():
    drawing = wmf(
        *WFONT, (0x0416, pack("4h", 25, 50, 0, 0)), wtext(10, 20, b"SEENin"), wtext(200, 100, b"LEAKwmf")
    )
    silent(word(("wmf", drawing)))


def test_white_letters_on_a_white_fill_give_no_text():
    white = emf(
        font(1, 20),
        box(0, 0, 320, 160, 0x80000000),
        ink(0xFFFFFF),
        run(20, 40, "LEAKwhite"),
        ink(0),
        run(20, 100, "SEENblack"),
    )
    silent(word(("emf", white)))


def test_black_letters_on_a_black_fill_give_no_text():
    black = emf(font(1, 20), box(0, 0, 320, 160), ink(0), run(20, 40, "LEAKblack"))
    silent(word(("emf", black)))


def test_white_letters_before_anything_is_painted_give_no_text():
    unpainted = emf(font(1, 20), ink(0xFFFFFF), run(20, 40, "LEAKwhite"), ink(0), run(20, 100, "SEENblack"))
    silent(word(("emf", unpainted)))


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
