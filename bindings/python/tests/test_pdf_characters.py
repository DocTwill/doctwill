"""The characters of a PDF are those its own font dictionaries define."""

import hashlib
import re
import zlib
from pathlib import Path

import doctwill
import pytest

TEXT = "Invoice 350 of 2019-07-14: 8,642.17 due"
# Neighbouring codes stand for unrelated characters, as in a subset font.
SIGNS = "".join(sorted(set(TEXT), key=lambda c: (ord(c) * 37) % 101))


def stream(data, entries=b""):
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (entries, len(data), data)


def scan(width, height):
    """Paints the picture of a scan over a page, with four pixels for three points."""
    wide, high = width * 4 // 3, height * 4 // 3
    rows = zlib.compress(b"\xff" * ((wide + 7) // 8 * high))
    head = b"q %d 0 0 %d 0 0 cm BI /W %d /H %d /CS /G /BPC 1 /F /Fl ID " % (width, height, wide, high)
    return head + rows + b" EI Q\n"


def write(path, objects, *, xref="table", junk=b""):
    """Write numbered objects. The first one is the catalog."""
    out = bytearray(junk + b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start, size = len(out), max(objects) + 1
    if xref == "table":
        out += b"xref\n0 1\n0000000000 65535 f \n"
        for number, offset in offsets.items():
            out += b"%d 1\n%010d 00000 n \n" % (number, offset)
        out += b"trailer\n<</Root 1 0 R/Size %d>>\n" % size
    elif xref == "stream":
        rows = b"\0" * 5
        for number in range(1, size):
            rows += b"\1" + offsets.get(number, 0).to_bytes(4, "big")
        rows += b"\1" + start.to_bytes(4, "big")
        head = b"/Type/XRef/Filter/FlateDecode/W[1 4 0]/Root 1 0 R/Size %d" % (size + 1)
        out += b"%d 0 obj\n%s\nendobj\n" % (size, stream(zlib.compress(rows), head))
    else:  # A damaged file without any table
        out += b"trailer\n<</Root 1 0 R/Size %d>>\n" % size
        start = 999999999
    out += b"startxref\n%d\n%%%%EOF\n" % start
    path.write_bytes(out)
    return path


def codes(text, signs=SIGNS, width=1, first=1):
    return b"<%s>" % "".join(f"{first + signs.index(c):0{width * 2}X}" for c in text).encode()


def document(path, cmap, shown=None, *, width=1, form=None, **options):
    """One page with one font. Its ToUnicode stream has exactly the given bytes.

    A form brings its own fonts, which the page does not know. It is drawn by
    the page or is the appearance of a note."""
    font = b"/Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 6 0 R"
    if width > 1:
        font = (
            b"/Type/Font/Subtype/Type0/BaseFont/Sample/Encoding/Identity-H/ToUnicode 6 0 R"
            b"/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Sample/DW 600"
            b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]"
        )
    text = b"BT /F 12 Tf 72 700 Td %s Tj ET" % (shown or codes(TEXT, width=width))
    own = page = b"/Resources<</Font<</F 5 0 R>>>>"
    objects = {}
    if form:
        objects[7] = stream(text, b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]" + own)
        text, page = b"/X Do", b"/Resources<</XObject<</X 7 0 R>>>>"
    if form == "note":
        note = b"/Type/Annot/Subtype/Stamp/Rect[0 0 612 792]/AP<</N 7 0 R>>"
        objects[8] = b"<<%s>>" % note
        text, page = b"", b"/Annots[8 0 R]"
    objects |= {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R%s>>" % page,
        4: stream(text),
        5: b"<<%s>>" % font,
        6: stream(cmap),
    }
    return write(path, dict(sorted(objects.items())), **options)


def to_unicode(*sections, width=1):
    space = b"<%s> <%s>" % (b"00" * width, b"FF" * width)
    return b"begincmap\n1 begincodespacerange\n%s\nendcodespacerange\n%s\nendcmap" % (
        space,
        b"\n".join(sections),
    )


def array(separator, every=1, signs=SIGNS, width=1):
    """All signs as one range with an array of destinations."""
    items = [b"<%04X>" % ord(c) for c in signs]
    lines = [b" ".join(items[i : i + every]) for i in range(0, len(items), every)]
    digits = width * 2
    return b"1 beginbfrange\n<%0*X> <%0*X> [%s]\nendbfrange" % (
        digits,
        1,
        digits,
        len(signs),
        separator.join(lines),
    )


@pytest.mark.parametrize(
    "separator,every",
    [
        (b"\n", 1),
        (b"\n", 8),
        (b"\r", 4),
        (b"\r\n", 3),
        (b"\n\n\t ", 5),
        (b" % <0041> [\n", 2),
        (b"", 1),
    ],
    ids=["one per line", "eight per line", "CR", "CRLF", "blank lines", "comments", "no space"],
)
@pytest.mark.parametrize("width", [1, 2])
def test_wrapped_range_arrays_keep_their_characters(tmp_path: Path, separator, every, width):
    cmap = to_unicode(array(separator, every, width=width), width=width)
    doc = doctwill.load(document(tmp_path / "wrapped.pdf", cmap, width=width))
    assert doc.content.strip() == TEXT
    assert not doc.warnings


@pytest.mark.parametrize("ending", [b" ", b"\n", b"\r", b"\r\n"])
def test_line_ends_have_no_meaning_in_any_section(tmp_path: Path, ending):
    half = len(SIGNS) // 2
    pairs = [b"<%02X>%s<%04X>" % (i + 1, ending, ord(c)) for i, c in enumerate(SIGNS[:half])]
    ranges = [
        b"<%02X>%s<%02X>%s<%04X>" % (i + 1, ending, i + 1, ending, ord(SIGNS[i]))
        for i in range(half, len(SIGNS))
    ]
    cmap = to_unicode(
        b"%d beginbfchar%s%s%sendbfchar" % (half, ending, ending.join(pairs), ending)
        # Some writers leave out the space between two operators.
        + b"%d beginbfrange%s%s%sendbfrange" % (len(ranges), ending, ending.join(ranges), ending),
    )
    doc = doctwill.load(document(tmp_path / "lines.pdf", cmap))
    assert doc.content.strip() == TEXT


def test_destinations_of_several_characters(tmp_path: Path):
    cmap = to_unicode(
        b"2 beginbfrange\n<01> <04> [<00660069>\n<0066 0066>\n<0020>\n<D835DC65>]\n"
        # The last character of a string counts up with the code.
        b"<05> <07> <00780031>\nendbfrange\n"
        # The later of two definitions counts.
        b"2 beginbfchar\n<08>\n<0041>\n<08>\n<0042>\nendbfchar"
    )
    shown = b"<010203040305030603070308>"
    doc = doctwill.load(document(tmp_path / "several.pdf", cmap, shown))
    assert doc.content.strip() == "fiff \U0001d465 x1 x2 x3 B"


@pytest.mark.parametrize(
    "options",
    [{"xref": "stream"}, {"xref": "none"}, {"form": "page"}, {"form": "note"}],
    ids=["cross-reference stream", "no cross-reference", "form", "appearance"],
)
def test_any_file_structure_can_be_corrected(tmp_path: Path, options):
    path = document(tmp_path / "structure.pdf", to_unicode(array(b"\n", 8)), **options)
    raw = path.read_bytes()
    doc = doctwill.load(path)
    assert doc.content.strip() == TEXT
    # The report is about the file on disk, not about the copy in memory.
    assert path.read_bytes() == raw
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    assert doc.metadata["size_bytes"] == len(raw)


def update(path, objects):
    """Append an incremental update that redefines the given objects."""
    raw = path.read_bytes()
    previous = int(raw.rsplit(b"startxref", 1)[1].split()[0])
    out = bytearray(raw)
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 1\n0000000000 65535 f \n"
    for number, offset in offsets.items():
        out += b"%d 1\n%010d 00000 n \n" % (number, offset)
    out += b"trailer\n<</Root 1 0 R/Size 9/Prev %d>>\n" % previous
    out += b"startxref\n%d\n%%%%EOF\n" % start
    path.write_bytes(out)
    return path


def test_the_latest_revision_of_a_map_is_corrected(tmp_path: Path):
    # The first revision maps every code to "?", the update wraps its array.
    path = document(tmp_path / "revised.pdf", to_unicode(b"1 beginbfrange\n<00> <FF> <003F>\nendbfrange"))
    update(path, {6: stream(to_unicode(array(b"\n", 8)))})
    raw = path.read_bytes()
    doc = doctwill.load(path)
    assert doc.content.strip() == TEXT
    assert not doc.warnings
    assert path.read_bytes() == raw
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()


def test_fonts_in_object_streams_are_corrected(tmp_path: Path):
    path = document(tmp_path / "packed.pdf", to_unicode(array(b"\n", 8)))
    objects = {}
    for number, body in re.findall(rb"(\d+) 0 obj\n(.*?)\nendobj", path.read_bytes(), re.DOTALL):
        objects[int(number)] = body
    # The font dictionary moves into an object stream, as PDF 1.5 writers store it.
    font = objects.pop(5)
    packed = b"5 0 " + font
    objects[7] = stream(packed, b"/Type/ObjStm/N 1/First 4")
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in sorted(objects.items()):
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    rows = b"\0" + b"\0" * 4 + b"\xff\xff"
    for number in range(1, 9):
        if number == 5:
            rows += b"\2" + (7).to_bytes(4, "big") + (0).to_bytes(2, "big")
        elif number == 8:
            rows += b"\1" + start.to_bytes(4, "big") + b"\0\0"
        else:
            rows += b"\1" + offsets[number].to_bytes(4, "big") + b"\0\0"
    head = b"/Type/XRef/Filter/FlateDecode/W[1 4 2]/Root 1 0 R/Size 9"
    out += b"8 0 obj\n%s\nendobj\n" % stream(zlib.compress(rows), head)
    out += b"startxref\n%d\n%%%%EOF\n" % start
    path.write_bytes(out)
    doc = doctwill.load(path)
    assert doc.content.strip() == TEXT
    assert not doc.warnings


@pytest.mark.parametrize(
    "widths", ["-1 4 0", "1 -4 0", "1 4 -1", "9223372036854775807 9223372036854775807 2"]
)
def test_impossible_widths_lead_to_a_rebuilt_table(tmp_path: Path, widths):
    path = document(tmp_path / "widths.pdf", to_unicode(array(b"\n", 8)), xref="stream")
    raw = path.read_bytes()
    assert raw.count(b"/W[1 4 0]") == 1
    path.write_bytes(raw.replace(b"/W[1 4 0]", b"/W[%s]" % widths.encode()))
    assert doctwill.load(path).content.strip() == TEXT


def test_a_table_with_wrong_offsets_is_corrected(tmp_path: Path):
    path = document(tmp_path / "shifted.pdf", to_unicode(array(b"\n", 8)))
    raw = path.read_bytes()
    # Bytes added after the header move every object away from its offset.
    raw = raw.replace(b"%PDF-1.7\n", b"%PDF-1.7\n% added by an editor\n", 1)
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert doc.content.strip() == TEXT
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()


def test_every_page_stays_where_it_was(tmp_path: Path):
    cmap = to_unicode(array(b"\n", 8))
    pages = b"[3 0 R 10 0 R 12 0 R]"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids%s/Count 3>>" % pages,
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 6 0 R>>",
        6: stream(cmap),
    }
    for number, words in ((3, "Invoice 350"), (10, "of 2019-07-14:"), (12, "8,642.17 due")):
        shown = b"BT /F 12 Tf 72 700 Td %s Tj ET" % codes(words)
        objects[number] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>>>" % (number + 1)
        )
        objects[number + 1] = stream(shown)
    doc = doctwill.load(write(tmp_path / "pages.pdf", dict(sorted(objects.items()))))
    found = [
        (block["source"]["page"], doc.content.encode()[block["start"] : block["end"]].decode())
        for block in doc.blocks
    ]
    assert found == [(1, "Invoice 350"), (2, "of 2019-07-14:"), (3, "8,642.17 due")]
    assert doc.metadata["page_count"] == 3


