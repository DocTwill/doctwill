"""Text that a page shows as pictures of letters and tells in its tags.

A program that may not embed a font draws each piece of a line as a picture of
one colour behind a mask in the shape of the letters. Word does so. The words
stand in the tag of the picture, and nowhere else.
"""

import re
import time
import zlib
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_placed import peak

HIGH = 100  # Rows of a mask. The letters in it have a size of 80.
SIZE = 12.0  # Points from the lower to the upper edge of a picture.
CLEAR = b"\0"
IMAGE = b"/Type/XObject/Subtype/Image/BitsPerComponent 8"
PHOTO = stream(bytes(range(0, 192, 12)), IMAGE + b"/ColorSpace/DeviceGray/Width 4/Height 4")


def shape(text, *, tail=1.0):
    """Letters as the rows of a mask, with room for `tail` more letters behind them, as Word leaves it."""
    draw = pytest.importorskip("PIL.ImageDraw")
    fonts = pytest.importorskip("PIL.ImageFont")
    image = pytest.importorskip("PIL.Image")
    font = fonts.load_default(80)
    own = font.getlength(text)
    wide = round(own + tail * own / max(1, len(text)))
    mask = image.new("L", (wide, HIGH), 0)
    draw.Draw(mask).text((0, 2), text, fill=255, font=font)
    return wide, mask.tobytes()


def marks(wide, tall, step, count, *, value=255):
    """Bars in a row, each so many columns wide and rows high."""
    row = b"".join(bytes([value]) * wide + CLEAR * (step - wide) for _ in range(count))
    return step * count, CLEAR * (step * count * (HIGH - tall)) + row * tall


class Page:
    """A tagged page whose lines are letters or pictures of letters."""

    def __init__(self):
        self.content, self.pictures, self.tags = [], {}, []

    def letters(self, y, text, colour="0 g"):
        number = self.tag()
        self.content.append(f"/P<</MCID {number}>>BDC {colour} BT /F 10 Tf 60 {y} Td ({text}) Tj ET 0 g EMC")

    def tag(self, told=None, kids=1):
        """An element for the next marked sequences. Gives the number of the first one."""
        number = sum(count for _, count in self.tags)
        self.tags.append((told, kids))
        return number

    def picture(self, x, y, told, mask, *, number=None, size=SIZE, long=None, **ways):
        """Draw a mask as high as a line."""
        way = {"colour": (0, 0, 0), "space": b"/DeviceRGB", "more": b"", "before": "", "behind": ""} | ways
        wide, rows = mask
        name = 100 + len(self.pictures)
        look = b"%s/Width 1/Height 1/ColorSpace%s/SMask %d 0 R%s"
        look %= IMAGE, way["space"], name + 1, way["more"]
        self.pictures[name] = stream(bytes(way["colour"]), look)
        look = b"%s/ColorSpace/DeviceGray/Filter/FlateDecode/Width %d/Height %d" % (IMAGE, wide, HIGH)
        self.pictures[name + 1] = stream(zlib.compress(rows), look)
        number = self.tag(told) if number is None else number
        drawn = f"q {long or wide * size / HIGH} 0 0 {size} {x} {y} cm /M{name} Do Q"
        self.content.append(f"/Span<</MCID {number}>>BDC q {way['before']} {drawn} {way['behind']} Q EMC")

    def write(self, path, catalog=b"", others=0):
        """Behind so many pages with a line of letters that have the same resources."""
        names = b"".join(b"/M%d %d 0 R" % (n, n) for n in self.pictures)
        before = {}
        for n in range(300, 300 + 2 * others, 2):
            before[n] = (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources 9 0 R>>" % (n + 1)
            )
            before[n + 1] = stream(b"BT /F 10 Tf 60 700 Td (The letters of page %d) Tj ET" % n)
        pages = b"".join(b"%d 0 R " % n for n in before if n % 2 == 0)
        kids, elements, number = [], {}, 0
        for i, (told, count) in enumerate(self.tags):
            own = b" ".join(b"%d" % (number + n) for n in range(count))
            number += count
            text = b"" if told is None else b"/ActualText<FEFF%s>" % told.encode("utf-16-be").hex().encode()
            kids.append(b"%d 0 R" % (20 + i))
            elements[20 + i] = b"<</Type/StructElem/S/%s/P 11 0 R/Pg 3 0 R/K[%s]%s>>" % (
                b"P" if told is None else b"Span",
                own,
                text,
            )
        assert len(kids) < 80 and len(self.pictures) < 200
        objects = {
            1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>%s>>" % catalog,
            2: b"<</Type/Pages/Kids[%s3 0 R]/Count %d>>" % (pages, others + 1),
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0/Resources 9 0 R>>",
            9: b"<</Font<</F 5 0 R>>/XObject<</Photo 8 0 R%s>>/ExtGState<</Faint<</ca 0.02>>"
            b"/Screen<</BM/Screen>>>>/Properties<</Off 7 0 R>>>>" % names,
            4: stream("\n".join(self.content).encode()),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
            7: b"<</Type/OCG/Name(Off)>>",
            8: PHOTO,
            10: b"<</Type/StructTreeRoot/K 11 0 R>>",
            11: b"<</Type/StructElem/S/Document/P 10 0 R/K[%s]>>" % b" ".join(kids),
            **elements,
            **self.pictures,
            **before,
        }
        return write(path, dict(sorted(objects.items())))


