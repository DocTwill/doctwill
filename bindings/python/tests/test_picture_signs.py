"""A picture that says something the text does not have leaves a sign at its place on the slide."""

import io
import zipfile

import doctwill
import pytest
from test_hidden_pictures import Reader, shown
from test_office_text import block_text, read, replaced, shape
from test_slide_sight import HEIGHT, WIDTH, frame, picture, png, slides

LARGE = (500, 2000, 6000, 3000)
# Two per cent of the slide.
SMALL = (500, 2000, 1000, 1250)
SIGN = "<!-- picture -->"


def photo(number, place=LARGE, description=None, file=None):
    """The picture `number` of a slide, which shows the file of the same number unless told otherwise."""
    words = "" if description is None else f' descr="{description}"'
    shown = picture(place, number, blip=f"<a:blip r:embed='p{file or number}'/>")
    return shown.replace(" name='x'", f" name='x'{words}")


def album(*shapes, files=12, image=None, master=""):
    """A deck whose slides know the pictures `p1`, `p2` and so on, all of them different files."""
    data = slides(*shapes, master=master)
    kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image"
    links = "".join(
        f'<Relationship Id="p{n}" Type="{kind}" Target="../media/p{n}.png"/>' for n in range(1, files + 1)
    )
    for at in range(1, len(shapes) + 1):
        part = f"ppt/slides/_rels/slide{at}.xml.rels"
        data = replaced(data, part, lambda xml: xml.replace("</Relationships>", links + "</Relationships>"))
    out = io.BytesIO(data)
    with zipfile.ZipFile(out, "a") as target:
        for n in range(1, files + 1):
            # What stands behind the end of a picture makes another file of it.
            target.writestr(f"ppt/media/p{n}.png", image or png() + bytes([n]))
    return out.getvalue()


def words(place=(500, 500, 6000, 600), text="Pumps"):
    return shape(text, place)


def lines(data, **options):
    return [line for line in read(data, "a.pptx", **options).content.splitlines() if line]


def test_a_picture_has_a_sign_at_its_place():
    data = album(words() + photo(3) + words((500, 5500, 6000, 600), "Valves"))
    doc = read(data, "a.pptx")
    assert doc.content == f"Pumps\n\n{SIGN}\n\nValves" and not doc.warnings
    assert [block["kind"] for block in doc.blocks] == ["text", "image", "text"]
    assert doc.blocks[1]["source"] == {"type": "slide", "slide": 1}
    assert block_text(doc, doc.blocks[1]) == SIGN
    assert doc.render("text").split() == ["Pumps", "Valves"]
    assert "<figure></figure>" in doc.render("html") and "<figure></figure>" in doc.render("xml")


def test_a_description_stands_in_the_sign():
    # The first words end no comment, and the marks of Markdown are words here.
    described = "The way of the water -->\nfrom *A* to B"
    data = album(words() + photo(3, description=described.replace(">", "&gt;").replace("\n", "&#10;")))
    doc = read(data, "a.pptx")
    sign = "<!-- picture: The way of the water -- > from *A* to B -->"
    assert doc.content == f"Pumps\n\n{sign}"
    assert doc.render("text").split("\n\n")[1].strip() == "The way of the water -- > from *A* to B"
    assert "<figcaption>The way of the water -- &gt; from *A* to B</figcaption>" in doc.render("html")


@pytest.mark.parametrize(
    "description",
    [
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==",
        "Ein Bild, das Text enthält.&#10;&#10;Beschreibung automatisch generiert.",
        "Imagen que contiene texto&#10;&#10;Descripción generada con confianza alta",
    ],
)
def test_what_no_person_wrote_is_no_description(description):
    assert lines(album(words() + photo(3, description=description))) == ["Pumps", SIGN]


@pytest.mark.parametrize(
    "case, signs",
    {
        "small": (photo(3, SMALL), 0),
        "three per cent": (photo(3, (500, 2000, 1400, 1400)), 1),
        "hangs over the edge": (photo(3, (WIDTH - 200, 0, 4000, HEIGHT)), 0),
        "fills the slide": (photo(3, (0, 0, WIDTH, HEIGHT)) + words(), 1),
        "the same file twice": (photo(3) + photo(4, (0, 0, 3000, 1500), file=3), 1),
        "two files": (photo(3) + photo(4, (0, 0, 3000, 1500)), 2),
        "beside the slide": (photo(3, (WIDTH + 100, 0, 4000, 3000)), 0),
        "without a place": (photo(3).replace(frame(LARGE), ""), 0),
    }.items(),
)
def test_what_is_large_enough_and_shows_has_a_sign(case, signs):
    shapes, count = signs
    assert lines(album(words() + shapes)).count(SIGN) == count, case


def filled(number, text=""):
    """A box whose ground is a picture."""
    content = f"<p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody>" if text else ""
    return (
        f"<p:sp><p:nvSpPr><p:cNvPr id='{number}' name='x'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{frame(LARGE)}"
        f"<a:prstGeom prst='rect'/><a:blipFill><a:blip r:embed='p{number}'/></a:blipFill></p:spPr>{content}</p:sp>"
    )


