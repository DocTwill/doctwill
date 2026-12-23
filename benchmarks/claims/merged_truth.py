"""The merged cells that a file itself declares, and the pairs that rule 15 of CONDITIONS-032.md counts.

    python -I benchmarks/claims/merged_truth.py FILE [FORMAT]      # what the program sees in one file

`tables()` reads the tables of a DOCX, PPTX, XLSX or XLSM file from its own XML, and those of SciTSR from its labels, with
no part of any reader that is compared: a table is a list of cells with their place, their spans and their text. Hidden
sheets, slides, rows and columns are not there. `pairs()` picks what is counted: for a merged cell T, the values that
belong to it, and the nearest values outside.

Texts are compared by `key()`: letters and digits only, in compatibility form and lower case. A number of a worksheet has
the stored form and the form of its number format (`Cell.keys`). A cell that is there but cannot be compared (a date, a
picture, a hidden word, ...) keeps its place and is not used.
"""

from __future__ import annotations

import html
import json
import re
import sys
import unicodedata
from bisect import bisect_left, bisect_right
from collections import Counter, defaultdict
from decimal import Context, Decimal
from itertools import accumulate
from pathlib import Path
from posixpath import join, normpath
from zipfile import ZipFile

from lxml import etree

LONG = 200  # characters: longer texts are no headings, and readers cut and wrap them in their own ways
REACH = 100  # rows (columns) that the search for a value goes down (to the right)
NEAR = 10  # rows (columns) around a merged cell whose texts can be a part of a joined name
TALL = 5000  # rows (columns) of a merged cell that are looked at

# ---------------------------------------------------------------------------------------------------- texts and numbers

TOKENS = re.compile(r"[0-9]+|[^\W\d_]+", re.UNICODE)
GROUPED = re.compile(r"(?<=\d)[,'\u2019\u00a0\u202f ](?=\d{3}(?!\d))")
ESCAPED = re.compile(r"_x[0-9a-f]{4}_")  # how Excel stores a character such as a line break in a string
NUMBER = re.compile(r"\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|\.\d+")


def key(text):
    """Letters and digits alone. Two numbers side by side keep a gap, so that 1.23 and 12.3 differ."""
    text = re.sub(r"(?<=\d),(?=\d{3}(?!\d))", "", unicodedata.normalize("NFKC", text).casefold())
    if "_x" in text:
        text = ESCAPED.sub(" ", text)
    out = []
    for token in TOKENS.findall(text):
        if out and token[0].isdigit() and out[-1][-1].isdigit():
            out.append(" ")
        out.append(token)
    return "".join(out)


def canon(value):
    """A number without sign, trailing zeros and exponent, as a text."""
    text = format(abs(value).normalize(), "f")
    return text.rstrip("0").rstrip(".") if "." in text else text


LONG_NUMBERS = Context(prec=500)


def number(text):
    """(canonical number, letters beside it) of a text that holds one number, else None."""
    text = text.strip()
    if not any(c.isdigit() for c in text) or len(text) > 60:
        return None
    text = GROUPED.sub("", unicodedata.normalize("NFKC", text))
    found = NUMBER.findall(text)
    if len(found) != 1:
        return None
    rest = text.replace(found[0], " ", 1)
    if any(c.isdigit() for c in rest):
        return None
    try:
        value = Decimal(found[0])
        if not -60 < value.adjusted() < 60:
            return None
        if "%" in rest:
            value = value.scaleb(-2)
        return canon(value), "".join(c for c in rest.casefold() if c.isalpha())
    except ArithmeticError:  # a code such as 12E4567890
        return None


def forms(text):
    """The keys under which a text that a reader wrote can be found."""
    out = {"t:" + key(text)}
    if out == {"t:"}:
        return set()
    if (n := number(text)) is not None:
        out.add(f"n:{n[1]}:{n[0]}")
    return out


DATE = re.compile(r"[ymdhs]", re.IGNORECASE)
CONDITION = re.compile(r"(<=|>=|<>|<|>|=)\s*(-?\d+(?:\.\d+)?)")
HOLDS = {
    "<=": Decimal.__le__,
    ">=": Decimal.__ge__,
    "<>": Decimal.__ne__,
    "<": Decimal.__lt__,
    ">": Decimal.__gt__,
    "=": Decimal.__eq__,
}


