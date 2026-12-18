"""One PDF page for each way in which programs write words, with the words known.

ways.py ROOT                 writes the suite: one page per way, its words in the manifest
ways.py ROOT --tag TAG       after all.sh: for each way and engine, the known words that the reading has, and its other words
                             (also for the suite of makers.py: the same document written by many programs)

Programs differ in how they put a word on a page: with spaces or with gaps, a word or a letter at a time, ligatures with
or without a mapping, small capitals by size, text in a form, flipped or scaled pages, an invisible layer of OCR. The
words are known because the page is written here, so any reader can be judged without a truth from elsewhere. A word
counts when it stands whole in the reading (compared in Unicode NFC). A word of the reading that is not on the page is a
piece of a torn word, two glued words, or invented. Programs named at each way are examples, not claims.

We wrote this set ourselves, so the numbers of other readers depend on our choice of ways. The 41 ways are fixed
since 17 December 2026, 10:20 Taipei time, before any repair was made for them. New ways go into a second group with
its date: makers.py, the same document written by the PDF programs that people use (17 December 2026).
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, findings, run

# Helvetica, codes 32 to 126.
WIDTH = dict(
    zip(
        range(32, 127),
        [
            278,
            278,
            355,
            556,
            556,
            889,
            667,
            191,
            333,
            333,
            389,
            584,
            278,
            333,
            278,
            278,
            *[556] * 10,
            278,
            278,
            584,
            584,
            584,
            556,
            1015,
            667,
            667,
            722,
            722,
            667,
            611,
            778,
            722,
            278,
            500,
            667,
            556,
            833,
            722,
            778,
            667,
            778,
            722,
            667,
            611,
            722,
            667,
            944,
            667,
            667,
            611,
            278,
            278,
            278,
            469,
            556,
            333,
            556,
            556,
            500,
            556,
            556,
            278,
            556,
            556,
            222,
            222,
            500,
            222,
            833,
            556,
            556,
            556,
            556,
            333,
            500,
            278,
            556,
            500,
            722,
            500,
            500,
            500,
            334,
            260,
            334,
            584,
        ],
    )
)
WIDTH |= {0xB4: 333, 0xE9: 556, 0xEF: 278, 0xE7: 500, 0xFC: 556, 0xE4: 556, 0xF6: 556}
LIGATURES = {11: ("ff", 556, "ff"), 12: ("fi", 500, "fi"), 13: ("fl", 500, "fl"), 14: ("ffi", 778, "ffi")}
SENTENCE = "The office staff filed fluent reports on the affinity of seven quick foxes"
KERNED = "AVATAR Toyota Wave Yearly Tea"


def width(text, size=12):
    return sum(WIDTH.get(ord(c) if isinstance(c, str) else c, 556) for c in text) * size / 1000


def esc(text):
    raw = text.encode("cp1252") if isinstance(text, str) else text
    return raw.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")


def stream(content, extra=b""):
    return b"<<%b/Length %d>>\nstream\n%b\nendstream" % (extra, len(content), content)


def tounicode(pairs):
    """A ToUnicode map: {code: text}, codes of one byte below 256 unless two bytes are asked for."""
    two = any(code > 255 for code in pairs)
    lines = b"".join(
        b"<%0*X> <%b>\n" % (4 if two else 2, code, text.encode("utf-16-be").hex().upper().encode())
        for code, text in sorted(pairs.items())
    )
    space = b"<0000> <FFFF>" if two else b"<00> <FF>"
    body = (
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Test def\n"
        b"1 begincodespacerange %b endcodespacerange\n%d beginbfchar\n%bendbfchar\nendcmap end end"
        % (space, len(pairs), lines)
    )
    return stream(body)


def simple(encoding=b"/WinAnsiEncoding", tu=None, widths=True):
    first, last = (11, 255)
    w = b" ".join(
        b"%d" % (LIGATURES[c][1] if c in LIGATURES else WIDTH.get(c, 556)) for c in range(first, last + 1)
    )
    font = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding %b" % encoding
    if widths:
        font += b"/FirstChar %d/LastChar %d/Widths[%b]" % (first, last, w)
    return font + (b"/ToUnicode 9 0 R" if tu else b"") + b">>"


LIGATURE_NAMES = b"<</Type/Encoding/BaseEncoding/WinAnsiEncoding/Differences[11/ff/fi/fl/ffi]>>"


def page(content, fonts=None, more=None, rotate=0, xobjects=b""):
    """Objects of one page. Font F1 is Helvetica with WinAnsi codes and widths, unless fonts names others."""
    fonts = fonts or {b"F1": simple()}
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        5: stream(content),
    }
    names = b""
    for i, (name, body) in enumerate(fonts.items()):
        objects[20 + i] = body
        names += b"/%b %d 0 R" % (name, 20 + i)
    objects[3] = (
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 5 0 R%b/Resources<</Font<<%b>>%b>>>>"
        % (b"/Rotate %d" % rotate if rotate else b"", names, xobjects)
    )
    objects.update(more or {})
    return findings.pdf(objects)


def lines(text=SENTENCE, size=12):
    """The sentence in three lines of a few words."""
    words = text.split()
    return [words[i : i + 5] for i in range(0, len(words), 5)]


def plain():
    """Spaces between the words, one string per line (most programs)."""
    out = b"BT /F1 12 Tf 16 TL 72 700 Td"
    for row in lines():
        out += b" (%b) Tj T*" % esc(" ".join(row))
    return page(out + b" (%b) ' ET" % esc(KERNED)), SENTENCE + " " + KERNED


def kerned():
    """Pairs of letters moved closer inside the words, spaces between them (word processors)."""
    pairs = {"AV": 74, "VA": 74, "TA": 55, "To": 80, "Wa": 60, "Ye": 75, "Te": 70, "ta": 10}
    items = []
    for word in KERNED.split():
        for a, b in zip(word, word[1:] + " "):
            items.append(b"(%b)" % esc(a))
            if a + b in pairs:
                items.append(b"%d" % pairs[a + b])
        items.append(b"( )")
    return page(b"BT /F1 12 Tf 72 700 Td [%b] TJ ET" % b"".join(items)), KERNED


def gaps(space):
    def way():
        """No space characters: the words are moved apart in TJ (TeX writes so, with about a third of an em)."""
        out = b"BT /F1 12 Tf 16 TL 72 700 Td"
        for row in lines():
            out += b" [%b] TJ T*" % b"".join(b"(%b)%d" % (esc(w), -space) for w in row)
        return page(out + b" ET"), SENTENCE

    return way


def words_by(operator):
    def way():
        """One string per word and no spaces; the words are placed by Td, or each by its own text matrix."""
        out = b""
        for n, row in enumerate(lines()):
            x, y = 72, 700 - 16 * n
            if operator == b"Td":
                out += b"BT /F1 12 Tf %d %d Td" % (x, y)
                for w in row:
                    out += b" (%b) Tj %.2f 0 Td" % (esc(w), width(w) + 3.3)
                out += b" ET\n"
            else:
                for w in row:
                    out += b"BT /F1 12 Tf 1 0 0 1 %.2f %d Tm (%b) Tj ET\n" % (x, y, esc(w))
                    x += width(w) + 3.3
        return page(out), SENTENCE

    return way


def letters_by(operator):
    def way():
        """Every letter on its own, placed by Td or by its own text object (print drivers, some browsers)."""
        out = b""
        for n, row in enumerate(lines()):
            x, y = 72.0, 700 - 16 * n
            text = " ".join(row)
            if operator == b"Td":
                out += b"BT /F1 12 Tf %.2f %d Td" % (x, y)
                for c in text:
                    if c != " ":
                        out += b" (%b) Tj" % esc(c)
                    out += b" %.2f 0 Td" % width(c)
                out += b" ET\n"
            else:
                for c in text:
                    if c != " ":
                        out += b"BT /F1 12 Tf 1 0 0 1 %.2f %d Tm (%b) Tj ET\n" % (x, y, esc(c))
                    x += width(c)
        return page(out), SENTENCE

    return way


def word_spacing(tw):
    def way():
        """Spaces stretched or squeezed by Tw (justified lines)."""
        out = b"BT /F1 12 Tf 16 TL %.1f Tw 72 700 Td" % tw
        for row in lines():
            out += b" (%b) Tj T*" % esc(" ".join(row))
        return page(out + b" ET"), SENTENCE

    return way


def tracking():
    """A heading with letter spacing: Tc, then the same by TJ with a wider gap between the words."""
    head = "INTRODUCTION AND METHODS"
    tj = b"".join(b"(%b)%d" % (esc(c), -850 if c == " " else -180) for c in head.replace(" ", " "))
    return page(
        b"BT /F1 12 Tf 3 Tc 72 700 Td (%b) Tj 0 Tc ET BT /F1 12 Tf 72 670 Td [%b] TJ ET" % (esc(head), tj)
    ), head + " " + head


def small_caps(separate):
    def way():
        """Small capitals: the first letter large, the others smaller, in one text object or in runs of their own."""
        out, x = b"", 72.0
        for word in ("INTRODUCTION", "AND", "METHODS"):
            for part, size in ((word[0], 12), (word[1:], 9)):
                if separate:
                    out += b"BT /F1 %d Tf 1 0 0 1 %.2f 700 Tm (%b) Tj ET\n" % (size, x, esc(part))
                x += width(part, size)
            x += width(" ")
        if not separate:
            out = (
                b"BT 72 700 Td "
                + b" ".join(
                    b"/F1 12 Tf (%s) Tj /F1 9 Tf (%s%s) Tj"
                    % (w[0].encode(), w[1:].encode(), b" " if w != "METHODS" else b"")
                    for w in ("INTRODUCTION", "AND", "METHODS")
                )
                + b" ET"
            )
        return page(out), "INTRODUCTION AND METHODS"

    return way


def ligature_text(mapping):
    """The sentence with ligature codes: ff 11, fi 12, fl 13, ffi 14 (the codes of TeX)."""

    def code(word):
        out = b""
        i = 0
        while i < len(word):
            for c, (name, _, text) in sorted(LIGATURES.items(), key=lambda x: -len(x[1][2])):
                if word.startswith(text, i):
                    out += mapping(c, text)
                    i += len(text)
                    break
            else:
                out += b"(%b)Tj " % esc(word[i])
                i += 1
        return out

    return (
        b"BT /F1 12 Tf 16 TL 72 700 Td "
        + b" T* ".join(b" ".join(code(w) + b"( )Tj" for w in row) for row in lines())
        + b" ET"
    )


def ligatures(kind):
    def way():
        """Ligatures as single glyphs: known by their names only, by ToUnicode to two letters or to the one ligature
        character, or by an ActualText span (Word, TeX with cmap, Distiller, InDesign)."""
        if kind == "actualtext":
            content = ligature_text(
                lambda c, t: (
                    b"/Span<</ActualText<FEFF%b>>> BDC (\\%03o)Tj EMC "
                    % (t.encode("utf-16-be").hex().upper().encode(), c)
                )
            )
        else:
            content = ligature_text(lambda c, t: b"(\\%03o)Tj " % c)
        tu = None
        if kind in ("two", "one"):
            pairs = {c: chr(c) for c in range(32, 127)}
            pairs |= {
                c: (
                    t
                    if kind == "two"
                    else {"ff": "\ufb00", "fi": "\ufb01", "fl": "\ufb02", "ffi": "\ufb03"}[t]
                )
                for c, (_, _, t) in LIGATURES.items()
            }
            tu = {9: tounicode(pairs)}
        font = simple(LIGATURE_NAMES, tu=tu)
        return page(content, {b"F1": font}, tu), SENTENCE

    return way


def actualtext_word():
    """One ActualText span for a whole word drawn with a ligature (word processors)."""
    content = b"BT /F1 12 Tf 72 700 Td (The )Tj /Span<</ActualText(office)>> BDC (o\\016ce)Tj EMC ( staff filed reports)Tj ET"
    return page(content, {b"F1": simple(LIGATURE_NAMES)}), "The office staff filed reports"


def soft_hyphen():
    """A word parted at the end of a line, the hyphen marked as a soft one by ActualText (tagged PDF)."""
    content = (
        b"BT /F1 12 Tf 16 TL 72 700 Td (The office staff filed infor)Tj /Span<</ActualText<FEFF00AD>>> BDC (-)Tj EMC"
        b" T* (mation on the affinity of seven foxes)Tj ET"
    )
    return page(content), "The office staff filed information on the affinity of seven foxes"


def cid(text_rows, spaces=True, vertical=False, gap=0, order=1):
    """Two-byte codes of a Type 0 font with Identity-H or V and a ToUnicode map (Word, Chrome, Quartz, LibreOffice)."""
    chars = sorted({c for row in text_rows for c in row})
    gid = {c: i + 1 for i, c in enumerate(chars)}
    w = b" ".join(b"%d [%d]" % (gid[c], 1000 if ord(c) > 0x2E80 else WIDTH.get(ord(c), 556)) for c in chars)
    font = (
        b"<</Type/Font/Subtype/Type0/BaseFont/ABCDEF+Test/Encoding/Identity-%b/DescendantFonts[8 0 R]/ToUnicode 9 0 R>>"
        % (b"V" if vertical else b"H")
    )
    more = {
        8: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/ABCDEF+Test/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)"
        b"/Supplement 0>>/FontDescriptor 10 0 R/DW 1000/W[%b]/CIDToGIDMap/Identity>>" % w,
        9: tounicode({gid[c]: c for c in chars}),
        10: b"<</Type/FontDescriptor/FontName/ABCDEF+Test/Flags 4/FontBBox[0 -200 1000 900]/ItalicAngle 0/Ascent 880"
        b"/Descent -120/CapHeight 700/StemV 80>>",
    }
    out = b""
    for n, row in enumerate(text_rows):
        if vertical:
            out += b"BT /F1 12 Tf %d 720 Td <%b> Tj ET\n" % (
                500 - 20 * n,
                b"".join(b"%04X" % gid[c] for c in row),
            )
            continue
        x = 72 if order > 0 else 72 + sum(12 if ord(c) > 0x2E80 else width(c) for c in row)
        if not spaces:
            words = row.split(" ")
            out += b"BT /F1 12 Tf %d %d Td [%b] TJ ET\n" % (
                x,
                700 - 16 * n,
                b" ".join(b"<%b> %d" % (b"".join(b"%04X" % gid[c] for c in word), -gap) for word in words),
            )
        elif gap:
            # One glyph at a time, placed by Td: right to left when order is -1.
            out += b"BT /F1 12 Tf %.2f %d Td" % (x, 700 - 16 * n)
            for c in row:
                step = 12 if ord(c) > 0x2E80 else width(c)
                if order < 0:
                    out += b" %.2f 0 Td" % -step
                out += b" <%04X> Tj" % gid[c]
                if order > 0:
                    out += b" %.2f 0 Td" % step
            out += b" ET\n"
        else:
            out += b"BT /F1 12 Tf %d %d Td <%b> Tj ET\n" % (
                x,
                700 - 16 * n,
                b"".join(b"%04X" % gid[c] for c in row),
            )
    return page(out, {b"F1": font}, more)


def type3(tu):
    def way():
        """A Type 3 font whose glyphs are drawn boxes, known by ToUnicode or by glyph names only (TeX bitmap fonts,
        browsers for some scripts)."""
        letters = sorted(set(SENTENCE.replace(" ", "")))
        codes = {c: 33 + i for i, c in enumerate(letters)}
        names = {c: (c if c.isalpha() else f"g{i}") for i, c in enumerate(letters)}
        procs = {c: 40 + i for i, c in enumerate(letters)}
        more = {40 + i: stream(b"500 0 0 0 450 700 d1 50 0 400 600 re f") for i, c in enumerate(letters)}
        more[39] = stream(b"250 0 0 0 0 0 d1")
        diffs = b"[32/space " + b" ".join(b"%d/%b" % (codes[c], names[c].encode()) for c in letters) + b"]"
        charprocs = (
            b"<</space 39 0 R "
            + b" ".join(b"/%b %d 0 R" % (names[c].encode(), procs[c]) for c in letters)
            + b">>"
        )
        font = (
            b"<</Type/Font/Subtype/Type3/FontBBox[0 0 500 700]/FontMatrix[0.001 0 0 0.001 0 0]/CharProcs %b"
            b"/Encoding<</Type/Encoding/Differences%b>>/FirstChar 32/LastChar %d/Widths[250 %b]/Resources<<>>%b>>"
            % (
                charprocs,
                diffs,
                32 + len(letters),
                b" ".join([b"500"] * len(letters)),
                b"/ToUnicode 9 0 R" if tu else b"",
            )
        )
        if tu:
            more[9] = tounicode({32: " ", **{codes[c]: c for c in letters}})
        out = b"BT /F1 12 Tf 16 TL 72 700 Td"
        for row in lines():
            out += (
                b" <%b> Tj T*"
                % "".join(f"{32 if c == ' ' else codes[c]:02X}" for c in " ".join(row)).encode()
            )
        return page(out + b" ET", {b"F1": font}, more), SENTENCE

    return way


def form():
    """The text inside a form XObject that the page draws (Quartz, Illustrator)."""
    inner = (
        b"BT /F1 12 Tf 16 TL 0 0 Td " + b" ".join(b"(%b) Tj T*" % esc(" ".join(r)) for r in lines()) + b" ET"
    )
    more = {
        11: stream(inner, b"/Type/XObject/Subtype/Form/BBox[0 -40 500 20]/Resources<</Font<</F1 20 0 R>>>>")
    }
    return page(b"q 1 0 0 1 72 700 cm /X1 Do Q", more=more, xobjects=b"/XObject<</X1 11 0 R>>"), SENTENCE


def matrix(kind):
    def way():
        """The same lines under another matrix: y flipped (Cairo, Skia), units of a tenth (print drivers), the size
        in the text matrix (Quartz, InDesign)."""
        if kind == "flipped":
            out = b"1 0 0 -1 0 792 cm BT /F1 12 Tf 1 0 0 -1 72 92 Tm"
            step = b"0 -16 Td"
        elif kind == "tenth":
            out = b"0.1 0 0 0.1 0 0 cm BT /F1 120 Tf 720 7000 Td"
            step = b"0 -160 Td"
        else:
            out = b"BT /F1 1 Tf 12 0 0 12 72 700 Tm"
            step = b"0 -1.3333 Td"
        for row in lines():
            out += b" (%b) Tj %b" % (esc(" ".join(row)), step)
        return page(out + b" ET"), SENTENCE

    return way


def rotated(kind):
    def way():
        """Turned text: a page with /Rotate 90 whose text stands upright on the screen, or text along the side."""
        out = b"BT /F1 12 Tf 0 1 -1 0 %d 72 Tm" % (300 if kind == "side" else 500)
        for row in lines():
            out += b" (%b) Tj 0 -16 Td" % esc(" ".join(row))
        return page(out + b" ET", rotate=90 if kind == "page" else 0), SENTENCE

    return way


def rise():
    """Subscripts by text rise and a smaller size inside a word."""
    out = b"BT /F1 12 Tf 72 700 Td (The CO) Tj /F1 8 Tf -2 Ts (2) Tj /F1 12 Tf 0 Ts ( and H) Tj /F1 8 Tf -2 Ts (2) Tj /F1 12 Tf 0 Ts (O of seven foxes) Tj ET"
    return page(out), "The CO2 and H2O of seven foxes"


def fake_bold():
    """Every line drawn twice, a little apart, to look bold (some converters)."""
    out = b""
    for n, row in enumerate(lines()):
        for dx in (0, 0.35):
            out += b"BT /F1 12 Tf %.2f %d Td (%b) Tj ET\n" % (72 + dx, 700 - 16 * n, esc(" ".join(row)))
    return page(out), SENTENCE


def ocr_layer():
    """Invisible text over a scanned picture, one word at a time, each fitted to its box by Tz (OCR programs)."""
    chars = sorted(set(SENTENCE))
    font = (
        b"<</Type/Font/Subtype/Type0/BaseFont/GlyphLessFont/Encoding/Identity-H/DescendantFonts[8 0 R]"
        b"/ToUnicode 9 0 R>>"
    )
    more = {
        8: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/GlyphLessFont/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)"
        b"/Supplement 0>>/FontDescriptor 10 0 R/DW 500/CIDToGIDMap/Identity>>",
        9: tounicode({ord(c): c for c in chars}),
        10: b"<</Type/FontDescriptor/FontName/GlyphLessFont/Flags 5/FontBBox[0 0 500 1000]/ItalicAngle 0/Ascent 1000"
        b"/Descent 0/CapHeight 1000/StemV 80>>",
        12: stream(
            b"\xff" * 64,
            b"/Type/XObject/Subtype/Image/Width 8/Height 8/ColorSpace/DeviceGray/BitsPerComponent 8",
        ),
    }
    out = b"q 468 0 0 60 72 650 cm /Im1 Do Q BT 3 Tr"
    for n, row in enumerate(lines()):
        x = 72.0
        for w in row:
            box = width(w)
            out += b" /F1 12 Tf 1 0 0 1 %.2f %d Tm %.1f Tz [<%b>] TJ" % (
                x,
                700 - 16 * n,
                100 * box / (len(w + " ") * 6),
                "".join(f"{ord(c):04X}" for c in w + " ").encode(),
            )
            x += box + 3.3
    return page(out + b" ET", {b"F1": font}, more, xobjects=b"/XObject<</Im1 12 0 R>>"), SENTENCE


def accents():
    """Accented letters as codes of WinAnsi, and an accent drawn apart over its letter (TeX with old fonts)."""
    out = (
        b"BT /F1 12 Tf 16 TL 72 700 Td (caf\\351 na\\357ve fa\\347ade Z\\374rich) Tj T* [(the caf)(\\264)%d(e is open)] TJ ET"
        % int(1000 * (width("\xb4") + width("e")) / 2 / 12 * 12 / 12)
    )
    return page(out), "café naïve façade Zürich the café is open"


def strings():
    """Strings in hexadecimal, with octal codes and a line continuation."""
    out = (
        b"BT /F1 12 Tf 72 700 Td <546865206F666669636520> Tj (sta\\146f fil\\\ned) Tj ( fluent reports) Tj ET"
    )
    return page(out), "The office staff filed fluent reports"


def drop_cap():
    """A large first letter beside the first two lines (magazines)."""
    out = (
        b"BT /F1 40 Tf 72 672 Td (T) Tj ET BT /F1 12 Tf 16 TL 98 700 Td (he office staff filed fluent) Tj T* "
        b"(reports on the affinity of) Tj ET BT /F1 12 Tf 72 668 Td (seven quick foxes) Tj ET"
    )
    return page(out), SENTENCE


def no_widths():
    """Helvetica without widths in the file: the gaps of the words must come from the font's own metrics."""
    out = b""
    for n, row in enumerate(lines()):
        x = 72.0
        for w in row:
            out += b"BT /F1 12 Tf 1 0 0 1 %.2f %d Tm (%b) Tj ET\n" % (x, 700 - 16 * n, esc(w))
            x += width(w) + width(" ")
    return page(out, {b"F1": simple(widths=False)}), SENTENCE