def read(path):
    """The text in one line, which passages and search text have as well."""
    doc = doctwill.load(path)
    entry = next(doctwill.ingest(path))
    passages = " ".join(passage["text"] for passage in entry.chunks)
    units = " ".join(unit["text"] for passage in entry.chunks for unit in passage.units)
    texts = [
        " ".join(text.replace("#", " ").replace("*", " ").split()) for text in (doc.content, passages, units)
    ]
    return doc, texts


TOLD = "report of the harbour master"


def one(path, mask=None, told=TOLD, *, catalog=b"", after="", **options):
    """A page with a line of letters, a line that is a picture, and a line of letters again."""
    page = Page()
    page.letters(700, "The letters above the picture")
    page.picture(60, 680, told, mask or shape(TOLD), **options)
    page.content.append(after)
    page.letters(640, "The letters below the picture")
    return page.write(path, catalog)


def assert_silent(path):
    doc, texts = read(path)
    for text in texts:
        assert "harbour" not in text and "report" not in text, text
        assert "above the picture" in text and "below the picture" in text, text
    return doc


@pytest.mark.parametrize("told", [TOLD, f"{TOLD} ", f"{TOLD}\r", "報告書第十二章港口主任年度"])
def test_pictures_of_letters_are_read_from_the_tags(tmp_path: Path, told):
    mask = shape(TOLD if told.isascii() else "ABCDEFGHIJKLM")
    doc, texts = read(one(tmp_path / "told.pdf", mask, told))
    for text in texts:
        assert f"above the picture {told.strip()} The letters below" in text, text
    assert not doc.warnings and "hidden_content" not in doc.metadata


def test_a_page_whose_fonts_are_known_from_other_pages(tmp_path: Path):
    """The words need a font that the pages did not have when they were looked at first."""
    page = Page()
    page.picture(60, 680, TOLD, shape(TOLD))
    path = page.write(tmp_path / "pages.pdf", others=24)
    for _ in range(4):
        text = doctwill.load(path).content
        assert text.count("The letters of page") == 24 and TOLD in text


@pytest.mark.parametrize("gap", [2, 5])
def test_the_pictures_of_a_line_are_one_sentence(tmp_path: Path, gap):
    """Each picture is wider than its text by a letter, and the next one begins there. The third blank is not told."""
    page = Page()
    page.letters(700, "The letters above the picture")
    x = 60.0
    for told, blank in (("The annual ", 0), ("report ", 0), ("of the", gap), ("harbour ", 0), ("master.", 0)):
        wide, rows = shape(told)
        page.picture(x, 680, told, (wide, rows))
        x += len(told) / (len(told) + 1) * wide * SIZE / HIGH + blank
    page.letters(666, "The letters below the picture")
    _, texts = read(page.write(tmp_path / "line.pdf"))
    for text in texts:
        assert "The annual report of the harbour master." in text, text


def test_a_blank_that_a_tag_tells_is_kept(tmp_path: Path):
    """The colon stands in a picture of its own with the blank, and the next one begins there."""
    page = Page()
    x = 60.0
    for told, long in (("Harbour product", 85), (": ", 5.8), ("Ferry report", 70)):
        page.picture(x, 700, told, shape(told), long=long)
        x += len(told) / (len(told) + 1) * long
    _, texts = read(page.write(tmp_path / "colon.pdf"))
    assert all("Harbour product: Ferry report" in text for text in texts), texts