def number_format(code):
    """What each section of a number format shows: ("plain", decimals or None, percent, letters, its parts) or (why it is
    not used,); and the condition of each section, or None."""
    sections, conditions, i = [[]], [None], 0
    text = code or "General"
    while i < len(text):
        c = text[i]
        if c == '"':
            j = text.find('"', i + 1)
            j = len(text) if j < 0 else j
            sections[-1].append(("literal", text[i + 1 : j]))
            i = j + 1
        elif c == "\\":
            sections[-1].append(("literal", text[i + 1 : i + 2]))
            i += 2
        elif c in "_*":
            i += 2
        elif c == "[":
            j = text.find("]", i)
            j = len(text) if j < 0 else j
            inside = text[i + 1 : j]
            if inside.startswith("$"):
                sections[-1].append(("literal", inside[1:].split("-")[0]))
            elif re.fullmatch(r"h+|m+|s+", inside, re.IGNORECASE):
                sections[-1].append(("code", inside))
            elif test := CONDITION.fullmatch(inside.strip()):
                conditions[-1] = (HOLDS[test[1]], Decimal(test[2]))
            i = j + 1
        elif c == ";":
            sections.append([])
            conditions.append(None)
            i += 1
        else:
            sections[-1].append(("code", c))
            i += 1
    out = []
    for section in sections:
        body = "".join(v for kind, v in section if kind == "code")
        letters = "".join(c for kind, v in section if kind == "literal" for c in v.casefold() if c.isalpha())
        plain = re.sub("general", "", body, flags=re.IGNORECASE)
        if plain != body or "@" in body:
            out.append(("plain", None, False, letters, section))
        elif DATE.search(plain):
            out.append(("date",))
        elif "/" in plain or "E" in plain or "e" in plain:
            out.append(("other",))
        elif not re.search(r"[0#?]", plain):
            out.append(("hidden",))
        elif re.search(r"[0#?],+(?:[^0#?,]*)$", plain):
            out.append(("scaled",))
        else:
            _, dot, after = plain.partition(".")
            places = len(re.findall(r"[0#?]", after)) if dot else 0
            out.append(("plain", places, "%" in plain, letters, section))
    if len(out) > 1 and any(kind == "code" and v == "@" for kind, v in sections[-1]):
        del out[-1], conditions[-1]  # the section for texts
    return out[:3], conditions[:3]


def section_of(value, code):
    """The section of a number format that shows a value, as spreadsheet programs choose it."""
    sections, conditions = number_format(code)
    if len(sections) == 1:
        return sections[0]
    first, second = conditions[:2]
    if not (first or second):
        return sections[1 if value < 0 else 0]
    if first and first[0](value, first[1]):
        return sections[0]
    if second and second[0](value, second[1]):
        return sections[1]
    return sections[(2 if len(sections) > 2 else 0) if first and second else 1]


def written(digits, after, parts):
    """The digits of a number before and after the point in the places of its format, with the signs that stand between
    them: 8809 under 00"-"00 is 88-09. Digits without a place of their own stand at the first one."""
    body = "".join(v if kind == "code" else "\0" * len(v) for kind, v in parts)
    start = re.search("general", body, re.IGNORECASE)
    if start or "@" in body:
        at = start.start() if start else body.index("@")
        whole = "".join(v for _, v in parts)
        return whole[:at] + digits + ("." + after if after else "") + whole[at + (7 if start else 1) :]
    point = next((i for i, part in enumerate(parts) if part == ("code", ".")), len(parts))
    places = [i for i in range(point) if parts[i][0] == "code" and parts[i][1] in "0#?"]
    grouped = any(parts[i] == ("code", ",") for i in range(places[0], places[-1])) if places else False
    out, left = [], digits.lstrip("0")
    count = 0
    for i in reversed(range(point)):
        kind, v = parts[i]
        if i not in places:
            out.append("" if kind == "code" and v == "," else v[::-1])
            continue
        taken = left[-1:] if i != places[0] else left
        left = left[: len(left) - len(taken)]
        for digit in reversed(taken or {"0": "0", "?": " "}.get(v, "")):
            if grouped and count and count % 3 == 0 and digit.isdigit():
                out.append(",")
            out.append(digit)
            count += 1
    text, rest = "".join(out)[::-1], after
    if point < len(parts):
        tail = []
        for kind, v in parts[point + 1 :]:
            if kind == "code" and v in "0#?":
                digit, rest = rest[:1], rest[1:]
                tail.append("" if v == "#" and not (digit + rest).strip("0") else digit)
            else:
                tail.append("" if kind == "code" and v == "," else v)
        text += "." + "".join(tail)
    return text


BUILTIN = {
    0: "General",
    1: "0",
    2: "0.00",
    3: "#,##0",
    4: "#,##0.00",
    5: "0",
    6: "0",
    7: "0.00",
    8: "0.00",
    9: "0%",
}
BUILTIN |= {10: "0.00%", 11: "0E+0", 12: "?/?", 13: "??/??", 37: "#,##0", 38: "#,##0", 39: "0.00", 40: "0.00"}
BUILTIN |= {41: "#,##0", 42: "#,##0", 43: "0.00", 44: "0.00", 48: "0E+0", 49: "@"}
BUILTIN |= dict.fromkeys([*range(14, 23), *range(27, 37), *range(45, 48), *range(50, 59)], "yyyy")