def test_a_box_filled_with_a_picture_is_one():
    assert lines(album(words() + filled(3))) == ["Pumps", SIGN]
    assert lines(album(words() + filled(3).replace("name='x'", "name='x' descr=''"))) == ["Pumps", SIGN]
    blank = "<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t> </a:t></a:r></a:p></p:txBody></p:sp>"
    assert lines(album(words() + filled(3).replace("</p:sp>", blank))) == ["Pumps", SIGN]
    # Under words it is their ground.
    assert lines(album(words() + filled(3, "Valves"))) == ["Pumps", "Valves"]


def test_words_on_the_master_are_no_slide_with_pictures():
    # They come after the slides.
    fixed = shape("Internal use", (0, 0, 10, 10))
    assert lines(album(words() + photo(3), words() + photo(4), master=fixed)) == ["Pumps", SIGN] * 2 + [
        "Internal use"
    ]


def test_an_ornament_has_no_sign():
    pages = [words(text=f"Page {n}") + photo(3) for n in range(1, 4)]
    others = [words(text=f"Page {n}") for n in range(4, 9)]
    # It stands on three of six slides. On three of eight it is a picture that three slides speak of.
    assert SIGN not in lines(album(*pages, *others[:3]))
    assert lines(album(*pages, *others)).count(SIGN) == 3
    # On both slides of a file, or on all three of a file where one of them is hidden, it is none.
    assert lines(album(*pages[:2])).count(SIGN) == 2
    hidden = replaced(
        album(*pages), "ppt/slides/slide3.xml", lambda xml: xml.replace("<p:sld ", '<p:sld show="0" ', 1)
    )
    assert lines(hidden) == ["Page 1", SIGN, "Page 2", SIGN]


def test_a_description_on_many_slides_is_searched_once(tmp_path):
    logo = photo(3, SMALL, "Arms of the city")
    path = tmp_path / "a.pptx"
    path.write_bytes(album(*[words(text=f"Page {n}") + logo for n in range(1, 5)]))
    doc = doctwill.load(path)
    assert doc.content.count("<!-- picture: Arms of the city -->") == 4
    (item,) = doctwill.ingest(path)
    assert sum(chunk["text"].count("Arms of the city") for chunk in item.chunks) == 1
    assert sum(passage["text"].count("Arms of the city") for passage in doc.passages()) == 1


def test_no_passage_has_a_sign_and_a_notice_names_the_slides(tmp_path):
    plain, shown = words(text="Pumps"), words(text="Valves") + photo(3)
    path = tmp_path / "a.pptx"
    path.write_bytes(
        album(plain, shown, photo(4) + words(text="Seals"), plain, photo(5) + words(text="Bolts"))
    )
    (item,) = doctwill.ingest(path, chunk_size=200)
    assert item.warnings == ["Pictures on slides 2-3, 5 were not read. OCR may be required."]
    assert item.status == "ok" and "picture" not in repr([dict(chunk) for chunk in item.chunks])
    doc = doctwill.load(path)
    assert not doc.warnings and doc.content.count(SIGN) == 3
    # The slide that begins with a picture does not go on with the one before.
    assert [passage["text"] for passage in doc.passages()] == ["Pumps", "Valves", "Seals", "Pumps", "Bolts"]
    assert "picture" not in repr(doctwill.read_layout(path).to_dict()["blocks"]).replace("'image'", "")
    # A description is searched as before, and that picture is not an unread one.
    path.write_bytes(album(plain, words(text="Valves") + photo(3, description="A water mill")))
    (item,) = doctwill.ingest(path)
    assert item.status == "ok" and not item.warnings and "*A water mill*" in item.chunks[-1]["text"]


def test_a_slide_that_shows_only_a_picture_has_no_text(tmp_path):
    path = tmp_path / "a.pptx"
    path.write_bytes(album(photo(3), photo(4)))
    doc = doctwill.load(path)
    assert not doc.content and not doc.blocks
    assert doc.warnings == ["No text in slides 1-2: only pictures. OCR may be required."]
    (item,) = doctwill.ingest(path)
    assert item.status == "needs_ocr" and not item.chunks
    # Beside a slide with words, the sign stands on the one without, whose notice stays as it was.
    path.write_bytes(album(words(), photo(4)))
    doc = doctwill.load(path)
    assert doc.content == f"Pumps\n\n{SIGN}"
    assert doc.warnings == ["No text in slide 2: only pictures. OCR may be required."]
    (item,) = doctwill.ingest(path)
    assert item.warnings == doc.warnings


def test_a_picture_that_is_read_has_no_sign():
    reader = Reader()
    doc = doctwill.load_bytes("a.pptx", album(words() + photo(3), image=shown()), ocr=reader)
    assert reader.seen == ["SHOWN"] and "SHOWN PICTURE 1" in doc.content and "<!--" not in doc.content
