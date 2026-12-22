"""Two fonts of one name in one file, equal but for a single entry, are two fonts.

Each pair is read alone first, one font in each file. A file with both of them must then read the
same, whichever comes first.
"""

import doctwill
import pytest

WIDTH = {" ": 250, "a": 444, "c": 444, "e": 444, "g": 500, "h": 500, "n": 500, "o": 500, "t": 278, "w": 722}
LETTERS = "".join(WIDTH)


def stream(data, entries=""):
    return f"<<{entries}/Length {len(data)}>>\nstream\n{data}\nendstream"


def pdf(path, pages, shared):
    """A page for each (content, font), after the objects that all fonts share. In an object, @0, @1, ...
    are the objects of its own font, and @s is the first shared one."""
    first = 3 + len(shared)
    starts, at = [], first
    for _, font in pages:
        starts.append(at)
        at += 2 + len(font)
    kids = " ".join(f"{start} 0 R" for start in starts)
    objects = ["<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Kids[{kids}]/Count {len(pages)}>>", *shared]
    for start, (content, font) in zip(starts, pages, strict=True):
        box = f"/MediaBox[0 0 612 792]/Contents {start + 1} 0 R/Resources<</Font<</F1 {start + 2} 0 R>>>>"
        objects += [f"<</Type/Page/Parent 2 0 R{box}>>", stream(content)]
        for body in font:
            for n in range(len(font)):
                body = body.replace(f"@{n}", f"{start + 2 + n} 0 R")
            objects.append(body.replace("@s", "3 0 R"))
    out, offsets = "%PDF-1.7\n", []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n"
    table = "".join(f"{offset:010d} 00000 n \n" for offset in offsets)
    size = len(objects) + 1
    out += f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Root 1 0 R/Size {size}>>\n"
    path.write_text(out + f"startxref\n{len(out)}\n%%EOF\n", encoding="latin-1")
    return path


def shown(runs, code, scale=1.0):
    """Each run where the one before it ends."""
    x, content = 72.0, ""
    for run in runs:
        content += f"BT /F1 12 Tf 1 0 0 1 {x:.3f} 700 Tm <{''.join(code(c) for c in run)}> Tj ET\n"
        x += sum(WIDTH[c] for c in run) * 0.012 * scale
    return content


def cmap(kind, lines):
    return stream(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Own def /CMapType 1 def\n"
        "1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
        f"{len(lines)} begin{kind}\n" + "\n".join(lines) + f"\nend{kind}\nendcmap end end",
        "/Type/CMap/CMapName/Own/CIDSystemInfo<</Registry(Adobe)/Ordering(UCS)/Supplement 0>>",
    )


def wide(c):
    return f"{LETTERS.index(c) + 1:04X}"


def word(runs):
    """As Word writes it: the array of the inner font is an object of its own, and a section has the
    widths of its own letters only. One map serves all sections."""
    used = {c for run in runs for c in run}
    widths = " ".join(str(WIDTH[c] if c in used else 0) for c in LETTERS)
    inner = "/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/CIDToGIDMap/Identity"
    return shown(runs, wide), [
        "<</Type/Font/Subtype/Type0/BaseFont/Cambria/Encoding/Identity-H/DescendantFonts @1/ToUnicode @s>>",
        "[@2]",
        f"<</Type/Font/Subtype/CIDFontType2/BaseFont/Cambria{inner}/FontDescriptor @3/DW 1000/W[1[{widths}]]>>",
        "<</Type/FontDescriptor/FontName/Cambria/Flags 32/ItalicAngle 0/Ascent 950/Descent -222/StemV 80>>",
    ]


def coded(runs, small):
    """A map of its own from the codes to the characters of Adobe-Japan1, whose first 94 follow ASCII."""
    lines = [f"<{wide(c)}> {ord(c if small else c.upper()) - 31}" for c in LETTERS]
    return shown(runs, wide), [
        "<</Type/Font/Subtype/Type0/BaseFont/Ryumin-Light/Encoding @1/DescendantFonts[@s]>>",
        cmap("cidchar", lines),
    ]


def letters():
    widths = " ".join(str(WIDTH.get(chr(c), 0)) for c in range(32, 120))
    return f"/FirstChar 32/LastChar 119/Widths[{widths}]"


def simple(runs, more):
    return shown(runs, lambda c: f"{ord(c):02X}"), [
        f"<</Type/Font/Subtype/TrueType/BaseFont/Calibri{letters()}/Encoding/WinAnsiEncoding/FontDescriptor @1>>",
        f"<</Type/FontDescriptor/FontName/Calibri/ItalicAngle 0/Ascent 750/Descent -250{more}>>",
    ]


def drawn(runs, scale):
    """Glyphs that are drawings, in a font that has no name."""
    frame = f"/FontBBox[0 0 750 750]/FontMatrix[{scale / 1000} 0 0 0.001 0 0]/CharProcs<</a @1>>"
    names = "/Encoding<</Differences[32/space 97/a 99/c 101/e 103/g/h 110/n/o 116/t 119/w]>>/Resources<<>>"
    return shown(runs, lambda c: f"{ord(c):02X}", scale), [
        f"<</Type/Font/Subtype/Type3{frame}{names}{letters()}>>",
        stream("500 0 0 0 500 500 d1 0 0 500 500 re f"),
    ]


MAP = cmap("bfchar", [f"<{wide(c)}> <{ord(c):04X}>" for c in LETTERS])
JAPAN = (
    "<</Type/Font/Subtype/CIDFontType0/BaseFont/Ryumin-Light/CIDSystemInfo<</Registry(Adobe)/Ordering(Japan1)"
    "/Supplement 2>>/DW 500>>"
)
GATE, TOWN = ["the ", "ga", "te"], ["one ", "to", "wn"]
PAIRS = {
    "widths of the inner font": (MAP, word(GATE), word(TOWN)),
    "codes": (JAPAN, coded(GATE, True), coded(GATE, False)),
    "weight": (
        "null",
        simple(GATE, "/Flags 32/StemV 80"),
        simple(TOWN, "/Flags 262176/StemV 160/FontWeight 700"),
    ),
    "matrix": ("null", drawn(GATE, 1.0), drawn(TOWN, 0.5)),
}


@pytest.mark.parametrize("kind", PAIRS)
def test_two_fonts_of_one_name_stay_two(tmp_path, kind):
    shared, one, two = PAIRS[kind]

    def read(name, *pages):
        return doctwill.load(pdf(tmp_path / f"{name}.pdf", pages, [shared])).content.split()

    first, second = read("one", one), read("two", two)
    assert first != second
    assert read("both", one, two) == first + second
    assert read("turned", two, one) == second + first
