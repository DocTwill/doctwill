"""Words of a slide that nobody sees: beside the slide, or under a picture or a box that lets nothing through."""

import io
import struct
import time
import zipfile
import zlib

import doctwill
import pytest
from test_hidden_pictures import Reader, hidden, shown
from test_office_text import deck, group, read, replaced, shape

WIDTH, HEIGHT = 9144, 6858
BOX = (1000, 2000, 3000, 1000)
OVER = (900, 1900, 3200, 1200)


def png(*alphas):
    """Two by two pixels: without transparency, or with these four values of it."""

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    pixel = [b"\x20\x40\x60" + (bytes([a]) if alphas else b"") for a in alphas or range(4)]
    rows = b"".join(b"\0" + b"".join(pixel[at : at + 2]) for at in (0, 2))
    head = struct.pack(">IIBBBBB", 2, 2, 8, 6 if alphas else 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", head)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


def jpeg(size=(64, 64)):
    image = pytest.importorskip("PIL.Image")
    out = io.BytesIO()
    image.new("RGB", size, "navy").save(out, "JPEG")
    return out.getvalue()


def frame(place, more=""):
    x, y, width, height = (side * 1000 for side in place)
    return f'<a:xfrm{more}><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>'


RECT = '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>'
FILL = '<a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill>'


def picture(place, number=7, more="", outline=RECT, blip="<a:blip r:embed='i'/>"):
    return (
        f"<p:pic><p:nvPicPr><p:cNvPr id='{number}' name='x'/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>"
        f"<p:blipFill>{blip}</p:blipFill><p:spPr>{frame(place, more)}{outline}</p:spPr></p:pic>"
    )


def box(place, words="", number=8, more="", fill=FILL, outline=RECT):
    """A shape with a fill. The words of a text box stand in a shape of the same form."""
    text = f"<p:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></p:txBody>" if words else ""
    return (
        f"<p:sp><p:nvSpPr><p:cNvPr id='{number}' name='x'/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>"
        f"<p:spPr>{frame(place, more)}{outline}{fill}</p:spPr>{text}</p:sp>"
    )


def moved(*numbers):
    targets = "".join(f'<p:tgtEl><p:spTgt spid="{number}"/></p:tgtEl>' for number in numbers)
    return f"<p:timing><p:tnLst><p:par>{targets}</p:par></p:tnLst></p:timing>"


def slides(*shapes, image=None, timing="", master=""):
    data = deck(*shapes, master=master)
    size = f'<p:sldSz cx="{WIDTH}000" cy="{HEIGHT}000"/></p:presentation>'
    data = replaced(data, "ppt/presentation.xml", lambda xml: xml.replace("</p:presentation>", size))
    for at in range(1, len(shapes) + 1):
        part = f"ppt/slides/slide{at}.xml"
        data = replaced(data, part, lambda xml: xml.replace("</p:cSld>", "</p:cSld>" + timing))
    return with_image(data, png() if image is None else image)


def with_image(data, image):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as source, zipfile.ZipFile(out, "w") as target:
        for item in source.infolist():
            target.writestr(item, image if item.filename.endswith("image1.png") else source.read(item))
    return out.getvalue()


def moved_group(place, *members):
    """A group whose members count in the space of the slide, and which stands at `place`."""
    inner = f'<a:chOff x="0" y="0"/><a:chExt cx="{WIDTH}000" cy="{HEIGHT}000"/></a:xfrm>'
    own = frame(place).replace("</a:xfrm>", inner)
    return group(*members).replace("<p:grpSpPr/>", f"<p:grpSpPr>{own}</p:grpSpPr>")


def words(doc):
    """The text of a deck without the signs of its pictures."""
    return doc.content.replace("<!-- picture -->", "").strip()


HIDDEN = {
    "under a picture": shape("LEAK", BOX) + picture(OVER),
    "under a picture of the same size": shape("LEAK", BOX) + picture(BOX),
    "under a box": shape("LEAK", BOX) + box(OVER),
    "under a box with words": shape("LEAK", BOX) + box(OVER, "SEEN"),
    "under a member of a group": shape("LEAK", BOX) + moved_group((0, 0, WIDTH, HEIGHT), picture(OVER)),
    "in a group under a picture": moved_group((0, 0, WIDTH, HEIGHT), shape("LEAK", BOX)) + picture(OVER),
    "on the left": shape("LEAK", (-3100, 0, 3000, 1000)),
    "on the right": shape("LEAK", (WIDTH + 10, 0, 3000, 1000)),
    "above": shape("LEAK", (0, -1100, 3000, 1000)),
    "below": shape("LEAK", (0, HEIGHT + 10, 3000, 1000)),
    "in a group beside the slide": moved_group((WIDTH + 100, 0, 900, 600), shape("LEAK", BOX)),
}


@pytest.mark.parametrize("case", sorted(HIDDEN))
def test_words_that_nobody_sees_are_withheld_and_counted(tmp_path, case):
    path = tmp_path / "a.pptx"
    path.write_bytes(slides(shape("SEEN before", (0, 0, 900, 500)) + HIDDEN[case]))
    doc = doctwill.load(path)
    assert "SEEN before" in doc.content and "LEAK" not in doc.content and not doc.warnings
    assert doc.metadata["hidden_content"] == {"shapes": 1}
    (item,) = doctwill.ingest(path)
    graph = doctwill.read_layout(path)
    assert "LEAK" not in repr([dict(chunk) for chunk in item.chunks]) + repr(graph.to_dict())
    assert "SEEN before" in repr([dict(chunk) for chunk in item.chunks])


SEEN = {
    "over the picture": picture(OVER) + shape("SEEN", BOX),
    "under half a picture": shape("SEEN", BOX) + picture((900, 1900, 1600, 1200)),
    "under a turned picture": shape("SEEN", BOX) + picture(OVER, more=' rot="600000"'),
    "under an outline without corners": shape("SEEN", BOX)
    + picture(OVER, outline=RECT.replace("rect", "ellipse")),
    "under a drawn outline": shape("SEEN", BOX) + picture(OVER, outline="<a:custGeom/>"),
    "under a pale picture": shape("SEEN", BOX)
    + picture(OVER, blip="<a:blip r:embed='i'><a:alphaModFix amt='40000'/></a:blip>"),
    "under a small picture in a large frame": shape("SEEN", BOX)
    + picture(OVER, blip="<a:blip r:embed='i'/><a:stretch><a:fillRect l='20000'/></a:stretch>"),
    "under a picture that is not there": shape("SEEN", BOX) + picture(OVER, blip="<a:blip r:embed='none'/>"),
    "under a pale box": shape("SEEN", BOX)
    + box(OVER, fill=FILL.replace("/></a:solidFill>", '><a:alpha val="50000"/></a:srgbClr></a:solidFill>')),
    "under a box without a fill": shape("SEEN", BOX) + box(OVER, fill="<a:noFill/>"),
    "under a box without an outline": shape("SEEN", BOX) + box(OVER, outline=""),
    "partly beside the slide": shape("SEEN", (-2900, 0, 3000, 1000)),
    "a frame without a height above": shape("SEEN", (0, -10, 3000, 0)),
    "a place that nobody gives": shape("SEEN") + picture(OVER),
    "a hidden cover": shape("SEEN", BOX) + picture(OVER).replace("id='7'", "id='7' hidden='1'"),
}


@pytest.mark.parametrize("case", sorted(SEEN))
def test_words_that_may_show_stay(case):
    doc = read(slides(SEEN[case]), "a.pptx")
    assert "SEEN" in doc.content and not doc.metadata.get("hidden_content", {}).get("shapes")


@pytest.mark.parametrize("number", [2, 7, 9])
def test_what_an_animation_moves_can_show(number):
    # The text itself, its cover, or a group around the text.
    words = group(shape("SEEN", BOX)).replace('id="3"', 'id="9"').replace("id='3'", "id='9'")
    assert "9" in words
    covered = slides(words + picture(OVER), timing=moved(number))
    assert "SEEN" in read(covered, "a.pptx").content
    beside = slides(shape("SEEN", (WIDTH + 10, 0, 3000, 1000)), timing=moved(2))
    assert "SEEN" in read(beside, "a.pptx").content
    # Another shape that moves shows nothing of this one.
    other = read(slides(shape("LEAK", BOX) + picture(OVER), timing=moved(41)), "a.pptx")
    assert "LEAK" not in other.content


@pytest.mark.parametrize("reuse", [False, True], ids=["distinct images", "same image"])
def test_only_the_visible_picture_is_extracted_and_sent_to_ocr(reuse):
    covered = picture(BOX).replace("name='x'", "name='x' descr='LEAK'")
    data = slides(covered + box(BOX, "Plan"), picture(BOX), image=shown())
    if not reuse:
        part = "ppt/slides/_rels/slide1.xml.rels"
        out = io.BytesIO(replaced(data, part, lambda xml: xml.replace("image1.png", "old.png")))
        with zipfile.ZipFile(out, "a") as archive:
            archive.writestr("ppt/media/old.png", hidden())
        data = out.getvalue()

    plain = doctwill.load_bytes("a.pptx", data)
    assert "Plan" in plain.content and "LEAK" not in plain.content
    assert plain.metadata["hidden_content"] == {"pictures": 1}

    reader = Reader()
    doc = doctwill.load_bytes("a.pptx", data, ocr=reader, extract_images=True)
    assert reader.seen == ["SHOWN"]
    assert "PICTURE 1" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"pictures": 1}
    (image,) = doc.images
    (reading,) = doc.to_dict()["readings"]
    assert image["source"] == reading["source"] == {"type": "slide", "slide": 2}


