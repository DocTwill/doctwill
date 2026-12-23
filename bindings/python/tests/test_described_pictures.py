"""What somebody wrote about a picture shows on no page. A slide or a file that says nothing else has no text,
and the reader says so where OCR could help. The words themselves stay where they were."""

import base64
import io
from email.message import EmailMessage
from functools import partial

import doctwill
import pytest
from test_ocr_objects import opendocument, scan

SLIDES = "No text in slide{} {}: only pictures. OCR may be required."
FILE = "No text in the document: only pictures. OCR may be required."
BODY = "The body of the document has no text, only pictures. OCR may be required."


class Reader:
    provider, model = "stand-in", "words"

    def __init__(self):
        self.seen = 0

    def recognize(self, picture, neighbors):
        self.seen += 1
        return f"words {self.seen}"


def deck(*slides):
    """Slides of a title, which can be empty, and the descriptions of their pictures."""
    pptx = pytest.importorskip("pptx")
    show = pptx.Presentation()
    for n, (title, alts) in enumerate(slides):
        slide = show.slides.add_slide(show.slide_layouts[5 if title else 6])
        if title:
            slide.shapes.title.text = title
        for i, alt in enumerate(alts):
            left, top, width, height = 500_000 + 4_200_000 * i, 2_000_000, 4_000_000, 1_500_000
            shown = slide.shapes.add_picture(io.BytesIO(scan(f"PLAN {n}{i}")), left, top, width, height)
            shown._element.nvPicPr.cNvPr.set("descr", alt)
    data = io.BytesIO()
    show.save(data)
    return data.getvalue()


def word(*parts, header=None, together=False):
    """Paragraphs of text, and pictures as a tuple of their description."""
    docx = pytest.importorskip("docx")
    document = docx.Document()
    if header:
        document.sections[0].header.paragraphs[0].text = header
    run = None
    for n, part in enumerate(parts):
        if isinstance(part, str):
            document.add_paragraph(part)
            continue
        if run is None or not together:
            run = document.add_paragraph().add_run()
        else:
            run.add_break()
        run.add_picture(io.BytesIO(scan(f"PLAN {n}")))
        run._element.xpath(".//wp:docPr")[-1].set("descr", part[0])
    data = io.BytesIO()
    document.save(data)
    return data.getvalue()


def frame(n, words=""):
    return (
        f'<draw:frame draw:name="p{n}" svg:width="8cm" svg:height="3cm" svg:x="2cm" svg:y="4cm">'
        f'<draw:image xlink:href="Pictures/{n}.png"/>{words and f"<svg:desc>{words}</svg:desc>"}</draw:frame>'
    )


PICTURES = {f"Pictures/{n}.png": scan(f"PLAN {n}") for n in range(3)}


@pytest.fixture
def checked(tmp_path):
    return partial(check, tmp_path)


def check(folder, name, data, warnings, content=None, status=None):
    """The warnings without OCR, and the pictures that are sent with it."""
    path = folder / name
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert doc.warnings == warnings, doc.warnings
    if content is not None:
        assert doc.content == content
    (item,) = doctwill.ingest(path)
    assert item.status == status, (item.status, item.warnings)
    reader = Reader()
    read = doctwill.load(path, ocr=reader)
    assert not any("only pictures" in w or "OCR may" in w for w in read.warnings)
    return reader.seen


def test_a_slide_whose_only_words_describe_its_picture_is_named(checked):
    data = deck(("", ["1"]), ("Pumps", ["2"]), ("", ["A water mill", ""]), ("Valves", []))
    text = "<!-- picture: 1 -->\n\n## Pumps\n\n<!-- picture: 2 -->\n\n<!-- picture: A water mill -->\n\n<!-- picture -->\n\n## Valves"
    assert checked("a.pptx", data, [SLIDES.format("s", "1, 3")], text, "partial") == 4
    # A deck of such slides alone.
    text = "<!-- picture: 1 -->\n\n<!-- picture: 2 -->"
    assert (
        checked("a.pptx", deck(("", ["1"]), ("", ["2"])), [SLIDES.format("s", "1-2")], text, "partial") == 2
    )


def test_a_slide_of_an_opendocument_show_is_named_as_well(checked):
    slide = '<draw:page draw:name="s{}">{}</draw:page>'
    text = '<draw:frame svg:width="8cm" svg:height="2cm" svg:x="1cm" svg:y="1cm"><draw:text-box><text:p>Pumps</text:p></draw:text-box></draw:frame>'
    body = slide.format(1, frame(0, "1")) + slide.format(2, text + frame(1, "2")) + slide.format(3, frame(2))
    seen = checked(
        "a.odp", opendocument("odp", body, PICTURES), [SLIDES.format("s", "1, 3")], status="partial"
    )
    assert seen == 3


def test_a_document_whose_only_words_describe_its_pictures_has_no_text(checked):
    assert checked("a.docx", word(("1",), ("A mill",)), [FILE], "*1*\n\n*A mill*", "partial") == 2
    assert checked("a.docx", word(("1",), ("",), header="Alder Ltd"), [BODY], status="partial") == 2
    assert checked("a.docx", word(("",), header="Alder Ltd"), [BODY], "Alder Ltd", "partial") == 1
    # A word beside them is text.
    assert checked("a.docx", word("Fig. 1", ("1",)), [], "Fig. 1\n\n*1*", "ok") == 1


def test_the_break_of_a_line_between_two_pictures_is_no_text():
    data = word(("",), ("",), together=True)
    doc = doctwill.load_bytes("a.docx", data)
    assert not doc.content.strip("\\\n ") and doc.warnings == [FILE]


def test_an_opendocument_text_of_pictures_asks_for_ocr(checked):
    body = "".join(f"<text:p>{frame(n, words)}</text:p>" for n, words in enumerate(("1", "A mill")))
    assert checked("a.odt", opendocument("odt", body, PICTURES), [FILE], "1\n\nA mill", "partial") == 2
    body = f"<text:p>{frame(0)}</text:p>"
    assert checked("a.odt", opendocument("odt", body, PICTURES), [FILE], "", "needs_ocr") == 1
    body += "<text:p>Pumps</text:p>"
    assert checked("a.odt", opendocument("odt", body, PICTURES), [], "Pumps", "ok") == 1
    # A drawing that somebody described is no picture that OCR could read.
    body = "<text:p><draw:g><svg:desc>River</svg:desc></draw:g></text:p>"
    assert not doctwill.load_bytes("a.odt", opendocument("odt", body)).warnings


def test_a_page_and_a_message_whose_only_words_describe_their_pictures(checked):
    data = [base64.b64encode(p).decode() for p in PICTURES.values()]
    page = "<html><body>{}</body></html>".format
    shown = '<p><img src="data:image/png;base64,{}" alt="{}"></p>'.format
    both = shown(data[0], "1") + shown(data[1], "A *mill*")
    assert checked("a.html", page(both).encode(), [FILE], "1\n\nA *mill*", "partial") == 2
    assert checked("a.html", page(both + "<p>Pumps</p>").encode(), [], status="ok") == 2
    mail = EmailMessage()
    mail["Subject"], mail["From"], mail["To"] = "Plan", "a@example.org", "b@example.org"
    mail.set_content(page('<img src="cid:p" alt="A mill">'), subtype="html")
    mail.add_related(PICTURES["Pictures/0.png"], "image", "png", cid="<p>")
    warning = "No text in the body of the message: only pictures. OCR may be required."
    assert checked("a.eml", bytes(mail), [warning], status="partial") == 1
