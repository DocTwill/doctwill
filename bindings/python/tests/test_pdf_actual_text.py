"""Text that a PDF names with /ActualText goes on where its drawn glyphs end.

Typesetting programs draw a ligature as one glyph inside a span that names its
letters: `/Span<</ActualText<feff00660069>>> BDC (glyph) Tj EMC`. The pen moves
over the drawn glyphs, whatever letters the span names, so the text after the
span touches them as on the page.
"""

import doctwill
import pytest


def stream(data):
    return b"<</Length %d>>\nstream\n%s\nendstream" % (len(data), data)


def write(path, objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start, size = len(out), max(objects) + 1
    out += b"xref\n0 1\n0000000000 65535 f \n"
    for number, offset in offsets.items():
        out += b"%d 1\n%010d 00000 n \n" % (number, offset)
    out += b"trailer\n<</Root 1 0 R/Size %d>>\nstartxref\n%d\n%%%%EOF\n" % (size, start)
    path.write_bytes(out)
    return path


def font(name, widths):
    """A face known by the widths that the file writes for it, as typesetting programs write them."""
    return (
        b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+%s/FirstChar 32/LastChar 255/Widths[%s]"
        b"/Encoding/WinAnsiEncoding/FontDescriptor 6 0 R>>" % (name, b" ".join(b"%d" % w for w in widths))
    )


def usual(code):
    """Widths of a usual sans face: narrow i, j, l, f, t, r, wide capitals."""
    c = chr(code)
    if c == " ":
        return 278
    if c in "ijl":
        return 222
    if c in "ftr":
        return 278
    return 667 if c.isupper() else 556


USUAL = font(b"Usual", [usual(code) for code in range(32, 256)])
# A condensed face: letters of 0.38 em, spaces of 0.2 em.
NARROW = font(b"Narrow", [200] + [380] * 223)
DESCRIPTOR = (
    b"<</Type/FontDescriptor/FontName/ABCDEF+Narrow/Flags 32/FontBBox[0 -200 400 800]"
    b"/ItalicAngle 0/Ascent 750/Descent -200/CapHeight 700/StemV 80>>"
)


def actual(text):
    """Open a span whose /ActualText is `text`."""
    if not text:
        return b"/Span<</ActualText()>> BDC "
    return b"/Span<</ActualText<FEFF%s>>> BDC " % text.encode("utf-16-be").hex().upper().encode()


FI, FL = b"(\xae)", b"(\xaf)"
LINES = [
    # one glyph for two letters
    (b"(The of) Tj " + actual("fi") + FI + b" Tj EMC (ce of the town) Tj", "The office of the town"),
    # two of them in one line
    (
        b"(A ) Tj "
        + actual("fl")
        + FL
        + b" Tj EMC (ow of water was ) Tj "
        + actual("fi")
        + FI
        + b" Tj EMC (ne) Tj",
        "A flow of water was fine",
    ),
    # one glyph for one letter, a capital of a heading
    (b"(MATER) Tj " + actual("I") + b"(I) Tj EMC (ALS AND METHODS) Tj", "MATERIALS AND METHODS"),
    # two glyphs for one letter
    (b"(SK) Tj " + actual("Å") + b"(A\xb0) Tj EMC (NE IS FAR) Tj", "SKÅNE IS FAR"),
    # a span over several show-text operators
    (b"(Our o) Tj " + actual("ffi") + b"(f) Tj (f) Tj (i) Tj EMC (ce is open) Tj", "Our office is open"),
    # arrays, with moves inside the span and after it
    (
        b"[(Her o)] TJ " + actual("ffi") + b"[(f) 15 (f) 15 (i)] TJ EMC [(ce) 20 ( is shut)] TJ",
        "Her office is shut",
    ),
    # a nested span
    (
        b"(An of) Tj "
        + actual("fi")
        + b"/Span<</Lang(en-GB)>> BDC "
        + FI
        + b" Tj EMC EMC (ce of the port) Tj",
        "An office of the port",
    ),
    # a span that begins inside a word and ends in the next
    (b"(One of) Tj " + actual("fice th") + b"(\xaece th) Tj EMC (en closed) Tj", "One office then closed"),
    # signs of InDesign for the layout, which no page shows
    (b"(Pumps: ) Tj " + actual("\x07") + b"() Tj EMC (three new ones) Tj", "Pumps: three new ones"),
    (b"(Three pumps) Tj " + actual("\x08 ") + b"( ) Tj EMC (4 of them) Tj", "Three pumps 4 of them"),
    # an empty replacement over a glyph that shows
    (b"(Its tow) Tj " + actual("") + b"(n) Tj EMC ( was open) Tj", "Its town was open"),
]


def pdf(path, font, turned):
    lines = []
    for i, (shown, _) in enumerate(LINES):
        place = b"0 1 -1 0 %d 120 Tm" % (90 + 26 * i) if turned else b"1 0 0 1 72 %d Tm" % (720 - 26 * i)
        lines.append(b"BT /F1 10 Tf %s %s ET" % (place, shown))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(b"\n".join(lines)),
        5: font,
        6: DESCRIPTOR,
    }
    return write(path, objects)


@pytest.mark.parametrize("turned", [False, True], ids=["upright", "turned"])
@pytest.mark.parametrize("font", [USUAL, NARROW], ids=["usual", "narrow"])
def test_text_after_an_actual_text_goes_on_where_its_glyphs_end(tmp_path, font, turned):
    text = " ".join(doctwill.load(str(pdf(tmp_path / "spans.pdf", font, turned))).content.split())
    missing = [want for _, want in LINES if want not in text]
    assert not missing, (missing, text)