@pytest.mark.parametrize(
    "shapes",
    [
        picture(BOX) + box(OVER),
        moved_group((0, 0, WIDTH, HEIGHT), picture(BOX)) + box(OVER),
        picture(BOX) + moved_group((0, 0, WIDTH, HEIGHT), box(OVER)),
    ],
)
def test_a_covered_picture_never_reaches_ocr(shapes):
    data = slides(shape("Plan", (0, 0, 900, 500)) + shapes, image=hidden())
    reader = Reader()
    doc = doctwill.load_bytes("a.pptx", data, ocr=reader, extract_images=True)
    assert not reader.seen and not doc.readings and not doc.images
    assert doc.content == "Plan" and doc.metadata["hidden_content"] == {"pictures": 1}


@pytest.mark.parametrize(
    ("shapes", "timing"),
    [
        (box(OVER) + picture(BOX), ""),
        (picture(BOX) + box((1001, 2000, 3000, 1000)), ""),  # A narrow strip shows.
        (picture(BOX) + box(BOX, more=' rot="1000"'), ""),
        (picture(BOX) + box(OVER, outline=RECT.replace("rect", "ellipse")), ""),
        (picture(BOX) + box(OVER, fill="<a:noFill/>"), ""),
        (picture(BOX) + box(OVER, outline=""), ""),
        (picture(BOX) + box(OVER).replace("id='8'", "id='8' hidden='1'"), ""),
        (picture(BOX) + box(OVER, fill=FILL.replace("/>", '><a:alpha val="90000"/></a:srgbClr>')), ""),
        (picture(BOX) + box(OVER), moved(7)),
        (picture(BOX) + box(OVER), moved(8)),
    ],
)
def test_a_picture_that_may_show_reaches_ocr(shapes, timing):
    reader = Reader()
    data = slides(shapes, image=shown(), timing=timing)
    doc = doctwill.load_bytes("a.pptx", data, ocr=reader, extract_images=True)
    assert len(reader.seen) == len(doc.images) == 1 and "PICTURE 1" in doc.content
    assert "pictures" not in doc.metadata.get("hidden_content", {})