def number_keys(raw, code):
    """The keys of a stored number under a number format and the form that this shows; or why it is not used."""
    try:
        value = Decimal(raw)
    except ArithmeticError:
        return None, "", "no number"
    if not value.is_finite() or not -60 < value.adjusted() < 60:
        return None, "", "no number"
    if value == 0:
        return None, "0", "zero"
    section = section_of(value, code)
    if section[0] != "plain":
        return None, raw, section[0]
    _, decimals, percent, letters, parts = section
    # As stored, as Python prints it, and as programs round long numbers: to 6 decimals or to so many digits.
    found = {canon(value), canon(Decimal(repr(float(value))))}
    found |= {canon(Decimal(f"{value:.{n - 1}e}")) for n in (7, *range(9, 18))}
    if Decimal("1e-4") < abs(value) < Decimal(10) ** 15:
        found.add(canon(value.quantize(Decimal("1e-6"))))
    shown = canon(+Decimal(f"{value:.9e}"))
    if decimals is not None:
        places = decimals + (2 if percent else 0)
        if abs(value) > Decimal(10) ** 25 or places > 25:
            return None, raw, "size"
        step = Decimal(1).scaleb(-places)
        # Excel rounds to 15 digits first, so 76.349999999999994 is shown as 76.4; other programs round the number itself.
        rounded = Decimal(f"{abs(value):.14e}").quantize(step, "ROUND_HALF_UP", LONG_NUMBERS)
        if rounded == 0:
            return None, raw, "zero"
        ways = {abs(value).quantize(step, way, LONG_NUMBERS) for way in ("ROUND_HALF_UP", "ROUND_HALF_EVEN")}
        found |= {canon(x) for x in ways | {rounded} if x}
        shown = f"{rounded.scaleb(2) if percent else rounded:,.{decimals}f}" + ("%" if percent else "")
    keys = {f"n::{n}" for n in found}
    if letters:
        keys |= {f"n:{letters}:{n}" for n in found}
    plain = shown.replace(",", "").removesuffix("%").partition(".")
    whole = written(plain[0], plain[2], parts).strip()
    if key(whole) and forms(whole).isdisjoint(
        keys
    ):  # signs or digits of the format stand between or beside the digits
        keys.add("t:" + key(whole))
        shown = whole
    return keys, shown, ""


class Cell:
    """A cell of the file: its place, its spans, the text as stored and as shown, the keys to find it by. `why` says why
    it cannot be compared (then it has no keys); `copied` says that every cell under it holds its text as well."""

    __slots__ = ("c", "copied", "h", "keys", "r", "shown", "text", "w", "why")

    def __init__(self, r, c, h, w, text, why="", keys=None, shown=None):
        self.r, self.c, self.h, self.w = r, c, h, w
        self.text, self.shown = text, text if shown is None else shown
        if keys is None and not why:
            k = key(text)
            if not k:
                why = "no letter or digit"
            elif len(text) > LONG:
                why = "long"
            else:
                keys = {"t:" + k}
        self.keys, self.why, self.copied = frozenset(keys or ()), why, False

    def __repr__(self):
        return f"R{self.r}C{self.c}+{self.h}x{self.w}={self.text[:40]!r}{' (' + self.why + ')' if self.why else ''}"


class Table:
    """The filled cells of one table; rows and cols are its size. `unseen` holds the texts that lie in the file but not
    in what it shows (hidden rows and columns, cells under a merged cell): a reader may write them all the same. Of a
    table that is not `counted` (a hidden sheet or slide, a text box) no pair is taken, but its texts are known."""

    def __init__(self, name, rows, cols, cells, unseen=(), counted=True):
        self.name, self.rows, self.cols, self.cells = name, rows, cols, cells
        self.unseen, self.counted = unseen, counted

    def turned(self):
        """Rows for columns: a label merged down rows is then a heading merged across columns."""
        cells = []
        for x in self.cells:
            y = Cell.__new__(Cell)
            y.r, y.c, y.h, y.w = x.c, x.r, x.w, x.h
            y.text, y.shown, y.keys, y.why, y.copied = x.text, x.shown, x.keys, x.why, x.copied
            cells.append(y)
        return Table(self.name, self.cols, self.rows, cells)


# ------------------------------------------------------------------------------------------------------------ the files


def parse(raw):
    return etree.fromstring(
        raw, etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True, recover=False)
    )


def local(node):
    tag = node.tag
    return tag.rsplit("}", 1)[-1] if isinstance(tag, str) else ""


def attribute(node, name, default=None):
    if node is None:
        return default
    for k, v in node.attrib.items():
        if k.rsplit("}", 1)[-1] == name:
            return v
    return default


def off(value):
    return value in ("0", "false", "off")


def relations(z, part):
    """rId -> part name, for the relations of a part."""
    folder, _, name = part.rpartition("/")
    try:
        root = parse(z.read(f"{folder}/_rels/{name}.rels" if folder else f"_rels/{name}.rels"))
    except KeyError:
        return {}
    out = {}
    for n in root:
        if local(n) == "Relationship" and n.get("TargetMode") != "External":
            target = n.get("Target", "")
            out[n.get("Id")] = (
                target.lstrip("/") if target.startswith("/") else normpath(join(folder, target)),
                n.get("Type", ""),
            )
    return out


