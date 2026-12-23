"""Pages with formulas, set as TeX sets them: every sign in its own font at its own place.

The fonts are made up. A glyph is a box with the width and the extent that the letter of this name has in
Computer Modern, in thousandths of its size: name, code, width, left, bottom, right and top.
"""

import re

from test_pdf_scripts import stream, write

METRICS = {
    "R": (
        "CMR10",
        """
    A 65 750 32 0 717 716; B 66 708 36 0 651 683; C 67 722 56 -22 665 705; D 68 763 35 0 707 683; F 70 652 33 0
    610 680; G 71 784 56 -22 735 705; H 72 750 33 0 716 683; I 73 361 28 0 333 683; L 76 625 33 0 582 683; M 77
    916 37 0 879 683; P 80 680 35 0 624 683; S 83 555 56 -22 499 705; T 84 722 36 0 685 677; W 87 1027 18 -22
    1009 683; a 97 500 42 -11 493 448; b 98 555 28 -11 521 694; bracketleft 91 277 118 -250 255 750;
    bracketright 93 277 22 -250 159 750; c 99 444 34 -11 415 448; circumflex 94 500 116 540 383 694; colon 58
    277 86 0 192 431; comma 44 277 86 -193 203 106; d 100 555 34 -11 527 694; e 101 444 28 -11 415 448; equal 61
    777 56 133 721 367; f 102 305 33 0 357 705; five 53 500 50 -22 449 666; four 52 500 28 0 471 677; g 103 500
    28 -206 485 453; h 104 555 32 0 535 694; hyphen 45 333 11 187 276 245; i 105 277 33 0 247 669; j 106 305 -40
    -205 210 669; k 107 527 28 0 511 694; l 108 277 33 0 255 694; m 109 833 32 0 813 442; n 110 555 32 0 535
    442; o 111 500 28 -11 471 448; one 49 500 89 0 419 666; p 112 555 28 -194 521 442; parenleft 40 388 99 -250
    331 750; parenright 41 388 57 -250 289 750; period 46 277 86 0 192 106; plus 43 777 56 -83 721 583; q 113
    527 34 -194 527 442; r 114 391 28 0 364 442; s 115 394 33 -11 360 448; t 116 388 19 -11 332 615; three 51
    500 42 -22 457 666; two 50 500 50 0 449 666; u 117 555 32 -11 535 442; v 118 527 19 -11 508 431; w 119 722
    18 -11 703 431; x 120 527 12 0 516 431; y 121 527 19 -205 508 431; z 122 444 28 0 401 431; zero 48 500 39
    -22 460 666; dollar 36 500 55 -56 444 750""",
    ),
    "I": (
        "CMMI10",
        """
    A 65 750 35 0 721 716; B 66 758 42 0 756 683; C 67 714 50 -22 760 705; D 68 827 40 0 804 683; F 70 643 38 0
    749 680; G 71 786 50 -22 760 705; H 72 831 39 0 881 683; K 75 849 38 0 889 683; L 76 680 39 0 643 683; M 77
    970 42 0 1044 683; N 78 803 39 0 881 683; P 80 642 40 0 754 683; S 83 613 52 -22 645 705; T 84 584 24 0 704
    677; V 86 583 56 -22 769 683; W 87 944 55 -22 1048 683; X 88 828 27 0 851 683; a 97 528 40 -11 498 442;
    alpha 11 639 41 -11 602 442; b 98 429 47 -11 415 694; beta 12 565 29 -194 575 706; c 99 432 41 -11 430 442;
    comma 59 277 86 -193 203 106; d 100 520 40 -11 516 694; e 101 465 46 -11 430 442; f 102 489 53 -205 552 705;
    g 103 476 15 -205 474 442; gamma 13 517 18 -215 543 442; greater 62 777 83 -40 694 540; h 104 576 55 -11 546
    694; i 105 344 29 -11 293 661; j 106 411 -13 -205 397 661; k 107 520 55 -11 508 694; lambda 21 583 53 -13
    548 694; less 60 777 83 -40 694 540; m 109 878 29 -11 848 442; n 110 600 29 -11 571 442; p 112 503 -32 -194
    490 442; period 58 277 86 0 192 106; phi 30 595 49 -205 573 694; pi 25 570 27 -11 567 431; q 113 446 40 -194
    452 442; r 114 451 29 -11 436 442; s 115 468 52 -11 420 442; sigma 27 571 38 -11 567 431; slash 61 500 55
    -250 444 750; t 116 361 23 -11 330 626; u 117 572 29 -11 543 442; v 118 484 29 -11 468 442; x 120 571 29 -11
    527 442; y 121 490 29 -205 490 442; z 122 465 43 -11 467 442""",
    ),
    "S": (
        "CMSY10",
        """
    arrowright 33 1000 55 -11 943 511; bar 106 277 119 -250 159 750; braceleft 102 500 72 -250 427 750;
    braceright 103 500 72 -250 427 750; element 50 666 83 -40 583 540; greaterequal 21 777 83 -137 694 636;
    infinity 49 1000 55 -11 944 442; lessequal 20 777 83 -137 694 636; minus 0 777 83 230 694 270; multiply 2
    777 147 9 630 491; periodcentered 1 277 86 197 192 303; prime 48 275 29 45 262 559; radical 112 833 73 -960
    853 40""",
    ),
    "X": (
        "CMEX10",
        """
    hatwide 98 555 -5 562 561 744; parenleftbigg 18 736 208 -2359 700 40; parenrightbigg 19 736 35 -2359 527 40;
    radicalbig 112 1000 110 -1160 1020 40; summationdisplay 88 1444 56 -1400 1387 0; summationtext 80 1055 56
    -1000 999 0""",
    ),
}
FONTS = {}
for key, (_, rows) in METRICS.items():
    fields = [row.split() for row in rows.split(";")]
    FONTS[key] = {name: tuple(map(int, numbers)) for name, *numbers in fields}