def test_a_picture_hides_words_where_no_pixel_lets_them_through():
    covered = shape("WORDS", BOX) + picture(OVER)
    for image, shows in [
        (png(), False),
        (png(255, 255, 255, 255), False),
        (png(255, 255, 254, 255), True),
        (png()[:60], True),
        (jpeg(), False),
        (jpeg()[:200], True),
        (
            b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><rect width='9' height='9'/></svg>",
            True,
        ),
        (b"\xd7\xcd\xc6\x9a any metafile", True),
        (b"", True),
    ]:
        doc = read(slides(covered, image=image), "a.pptx")
        assert ("WORDS" in doc.content) is shows, image[:20]


@pytest.mark.parametrize("length", [0, 90_000], ids=["one thread", "several threads"])
def test_with_too_many_pixels_the_first_slides_count(length):
    """Threads that share the slides of a long deck do not decide which pictures are looked at."""
    count, parts = 24, {}
    data = slides(*(shape(f"WORDS{at:02}", BOX) + picture(OVER) for at in range(count)))
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        for name in source.namelist():
            part = source.read(name)
            if name.startswith("ppt/slides/_rels/"):
                own = f"image{name.removeprefix('ppt/slides/_rels/slide').split('.')[0]}.png"
                part = part.replace(b"image1.png", own.encode())
                parts[f"ppt/media/{own}"] = png()
            elif name.startswith("ppt/slides/"):
                part = part.replace(b"</p:cSld>", b"</p:cSld><!--" + b"x" * length + b"-->")
            parts[name] = part
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target:
        for name, part in parts.items():
            target.writestr(name, part)
    for _ in range(5):
        # Four pictures of four pixels are looked at in one deck.
        text = read(out.getvalue(), "a.pptx", max_pixels=4).content
        assert [at for at in range(count) if f"WORDS{at:02}" not in text] == [0, 1, 2, 3]