def main_part(z, default):
    for target, kind in relations(z, "").values():
        if kind.endswith("/officeDocument"):
            return target
    return default


# Word ------------------------------------------------------------------------------------------------------------------

SEEN_THROUGH = {"sdt", "sdtContent", "customXml", "ins", "moveTo", "smartTag"}
PICTURES = {
    "drawing",
    "pict",
    "object",
    "oMath",
    "oMathPara",
    "footnoteReference",
    "endnoteReference",
    "sym",
    "ruby",
}
PICTURES |= {"AlternateContent", "altChunk"}


def through(node, name):
    """The children called `name`, also inside content controls and other wrappers."""
    for child in node:
        tag = local(child)
        if tag == name:
            yield child
        elif tag in SEEN_THROUGH:
            yield from through(child, name)


def child(node, name):
    return next((n for n in node if local(n) == name), None) if node is not None else None


def word_text(cell):
    """(text, why it is not used) of a table cell."""
    out, why = [], ""

    def walk(node):
        nonlocal why
        for n in node:
            tag = local(n)
            if tag in ("del", "moveFrom"):
                if any(local(x) in ("delText", "t") for x in n.iter()):
                    why = "deleted text"
            elif tag == "tbl":
                why = "table inside"
            elif tag in PICTURES:
                why = "picture, note or equation"
            elif tag == "r":
                properties = child(n, "rPr")
                vanish = child(properties, "vanish")
                if vanish is not None and not off(attribute(vanish, "val")):
                    if any(local(x) == "t" for x in n):
                        why = "hidden text"
                    continue
                walk(n)
            elif tag == "t":
                out.append(n.text or "")
            elif tag == "tab":
                out.append(" ")
            elif tag in ("br", "cr"):
                out.append("\n")
            elif tag == "noBreakHyphen":
                out.append("-")
            elif tag == "p":
                if out:
                    out.append("\n")
                walk(n)
            elif tag in ("rPr", "pPr", "tcPr", "instrText", "delText", "delInstrText", "sdtPr", "sdtEndPr"):
                continue
            else:
                walk(n)

    walk(cell)
    return "".join(out).strip(), why


def word(z):
    root = parse(z.read(main_part(z, "word/document.xml")))
    for number_, table in enumerate(n for n in root.iter() if local(n) == "tbl"):
        around = {local(a) for a in table.iterancestors()}
        if not around.isdisjoint(("del", "moveFrom", "Fallback")):
            continue
        cells, active, r, width = [], {}, 0, 0
        for row in through(table, "tr"):
            properties = child(row, "trPr")
            if child(properties, "del") is not None:
                continue
            hidden = child(properties, "hidden")
            if hidden is not None and not off(attribute(hidden, "val")):
                continue
            c, fresh = int(attribute(child(properties, "gridBefore"), "val", 0)), {}
            for cell in through(row, "tc"):
                p = child(cell, "tcPr")
                w = max(1, int(attribute(child(p, "gridSpan"), "val", 1)))
                legacy, merge = child(p, "hMerge"), child(p, "vMerge")
                if (
                    legacy is not None
                    and attribute(legacy, "val", "continue") != "restart"
                    and cells
                    and cells[-1].r == r
                ):
                    cells[-1].w += w
                    c += w
                    continue
                state = None if merge is None else attribute(merge, "val", "continue")
                above = active.get(c)
                if state == "continue" and above is not None and above.w == w:
                    above.h += 1
                    fresh[c] = above
                else:
                    text, why = word_text(cell)
                    made = Cell(
                        r, c, 1, w, text, why or ("merge without a start" if state == "continue" else "")
                    )
                    cells.append(made)
                    if state == "restart":
                        fresh[c] = made
                c += w
            width, active = max(width, c), fresh
            r += 1
        filled = [x for x in cells if x.text or x.why not in ("", "no letter or digit")]
        yield Table(f"table {number_ + 1}", r, width, filled, counted="txbxContent" not in around)


# PowerPoint -----------------------------------------------------------------------------------------------------------


def slide_text(cell):
    body, out, why = child(cell, "txBody"), [], ""
    if body is None:
        return "", ""
    for i, p in enumerate(n for n in body if local(n) == "p"):
        if i:
            out.append("\n")
        for n in p:
            tag = local(n)
            if tag in ("r", "fld"):
                out.append("".join(t.text or "" for t in n if local(t) == "t"))
            elif tag == "br":
                out.append("\n")
            elif tag in ("m", "AlternateContent"):
                why = "picture, note or equation"
    return "".join(out).strip(), why


def length(node, name):
    """A length of the file in its own unit, or None. The strict form of the format also allows `2cm`: that is None."""
    value = node.get(name, "") if node is not None else ""
    return int(value) if re.fullmatch(r"-?\d+", value) else None