DIGITS = dict(zip("012345", ("zero", "one", "two", "three", "four", "five")))
SIGNS = {
    "=": ("R", "equal", "relation"),
    "+": ("R", "plus", "binary"),
    "-": ("S", "minus", "binary"),
    "(": ("R", "parenleft", ""),
    ")": ("R", "parenright", ""),
    "[": ("R", "bracketleft", ""),
    "]": ("R", "bracketright", ""),
    ":": ("R", "colon", "relation"),
    ",": ("I", "comma", "punctuation"),
    ".": ("I", "period", ""),
    "/": ("I", "slash", ""),
    "<": ("I", "less", "relation"),
    ">": ("I", "greater", "relation"),
    "|": ("S", "bar", ""),
    "'": ("S", "prime", ""),
    "\\{": ("S", "braceleft", ""),
    "\\}": ("S", "braceright", ""),
    "\\in": ("S", "element", "relation"),
    "\\leq": ("S", "lessequal", "relation"),
    "\\geq": ("S", "greaterequal", "relation"),
    "\\rightarrow": ("S", "arrowright", "relation"),
    "\\infty": ("S", "infinity", ""),
    "\\cdot": ("S", "periodcentered", "binary"),
    "\\times": ("S", "multiply", "binary"),
}
SMALLER = {10: 7, 7: 5, 5: 5}
LEFT, WIDE = 72, 450
SPACE = {"relation": 2.78, "binary": 2.22, "punctuation": 1.67}


def encrypted(data, key):
    out = bytearray()
    for byte in data:
        out.append(byte ^ key >> 8)
        key = (out[-1] + key) * 52845 + 22719 & 0xFFFF
    return bytes(out)


def outline(code, width, left, low, right, high):
    """A box in the operators of a Type 1 font."""
    steps = ((left, width, 13), (low, 4), (right - left, 6), (high - low, 7), (left - right, 6))
    numbers = (b"".join(b"\xff" + v.to_bytes(4, "big", signed=True) for v in values) for *values, _ in steps)
    return b"".join(n + bytes([step[-1]]) for n, step in zip(numbers, steps)) + b"\x09\x0e"


def program(name, glyphs):
    """The clear and the encrypted part of a Type 1 font."""
    clear = b"%%!PS-AdobeFont-1.0: %s\n/FontName /%s def\n/FontType 1 def\n" % (name, name)
    clear += b"/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/FontBBox {-100 -2400 1500 900} readonly def\n"
    clear += b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n"
    clear += b"".join(b"dup %d /%s put\n" % (box[0], glyph.encode()) for glyph, box in glyphs.items())
    clear += b"readonly def\ncurrentfile eexec\n"
    inner = b"0000dup /Private 8 dict dup begin /lenIV 4 def\n2 index /CharStrings %d dict dup begin\n" % (
        len(glyphs) + 1
    )
    for glyph, box in {".notdef": (0, 0, 0, 0, 0, 0), **glyphs}.items():
        code = encrypted(b"0000" + outline(*box), 4330)
        inner += b"/%s %d RD %s ND\n" % (glyph.encode(), len(code), code)
    inner += b"end\nend\nreadonly put\nmark currentfile closefile\n"
    return clear, encrypted(inner, 55665)