def test_a_title_that_does_not_show_names_its_slide_unless_other_words_do():
    title = shape("Pump hall", BOX, kind="title")
    beside = shape("Pump hall", (0, -1100, 3000, 1000), kind="title")
    # The author laid a picture over the title, or moved it away, so that the slide has a name.
    for named in (title + picture(OVER), beside + picture(OVER), beside + shape("Words", BOX)):
        doc = read(slides(named), "a.pptx")
        assert doc.content.startswith("## Pump hall") and "hidden_content" not in doc.metadata
    old = shape("LEAK", BOX, kind="title")
    for replaced_by in (
        # Other words stand at its place, in the cover itself or on it.
        old + box(OVER, "Valves"),
        old + picture(OVER) + shape("Valves", BOX),
        # Another title shows.
        old + picture(OVER) + shape("Valves", (0, 0, 900, 500), kind="title"),
    ):
        doc = read(slides(replaced_by), "a.pptx")
        assert "LEAK" not in doc.content and "Valves" in doc.content
        assert doc.metadata["hidden_content"] == {"shapes": 1}


def test_places_come_from_the_layout_and_its_master():
    body = shape("LEAK", kind="body")
    data = slides(body + picture(OVER), shape("SEEN", kind="body"))
    layout = shape("Prompt", BOX, kind="body")
    for part in ("slideLayouts/slideLayout1.xml", "slideMasters/slideMaster1.xml"):
        placed = replaced(data, f"ppt/{part}", lambda xml: xml.replace("</p:spTree>", layout + "</p:spTree>"))
        doc = read(placed, "a.pptx")
        assert "LEAK" not in doc.content and "SEEN" in doc.content
    # A layout that says nothing of the place leaves the words where they are.
    assert "LEAK" in read(data, "a.pptx").content


def lines(count, text="SEEN hangs out of the frame", size=""):
    run = f"<a:r><a:rPr{size}/><a:t>{text}</a:t></a:r>"
    return "".join(f"<a:p>{run}</a:p>" for _ in range(count))


def open_row(place, align):
    """One long row that begins, ends or has its middle at a small frame."""
    long = shape("", place, paragraphs=lines(1, "SEEN words of one row that is far longer than its frame"))
    long = long.replace("<a:bodyPr/>", '<a:bodyPr wrap="none"/>')
    return long.replace("<a:p>", f'<a:p><a:pPr algn="{align}"/>')


def held(place, uri, what):
    """What is no shape of its own: a table, a chart or an embedded object."""
    x, y, width, height = (side * 1000 for side in place)
    return (
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id='5' name='t'/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>"
        f'<p:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></p:xfrm><a:graphic>'
        f'<a:graphicData uri="{uri}">{what}</a:graphicData></a:graphic></p:graphicFrame>'
    )