JAPANESE = ["東京都庁で会議", "大阪の天気は晴れ"]
HEBREW = ["שלום עולם", "ספר טוב מאוד"]

WAYS = {
    "plain": plain,
    "kerned": kerned,
    "tj-gaps": gaps(333),
    "tj-gaps-tight": gaps(220),
    "words-td": words_by(b"Td"),
    "words-tm": words_by(b"Tm"),
    "letters-td": letters_by(b"Td"),
    "letters-tm": letters_by(b"Tm"),
    "tw-wide": word_spacing(6),
    "tw-narrow": word_spacing(-1.2),
    "tracking": tracking,
    "small-caps": small_caps(False),
    "small-caps-runs": small_caps(True),
    "ligature-names": ligatures("names"),
    "ligature-tounicode-two": ligatures("two"),
    "ligature-tounicode-one": ligatures("one"),
    "ligature-actualtext": ligatures("actualtext"),
    "actualtext-word": actualtext_word,
    "soft-hyphen": soft_hyphen,
    "cid": lambda: (cid([" ".join(r) for r in lines()]), SENTENCE),
    "cid-tj-gaps": lambda: (cid([" ".join(r) for r in lines()], spaces=False, gap=333), SENTENCE),
    "cid-letters": lambda: (cid([" ".join(r) for r in lines()], gap=1), SENTENCE),
    "type3-tounicode": type3(True),
    "type3-names": type3(False),
    "form": form,
    "flipped": matrix("flipped"),
    "tenth-units": matrix("tenth"),
    "size-in-matrix": matrix("size"),
    "rotated-page": rotated("page"),
    "text-on-side": rotated("side"),
    "rise": rise,
    "fake-bold": fake_bold,
    "ocr-layer": ocr_layer,
    "accents": accents,
    "strings": strings,
    "drop-cap": drop_cap,
    "no-widths": no_widths,
    "japanese-letters": lambda: (cid(JAPANESE, gap=1), " ".join(JAPANESE)),
    "japanese-vertical": lambda: (cid(JAPANESE, vertical=True), " ".join(JAPANESE)),
    "hebrew-visual": lambda: (cid([r[::-1] for r in HEBREW]), " ".join(HEBREW)),
    "hebrew-right-to-left": lambda: (cid(HEBREW, gap=1, order=-1), " ".join(HEBREW)),
}