def rectangle(node, place="off", size="ext"):
    """(x, y, width, height), or None where the file does not say it."""
    at, big = child(node, place), child(node, size)
    out = length(at, "x"), length(at, "y"), length(big, "cx"), length(big, "cy")
    return None if None in out else out


def outside(table, frame, slide):
    """Whether a table lies wholly outside its slide, where nobody sees it, by the places and sizes in the file. Rows and
    columns are drawn as large as they say, also where the frame is smaller. A table without a place of its own, or in a
    group that is turned, counts as seen."""
    own = rectangle(child(frame, "xfrm"))
    if own is None or None in slide:
        return False
    x, y, w, h = own
    w = max(w, sum(length(n, "w") or 0 for n in table.iter() if local(n) == "gridCol"))
    h = max(h, sum(length(n, "h") or 0 for n in table if local(n) == "tr"))
    for group in (a for a in frame.iterancestors() if local(a) == "grpSp"):
        change = child(child(group, "grpSpPr"), "xfrm")
        if change is None:
            continue
        outer, inner = rectangle(change), rectangle(change, "chOff", "chExt")
        turned = any(not off(change.get(name, "0")) for name in ("rot", "flipH", "flipV"))
        if turned or outer is None or inner is None or not inner[2] or not inner[3]:
            return False
        wide, high = outer[2] / inner[2], outer[3] / inner[3]
        x, y = outer[0] + (x - inner[0]) * wide, outer[1] + (y - inner[1]) * high
        w, h = w * wide, h * high
    return x + w <= 0 or y + h <= 0 or x >= slide[0] or y >= slide[1]


def slides(z):
    main = main_part(z, "ppt/presentation.xml")
    targets, whole = relations(z, main), parse(z.read(main))
    size = child(whole, "sldSz")
    size = length(size, "cx"), length(size, "cy")
    for i, entry in enumerate(n for n in whole.iter() if local(n) == "sldId"):
        part = next(
            (targets[v][0] for k, v in entry.attrib.items() if k.endswith("}id") and v in targets), None
        )
        if part is None:
            continue
        root = parse(z.read(part))
        shown = not off(root.get("show"))
        for j, table in enumerate(n for n in root.iter() if local(n) == "tbl"):
            frame = next((a for a in table.iterancestors() if local(a) == "graphicFrame"), None)
            named = (
                next((n for n in frame.iter() if local(n) == "cNvPr"), None) if frame is not None else None
            )
            if any(local(a) == "Fallback" for a in table.iterancestors()):
                continue
            seen = shown and not (named is not None and named.get("hidden") in ("1", "true"))
            seen = seen and not outside(table, frame, size)
            cells, rows, width = [], 0, 0
            for r, row in enumerate(n for n in table if local(n) == "tr"):
                rows = r + 1
                for c, cell in enumerate(n for n in row if local(n) == "tc"):
                    width = max(width, c + 1)
                    if cell.get("hMerge") in ("1", "true") or cell.get("vMerge") in ("1", "true"):
                        continue
                    text, why = slide_text(cell)
                    if text or why:
                        h, w = int(cell.get("rowSpan", 1)), int(cell.get("gridSpan", 1))
                        cells.append(Cell(r, c, max(1, h), max(1, w), text, why))
            yield Table(f"slide {i + 1} table {j + 1}", rows, width, cells, counted=seen)


# Excel ----------------------------------------------------------------------------------------------------------------

ADDRESS = re.compile(r"\$?([A-Z]{1,3})\$?([0-9]+)")


def place(ref):
    m = ADDRESS.fullmatch(ref)
    c = 0
    for x in m.group(1):
        c = c * 26 + ord(x) - 64
    return int(m.group(2)), c


def shared_strings(z, part):
    out = []
    if part is None or part not in z.namelist():
        return out
    for si in parse(z.read(part)):
        if local(si) != "si":
            continue
        out.append(
            "".join(t.text or "" for t in si.iter() if local(t) == "t" and local(t.getparent()) != "rPh")
        )
    return out


def cell_formats(z, part):
    """The number format of each cell style."""
    if part is None or part not in z.namelist():
        return []
    root, codes = parse(z.read(part)), dict(BUILTIN)
    for n in root.iter():
        if local(n) == "numFmt" and n.get("numFmtId") and local(n.getparent()) == "numFmts":
            codes[int(n.get("numFmtId"))] = n.get("formatCode") or "General"
    styles = next((n for n in root if local(n) == "cellXfs"), ())
    return [codes.get(int(x.get("numFmtId") or 0), "yyyy") for x in styles if local(x) == "xf"]


def shown_places(hidden, used):
    """place -> its number among the places shown."""
    hidden = sorted(hidden)
    return {p: p - bisect_left(hidden, p) for p in used}, hidden