def table(place, rows, high=9):
    cell = "<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></a:txBody></a:tc>".format
    body = "".join(f'<a:tr h="{high}">{cell(row)}</a:tr>' for row in rows)
    grid = '<a:tblGrid><a:gridCol w="9"/></a:tblGrid>'
    uri = "http://schemas.openxmlformats.org/drawingml/2006/table"
    return held(place, uri, f"<a:tbl>{grid}{body}</a:tbl>")


def embedded(place):
    """An object with the picture that stands for it, as PowerPoint writes both."""
    inner = f'<p:oleObj name="Sheet" progId="Excel.Sheet.12"><p:embed/>{picture(place)}</p:oleObj>'
    return held(place, "http://schemas.openxmlformats.org/presentationml/2006/ole", inner)


LOW = (1000, 1500, 5000, 400)


@pytest.mark.parametrize(
    "shapes",
    [
        shape("", LOW, paragraphs=lines(7)) + picture(LOW),
        shape("", LOW, paragraphs=lines(7)) + box(LOW),
        shape("", LOW, paragraphs=lines(1, "SEEN " + "and more words " * 12)) + picture(LOW),
        shape("", LOW, paragraphs=lines(1, "SEEN", size=' sz="6000"')) + picture(LOW),
        shape("", (1000, -500, 5000, 450), paragraphs=lines(7)),
        shape("", (1000, HEIGHT + 5, 5000, 400), paragraphs=lines(8)),
        open_row((WIDTH + 5, 2000, 300, 400), "r"),
        open_row((WIDTH + 5, 2000, 300, 400), "ctr"),
        open_row((1000, 2000, 400, 400), "l") + picture((950, 1950, 500, 500)),
        table((500, -400, 6000, 300), ["SEEN"] * 21),
    ],
)
def test_words_that_hang_out_of_their_frame_show(shapes):
    doc = read(slides(shapes), "a.pptx")
    assert "SEEN" in doc.content and "hidden_content" not in doc.metadata


@pytest.mark.parametrize(
    "shapes",
    [
        # The words fit, also those of a frame that is a little low.
        shape("", LOW, paragraphs=lines(1, "LEAK")) + picture(LOW),
        shape("", LOW, paragraphs=lines(2, "LEAK", size=' sz="1200"')) + picture(LOW),
        shape("", (1000, 1500, 5000, 150), kind="dt", paragraphs=lines(1, "LEAK")) + picture(LOW),
        # The picture is as large as they are, or they hang where the slide is not.
        shape("", (1000, 1500, 5000, 100), paragraphs=lines(3, "LEAK")) + picture((900, 100, 5200, 3000)),
        shape("", (-6000, 1500, 5000, 100), paragraphs=lines(9, "LEAK")),
        table((-7000, 1000, 6000, 300), ["LEAK"] * 21),
    ],
)
def test_words_that_do_not_come_out_of_the_cover_stay_out(shapes):
    doc = read(slides(shapes + shape("SEEN", BOX)), "a.pptx")
    assert words(doc) == "SEEN" and doc.metadata["hidden_content"] == {"shapes": 1}


@pytest.mark.parametrize("cover", [picture(OVER), box(OVER), box((0, 0, WIDTH, HEIGHT)), box(OVER, "SEEN")])
def test_a_table_wholly_under_a_cover_stays_out(tmp_path, cover):
    path = tmp_path / "a.pptx"
    path.write_bytes(slides(table(BOX, ["LEAK one", "LEAK two"]) + cover + shape("SEEN", (0, 0, 900, 500))))
    doc = doctwill.load(path)
    assert "SEEN" in doc.content and doc.metadata["hidden_content"] == {"shapes": 1}
    (item,) = doctwill.ingest(path)
    everything = doc.content + repr([dict(chunk) for chunk in item.chunks]) + repr(doctwill.read_layout(path))
    assert "LEAK" not in everything and not doc.warnings


@pytest.mark.parametrize(
    "shapes",
    [
        # One row lies under the picture, or the picture under the table.
        table(BOX, ["one", "SEEN"]) + picture((900, 1900, 3200, 600)),
        picture(OVER) + table(BOX, ["SEEN"]),
        # More rows than the frame has room for, and rows that are higher than the frame.
        table(BOX, ["one"] * 9 + ["SEEN"]) + picture(OVER),
        table(BOX, ["one", "SEEN"], high=1_000_000) + picture(OVER),
        table(BOX, ["SEEN"]) + picture(OVER, blip="<a:blip r:embed='none'/>"),
    ],
)
def test_a_table_that_may_show_stays(shapes):
    doc = read(slides(shapes), "a.pptx")
    assert "SEEN" in doc.content and "hidden_content" not in doc.metadata