def test_a_number_that_is_written_between_two_pictures(tmp_path: Path):
    """The brackets of a question are pictures in the full width of East Asian signs, and the number is written."""
    page = Page()
    for x, told in ((60, "【"), (78, "】")):
        page.picture(x, 700, told, shape("H"), long=24)
    page.letters(702.5, "4")
    page.content.append(page.content.pop().replace("60 702.5", "72 702.5"))
    page.letters(702.5, "Which of these is a report?")
    page.content.append(page.content.pop().replace("60 702.5", "92 702.5"))
    _, texts = read(page.write(tmp_path / "number.pdf"))
    assert all("【4】" in text for text in texts), texts


@pytest.mark.parametrize("first", ["letters", "picture"])
def test_the_shadow_of_letters_is_no_second_text(tmp_path: Path, first):
    """PowerPoint draws the shadow of a word as a picture with a wide margin, and tells the word again."""
    page = Page()
    page.letters(700, "The letters above the picture")
    edge = 160  # Columns on both sides of the word, as wide as two letters.
    x = 60.0
    for told, code in (
        ("\u2022", "\\225"),
        *((word, word) for word in ("The", "ferry", "leaves", "at", "noon", "?")),
    ):
        wide, rows = shape("o" if told == "\u2022" else told)
        rows = b"".join(bytes(edge) + rows[i * wide :][:wide] + bytes(edge) for i in range(HIGH))
        page.letters(680, code)
        letters = page.content.pop().replace("60 680", f"{x} 680")
        page.picture(x - edge / 8, 677, told, (wide + 2 * edge, rows), size=12.5)
        shadow = page.content.pop()
        page.content += [shadow, letters] if first == "picture" else [letters, shadow]
        x += wide / 8
    page.letters(640, "The letters below the picture")
    doc, texts = read(page.write(tmp_path / "shadow.pdf"))
    for text in texts:
        assert re.search(r"above the picture (\W )?The ferry leaves at noon ?\? The letters below", text), (
            text
        )
    assert not doc.warnings


def test_a_picture_in_the_blanks_of_a_line_is_read(tmp_path: Path):
    """The letters around it are one string with many blanks, and no letter stands in the place of the picture."""
    page = Page()
    page.letters(700, "The master of" + " " * 30 + "opens the gate")
    page.picture(126, 697, "the harbour", shape("the harbour"))
    _, texts = read(page.write(tmp_path / "blanks.pdf"))
    assert all("The master of" in text and "the harbour" in text for text in texts), texts


def test_a_word_in_two_pictures_beside_columns(tmp_path: Path):
    """The capital has a picture of its own. The blank before the last word is in no tag."""
    page = Page()
    x = 60.0
    for told, step in (("C", 1), ("ities are embracing the use of", 30.4), ("bicycles", 8)):
        wide, rows = shape(told)
        page.picture(x, 700, told, (wide, rows))
        x += step / (len(told) + 1) * wide * SIZE / HIGH
    for i in range(16):
        page.letters(660 - 14 * i, f"The north wing of house {i} was built late")
        page.content.append(
            page.content.pop().replace(" Tj", f" Tj 260 0 Td (All rooms of floor {i} face the river) Tj")
        )
    _, texts = read(page.write(tmp_path / "columns.pdf"))
    for text in texts:
        assert "Cities are embracing the use of bicycles" in text, text