def worksheet(name, raw, strings, formats):
    root = parse(raw)
    rows_hidden, cols_hidden, values, merges = set(), [], {}, []
    default_hidden, listed, c_tag = False, set(), None
    last_row = 0
    for part in root:
        tag = local(part)
        if tag == "sheetFormatPr":
            default_hidden = part.get("zeroHeight") in ("1", "true")
        elif tag == "cols":
            for col in part:
                if col.get("hidden") in ("1", "true") or (col.get("width") and float(col.get("width")) == 0):
                    cols_hidden.append((int(col.get("min")), min(16384, int(col.get("max")))))
        elif tag == "sheetData":
            for row in part:
                if local(row) != "row":
                    continue
                r = int(row.get("r") or last_row + 1)
                last_row = r
                listed.add(r)
                if row.get("hidden") in ("1", "true") or (row.get("ht") and float(row.get("ht")) == 0):
                    rows_hidden.add(r)
                last, before = 0, None  # the column of the cell before, or its address
                for cell in row:
                    if cell.tag != c_tag:
                        if local(cell) != "c":
                            continue
                        c_tag = cell.tag
                    ref = cell.get("r")
                    if not ref:
                        last, before = (place(before)[1] if before else last) + 1, None
                    if not len(cell):  # formatted, but empty
                        before = ref
                        continue
                    c = place(ref)[1] if ref else last
                    last, before = c, None
                    v, kind = child(cell, "v"), cell.get("t", "n")
                    if kind == "inlineStr":
                        inline = child(cell, "is")
                        text = (
                            ""
                            if inline is None
                            else "".join(
                                t.text or ""
                                for t in inline.iter()
                                if local(t) == "t" and local(t.getparent()) != "rPh"
                            )
                        )
                    elif v is None or v.text is None:
                        if child(cell, "f") is not None:
                            values[r, c] = ("", "formula without a result", None, "")
                        continue
                    else:
                        text = v.text
                    if kind == "s":
                        text = strings[int(text)] if int(text) < len(strings) else ""
                    if kind in ("s", "str", "inlineStr"):
                        if text.strip():
                            values[r, c] = (text.strip(), "", None, None)
                        continue
                    if kind in ("b", "e", "d"):
                        values[r, c] = (
                            text,
                            {"b": "truth value", "e": "error", "d": "date"}[kind],
                            None,
                            None,
                        )
                        continue
                    style = int(cell.get("s") or 0)
                    code = formats[style] if style < len(formats) else "General"
                    keys, shown, why = number_keys(text, code)
                    values[r, c] = (text, why, keys, shown)
        elif tag == "mergeCells":
            for m in part:
                ends = (m.get("ref") or "").split(":")
                if len(ends) == 2 and all(ADDRESS.fullmatch(e) for e in ends):
                    (r0, c0), (r1, c1) = place(ends[0]), place(ends[1])
                    if (r0, c0) != (r1, c1):
                        merges.append((min(r0, r1), min(c0, c1), max(r0, r1), max(c0, c1)))
    last_row = max([last_row, *(m[2] for m in merges)])
    if default_hidden:
        rows_hidden |= {r for r in range(1, last_row + 1) if r not in listed}
    hidden_rows = sorted(rows_hidden)
    hidden_cols = sorted({c for a, b in cols_hidden for c in range(a, b + 1)})

    def seen(first, last, hidden):
        """(first place shown, how many are shown) of a range."""
        before = bisect_left(hidden, first)
        return first - 1 - before, last - first + 1 - (bisect_right(hidden, last) - before)

    by_row = defaultdict(
        list
    )  # the filled places, to find those below a merged cell without going through its range
    for r, c in sorted(values):
        by_row[r].append(c)
    filled = sorted(by_row)

    cells, covered, unseen = [], set(), []
    for r0, c0, r1, c1 in merges:
        (r, h), (c, w) = seen(r0, r1, hidden_rows), seen(c0, c1, hidden_cols)
        anchor = values.get((r0, c0))
        inside = [
            (i, j)
            for i in filled[bisect_left(filled, r0) : bisect_right(filled, r1)]
            for j in by_row[i][bisect_left(by_row[i], c0) : bisect_right(by_row[i], c1)]
            if (i, j) != (r0, c0)
        ]
        covered.update(inside)
        covered.add((r0, c0))
        same = [values[p][0] for p in inside if anchor is not None and values[p][0] == anchor[0]]
        unseen += [values[p][0] for p in inside if anchor is None or values[p][0] != anchor[0]]
        if anchor is None or not h or not w:
            continue
        cell = Cell(r, c, h, w, anchor[0], anchor[1], anchor[2], anchor[3])
        cell.copied = len(same) == (r1 - r0 + 1) * (c1 - c0 + 1) - 1
        cells.append(cell)
    for (r0, c0), (text, why, keys, shown) in values.items():
        if (r0, c0) in covered:
            continue
        (r, h), (c, w) = seen(r0, r0, hidden_rows), seen(c0, c0, hidden_cols)
        if h and w:
            cells.append(Cell(r, c, 1, 1, text, why, keys, shown))
        else:
            unseen.append(shown or text)
    rows = max((x.r + x.h for x in cells), default=0)
    cols = max((x.c + x.w for x in cells), default=0)
    return Table(name, rows, cols, cells, unseen)