def test_the_picture_of_an_object_does_not_cover_it():
    doc = read(slides(shape("SEEN", (0, 0, 900, 500)) + embedded(BOX)), "a.pptx")
    assert "<!-- picture -->" in doc.content and "hidden_content" not in doc.metadata
    # Another picture does.
    doc = read(slides(shape("SEEN", (0, 0, 900, 500)) + embedded(BOX) + box(OVER)), "a.pptx")
    assert doc.content == "SEEN"


def test_what_stands_beside_the_slide_says_nothing():
    parked = picture((WIDTH + 100, 0, 900, 900)).replace("name='x'", "name='x' descr='LEAK of a pump'")
    aside = table((-9000, 0, 3000, 1000), ["LEAK"])
    doc = read(slides(shape("SEEN", BOX) + aside + parked), "a.pptx")
    assert doc.content == "SEEN" and doc.metadata["hidden_content"] == {"shapes": 1, "pictures": 1}


def test_many_shapes_take_bounded_time():
    shapes = "".join(shape(f"Words {i}", BOX) + picture(OVER) for i in range(3000))
    doc = read(slides(shapes + shape("SEEN", BOX)), "a.pptx")
    # Every opaque placement covers its predecessors. Exactly one
    # picture remains visible, above all 3,000 hidden text boxes.
    assert doc.content == "<!-- picture -->\n\nSEEN"
    assert doc.metadata["hidden_content"] == {"shapes": 3000, "pictures": 2999}


@pytest.mark.parametrize("copies", [2, 5])
def test_coincident_copies_keep_only_the_top_picture(copies):
    reader = Reader()
    data = slides("".join(picture(BOX, number=20 + i) for i in range(copies)), image=shown())
    doc = doctwill.load_bytes("deck.pptx", data, ocr=reader, extract_images=True)
    assert reader.seen == ["SHOWN"]
    assert doc.metadata["hidden_content"] == {"pictures": copies - 1}
    assert len(doc.images) == 1 and len(doc.images[0]["places"]) == 1


@pytest.mark.parametrize("where", ["layout", "master"])
def test_the_last_of_many_placeholders_is_found_as_fast_as_the_first(where):
    many = 30_000
    # The numbers and words differ, so that the parts do not deflate too well to be read.
    prompts = [shape("", (0, 0, 10, 10), kind=f'body" idx="{number}') for number in range(1, many)]
    leaks = "".join(shape(f"LEAK {n}", kind=f'body" idx="{many}') for n in range(many))
    dates = "".join(shape("", kind=f'dt" idx="{number}') for number in range(1, many))

    def spent(first):
        if where == "layout":
            asked = shape("", BOX, kind=f'body" idx="{many}')
            data, part = slides(leaks + picture(OVER) + shape("SEEN", BOX)), "slideLayouts/slideLayout1.xml"
        else:
            # Every date of the layout looks for the date of the master.
            asked, part = shape("", BOX, kind="dt"), "slideMasters/slideMaster1.xml"
            data = slides(shape("LEAK", kind='dt" idx="7') + picture(OVER) + shape("SEEN", BOX))
            tree = dates + "</p:spTree>"
            data = replaced(
                data, "ppt/slideLayouts/slideLayout1.xml", lambda xml: xml.replace("</p:spTree>", tree)
            )
        rows = [asked, *prompts] if first else [*prompts, asked]
        data = replaced(
            data, f"ppt/{part}", lambda xml: xml.replace("</p:spTree>", "".join(rows) + "</p:spTree>")
        )
        seconds = []
        for _ in range(3):
            start = time.process_time()
            doc = read(data, "a.pptx")
            seconds.append(time.process_time() - start)
        # The words stand where the placeholder asked for does, and that is under the picture.
        assert words(doc) == "SEEN" and not doc.warnings
        return min(seconds)

    assert spent(first=False) < 3 * spent(first=True)