@pytest.mark.parametrize("strength", [40, 128])
def test_encrypted_files_are_corrected(tmp_path: Path, monkeypatch, strength):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    pdfencrypt = pytest.importorskip("reportlab.lib.pdfencrypt")
    pdfmetrics = pytest.importorskip("reportlab.pdfbase.pdfmetrics")
    ttfonts = pytest.importorskip("reportlab.pdfbase.ttfonts")

    def wrapped(name, subset):
        items = b"\n".join(b"<%04X>" % c for c in subset)
        ranges = b"<00> <%02X> [%s]" % (len(subset) - 1, items)
        return to_unicode(b"1 beginbfrange\n%s\nendbfrange" % ranges).decode()

    monkeypatch.setattr(ttfonts, "makeToUnicodeCMap", wrapped)
    # Number the characters in the order of their use, not by their ASCII code.
    pdfmetrics.registerFont(ttfonts.TTFont("Sample", "Vera.ttf", asciiReadable=0))
    path = tmp_path / "encrypted.pdf"
    lock = pdfencrypt.StandardEncryption("", "owner", strength=strength)
    page = canvas.Canvas(str(path), pagesize=(600, 800), invariant=1, encrypt=lock)
    page.setFont("Sample", 12)
    page.drawString(60, 700, TEXT)
    page.save()
    doc = doctwill.load(path)
    assert doc.content.strip() == TEXT
    assert not doc.warnings