def workbook(z):
    """The sheets of a workbook in which a cell is merged; of any other workbook, none."""
    main = main_part(z, "xl/workbook.xml")
    targets, sheets = relations(z, main), []
    for sheet in (n for n in parse(z.read(main)).iter() if local(n) == "sheet"):
        rid = next((v for k, v in sheet.attrib.items() if k.endswith("}id")), None)
        target, kind = targets.get(rid, ("", ""))
        if kind.endswith("/worksheet") and target in z.namelist():
            sheets.append((sheet.get("name"), target, sheet.get("state", "visible") == "visible"))
    if not any(shown and b"mergeCell" in z.read(target) for _, target, shown in sheets):
        return
    by_kind = {k.rsplit("/", 1)[-1]: t for t, k in targets.values()}
    strings, formats = shared_strings(z, by_kind.get("sharedStrings")), cell_formats(z, by_kind.get("styles"))
    for name, target, shown in sheets:
        table = worksheet(name, z.read(target), strings, formats)
        table.counted = shown
        yield table


# SciTSR ---------------------------------------------------------------------------------------------------------------


def scitsr(path):
    """The one table of a SciTSR label file: cells with first and last row and column, texts from the LaTeX source."""
    cells = []
    for x in json.loads(Path(path).read_text(encoding="utf-8"))["cells"]:
        text = " ".join(x["content"]).strip()
        if text:
            why = "LaTeX left in the label" if "\\" in text or "$" in text else ""
            r, c = x["start_row"], x["start_col"]
            cells.append(Cell(r, c, x["end_row"] - r + 1, x["end_col"] - c + 1, text, why))
    yield Table(
        "table", max((x.r + x.h for x in cells), default=0), max((x.c + x.w for x in cells), default=0), cells
    )


def package(path):
    """The ZIP file. Some programs write the names in it with backslashes."""
    z = ZipFile(path)
    for info in z.filelist:
        if "\\" in info.filename:
            info.filename = info.filename.replace("\\", "/")
            z.NameToInfo.setdefault(info.filename, info)
    return z


def tables(path, fmt):
    if fmt == "scitsr":
        return list(scitsr(path))
    with package(path) as z:
        return list({"docx": word, "pptx": slides, "xlsx": workbook, "xlsm": workbook}[fmt](z))


# ------------------------------------------------------------------------------------------------------------ the pairs


class Pair:
    """T and V, with W, the value of the first column (row), or None; for a false pair V is the value outside. Each is the
    set of its keys; `texts` shows them. way: "across" (V below T) or "down" (V beside T); shape: across, down or block, the
    merged cell's own; merge: its number in the file; copied: the cells under it hold its text as well; heads: the keys of
    the cells above V (beside it), which a reader can join to one name."""

    __slots__ = ("copied", "heads", "merge", "shape", "t", "texts", "v", "w", "way")

    def __init__(self, way, shape, t, v, w, merge, copied, texts, heads=()):
        self.way, self.shape, self.t, self.v, self.w = way, shape, t, v, w
        self.merge, self.copied, self.texts, self.heads = merge, copied, texts, frozenset(heads)

    @property
    def sign(self):
        return self.way, self.t, self.v, self.w

    def row(self):
        keys = [sorted(self.t), sorted(self.v), self.w and sorted(self.w)]
        return [self.way, self.shape, *keys, self.merge, self.copied, self.texts, sorted(self.heads)]

    @classmethod
    def of(cls, row):
        way, shape, t, v, w, merge, copied, texts, heads = row
        w = frozenset(w) if w else None
        return cls(way, shape, frozenset(t), frozenset(v), w, merge, copied, texts, heads)

    def __str__(self):
        t, v, w = (x if x is None else x[:60] for x in self.texts)
        return f"{self.way} {self.shape} {t!r} -> {v!r}" + (f" (first: {w!r})" if w is not None else "")


