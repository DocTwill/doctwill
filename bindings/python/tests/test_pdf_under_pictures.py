"""Texts under a picture that is painted later: a scan shows the words of its own text layer, a photo hides them."""

import io
import zlib

import doctwill
import pytest
from test_pdf_hidden_text import BODY, WIDE_FONT, _page, _stream

ROWS = [
    "harbour master reports each morning at six",
    "the ferry leaves at nine and comes back late",
    "four crates of oranges stand on the old quay",
    "nobody asked for the blue bicycle again today",
    "a storm took the roof of the village school",
    "the baker opens early in the winter months",
]
SHARP = 2  # Pixels for each point.
HEAD = "/Type/XObject/Subtype/Image/BitsPerComponent 8/ColorSpace/DeviceGray/Filter/FlateDecode"
WHOLE = "q 400 0 0 200 60 400 cm /X20 Do Q\n"


def _picture(draw_on=None, ground=255):
    """The pixels of a picture of 400 by 200 points."""
    image = pytest.importorskip("PIL.Image").new("L", (400 * SHARP, 200 * SHARP), ground)
    if draw_on:
        draw_on(image)
    return image


def _packed(image, more=""):
    wide, high = image.size
    return _stream(zlib.compress(image.tobytes()), f"{HEAD}/Width {wide}/Height {high}{more}".encode())


def _printed(rows=ROWS, down=0):
    """What draws some rows of words, and the same words as a text layer: each one where it stands in the picture."""
    font = pytest.importorskip("PIL.ImageFont").load_default(12 * SHARP)
    words = []
    for n, row in enumerate(rows):
        x = 10.0
        for word in row.split():
            wide = font.getlength(word) / SHARP
            words.append((x, 24 + 30 * n, word, wide))
            x += wide + 4

    def draw_on(image):
        pen = pytest.importorskip("PIL.ImageDraw").Draw(image)
        for x, y, word, _ in words:
            pen.text((x * SHARP, (y + down) * SHARP), word, fill=0, font=font, anchor="ls")

    layer = "".join(
        f"BT /F2 12 Tf {100 * wide / (7.2 * len(word)):.2f} Tz 1 0 0 1 {60 + x:.2f} {600 - y} Tm "
        f"<{''.join(f'{ord(letter):04X}' for letter in word)}> Tj ET\n"
        for x, y, word, wide in words
    )
    return draw_on, layer