def joined(text, share=1.0):
    """Bars for a share of the pieces of Arabic words: letters that hang together are one shape."""
    pieces = sum(len(re.findall("[^اأإدرزوةء]*.", word)) for word in text.split())
    wide = 40 * (len(text) + 1)
    step = 40 * len(text) // pieces
    _, rows = marks(step // 2, 50, step, round(pieces * share))
    own = len(rows) // HIGH
    return wide, b"".join(rows[at : at + own] + CLEAR * (wide - own) for at in range(0, len(rows), own))


@pytest.mark.parametrize("letter", [2.6, 5])
def test_the_words_of_an_arabic_line_are_read_from_the_right(tmp_path: Path, letter):
    """Each word is a picture with a margin on its right side. No tag tells a blank, and one word is written."""
    line = "الإجراءات القضائية للحد من انتشار COVID في المملكة العربية"
    page = Page()
    page.letters(700, "The letters above the picture")
    x = 500.0
    for told in line.split():
        if told.isascii():
            x -= 36
            page.letters(682.5, told)
            page.content.append(page.content.pop().replace("60 682.5", f"{x} 682.5"))
        else:
            x -= letter * len(told)
            page.picture(x, 680, told, joined(told), long=letter * (len(told) + 1))
        x -= 2.4
    page.letters(660, "The letters below the picture")
    doc, texts = read(page.write(tmp_path / "line.pdf"))
    for text in texts:
        assert line in text, text
    assert not doc.warnings and "hidden_content" not in doc.metadata


@pytest.mark.parametrize("end", [").", ") ."])
def test_the_signs_of_an_arabic_line_stand_as_the_tag_tells(tmp_path: Path, end):
    """A name in Latin letters stands between two brackets, in three pictures."""
    page = Page()
    page.letters(700, "The letters above the picture")
    x = 500.0
    for told in ("انتشار فيروس كورونا", "الجديد (", ("covid", "-", "19"), end):
        latin = isinstance(told, tuple)
        sizes = [5 * len(part) for part in told] if latin else [3 * len(told)]
        x -= sum(sizes)
        at = x
        for part, size in zip(told if latin else [told], sizes, strict=True):
            mask = joined(part) if re.search("[ء-ي]", part) else shape(part)
            page.picture(at, 680, part, mask, long=size * (len(part) + 1) / len(part))
            at += size
        x -= 2.4 * (not latin and told[-1] != "(")
    page.letters(660, "The letters below the picture")
    _, texts = read(page.write(tmp_path / "signs.pdf"))
    for text in texts:
        assert f"الجديد (covid-19{end}" in text, text


@pytest.mark.parametrize("share", [0.9, 0.4])
def test_an_arabic_text_needs_most_of_its_pieces(tmp_path: Path, share):
    told = "الإجراءات القضائية للحد"
    doc, texts = read(one(tmp_path / "told.pdf", joined(told, share), told))
    assert all((told in text) == (share > 0.5) for text in texts), texts
    assert bool(doc.warnings) == (share < 0.5)


def test_a_sign_of_private_use_is_not_given(tmp_path: Path):
    """Word tells the code that a sign has in its font, and no tag says which font that is."""
    for number, (told, wanted) in enumerate(
        (("\uf0fe", ""), ("At 23 \uf0b0C in the harbour", "At 23 C in the harbour"))
    ):
        path = one(tmp_path / f"{number}.pdf", shape("H" * len(told)), told)
        doc, texts = read(path)
        for text in texts:
            assert " ".join(f"above the picture {wanted} The letters below".split()) in text, text
        assert not doc.warnings


def test_a_margin_that_is_clipped_away_takes_no_text_with_it(tmp_path: Path):
    """A cell of a table can end behind the last letter, where the picture goes on."""
    wide, rows = shape(TOLD)
    cell = f"60 676 {wide * SIZE / HIGH * len(TOLD) / (len(TOLD) + 1):.2f} 20 re W n"
    doc, texts = read(one(tmp_path / "cell.pdf", (wide, rows), before=cell))
    assert all(TOLD in text for text in texts), texts
    assert "hidden_content" not in doc.metadata


def test_a_colour_that_stands_out_is_read(tmp_path: Path):
    bar = "0 0 0.6 rg 50 676 400 20 re f"
    doc, texts = read(one(tmp_path / "bar.pdf", colour=(255, 255, 255), before=bar))
    assert all(TOLD in text for text in texts), texts
    assert "hidden_content" not in doc.metadata


HIDDEN = {
    "white on white": {"colour": (255, 255, 255)},
    "almost white": {"colour": (250, 252, 251)},
    "black on a black box": {"before": "50 676 400 20 re f"},
    "under a box that comes later": {"behind": "0.9 g 50 676 400 20 re f"},
    "half of it under a box": {"behind": "0.9 g 50 676 80 20 re f"},
    "under a photo": {"after": "q 400 0 0 20 50 676 cm /Photo Do Q"},
    "clipped away": {"before": "0 0 5 5 re W n"},
    "in a layer that is off": {"more": b"/OC 7 0 R"},
    "with an opacity of 0.02": {"before": "/Faint gs"},
    "in another blend mode": {"before": "0 g 50 676 400 20 re f /Screen gs"},
    "less than a point high": {"size": 0.8},
    "outside the page": {"before": "1 0 0 1 700 0 cm"},
    "a stencil": {"more": b"/ImageMask true"},
    "in a sequence with another text": {
        "before": "/Span<</ActualText(report on the harbour thieves)>>BDC",
        "behind": "EMC",
    },
    "white in Lab": {
        "colour": (255, 128, 128),
        "space": b"[/Lab<</WhitePoint[.95 1 1.09]/Range[-128 127 -128 127]>>]",
    },
    "no ink of a spot colour": {
        "colour": (0,),
        "space": b"[/Separation/Red/DeviceGray<</FunctionType 2/Domain[0 1]/C0[1]/C1[0]/N 1>>]",
    },
}


@pytest.mark.parametrize("way", HIDDEN)
def test_a_picture_that_does_not_show_is_not_read(tmp_path: Path, way):
    off = b"/OCProperties<</OCGs[7 0 R]/D<</OFF[7 0 R]>>>>"
    assert_silent(one(tmp_path / "hidden.pdf", catalog=off, **HIDDEN[way]))


def noise(value):
    """The same of all numbers up to a value in each place, as if drawn by lot."""
    state, rows = 1, bytearray()
    for _ in range(1300 * HIGH):
        state = state * 1103515245 + 12345 & 0x7FFFFFFF
        rows.append((state >> 16) % (value + 1))
    return 1300, bytes(rows)


SHOWN = {
    "nothing": lambda: (1300, CLEAR * 1300 * HIGH),
    "letters at a third of the opacity": lambda: (shape(TOLD)[0], bytes(b // 3 for b in shape(TOLD)[1])),
    "faint noise": lambda: noise(2),
    "noise": lambda: noise(255),
    "a box": lambda: (1300, b"\xff" * 1300 * HIGH),
    "dots": lambda: marks(8, 8, 40, 32),
    "dashes": lambda: marks(28, 7, 40, 32),
    "a line": lambda: marks(1300, 4, 1300, 1),
    # In a picture of 156 points these are narrower than a hundredth of a point.
    "lines too fine to be seen": lambda: marks(1, 60, 700, 30),
    "one word": lambda: shape("harbour", tail=8),
    "half of the text": lambda: shape(TOLD[:14], tail=12),
}


@pytest.mark.parametrize("mask", SHOWN)
def test_a_picture_that_shows_something_else_is_not_read(tmp_path: Path, mask):
    doc = assert_silent(one(tmp_path / "other.pdf", SHOWN[mask](), long=156))
    assert any("Words drawn as pictures on page 1 were not read" in warning for warning in doc.warnings)


def test_a_mask_that_is_smaller_than_its_entries_say(tmp_path: Path):
    """A faint haze of forty columns that is told as a picture of 1300."""
    image = pytest.importorskip("PIL.Image")
    image.new("L", (40, HIGH), 60).save(tmp_path / "haze.jpg", quality=95)
    page = Page()
    page.letters(700, "The letters above the picture")
    page.picture(60, 680, TOLD, (1300, b""), long=156)
    look = b"%s/ColorSpace/DeviceGray/Filter/DCTDecode/Width 1300/Height %d" % (IMAGE, HIGH)
    page.pictures[101] = stream((tmp_path / "haze.jpg").read_bytes(), look)
    page.letters(640, "The letters below the picture")
    assert_silent(page.write(tmp_path / "haze.pdf"))


def test_the_text_of_an_element_is_given_once(tmp_path: Path):
    """Word cuts a picture in two where it is long. Both have the same tag."""
    page = Page()
    page.letters(700, "The letters above the picture")
    number = page.tag(TOLD, kids=2)
    page.picture(60, 680, None, shape(TOLD), number=number)
    page.picture(60, 640, None, shape(TOLD), number=number + 1)
    page.letters(620, "The letters below the picture")
    _, texts = read(page.write(tmp_path / "once.pdf"))
    assert all(text.count("harbour") == 1 for text in texts), texts


def test_the_description_of_a_drawing_is_not_its_text(tmp_path: Path):
    told = (
        "A drawing of the harbour with two ships at the quay, a crane and three people who read a report. "
        * 3
    )
    page = Page()
    page.letters(700, "The letters above the picture")
    page.picture(60, 560, told, marks(60, 70, 100, 3), size=100)
    page.letters(540, "The letters below the picture")
    assert_silent(page.write(tmp_path / "drawing.pdf"))


def test_a_page_with_many_masks_ends_soon(tmp_path: Path):
    """A small file can hold masks of billions of pixels. Letters beside them are read."""
    page = Page()
    page.letters(700, "The letters above the picture")
    for n in range(30):
        page.picture(60, 650 - 12 * n, TOLD, (1300, CLEAR * 1300 * HIGH))
    huge = zlib.compress(CLEAR * 30_000 * 30_000)
    huge = stream(huge, IMAGE + b"/ColorSpace/DeviceGray/Filter/FlateDecode/Width 30000/Height 30000")
    page.pictures = {name: huge if name % 2 else picture for name, picture in page.pictures.items()}
    page.letters(100, "The letters below the picture")
    assert_silent(page.write(tmp_path / "huge.pdf"))


def test_a_picture_is_not_unpacked_before_its_tag_tells_a_text(tmp_path: Path):
    """Most masked pictures are logos and charts, and nothing is told for them."""

    def seconds(told):
        page = Page()
        page.letters(730, "The letters above the picture")
        for n in range(70):
            page.picture(60 + 60 * (n % 7), 700 - 12 * (n // 7), told, shape("H"))
        # One colour in 200,000 pixels takes a few hundred bytes.
        plain = zlib.compress(bytes(3 * 450 * 450))
        for name in list(page.pictures)[::2]:
            look = b"%s/ColorSpace/DeviceRGB/Filter/FlateDecode/Width 450/Height 450/SMask %d 0 R" % (
                IMAGE,
                name + 1,
            )
            page.pictures[name] = stream(plain, look)
        path = page.write(tmp_path / "plain.pdf")
        times = []
        for _ in range(3):
            start = time.process_time()
            text = doctwill.load(path).content
            times.append(time.process_time() - start)
        assert text.count("H") == (70 if told else 0)
        return min(times)

    assert seconds(None) < seconds("H") / 2


@pytest.mark.parametrize("side,rows", [(11_000, 11_000), (100, 2_000_000)], ids=["large", "too much data"])
def test_a_look_at_a_mask_takes_little_memory(tmp_path: Path, side, rows):
    """What a mask holds beyond its rows is not unpacked, and no mask that needs much more than a page."""
    took = []
    for count in (100, rows):
        page = Page()
        page.letters(700, "The letters above the picture")
        page.picture(60, 680, TOLD, shape(TOLD))
        page.letters(640, "The letters below the picture")
        pack = zlib.compressobj()
        data = b"".join(pack.compress(CLEAR * 100 * side) for _ in range(count // 100)) + pack.flush()
        look = b"%s/ColorSpace/DeviceGray/Filter/FlateDecode/Width %d/Height %d"
        page.pictures[101] = stream(data, look % (IMAGE, side, min(count, side)))
        most, words = peak(page.write(tmp_path / "mask.pdf"))
        took.append(most)
        assert "harbour" not in words and "below" in words
    assert took[1] - took[0] < 80


@pytest.mark.parametrize("order", ["text first", "picture first"])
@pytest.mark.parametrize("pieces", [1, 2])
def test_a_mask_can_draw_the_letters_of_a_separate_text_layer(tmp_path, order, pieces):
    page = Page()
    text = "Garden"
    # The unpainted text and the visible stencil are distinct objects. The image
    # itself has a single colour sample, the letter shapes are in its soft mask.
    page.picture(60, 680, None, shape(text, tail=0), long=33)
    words = "BT /F 10 Tf 3 Tr 60 683 Td (Garden) Tj 0 Tr ET"
    if pieces == 2:
        words = words.replace("(Garden) Tj", "(Gar) Tj (den) Tj")
    page.content.insert(0 if order == "text first" else 1, words)
    doc, texts = read(page.write(tmp_path / "layer.pdf"))
    assert all(item.count(text) == 1 for item in texts)
    assert "text" not in doc.metadata.get("hidden_content", {})


@pytest.mark.parametrize("case", ["blank", "solid", "short", "covered", "beside", "white", "clipped"])
def test_a_mask_is_not_enough_to_reveal_hidden_words(tmp_path, case):
    page = Page()
    page.letters(700, "The letters above the picture")
    page.content.append("q BT /F 10 Tf 3 Tr 60 683 Td (Garden) Tj ET Q")
    mask = shape("Garden", tail=0)
    if case in ("blank", "solid"):
        mask = (mask[0], bytes([255 if case == "solid" else 0]) * len(mask[1]))
    if case == "short":
        mask = shape("A", tail=0)
    page.picture(
        60 if case != "beside" else 120,
        680,
        None,
        mask,
        long=33,
        colour=(255, 255, 255) if case == "white" else (0, 0, 0),
        before="60 680 8 12 re W n" if case == "clipped" else "",
    )
    if case == "covered":
        page.content.append("0 g 62 680 12 12 re f")
    page.letters(640, "The letters below the picture")
    doc, texts = read(page.write(tmp_path / "layer.pdf"))
    assert all("Garden" not in item and "above" in item and "below" in item for item in texts)
    assert doc.metadata["hidden_content"]["text"] == 1


class Pictures:
    """A stand-in for OCR that counts what it gets."""

    provider, model, markdown = "stand-in", "count", False

    def __init__(self):
        self.count = 0

    def recognize(self, picture, neighbors):
        self.count += 1
        return {"text": f"PICTURE {self.count}", "confidence": 95.0}


def layers(path, *masks, letters=None):
    """Lines of an unpainted text layer, each under a picture whose mask shows other letters, or the same."""
    page = Page()
    if letters:
        page.letters(730, letters)
    for n, (text, shown) in enumerate(masks):
        page.content.append(f"BT /F 10 Tf 3 Tr 60 {703 - 20 * n} Td ({text}) Tj 0 Tr ET")
        page.picture(60, 700 - 20 * n, None, shape(shown, tail=0), long=5.5 * len(text))
    # Enough ink for a page that is worth a look.
    page.content.append("0 g 60 400 200 60 re f 80 300 9 40 re f 120 300 9 40 re f 160 300 9 40 re f")
    return page.write(path)


GARDEN, HARBOUR = ("Garden", "Garden"), ("Harbour", "H")


def test_a_page_tells_of_the_masks_that_were_not_read(tmp_path: Path):
    """One line agrees with its mask, the other one does not."""
    path = layers(tmp_path / "both.pdf", GARDEN, HARBOUR)
    doc, texts = read(path)
    assert all("Garden" in text and "Harbour" not in text for text in texts)
    assert doc.warnings == ["Words drawn as pictures on page 1 were not read. OCR may be required."]
    assert next(doctwill.ingest(path)).status == "partial"


def test_a_page_whose_masks_are_all_read_tells_nothing(tmp_path: Path):
    path = layers(tmp_path / "all.pdf", GARDEN, ("Harbour", "Harbour"))
    doc, texts = read(path)
    assert all("Garden" in text and "Harbour" in text for text in texts)
    assert not doc.warnings and next(doctwill.ingest(path)).status == "ok"


@pytest.mark.parametrize("masks", [(GARDEN, HARBOUR), (GARDEN, ("Harbour", "Harbour"))], ids=["both", "all"])
def test_ocr_reads_a_page_of_masks_once_and_whole(tmp_path: Path, masks):
    """The line that the text layer could tell must not stand beside what OCR reads."""
    path = layers(tmp_path / "page.pdf", *masks)
    reader = Pictures()
    doc = doctwill.load(path, ocr=reader)
    assert (reader.count, doc.content.split()) == (1, ["PICTURE", "1"])
    assert doctwill.load(path, estimate_ocr=True).metadata["ocr_candidates"] == 1
    handed = doctwill.load(path, extract_images=True)
    assert len(handed.images) == 1 and "Garden" not in handed.content


def test_ocr_reads_each_mask_once_beside_letters(tmp_path: Path):
    path = layers(tmp_path / "beside.pdf", GARDEN, HARBOUR, letters="The letters above the pictures")
    reader = Pictures()
    doc = doctwill.load(path, ocr=reader)
    assert "letters above" in doc.content and "Garden" not in doc.content
    assert reader.count == doc.content.count("PICTURE") == 2