@pytest.mark.parametrize(
    "section",
    [
        b"1 beginbfrange\n<00000000> <FFFFFFFF> <0041>\nendbfrange",
        b"1 beginbfrange\n<00> <FF> [" + b"<0041>\n" * 300_000,
        b"1 beginbfchar\n" + b"<01> <" + b"0041" * 100_000 + b">",
        b"beginbfrange " * 20_000,
        b"1 beginbfrange\n" + b"<0000> <FFFF> <0041>\n" * 40_000 + b"endbfrange",
        b"1 beginbfrange\n" + b"<0000> <FFFF> <D800>\n" * 40_000 + b"endbfrange",
        b"1 beginbfrange\n<02> <01> [<0041>]\n<zz> <01> <>\n<01>\nendbfrange",
        b"(((",
    ],
)
def test_hostile_maps_do_not_stop_the_reader(tmp_path: Path, section):
    doc = doctwill.load(document(tmp_path / "hostile.pdf", to_unicode(section), b"<01020304>"))
    assert len(doc.content) < 1_000_000


def test_a_map_that_is_not_read_to_its_end_stays_as_it_is(tmp_path: Path):
    # What comes last counts, and the range alone has more codes than are read.
    section = b"1 beginbfrange\n<00000000> <0002FFFF> <0100>\nendbfrange\n"
    section += b"3 beginbfchar\n<41> <0041>\n<42> <0042>\n<43> <0043>\nendbfchar"
    doc = doctwill.load(document(tmp_path / "long.pdf", to_unicode(section), b"(ABC CAB)"))
    assert re.fullmatch("ABC.CAB", doc.content.strip("# \n"))
    assert any("character maps of 1 font" in warning for warning in doc.warnings)