def fonts(first):
    """The objects of the four fonts from this number on, and their names for the resources."""
    objects, names = {}, []
    for at, (key, (name, _)) in enumerate(METRICS.items()):
        font, descriptor, file = (first + 3 * at + k for k in range(3))
        name = b"ABCDE%c+%s" % (65 + at, name.encode())
        codes = sorted((box[0], glyph.encode(), box[1]) for glyph, box in FONTS[key].items())
        widths = {code: width for code, _, width in codes}
        objects[font] = (
            b"<</Type/Font/Subtype/Type1/BaseFont/%s/FirstChar 0/LastChar 127/Widths[%s]/FontDescriptor %d 0 R"
            b"/Encoding<</Type/Encoding/Differences[%s]>>>>"
            % (
                name,
                b" ".join(b"%d" % widths.get(code, 0) for code in range(128)),
                descriptor,
                b" ".join(b"%d/%s" % (code, glyph) for code, glyph, _ in codes),
            )
        )
        objects[descriptor] = (
            b"<</Type/FontDescriptor/FontName/%s/Flags 4/FontBBox[-100 -2400 1500 900]/ItalicAngle 0"
            b"/Ascent 700/Descent -200/CapHeight 683/StemV 70/FontFile %d 0 R>>" % (name, file)
        )
        clear, hidden = program(name, FONTS[key])
        body = clear + hidden
        objects[file] = b"<</Length %d/Length1 %d/Length2 %d/Length3 0>>\nstream\n%s\nendstream" % (
            len(body),
            len(clear),
            len(hidden),
            body,
        )
        names.append(b"/%s %d 0 R" % (key.encode(), font))
    return objects, b"<</Font<<%s>>>>" % b"".join(names)


def tokens(tex):
    return re.findall(r"\\[A-Za-z]+|\\.|[^\s\\]", tex)