def words(text):
    return re.findall(r"[^\W_]+", unicodedata.normalize("NFC", text))


def suite(root):
    rows = []
    for name, make in WAYS.items():
        raw, text = make()
        rows.append(cases.case(root, "ways", "synthetic", "pdf", raw, "good", raw, way=name, expected=text))
    cases.write(root, rows)
    (root / "limits.json").write_text(json.dumps({"ways": len(rows)}) + "\n")


def judge(expected, text, fold=False):
    if fold:
        expected, text = expected.casefold(), text.casefold()
    want, got = Counter(words(expected)), Counter(words(text))
    return sum((want & got).values()), sum(want.values()), sum((got - want).values())


def cause(expected, text, fold=False):
    """What is wrong with a reading, in one word, from its words alone: lost, doubled, backwards, torn (pieces of a
    word), glued (a word with more around it), adds (all words there and others too) or misread (other letters)."""
    if fold:
        expected, text = expected.casefold(), text.casefold()
    want, got = Counter(words(expected)), Counter(words(text))
    extra, missing = got - want, want - got
    if not extra:
        return "lost" if missing else ""
    kinds = Counter()
    for word, n in extra.items():
        kinds[
            "doubled"
            if word in want
            else "backwards"
            if word[::-1] in want
            else "torn"
            if any(word in w for w in want if len(w) > len(word))
            else "glued"
            if any(w in word for w in want if len(w) < len(word))
            else "adds"
            if not missing
            else "misread"
        ] += n
    return kinds.most_common(1)[0][0]