def _photo(image):
    """Light and dark places as large as letters."""
    wide, high = image.size
    image.putdata(
        [(x // 9 * 53 + y // 7 * 91 + x * y // 9000) % 256 for y in range(high) for x in range(wide)]
    )


def _read(path, content, pictures, resources=""):
    """The rows that are read, and how many strings are left out."""
    names = "".join(f"/X{number} {number} 0 R" for number in pictures)
    objects = WIDE_FONT | pictures
    resources = f"/XObject<<{names}>>{resources}"
    _page(path / "page.pdf", BODY + content, resources, "", objects, "", "0 0 612 792", "/F2 6 0 R")
    loaded = doctwill.load(path / "page.pdf")
    content = " ".join(loaded.content.replace("|", " ").split())
    assert "second below it" in content
    return [row for row in ROWS if row in content], loaded.metadata.get("hidden_content", {}).get("text", 0)


def test_a_scan_shows_the_text_under_it(tmp_path):
    draw_on, layer = _printed()
    assert _read(tmp_path, f"0 g\n{layer}{WHOLE}", {20: _packed(_picture(draw_on))}) == (ROWS, 0)


def _fax(image, k, black, reverse, chained):
    """One TIFF strip provides a Group 3 or Group 4 stream, including odd-width row padding."""
    pillow = pytest.importorskip("PIL.Image")
    width, height = image.size
    out = io.BytesIO()
    image.save(out, "TIFF", compression="group4" if k < 0 else "group3", tiffinfo={278: height})
    with pillow.open(out) as tiff:
        (start,), (length,) = tiff.tag_v2[273], tiff.tag_v2[279]
    data = out.getvalue()[start : start + length]
    options = f"<</K {k}/Columns {width}/Rows {height}/BlackIs1 {str(black).lower()}>>"
    filters = f"/Filter/CCITTFaxDecode/DecodeParms{options}"
    if chained:
        data = data.hex().encode() + b">"
        filters = f"/Filter[/ASCIIHexDecode/CCITTFaxDecode]/DecodeParms[null {options}]"
    decode = "/Decode[1 0]" if reverse else ""
    header = (
        f"/Type/XObject/Subtype/Image/BitsPerComponent 1/ColorSpace/DeviceGray/Width {width}/Height {height}"
    )
    return _stream(data, (header + filters + decode).encode())


@pytest.mark.parametrize(
    ("k", "black", "reverse", "chained"),
    [
        (-1, False, False, False),
        (-1, True, False, True),
        (0, False, True, True),
        (0, True, True, False),
    ],
)
@pytest.mark.parametrize("ink", ["matching", "shifted", "blank"])
def test_an_odd_width_fax_only_shows_its_own_text(tmp_path, k, black, reverse, chained, ink):
    pillow = pytest.importorskip("PIL.Image")
    draw, layer = _printed()
    if ink == "shifted":
        draw = _printed(down=14)[0]
    image = _picture(None if ink == "blank" else draw)
    if black != reverse:
        image = image.point(lambda value: 255 - value)
    image = image.convert("1", dither=pillow.Dither.NONE).resize((1763, 881), pillow.Resampling.NEAREST)
    shown, hidden = _read(tmp_path, f"0 g\n{layer}{WHOLE}", {20: _fax(image, k, black, reverse, chained)})
    assert shown == (ROWS if ink == "matching" else [])
    assert hidden == (0 if ink == "matching" else len(" ".join(ROWS).split()))


@pytest.mark.parametrize("dark", [120, 200])
def test_a_grey_scan_shows_the_text_under_it(tmp_path, dark):
    # Old paper is not white.
    draw_on, layer = _printed()
    assert _read(tmp_path, f"0 g\n{layer}{WHOLE}", {20: _packed(_picture(draw_on, dark))}) == (ROWS, 0)


@pytest.mark.parametrize("name", ["a photo", "a white sheet", "a black sheet", "other lines"])
def test_a_picture_of_something_else_hides_the_text(tmp_path, name):
    other, _ = _printed([row[::-1] for row in ROWS], down=14)
    pictures = {
        "a photo": (_photo,),
        "a white sheet": (),
        "a black sheet": (None, 0),
        "other lines": (other,),
    }
    _, layer = _printed()
    rows, hidden = _read(tmp_path, f"0 g\n{layer}{WHOLE}", {20: _packed(_picture(*pictures[name]))})
    assert rows == [] and hidden == len(" ".join(ROWS).split())


@pytest.mark.parametrize("shown", [True, False])
def test_a_picture_in_stripes_counts_as_one(tmp_path, shown):
    # Each one covers only a part of the letters of a line.
    draw_on, layer = _printed()
    whole, high = _picture(draw_on if shown else _photo), 8
    stripes = {
        20 + n: _packed(whole.crop((0, n * high * SHARP, 400 * SHARP, (n + 1) * high * SHARP)))
        for n in range(25)
    }
    paint = "".join(f"q 400 0 0 {high} 60 {600 - (n + 1) * high} cm /X{20 + n} Do Q\n" for n in range(25))
    rows, hidden = _read(tmp_path, f"0 g\n{layer}{paint}", stripes)
    assert rows == (ROWS if shown else []) and (hidden == 0) == shown


def test_the_letters_of_a_scan_can_be_a_stencil_over_empty_paper(tmp_path):
    draw_on, layer = _printed()
    ink = _picture(draw_on).point(lambda light: 255 - light)
    pictures = {20: _packed(_picture()), 21: _packed(_picture(ground=0), "/SMask 22 0 R"), 22: _packed(ink)}
    content = f"0 g\n{layer}{WHOLE}{WHOLE.replace('X20', 'X21')}"
    assert _read(tmp_path, content, pictures) == (ROWS, 0)


@pytest.mark.parametrize("free", [True, False])
def test_the_clip_of_a_picture_can_leave_the_text_free(tmp_path, free):
    # The clip has a hole or a corner there, and its box is as large as the picture.
    clip = "60 400 m 460 400 l 460 600 l 60 600 l h "
    clip += "62 402 396 196 re W* n" if free else "460 400 9 9 re W n"
    _, layer = _printed()
    paint = WHOLE.replace("q ", f"q {clip} ", 1)
    rows, hidden = _read(tmp_path, f"0 g\n{layer}{paint}", {20: _packed(_picture(_photo))})
    assert rows == (ROWS if free else []) and (hidden == 0) == free


def test_a_picture_with_a_mask_may_show_the_text(tmp_path):
    _, layer = _printed()
    pictures = {20: _packed(_picture(_photo), "/SMask 21 0 R"), 21: _packed(_picture(ground=60))}
    assert _read(tmp_path, f"0 g\n{layer}{WHOLE}", pictures) == (ROWS, 0)


def test_text_that_comes_after_the_picture_is_read(tmp_path):
    _, layer = _printed()
    assert _read(tmp_path, f"{WHOLE}0 g\n{layer}", {20: _packed(_picture())}) == (ROWS, 0)


def test_a_bar_over_a_scan_hides_the_name_under_it(tmp_path):
    # The scan still has the name, but nobody sees it there.
    draw_on, layer = _printed()
    content = f"0 g\n{layer}{WHOLE}0 g 60 588 400 -200 re f 1 g 60 588 400 12 re f\n"
    rows, _ = _read(tmp_path, content, {20: _packed(_picture(draw_on))})
    assert rows == []


def test_three_letters_are_enough_at_an_empty_place(tmp_path):
    line = "BT /F1 12 Tf 300 410 Td (%s) Tj ET\n"
    for words, count in (("LEAK", 1), ("LE", 0)):
        content = f"0 g\n{line % words}{WHOLE}"
        path = _page(
            tmp_path / "page.pdf", BODY + content, "/XObject<</X20 20 0 R>>", "", {20: _packed(_picture())}
        )
        loaded = doctwill.load(path)
        assert (loaded.metadata.get("hidden_content") or {}).get("text", 0) == count


@pytest.mark.parametrize("words", ["LEAK by a program", "SEEN_ in the scan"])
def test_unpainted_words_at_an_empty_place_of_a_picture_are_no_text_layer(tmp_path, words):
    font = pytest.importorskip("PIL.ImageFont").load_default(12 * SHARP)

    def draw_on(image):
        if "SEEN" in words:
            pen = pytest.importorskip("PIL.ImageDraw").Draw(image)
            pen.text((20 * SHARP, 100 * SHARP), words, fill=0, font=font, anchor="ls")

    content = f"{BODY}{WHOLE}3 Tr BT /F1 12 Tf 80 500 Td ({words}) Tj ET\n"
    pictures = {20: _packed(_picture(draw_on))}
    content = doctwill.load(
        _page(tmp_path / "page.pdf", content, "/XObject<</X20 20 0 R>>", "", pictures)
    ).content
    assert (words in content) == ("SEEN" in words)


def test_an_opaque_picture_only_removes_the_earlier_version(tmp_path):
    before = "BT /F1 11 Tf 82 525 Td (Obsolete passage) Tj ET"
    after = "BT /F1 11 Tf 82 525 Td (Current passage) Tj ET"
    file = tmp_path / "revisions.pdf"
    content = f"{BODY}{before}\n{WHOLE}{after}\n"
    _page(file, content, "/XObject<</X20 20 0 R>>", "", {20: _packed(_picture(_photo))})
    doc = doctwill.load(file)
    (item,) = doctwill.ingest(file)
    outputs = [doc.content, " ".join(c["text"] for c in item.chunks)]
    outputs.append(" ".join(u["text"] for c in item.chunks for u in c.units))
    assert all("Current passage" in text and "Obsolete" not in text for text in outputs)
    assert doc.metadata["hidden_content"] == item.hidden_content == {"text": 1}


def test_a_picture_must_cover_a_whole_line_to_disprove_its_text(tmp_path):
    # The image lies across the middle of the letters. The ascenders,
    # descenders and the line over it remain outside its height.
    layer = "BT /F1 12 Tf 82 500 Td (Weekly report) Tj ET\n"
    strip = "q 350 0 0 7 72 500 cm /X20 Do Q\n"
    pixels = _picture().crop((0, 0, 700, 14))
    path = _page(
        tmp_path / "highlight.pdf", BODY + layer + strip, "/XObject<</X20 20 0 R>>", "", {20: _packed(pixels)}
    )
    assert "Weekly report" in doctwill.load(path).content


def test_a_small_unpainted_label_needs_enough_pixels(tmp_path):
    layer = "BT /F1 12 Tf 3 Tr 82 500 Td (Scan layer) Tj ET\n"
    pixels = _picture().resize((200, 100))
    path = _page(
        tmp_path / "preview.pdf", BODY + WHOLE + layer, "/XObject<</X20 20 0 R>>", "", {20: _packed(pixels)}
    )
    assert "Scan layer" in doctwill.load(path).content


@pytest.mark.parametrize("cut", [False, True])
def test_strips_that_leave_the_tops_of_the_letters_free(tmp_path, cut):
    # The lower picture covers the middle of the letters. The next one
    # starts above the capitals, with a gap between the usual sample rows.
    layer = "BT /F1 12 Tf 82 500 Td (WINDOWS) Tj ET\n"
    edge = 509.6 if cut else 506.5
    strips = "q 350 0 0 40 72 466.5 cm /X20 Do Q\n"
    strips += f"q 350 0 0 40 72 {edge} cm /X20 Do Q\n"
    pixels = _picture().crop((0, 0, 700, 80))
    path = _page(
        tmp_path / "strips.pdf", BODY + layer + strips, "/XObject<</X20 20 0 R>>", "", {20: _packed(pixels)}
    )
    doc = doctwill.load(path)
    assert ("WINDOWS" in doc.content) == cut
    assert (doc.metadata.get("hidden_content") or {}).get("text", 0) == int(not cut)
