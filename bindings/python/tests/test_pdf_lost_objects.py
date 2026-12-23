"""Damaged PDF files: a table of objects that is built again from the file, and fonts that cannot be read."""

import time
import zlib
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write
from test_pdf_object_streams import modern

WORDS = "The harbour master counted seven boats"
FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"


def codes(text, first=1):
    """A text in codes of two bytes, the first letter of the alphabet that it uses with the number `first`."""
    letters = sorted(set(text))
    return b"".join(b"%04x" % (first + letters.index(c)) for c in text)


def table(text, first=1):
    """The table that says which letter each of these codes is."""
    pairs = b"".join(b"<%04x> <%04x>\n" % (n, ord(c)) for n, c in enumerate(sorted(set(text)), first))
    return stream(to_unicode(b"%d beginbfchar\n%sendbfchar" % (len(set(text)), pairs), width=2))


def composite(tells):
    """A font with codes of two bytes whose letters stand in the object `tells`."""
    return (
        b"<</Type/Font/Subtype/Type0/BaseFont/Orchid/Encoding/Identity-H/ToUnicode %d 0 R/DescendantFonts[<</Type/Font"
        b"/Subtype/CIDFontType2/BaseFont/Orchid/DW 500/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0"
        b">>>>]>>" % tells
    )


def packed(objects, length=None):
    """An object stream. `length` is the number of the object that tells how long it is."""
    index, body = b"", b""
    for number, text in objects.items():
        index += b"%d %d " % (number, len(body))
        body += text + b" "
    data = zlib.compress(index + body)
    size = b"%d 0 R" % length if length else b"%d" % len(data)
    return b"<</Type/ObjStm/N %d/First %d/Filter/FlateDecode/Length %s>>\nstream\n%s\nendstream" % (
        len(objects),
        len(index),
        size,
        data,
    )


def page(shown, fonts=b"/F 5 0 R"):
    """The first objects of a file with one page."""
    return {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<<%s>>>>>>"
        % fonts,
        4: stream(shown),
    }


def without_table(data):
    """The file as it is when its end is lost."""
    return data[: data.rfind(b"/Type/XRef")]


def test_the_objects_of_object_streams_are_found_without_the_table(tmp_path: Path):
    """The letters came out as the numbers of their glyphs, because the fonts stand in an object stream."""
    path = tmp_path / "a.pdf"
    shown = b"BT /F 11 Tf 72 700 Td <%s> Tj ET" % codes(WORDS, 40)
    objects = page(shown) | {6: table(WORDS, 40), 20: packed({5: composite(6)})}
    whole = modern(objects, {5: (20, 0)})
    path.write_bytes(whole)
    assert doctwill.load(path).content.strip() == WORDS
    path.write_bytes(without_table(whole))
    assert doctwill.load(path).content.strip() == WORDS


def test_the_last_copy_of_an_object_is_the_newest(tmp_path: Path):
    path = tmp_path / "a.pdf"
    shown = b"BT /F 11 Tf 72 700 Td <%s> Tj ET" % codes(WORDS, 40)
    objects = page(shown) | {6: table(WORDS.upper().ljust(80, "?"), 40), 7: table(WORDS, 40)}
    objects |= {
        20: packed({5: composite(6), 30: b"null"}),
        21: packed({5: composite(7)}),
        22: packed({31: b"null"}),
    }
    path.write_bytes(without_table(modern(objects, {5: (21, 0), 30: (20, 1), 31: (22, 0)})))
    assert doctwill.load(path).content.strip() == WORDS


def test_many_object_streams_are_looked_through_once(tmp_path: Path):
    """Each of them names an object for its length that nothing has."""

    def taken(count):
        shown = b"BT /F 11 Tf 72 700 Td (%s) Tj ET" % WORDS.encode()
        objects = page(shown, b"/F 5 0 R/G 6 0 R/H 7 0 R") | {5: FONT}
        objects |= {100 + n: packed({500_000 + n: b"null"}, length=700_000 + n) for n in range(count)}
        path = write(tmp_path / f"{count}.pdf", objects, xref=None)
        start = time.perf_counter()
        assert doctwill.load(path).content.strip() == WORDS
        return time.perf_counter() - start

    taken(10)
    few = min(taken(1_000) for _ in range(3))
    assert taken(16_000) < 40 * few + 0.2


@pytest.mark.parametrize(
    "broken", [None, b"<</Type/Font/Subtype/Type0/BaseFont(", b"7", b"<</Type/Font/Subtype>>"]
)
def test_the_numbers_of_glyphs_are_no_letters(tmp_path: Path, broken):
    """A font that is missing or damaged took the other fonts of the page with it, and its glyphs became letters."""
    shown = (
        b"BT /B 11 Tf 72 700 Td <003200460057> Tj 0 -40 Td [<0052> 20 <0045004800550003001500130015>] TJ"
        b" /F 11 Tf 0 -40 Td <%s> Tj /H 11 Tf 0 -40 Td (and went home) Tj ET" % codes(WORDS, 40)
    )
    objects = page(shown, b"/B 9 0 R/F 5 0 R/H 8 0 R") | {5: composite(6), 6: table(WORDS, 40), 8: FONT}
    if broken:
        objects[9] = broken
    doc = doctwill.load(write(tmp_path / "a.pdf", objects))
    assert doc.content.split() == [*WORDS.split(), "and", "went", "home"]
    assert any("unreadable text in font(s) B. Omitted 11 glyphs" in warning for warning in doc.warnings)


def test_the_text_of_a_missing_font_with_codes_of_one_byte_is_read(tmp_path: Path):
    """TeX has the ligature fi at the code 12."""
    shown = (
        b"BT /B 11 Tf 72 700 Td (%s) Tj 0 -20 Td [(and\\r\\n) 20 (\\014x)] TJ 0 -20 Td (\\014x) Tj"
        % WORDS.encode()
    )
    shown += b" 0 -20 Td (went home) Tj ET"
    doc = doctwill.load(write(tmp_path / "a.pdf", page(shown, b"/B 9 0 R")))
    assert doc.content.split()[:7] == [*WORDS.split(), "and"]
    assert doc.content.split()[-2:] == ["went", "home"]
    assert not any("unreadable" in warning for warning in doc.warnings)