class Sheet:
    """The content of a page."""

    def __init__(self, gap=3.33):
        self.ops = []
        self.gap, self.gaps = gap, 0

    def sign(self, font, name, x, y, size=10):
        code, width = FONTS[font][name][:2]
        self.ops.append(b"BT /%s %g Tf 1 0 0 1 %.3f %.3f Tm <%02x> Tj ET" % (font.encode(), size, x, y, code))
        return x + width * size / 1000

    def rule(self, x0, x1, y, thick=0.4):
        self.ops.append(b"%.3f %.3f %.3f %.3f re f" % (x0, y, x1 - x0, thick))

    def blank(self):
        self.gaps += 1
        return self.gap

    def words(self, x, y, text, size=10):
        """Words of the text, with a gap before each but the first. Gives where the last one ends."""
        for at, word in enumerate(text.split()):
            x += self.blank() if at else 0
            start, codes = x, b""
            for letter in tokens(word):
                name = SIGNS[letter][1] if letter in SIGNS else DIGITS.get(letter, letter)
                name = {"-": "hyphen", "\\$": "dollar"}.get(letter, name)
                code, width = FONTS["R"][name][:2]
                codes, x = codes + b"%02x" % code, x + width * size / 1000
            self.ops.append(b"BT /R %g Tf 1 0 0 1 %.3f %.3f Tm <%s> Tj ET" % (size, start, y, codes))
        return x

    def line(self, x, y, text):
        """A line of a text with formulas between dollar signs. One that is printed has a backslash."""
        for at, part in enumerate(re.split(r"(?<!\\)\$", text)):
            if at % 2:
                x = self.math(x, y, part)
            elif part.strip():
                x += self.blank() if part[0].isspace() else 0
                x = self.words(x, y, part)
                x += self.blank() if part[-1].isspace() else 0
        return x

    def lines(self, y, *texts):
        """Lines from the left to the right margin. One that is much shorter ends where its words end."""
        for at, text in enumerate(texts):
            trial = Sheet()
            room = LEFT + WIDE - trial.line(LEFT, y, text)
            self.gap = 3.33 + (room / trial.gaps if room < 0.2 * WIDE else 0)
            self.line(LEFT, y - 12 * at, text)
        return self

    def display(self, y, tex, number=None):
        self.math(LEFT + (WIDE - self.width(tex, display=True)) / 2, y, tex, display=True)
        if number:
            number = f"({number})"
            self.words(LEFT + WIDE - Sheet().words(0, 0, number), y, number)
        return self

    def width(self, tex, size=10, display=False):
        return Sheet().math(0, 0, tex, size, display)

    def math(self, x, y, tex, size=10, display=False):
        """Set a formula from here. Gives where it ends."""
        left = tokens(tex) if isinstance(tex, str) else tex
        before = "relation"
        while left:
            token = left.pop(0)
            kind, start, large = "", x, False
            if token == "\\frac":
                x = self.fraction(x, y, group(left), group(left), size, display)
            elif token == "\\sqrt":
                inner = group(left)
                top = y + (0.95 if "^" in inner else 0.8) * size
                self.sign("S", "radical", x, top, size)
                x += 0.833 * size
                end = self.math(x, y, inner, size)
                self.rule(x, end, top)
                x = end
            elif token == "\\hat":
                (letter,) = group(left)
                x = self.sign("I", letter, x, y, size)
                self.sign("R", "circumflex", start + 0.08 * size, y, size)
            elif token == "\\sum":
                large = display
                name, high = ("summationdisplay", 0.95) if display else ("summationtext", 0.75)
                x = self.sign("X", name, x, y + high * size, size)
            elif token in ("\\sin", "\\log", "\\max"):
                x = self.words(x, y, token[1:], size)
            elif token == "\\quad":
                x += size
                continue
            elif token in DIGITS:
                x = self.sign("R", DIGITS[token], x, y, size)
            elif token in SIGNS:
                font, name, kind = SIGNS[token]
                gap = SPACE.get(kind, 0) if size == 10 and not (kind == "binary" and before) else 0
                x += gap * (kind != "punctuation")
                x = self.sign(font, name, x, y, size) + gap
            else:
                x = self.sign("I", token.lstrip("\\"), x, y, size)
            before = kind
            scripts = {}
            while left and left[0] in ("_", "^"):
                mark = left.pop(0)
                scripts[mark] = group(left)
            if not scripts:
                continue
            small, ends = SMALLER[size], [x]
            low = 0.247 if len(scripts) == 2 else 0.15
            for mark, inner in scripts.items():
                wide = self.width(list(inner), small)
                if large:
                    shift = 1.24 if mark == "^" else -1.3
                    self.math((start + x - wide) / 2, y + shift * size, inner, small)
                else:
                    shift = 0.363 if mark == "^" else -low
                    ends.append(self.math(x, y + shift * size, inner, small))
            x = max(ends) + 0.05 * size
        return x

    def fraction(self, x, y, over, under, size, display):
        inner, up, down = (size, 0.677, 0.686) if display else (SMALLER[size], 0.394, 0.345)
        wides = [self.width(list(part), inner) for part in (over, under)]
        x += 0.12 * size
        for part, wide, shift in zip((over, under), wides, (up, -down)):
            self.math(x + (max(wides) - wide) / 2, y + shift * size, part, inner)
        self.rule(x, x + max(wides), y + 0.23 * size)
        return x + max(wides) + 0.12 * size


def group(left):
    """The next sign, or those between the next braces."""
    token = left.pop(0)
    if token != "{":
        return [token]
    inner, depth = [], 1
    while True:
        token = left.pop(0)
        depth += (token == "{") - (token == "}")
        if not depth:
            return inner
        inner.append(token)


def pdf(path, *sheets, first=20):
    """A file with a page for each of these."""
    objects, resources = fonts(first)
    objects = {1: b"<</Type/Catalog/Pages 2 0 R>>", **objects}
    pages = []
    for at, sheet in enumerate(sheets):
        page = first + 20 + 2 * at
        pages.append(b"%d 0 R" % page)
        content = sheet.ops if isinstance(sheet, Sheet) else [sheet]
        objects[page] = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources %s>>" % (
            page + 1,
            resources,
        )
        objects[page + 1] = stream(b"\n".join(content))
    objects[2] = b"<</Type/Pages/Kids[%s]/Count %d>>" % (b" ".join(pages), len(pages))
    return str(write(path, objects))