def below(table, way, single, tally):
    """The pairs and the false pairs of the cells of a table that are merged across columns: (is it a pair, T, V, W,
    keys of the cells above V)."""
    rows = defaultdict(list)
    for x in table.cells:
        for r in range(x.r, x.r + min(x.h, TALL)):
            rows[r].append(x)
    index = {}  # row -> where its cells start, and how far the cells up to each one reach
    for r, row in rows.items():
        row.sort(key=lambda x: x.c)
        index[r] = [x.c for x in row], list(accumulate((x.c + x.w for x in row), max))

    def touching(r, a, b):
        """The cells of row r that touch the columns a to b."""
        if r not in index:
            return []
        starts, ends = index[r]
        return [x for x in rows[r][bisect_right(ends, a) : bisect_right(starts, b)] if x.c + x.w > a]

    def heads(t, v):
        """The cells in the columns of T and V, from some rows above T to some rows below it: a header of three rows is
        joined to names in which something stands before T and after V."""
        out = set()
        for r in range(max(0, t.r - NEAR), t.r + t.h + NEAR):
            for x in touching(r, min(v.c, t.c), max(v.c + v.w, t.c + t.w) - 1):
                out |= x.keys
        return out

    for t in table.cells:
        if t.w < 2 or t.w > TALL:
            continue
        if not t.keys:
            tally["merge without a usable text"] += 1
            continue
        first, last = t.c, t.c + t.w - 1
        found, start, before, after = {}, [], None, None
        later = {}  # value -> the row of the last cell above it that is merged over all these columns, or more
        over = -1
        for r in range(t.r + t.h, min(t.r + t.h + REACH, table.rows)):
            row = touching(r, first - 1, last + 1)
            if not any(x.c <= last and x.c + x.w > first for x in row):
                break
            for x in row:
                if x.r != r or not x.keys or not single(x):
                    continue
                if first <= x.c and x.c + x.w - 1 <= last:
                    if x.c == first:
                        start.append(x)
                    else:
                        later[id(x)] = over
                        for c in range(x.c, x.c + x.w):
                            found.setdefault(c, x)
                elif x.c + x.w - 1 == first - 1:
                    before = before or x
                elif x.c == last + 1:
                    after = after or x
            if any(x.r == r and x.c <= first and x.c + x.w > last for x in row):
                over = r
            if len(found) == t.w - 1 and start and before and after:
                break
        outside = [x for x in (before, after) if x is not None]
        # A value that spans several of the covered columns counts once.
        inside = list({id(found[c]): found[c] for c in sorted(found)}.values())
        if not outside:
            tally["merge with nothing beside it"] += bool(inside)
            continue
        if not inside:
            tally["merge without a value"] += 1
        for v in inside:
            w = max((x for x in start if x.r <= v.r), key=lambda x: x.r, default=None)
            # Below a later heading a value belongs to that one, unless the value of the first column stands there too: then
            # it is the title of a part of the table.
            if later[id(v)] >= (w.r if w is not None else 0) and later[id(v)] >= 0:
                tally["value below a later heading"] += 1
            else:
                yield True, t, v, w, heads(t, v)
        for v in outside:
            yield False, t, v, None, heads(t, v)


def numbered(found):
    """(table, number of its first cell) for the tables that can have pairs: Pair.merge counts the cells of these."""
    start = 0
    for table in found:
        if table.counted and any(x.h * x.w > 1 for x in table.cells):
            yield table, start
            start += len(table.cells)


def holding(found, merges):
    """How many tables hold these merged cells (Pair.merge)."""
    return sum(any(start <= m < start + len(table.cells) for m in merges) for table, start in numbered(found))


def pairs(found, tally=None):
    """(pairs, false pairs) of the tables of a file, before the check against the wrong copies (merged_cells.py)."""
    tally = Counter() if tally is None else tally
    good, bad = [], []
    for table, merges in numbered(found):
        count = Counter()
        for x in table.cells:
            count.update(x.keys | (forms(x.shown) if not x.text.isalpha() or not x.keys else x.keys))
        for text in table.unseen:
            count.update(forms(text))

        def single(x, count=count):
            return all(count[k] == 1 for k in x.keys)

        turned = table.turned()
        # The turned copies stand for the same merged cells: they share one number.
        numbers = {id(x): merges + i for i, x in enumerate(table.cells)}
        numbers |= {id(x): merges + i for i, x in enumerate(turned.cells)}
        for way, view in (("across", table), ("down", turned)):
            # A heading that stands several times above the same value makes one pair, with the nearest one.
            rows, nearest = list(below(view, way, single, tally)), {}
            for i, (right, t, v, *_) in enumerate(rows):
                k = right, t.keys, v.keys
                if k not in nearest or rows[nearest[k]][1].r < t.r:
                    nearest[k] = i
            for right, t, v, w, heads in (rows[i] for i in sorted(nearest.values())):
                shape = "block" if t.h > 1 and t.w > 1 else way
                texts = [t.shown, v.shown, w and w.shown]
                pair = Pair(way, shape, t.keys, v.keys, w and w.keys, numbers[id(t)], t.copied, texts, heads)
                (good if right else bad).append(pair)
    return good, bad


def main():
    path = Path(sys.argv[1])
    fmt = sys.argv[2] if len(sys.argv) > 2 else path.suffix[1:].lower()
    tally = Counter()
    found = tables(path, fmt)
    good, bad = pairs(found, tally)
    for table in found:
        print(
            html.escape(table.name),
            table.rows,
            "x",
            table.cols,
            len(table.cells),
            "cells",
            sum(x.h * x.w > 1 for x in table.cells),
            "merged",
        )
    for name, rows in (("pair", good), ("false pair", bad)):
        for p in rows[:40]:
            print(name, p)
    print(len(good), "pairs,", len(bad), "false pairs", dict(tally))


if __name__ == "__main__":
    main()