def test_maps_beyond_the_limit_are_reported(tmp_path: Path):
    fonts = range(10, 60, 2)
    names = b"".join(b"/F%d %d 0 R" % (i, i) for i in fonts)
    page = b"/Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<<%s/Resources<</Font<<%s>>>>>>" % (page, names),
        4: stream(b"BT /F10 12 Tf 72 700 Td <41> Tj ET"),
    }
    for i in fonts:
        objects[i] = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode %d 0 R>>" % (i + 1)
        endless = b"1 beginbfrange\n<00000000> <%08X> <0000>\nendbfrange" % (0xFFFFFFFF - i)
        objects[i + 1] = stream(to_unicode(endless))
    doc = doctwill.load(write(tmp_path / "many.pdf", objects))
    assert doc.content.strip() == "A"
    assert any("character maps" in warning for warning in doc.warnings)


@pytest.mark.parametrize(
    "fonts,unverified,form",
    [("AB", 1, False), ("BC", 0, False), ("C", 0, False), ("C", 0, True), ("", 0, False)],
)
def test_maps_count_by_their_size_if_text_needs_them(tmp_path: Path, fonts, unverified, form):
    # Two maps hold little more than blanks, together more than is read of a
    # file. The third one is small and has to be corrected.
    long = to_unicode(b" " * 40_000_000 + b"\n1 beginbfchar\n<01> <0058>\nendbfchar")
    long = stream(zlib.compress(long), b"/Filter/FlateDecode")
    maps = {"A": long, "B": long.replace(b"/Filter", b" /Filter"), "C": stream(to_unicode(array(b"\n")))}
    text = b"BT 14 TL 72 700 Td "
    text += b" ".join(b"/%s 12 Tf %s '" % (f.encode(), codes(TEXT) if f == "C" else b"<01>") for f in fonts)
    font = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode %d 0 R>>"
    own = b"/Resources<</Font<</A 10 0 R/B 11 0 R/C 12 0 R>>/XObject<</X 5 0 R>>>>"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R%s>>" % own,
        4: stream(b"/X Do" if form else text + b" ET"),
        5: stream(text + b" ET", b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]"),
    }
    for i, name in enumerate(maps):
        objects |= {10 + i: font % (20 + i), 20 + i: maps[name]}
    doc = doctwill.load(write(tmp_path / "long.pdf", objects))
    assert doc.content.count("X") == len(set(fonts) & {"A", "B"})
    assert (TEXT in doc.content) == ("C" in fonts)
    found = " ".join(warning for warning in doc.warnings if "character maps" in warning)
    assert re.findall(r"\d+", found) == [str(unverified)] * (unverified > 0)