STATES = {"error": "refused", "unsupported": "unsupported"}


def table(root, tags, out=None, markdown=False):
    """TAGS is TAG or TAG+TAG:ENGINE,...: the readings of a later tag take the place of those of its engines.

    With markdown, a table for a page: each wrong reading with its cause in one word.
    """
    got = defaultdict(dict)
    for spec in tags.split("+"):
        tag, *only = spec.split(":")
        for path in sorted((root / f"reads-{tag}").glob("*.jsonl")):
            for row in cases.load(path):
                if (
                    row["threads"] == 1
                    and row["repeat"] == 0
                    and (not only or row["engine"] in only[0].split(","))
                ):
                    text = (
                        cases.fetch(root / "cache/texts", row["text_sha"]).decode()
                        if row.get("text_sha")
                        else ""
                    )
                    got[row["way"]][row["engine"]] = (
                        row["status"],
                        *judge(row["expected"], text, row.get("fold")),
                        cause(row["expected"], text, row.get("fold")),
                    )
    engines = [e for e in run.VERSIONS if any(e in g for g in got.values())]
    if markdown:
        print("| way | " + " | ".join(engines) + " |\n|---|" + "---|" * len(engines))
    else:
        print(
            "known words in the reading / words on the page, + words that are not on the page; ok when all and none"
        )
        print(f"{'':24}" + "".join(f"{e[:11]:>13}" for e in engines))
    right, found, words_, added = Counter(), Counter(), Counter(), Counter()
    order = [row["way"] for row in cases.load(root / "cases.jsonl")]
    for way in order:
        cells = []
        for e in engines:
            status, have, of, other, why = got[way].get(e, ("-", 0, 0, 0, ""))
            ok = status == "ok" and have == of and not other
            right[e] += ok
            found[e] += have
            words_[e] += of or sum(v[2] for v in got[way].values()) // max(1, len(got[way]))
            added[e] += other
            wrong = (
                STATES.get(status, "ended") if status not in ("ok", "partial") else f"{have}/{of} +{other}"
            )
            cells.append(
                "ok"
                if ok
                else f"{why} {wrong}"
                if markdown and why and status in ("ok", "partial")
                else wrong
                if markdown
                else status
                if status not in ("ok", "partial")
                else wrong
            )
        print(
            f"| {way} | " + " | ".join(cells) + " |"
            if markdown
            else f"{way:24}" + "".join(f"{c:>13}" for c in cells)
        )
    rows = [
        ("right", [f"{right[e]} of {len(order)}" for e in engines]),
        ("words found", [f"{found[e] / words_[e]:.1%}" for e in engines]),
        ("words added", [f"{added[e]}" for e in engines]),
    ]
    for name, cells in rows:
        print(
            f"| **{name}** | " + " | ".join(cells) + " |"
            if markdown
            else f"{name:24}" + "".join(f"{c:>13}" for c in cells)
        )
    if out:
        out.write_text(json.dumps({w: {e: v for e, v in g.items()} for w, g in got.items()}, indent=1) + "\n")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("--tag", help="TAG, or TAG+TAG:ENGINE,... where the later readings of these engines count")
    p.add_argument("--json", type=Path)
    p.add_argument(
        "--markdown", action="store_true", help="a table for a page, each wrong reading with its cause"
    )
    args = p.parse_args()
    table(args.root, args.tag, args.json, args.markdown) if args.tag else suite(args.root)


if __name__ == "__main__":
    main()
