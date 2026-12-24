"""The text a person sees: the second reference of the text measures (CONDITIONS.md, 16 December 2026).

  python -I benchmarks/claims/seen.py refs OUT [--split dev|held|all] [--formats docx pptx ...] [--order WORD] [--jobs 4]
  python -I benchmarks/claims/seen.py add OUT --refs REFS [--jobs 4]
  python -I benchmarks/claims/seen.py score OUT --refs REFS [REFS ...] --doctwill RUN [--jobs 4] [--as-032]

One rule for every format: everything the program shows on the page, slide or sheet, once, as it shows it. The old
reference (comparison/references.py) stays as it is. Files are read as XML and never run; LibreOffice, which is not
under test, gives the shown values of the cells of a workbook, with macros, links and recalculation on loading off. It
runs in the locale en_US.UTF-8, and a run stops where that is not installed; a workbook with a visible sheet for which
LibreOffice wrote no file has no reference (the status MissingSheet).

A file's reference is a set of kinds. A main kind counts for every text measure. A kind of its own gets rows of its
own and is never charged. A neutral kind, text shown only on request or whose visibility the file does not settle, is
neither rewarded nor charged. An exempt kind names words of the main kinds that are neutral as well (rules 17 and 18 of
CONDITIONS-040.md), and a kind of halves the words of the main kinds that a reader may join (rule 19); `score --as-032`
counts without both, as 0.3.2 was counted. Text that nobody sees is in no kind, so a reader that writes it is charged.
In every format but HTML a neutral kind `inside` can hold what stands in the file but not on its pages: the words of
files inside it, names of pictures, addresses of links, bookmarks, labels (rule 24; words/aside.py adds the kind).

- DOCX: main `body` (the paragraphs without hidden text, without text moved away or deleted under tracked changes and
  without the legacy copy of a drawing; a line break or tab parts words, a non-breaking hyphen is a hyphen, white text
  takes its place on the line), `headers` (the headers and footers that the sections show: default ones, first-page
  ones where the section has a title page, even-page ones where the settings turn them on; the same text once),
  `notes` (the footnotes and endnotes that the body cites), `charts`, `smartart`; neutral `comments`, `white` (white
  text without shading of its own on a page without colour; a theme colour darkened by a shade is not white),
  `labels` (the numbers and letters of numbered lists and the page numbers of headers and footers, which the program
  makes on each page), `values` and `alt`.
- PPTX: main `slides` (the shapes of the slides shown, without hidden shapes, shapes outside the slide and the legacy
  copy of a shape; a line break parts words), `master` (the shapes that the layouts and masters of those slides show,
  not those wholly off the slide and not those that an opaque shape of every slide showing them covers: a rectangle
  with a solid fill without transparency or a JPEG picture; each layout and master once per deck), `charts`,
  `smartart`; neutral `notes`, `comments`, `labels` (the numbers of automatically numbered paragraphs and the slide
  numbers, which the program makes on each slide), `values`, `alt`; exempt `covered` (the words of `slides` and
  `charts` in shapes that lie wholly under a later shape of the slide, or in a group wholly off the slide). A text
  typed on several slides counts on each.
- XLSX, XLSM: main `cells` (every cell of the sheets, rows and columns shown, a merged range by its first cell, as
  LibreOffice shows it through the number format); of their own `shapes`, `charts` and `controls` (captions of form
  controls); neutral `comments`, `print` (headers and footers of the printed page), `white` (white text without a
  fill), `left`, `values` and `alt`. A cell that LibreOffice and Excel are known to show differently is left out and
  counted by reason (LEFT_OUT), among them a number under a conditional format that sets a number format, which
  LibreOffice's export does not apply; what LibreOffice shows of it, the value stored and, for a conditional format,
  the value through each format it may take form the neutral `left`.
- HTML: main `body` (without hidden elements; blocks and line breaks part words); neutral `title` (shown in the
  browser's tab, not on the page), `options` (entries of a list that show only when it is opened) and `alt` (alt text
  of images and the titles of elements, shown on request).
- Charts, in every format (DrawingML charts and the newer chartEx): titles (also those taken from a cell) and other
  rich text; the name of each series that the chart draws by name, in its legend, in data labels or as the title
  that the program writes for a chart of one series; each category once (every level of multi-level categories;
  dates through the axis' number format, each on a text axis and at each major unit on a date axis); and the values
  that the chart prints as data labels, through their number format. A pie draws its first series only, and the
  label of a point that a series does not have is drawn nowhere: neither counts. What a chart shows only when
  pointing at it forms the neutral `values`: the names it does not draw, its other numbers as a cell without a
  format shows them (to 15 digits) and its other dates as dates. So does the text that the program writes itself
  ("Chart Title" over several series, "Axis Title", the numbers 1, 2, ... of categories that series lack, the
  numbers at a scale whose minimum, maximum and unit the file fixes). Where the program chooses the scale, the file
  holds no such number. The labels of a chart have
  no reading order among themselves: its trigrams stay within each label (LINE_ORDER).
- `alt`: the titles and descriptions of pictures and shapes, shown only on request.
- PDF (the rule of a study of lost PDF text, seen_pdf.py): main `text`, the old reference as it stands (pdftotext -layout of
  the benchmark's refs), less `unseen`, the tokens of the words that nobody sees (clipped, invisible, transparent,
  covered, white, outside the crop box, with no glyph, or a second paint of a word over itself). Page numbers,
  running heads and watermarks are seen; exempt `copies`, the seen words of the later copies of running heads and feet
  (seen_pdf.later_copies()); halves `divided`, the words that the end of a line divides, two tokens each
  (seen_pdf.divided()). The tokens leave the reference as a multiset, so the seen words have no places and no
  reading order; a reader that prints words nobody sees is charged for them in words not invented.

`refs` writes OUT/refs/<file>.json.z ({"format", "kinds": {kind: text}, "left_out": {reason: count}}) and
OUT/references.csv (file, format, status, the words of each kind, and what was left out by reason; for PDF the
unseen tokens by reason). `add` takes a folder that `refs` wrote before rules 17 to 19 of CONDITIONS-040.md and writes it
again with their kinds for its PPTX and PDF files; every other kind and format stays as it is.

`score` measures the recorded output of every reader (benchmark output/) and DocTwill's text (RUN/text, from read.py)
against these references, every text tokenized by the rescored rule (`every`). Words kept, reading order (trigrams,
each kind on its own, each line on its own for the kinds in LINE_ORDER) and numbers kept count the main kinds. Words not invented counts a reader's words that match a
main kind or a kind of its own, over all its words less those that match only a neutral kind: a word written twice,
or one that nobody sees, is charged. A kind of its own gets its own words kept. A file whose reference failed counts
for no reader and is counted; a reader that failed on a file keeps it, with nothing kept. On PDF, `unseen_printed`
counts the words nobody sees that a reader prints: its words that the old reference matches and the seen one does not
(an upper bound, since a common word may also stand where it is seen). `score --first` scores PDF against the old
reference as it stands, the first version beside the seen one. Writes OUT/files.csv and OUT/formats.csv (per reader
and format: means over files, as the old block has them).
"""

from __future__ import annotations

import argparse
import calendar
import csv
import functools
import hashlib
import importlib.util
import io
import json
import locale
import math
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
import zlib
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from datetime import datetime, timedelta
from decimal import ROUND_HALF_UP, Decimal, InvalidOperation, localcontext
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
FORMATS = ("docx", "pptx", "xlsx", "xlsm", "html", "pdf")
DEV = frozenset("0123")
MAIN, OWN, NEUTRAL = "main", "own", "neutral"
UNSEEN = "unseen"  # tokens that leave the main kinds: a reader that prints them is charged
EXEMPT = "exempt"  # tokens of the main kinds that are neutral (rules 17 and 18 of CONDITIONS-040.md)
HALVES = "halves"  # tokens of the main kinds, two by two, that a reader may write as one word (rule 19)
INSIDE = "inside"  # the kind with the words of the files inside a document (rule 24, harvest/inside.py): neutral
_SHEET = {
    "cells": MAIN,
    "shapes": OWN,
    "charts": OWN,
    "controls": OWN,
    "comments": NEUTRAL,
    "print": NEUTRAL,
    "white": NEUTRAL,
    "left": NEUTRAL,  # the cells left out (LEFT_OUT): what LibreOffice shows and the value stored
    "values": NEUTRAL,
    "alt": NEUTRAL,
    INSIDE: NEUTRAL,
}
KINDS = {  # format -> kind -> its role
    "docx": {
        "body": MAIN,
        "headers": MAIN,
        "notes": MAIN,
        "charts": MAIN,
        "smartart": MAIN,
        "comments": NEUTRAL,
        "white": NEUTRAL,
        "labels": NEUTRAL,
        "values": NEUTRAL,
        "alt": NEUTRAL,
        INSIDE: NEUTRAL,
    },
    "pptx": {
        "slides": MAIN,
        "master": MAIN,
        "charts": MAIN,
        "smartart": MAIN,
        "notes": NEUTRAL,
        "comments": NEUTRAL,
        "labels": NEUTRAL,
        "values": NEUTRAL,
        "alt": NEUTRAL,
        "covered": EXEMPT,  # what the main kinds hold of shapes that lie wholly under a later one
        INSIDE: NEUTRAL,
    },
    "xlsx": _SHEET,
    "xlsm": _SHEET,
    "html": {"body": MAIN, "title": NEUTRAL, "options": NEUTRAL, "alt": NEUTRAL},
    "pdf": {
        "text": MAIN,
        "unseen": UNSEEN,
        "copies": EXEMPT,  # the later copies of running heads and feet
        "divided": HALVES,  # the words that the end of a line divides
        INSIDE: NEUTRAL,
    },
}
LINE_ORDER = frozenset(
    {"charts"}
)  # kinds whose lines are labels apart: reading order counts within each line
PAGE_FIELD = re.compile(r"\s*(?:PAGE|NUMPAGES|SECTIONPAGES)\b", re.IGNORECASE)
LEFT_OUT = {  # reason -> why a cell (or a control) is left out of a workbook's reference
    "general_long": "a number in the General format that LibreOffice writes with more than 11 characters: Excel's "
    "General shows at most 11",
    "volatile": "a formula with NOW, TODAY, RAND, RANDBETWEEN or RANDARRAY, which Excel calculates again on opening",
    "libreoffice_error": "an error that LibreOffice names by a code of its own (Err:...)",
    "newer_error": "an error value newer than the seven classic ones",
    "native_numerals": "a number format with native numerals ([DBNum...], [NatNum...])",
    "early_date": "a date before 1 March 1900, which Excel shows one day off (its leap day of 1900)",
    "macro_sheet": "a cell of an Excel 4 macro sheet or a dialog sheet, where Excel shows formulas",
    "activex": "an ActiveX control, whose caption is stored in binary form",
    "conditional_format": "a number under a conditional format that sets a number format of its own, which "
    "LibreOffice's export of shown values does not apply; its forms through those formats are neutral too",
}
CLASSIC_ERRORS = frozenset(("#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A"))
VOLATILE = re.compile(r"\b(?:NOW|TODAY|RAND|RANDBETWEEN|RANDARRAY)\s*\(", re.IGNORECASE)
OFF = ("0", "false", "off")
PIES = ("pieChart", "pie3DChart", "ofPieChart")  # a pie draws its first series only
MONTHS = tuple(calendar.month_name[1:])
DAYS = tuple(calendar.day_name)  # Monday first, as datetime.weekday counts
SOFFICE = os.environ.get("SOFFICE", "soffice")
LOCALE = "en_US.UTF-8"  # LibreOffice's: it decides which letters of a sheet's name can be written
TIMEOUT = 600
# LibreOffice's CSV export of every sheet (token 12: -1), in UTF-8, each cell as shown (token 9: true)
CSV_FILTER = "csv:Text - txt - csv (StarCalc):44,34,76,1,,1033,false,true,true,false,false,-1"
# A fresh profile that runs no macro, updates no link and recalculates nothing that the file has a result for
PROFILE = """<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema"
 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="DisableMacrosExecution"
 oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="MacroSecurityLevel"
 oor:op="fuse"><value>3</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="BlockUntrustedRefererLinks"
 oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Calc/Formula/Load"><prop oor:name="OOXMLRecalcMode"
 oor:op="fuse"><value>1</value></prop></item>
<item oor:path="/org.openoffice.Office.Calc/Content/Update"><prop oor:name="Link"
 oor:op="fuse"><value>LINK_NEVER</value></prop></item>
</oor:items>
"""
LINK_NEVER = (
    "1"  # Calc/Content/Update/Link: 0 always, 1 never, 2 on request (the default); OOXMLRecalcMode 1: never
)
BLOCKS = frozenset(  # elements that a browser shows as blocks or line breaks
    (
        "address",
        "article",
        "aside",
        "blockquote",
        "br",
        "dd",
        "details",
        "dialog",
        "div",
        "dl",
        "dt",
        "fieldset",
        "figcaption",
        "figure",
        "footer",
        "form",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hr",
        "li",
        "main",
        "nav",
        "ol",
        "p",
        "pre",
        "section",
        "summary",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "tr",
        "ul",
        "caption",
    )
)


def parse(data):
    from lxml import etree

    parser = etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True)
    return etree.fromstring(data, parser=parser)


def local(tag):
    return tag.rsplit("}", 1)[-1] if isinstance(tag, str) else ""


def attr(el, name):
    """An attribute by its local name, with or without a namespace."""
    if el is None:
        return None
    return next((v for k, v in el.attrib.items() if local(k) == name), None)


def rid(el):
    """The relationship id of an element (r:id), never its plain id."""
    return next((v for k, v in el.attrib.items() if k.endswith("}id")), None)


def rels(z, part):
    """{id: (type, target part)} of a part, internal targets only."""
    folder, name = posixpath.split(part)
    path = posixpath.join(folder, "_rels", name + ".rels")
    if path not in z.namelist():
        return {}
    out = {}
    for r in parse(z.read(path)):
        if not isinstance(r.tag, str) or r.get("TargetMode") == "External":
            continue
        target = r.get("Target", "")
        full = (
            target.lstrip("/")
            if target.startswith("/")
            else posixpath.normpath(posixpath.join(folder, target))
        )
        out[r.get("Id")] = (r.get("Type", "").rsplit("/", 1)[-1], full)
    return out


def drop_fallbacks(tree):
    """Remove the legacy copy of what a newer program shows (mc:Fallback beside an mc:Choice)."""
    for fallback in list(tree.iter("{*}Fallback")):
        parent = fallback.getparent()
        if parent is not None and parent.find("{*}Choice") is not None:
            parent.remove(fallback)


def drawing_lines(node):
    """The paragraphs of DrawingML text as shown: runs and fields joined, a line break parting words."""
    lines = []
    for p in node.iter("{*}p"):
        if local(p.tag) != "p":
            continue
        pieces = []
        for c in p:
            if local(c.tag) == "br":
                pieces.append("\n")
            elif local(c.tag) not in ("pPr", "endParaRPr"):
                pieces.append("".join(t.text or "" for t in c.iter("{*}t")))
        text = "".join(pieces)
        if text.strip():
            lines.append(text)
    return lines


def shown_number(text, code):
    """A number as a data label shows it through a number format: General, digits with fixed or optional decimals,
    thousands, percent, sections for negative numbers and zero, and literal text. A date, a fraction or an exponent
    gives None: the number stays neutral."""
    try:
        x = Decimal((text or "").strip())
    except InvalidOperation:
        return None
    if not x.is_finite():
        return None
    sections = (code or "General").split(";")
    sign = ""
    if x < 0 and len(sections) > 1:
        code, x = sections[1], -x
    elif x == 0 and len(sections) > 2:
        code = sections[2]
    else:
        code, sign, x = sections[0], "-" if x < 0 else "", abs(x)
    plain = re.sub(r'"[^"]*"|\\.', "", code)
    if is_date(code) or "/" in plain or re.search(r"[eE][+-]", plain):
        return None
    code = re.sub(r"\[[^\]]*\]", "", code)  # colours, conditions and locales
    pieces, i = [], 0
    while i < len(code):
        ch = code[i]
        if ch == '"':
            j = code.find('"', i + 1)
            j = len(code) if j < 0 else j
            pieces.append(("text", code[i + 1 : j]))
            i = j + 1
        elif ch in "\\_*" and i + 1 < len(code):
            pieces.append(("text", code[i + 1] if ch == "\\" else " " if ch == "_" else ""))
            i += 2
        elif code[i : i + 7].lower() == "general":
            pieces.append(("general", ""))
            i += 7
        elif ch in "0#?,.":
            pieces.append(("number", ch))
            i += 1
        else:
            pieces.append(("percent" if ch == "%" else "text", ch))
            i += 1
    pattern = "".join(t for k, t in pieces if k == "number")
    x *= Decimal(100) ** sum(1 for k, _ in pieces if k == "percent")
    if not re.search(r"[0#?]", pattern):
        general = str(int(x)) if x == x.to_integral_value() and x < Decimal(10) ** 11 else f"{float(x):.10g}"
        return sign + "".join(general if k == "general" else t for k, t in pieces if k != "number")
    integer, _, fraction = pattern.partition(".")
    x /= Decimal(1000) ** (len(integer) - len(integer.rstrip(",")))
    decimals = sum(1 for ch in fraction if ch in "0#?")
    q = x.quantize(Decimal(1).scaleb(-decimals), rounding=ROUND_HALF_UP)
    body = f"{q:,.{decimals}f}" if "," in integer.rstrip(",") else f"{q:.{decimals}f}"
    optional = len(fraction) - len(fraction.rstrip("#"))
    if optional and "." in body:
        head, tail = body.split(".")
        tail = tail[: decimals - optional] + tail[decimals - optional :].rstrip("0")
        body = head + ("." + tail if tail else "")
    out, placed = [], False
    for k, t in pieces:
        if k == "number":
            if not placed:
                out.append(body)
                placed = True
        elif k != "general":
            out.append(t)
    return sign + "".join(out)


def general(text):
    """A number as Excel shows it in a cell without a format: to 15 significant digits, so 4.4000000000000004 is
    4.4. Anything else as it is."""
    try:
        x = Decimal((text or "").strip())
    except InvalidOperation:
        return text
    if not x.is_finite():
        return text
    if x == 0:
        return "0"
    with localcontext() as context:
        context.prec, context.rounding = 15, ROUND_HALF_UP
        x = (+x).normalize()
    return f"{x:f}" if -10 < x.adjusted() < 15 else f"{x:E}"


def serial_date(serial, date1904=False):
    """The moment of a serial number of Excel's date systems, or None where there is none: before its first day,
    or 29 February 1900, which Excel counts and which never was."""
    if serial is None or serial < (0 if date1904 else 1):
        return None
    if date1904:
        base = datetime(1904, 1, 1)
    elif serial < 60:
        base = datetime(1899, 12, 31)
    elif serial < 61:
        return None
    else:
        base = datetime(1899, 12, 30)
    try:
        return base + timedelta(seconds=round(serial * 86400))
    except OverflowError:
        return None


def date_serial(moment, date1904=False):
    """The serial number of a moment in Excel's date systems."""
    days = (moment - (datetime(1904, 1, 1) if date1904 else datetime(1899, 12, 30))).total_seconds() / 86400
    return days - 1 if not date1904 and days < 61 else days  # before Excel's 29 February 1900


DATE_TOKEN = re.compile(
    r'"[^"]*"|\\.|_.|\*.|\[[^\]]*\]|am/pm|a/p|y+|m+|d+|h+|s+|[egb]+|0+|.', re.IGNORECASE | re.DOTALL
)


def shown_date(text, code, date1904=False):
    """A serial number as a date format code shows it, with the English names of months and days; None where the
    code asks for another language, elapsed time, an era or fractions of a second, or the number is no date."""
    moment = serial_date(size(text), date1904)
    if moment is None:
        return None
    parts = []
    for token in DATE_TOKEN.findall((code or "").split(";")[0]):
        first, lower = token[0], token.lower()
        if first == '"':
            parts.append(("text", token[1:-1]))
        elif first == "\\":
            parts.append(("text", token[1:]))
        elif first == "_":
            parts.append(("text", " "))
        elif first == "*":
            continue
        elif first == "[":
            inner = token[1:-1]
            if re.fullmatch(r"[hms]+", inner, re.IGNORECASE):
                return None  # elapsed time
            if inner.startswith("$"):
                symbol, _, language = inner[1:].partition("-")
                if language.lower() not in ("", "409", "0409", "en-us"):
                    return None  # the names of another language, or the system's own format
                if symbol:
                    parts.append(("text", symbol))
        elif lower in ("am/pm", "a/p"):
            parts.append(("half", token))
        elif lower[0] in "ymdhs":
            parts.append((lower[0], len(token)))
        elif lower[0] in "egb0":
            return None  # eras and fractions of a second
        else:
            parts.append(("text", token))
    kinds = [k for k, _ in parts]
    twelve = "half" in kinds
    out = []
    for i, (kind, value) in enumerate(parts):
        before = next((k for k in reversed(kinds[:i]) if k != "text"), None)
        after = next((k for k in kinds[i + 1 :] if k != "text"), None)
        if kind == "text":
            out.append(value)
        elif kind == "y":
            out.append(f"{moment.year % 100:02d}" if value <= 2 else f"{moment.year:04d}")
        elif kind == "m" and value <= 2 and (before == "h" or after == "s"):
            out.append(f"{moment.minute:0{value}d}")
        elif kind == "m":
            name = MONTHS[moment.month - 1]
            out.append(
                {1: str(moment.month), 2: f"{moment.month:02d}", 3: name[:3], 5: name[0]}.get(value, name)
            )
        elif kind == "d":
            name = DAYS[moment.weekday()]
            out.append({1: str(moment.day), 2: f"{moment.day:02d}", 3: name[:3]}.get(value, name))
        elif kind == "h":
            hour = (moment.hour % 12 or 12) if twelve else moment.hour
            out.append(f"{hour:0{min(value, 2)}d}")
        elif kind == "s":
            out.append(f"{moment.second:0{min(value, 2)}d}")
        else:
            am = moment.hour < 12
            out.append(
                (value[:2] if am else value[3:5]) if len(value) == 5 else (value[0] if am else value[2])
            )
    return "".join(out)


def flag(el, tag):
    """Whether the child `tag` of an element is on: there, with a val that is not off."""
    found = el.find("{*}" + tag) if el is not None else None
    return found is not None and (attr(found, "val") or "1") not in OFF


def points(ser):
    """The number of points of a series, by its values, or None where the file does not give it."""
    for cache in (
        c
        for tag in ("val", "yVal")
        for el in ser.iterfind("{*}" + tag)
        for c in el.iter("{*}numCache", "{*}numLit")
    ):
        count = size(attr(cache.find("{*}ptCount"), "val"))
        if count is not None:
            return int(count)
        found = [int(pt.get("idx")) for pt in cache.iterfind("{*}pt") if (pt.get("idx") or "").isdigit()]
        return max(found) + 1 if found else 0
    return None


def shows_name(ser):
    """Whether the data labels of a series show its name."""
    own = ser.find("{*}dLbls")
    labels = own if own is not None else ser.getparent().find("{*}dLbls")
    if labels is None or flag(labels, "delete"):
        return False
    return flag(labels, "showSerName") or any(
        flag(one, "showSerName") and not flag(one, "delete") for one in labels.iterfind("{*}dLbl")
    )


def drawn_series(tree):
    """Takes out of a chart (DrawingML) what it does not draw: each series of a pie after its first, and the
    labels of points that a series does not have. Returns {series left: whether the chart draws its name}: in its
    legend, unless the legend names the categories of a chart of one series whose colours vary by point or the
    series' entry is deleted; in data labels that show it; or as the title that the program writes itself for a
    chart of one series. A name that the chart does not draw shows when pointing at the series. Also returns the
    number of series before a pie's were taken out."""
    every = list(tree.iter("{*}ser"))
    for group in tree.iter(*("{*}" + name for name in PIES)):
        for ser in sorted(group.iterfind("{*}ser"), key=lambda s: size(attr(s.find("{*}order"), "val")) or 0)[
            1:
        ]:
            group.remove(ser)
    drawn = list(tree.iter("{*}ser"))
    for ser in drawn:
        count = points(ser)
        for labels in ser.iterfind("{*}dLbls"):
            for one in list(labels.iterfind("{*}dLbl")):
                idx = attr(one.find("{*}idx"), "val") or ""
                if count is not None and (not idx.isdigit() or int(idx) >= count):
                    labels.remove(one)
    chart = tree.find("{*}chart")
    legend = chart.find("{*}legend") if chart is not None else None
    gone = set()
    if legend is not None:
        gone = {attr(e.find("{*}idx"), "val") for e in legend.iterfind("{*}legendEntry") if flag(e, "delete")}
    by_point = len(drawn) == 1 and flag(drawn[0].getparent(), "varyColors")
    title = chart.find("{*}title") if chart is not None else None
    titled = title is not None and title.find("{*}tx") is None and not flag(chart, "autoTitleDeleted")
    named = {
        ser: (legend is not None and not by_point and attr(ser.find("{*}idx"), "val") not in gone)
        or shows_name(ser)
        or (titled and len(every) == 1)
        for ser in drawn
    }
    return named, len(every)


def scale_numbers(axis):
    """The numbers at the scale of a value axis where the file fixes it, by its minimum, maximum and major unit,
    through the axis' number format; none where the program chooses the scale or the axis is logarithmic."""
    scaling = axis.find("{*}scaling")
    low = size(attr(scaling.find("{*}min"), "val")) if scaling is not None else None
    high = size(attr(scaling.find("{*}max"), "val")) if scaling is not None else None
    unit = size(attr(axis.find("{*}majorUnit"), "val"))
    if None in (low, high, unit) or unit <= 0 or high < low or scaling.find("{*}logBase") is not None:
        return []
    if flag(axis, "delete") or attr(axis.find("{*}tickLblPos"), "val") == "none":
        return []
    fmt = axis.find("{*}numFmt")
    code = attr(fmt, "formatCode") if fmt is not None and (attr(fmt, "sourceLinked") or "0") in OFF else None
    ticks = [general(repr(low + k * unit)) for k in range(min(1000, int((high - low) / unit + 1e-9) + 1))]
    return [(code and shown_number(t, code)) or t for t in ticks]


def made_text(tree, named, total):
    """The text that the program writes itself into a chart: "Chart Title" for an automatic title over several
    series, "Axis Title" for a title without text, the numbers 1, 2, ... of the categories of series that have none,
    and the numbers at a scale that the file fixes. It is neutral: the file does not hold it as text, and its words
    depend on the program."""
    out = []
    chart = tree.find("{*}chart")
    title = chart.find("{*}title") if chart is not None else None
    if (
        title is not None
        and title.find("{*}tx") is None
        and not flag(chart, "autoTitleDeleted")
        and total != 1
    ):
        out.append("Chart Title")
    for axis in tree.iter("{*}catAx", "{*}valAx", "{*}dateAx", "{*}serAx"):
        found = axis.find("{*}title")
        if found is not None and found.find("{*}tx") is None:
            out.append("Axis Title")
    for axis in tree.iter("{*}valAx"):
        out += scale_numbers(axis)
    for group in dict.fromkeys(ser.getparent() for ser in named):
        series = list(group.iterfind("{*}ser"))
        if all(s.find("{*}cat") is None and s.find("{*}xVal") is None for s in series):
            out += [str(i) for i in range(1, max((points(s) or 0) for s in series) + 1)]
    return out


def category_axis(ser, tree):
    """The category axis (text or date) of a series' chart group."""
    group = ser.getparent()
    ids = {attr(a, "val") for a in group.iterfind("{*}axId")} if group is not None else set()
    return next(
        (ax for ax in tree.iter("{*}catAx", "{*}dateAx") if attr(ax.find("{*}axId"), "val") in ids), None
    )


def date_ticks(axis, serials, date1904):
    """The serial numbers at which a date axis draws its labels: from its minimum (else the first date) to its
    maximum (else the last) at each major unit; None where the unit is left to the program."""
    unit = size(attr(axis.find("{*}majorUnit"), "val"))
    if not unit or unit <= 0 or not serials:
        return None
    scaling = axis.find("{*}scaling")
    low = size(attr(scaling.find("{*}min"), "val")) if scaling is not None else None
    high = size(attr(scaling.find("{*}max"), "val")) if scaling is not None else None
    low, high = min(serials) if low is None else low, max(serials) if high is None else high
    step = attr(axis.find("{*}majorTimeUnit"), "val") or attr(axis.find("{*}baseTimeUnit"), "val") or "days"
    start = serial_date(low, date1904)
    out = []
    while start is not None and len(out) < 5000:
        if step == "days":
            tick = low + len(out) * unit
        else:
            months = start.month - 1 + round(len(out) * unit * (12 if step == "years" else 1))
            year, month = start.year + months // 12, months % 12 + 1
            if not 1 <= year <= 9999:
                break
            day = min(start.day, calendar.monthrange(year, month)[1])
            tick = date_serial(start.replace(year=year, month=month, day=day), date1904)
        if tick > high + 1e-9:
            break
        out.append(tick)
    return out


def category_numbers(values, source, axis, date1904):
    """Categories that are numbers: (drawn, neutral). Dates, by the axis' number format or else their own, show as
    dates: a text axis draws each, a date axis those at its major units; the rest are neutral, dates as dates and
    other numbers as a cell without a format shows them."""
    code = source or "General"
    fmt = axis.find("{*}numFmt") if axis is not None else None
    if fmt is not None and (attr(fmt, "sourceLinked") or "0") in OFF and attr(fmt, "formatCode"):
        code = attr(fmt, "formatCode")
    dates = is_date(code)
    texts = [(dates and shown_date(v, code, date1904)) or general(v) for v in values]
    if axis is None or not dates or flag(axis, "delete") or attr(axis.find("{*}tickLblPos"), "val") == "none":
        return [], texts
    if local(axis.tag) == "catAx":
        return texts, []
    ticks = date_ticks(axis, [x for x in map(size, values) if x is not None], date1904)
    if ticks is None:
        return [], texts
    drawn = [shown_date(t, code, date1904) or general(str(t)) for t in ticks]
    left, neutral = Counter(drawn), []
    for text in texts:
        if left[text] > 0:
            left[text] -= 1
        else:
            neutral.append(text)
    return drawn, neutral


def value_labels(ser):
    """Whether a series prints its values as data labels: (by default, {point: shown}, format code or None). The
    series' own labels count, else those of its chart group; deleted labels show nothing."""
    own = ser.find("{*}dLbls")
    group = ser.getparent().find("{*}dLbls") if ser.getparent() is not None else None
    labels = own if own is not None else group

    def on(el, tag):
        flag = el.find("{*}" + tag)
        return flag is not None and (attr(flag, "val") or "1") not in OFF

    if labels is None or on(labels, "delete"):
        return False, {}, None
    points = {}
    for one in labels.iterfind("{*}dLbl"):
        idx = attr(one.find("{*}idx"), "val")
        if idx is None or not idx.isdigit():
            continue
        if on(one, "delete"):
            points[int(idx)] = False
        elif one.find("{*}showVal") is not None:
            points[int(idx)] = on(one, "showVal")
    fmt = labels.find("{*}numFmt")
    code = attr(fmt, "formatCode") if fmt is not None and (attr(fmt, "sourceLinked") or "0") in OFF else None
    return on(labels, "showVal"), points, code


def chart_lines(z, part):
    """The text of a chart (DrawingML or chartEx), each once: titles and other rich text, the names of the series
    that it draws by name, each category (every level of multi-level categories, dates as dates where the axis draws
    them) and the values that it prints as data labels, through their number format; and apart what it shows only
    when pointing at it, or what the program writes itself (`drawn_series`, `made_text`, `category_numbers`).
    Returns (lines, neutral)."""
    if part not in z.namelist():
        return [], []
    tree = parse(z.read(part))
    drop_fallbacks(tree)
    named, total = drawn_series(tree)
    date1904 = flag(tree, "date1904")
    lines, numbers, seen = drawing_lines(tree), made_text(tree, named, total), set()
    for title in tree.iter("{*}title"):  # titles taken from a cell
        lines += [
            v.text for v in title.iterfind("{*}tx/{*}strRef/{*}strCache/{*}pt/{*}v") if (v.text or "").strip()
        ]

    def once(values, into):
        if values and values not in seen:
            seen.add(values)
            into += [v for v in values if v.strip()]

    def labelled(points, shows, code):
        """Each point's value: to the lines as printed where its label shows it, else to the numbers."""
        for idx, value, own_code in points:
            text = shows(idx) and shown_number(value, code or own_code or "General")
            if text:
                lines.append(text)
            else:
                numbers.append(general(value))

    for data in tree.iter("{*}txData"):  # chartEx: titles and the names of series
        lines += [v.text for v in data.iter("{*}v") if v.text and v.text.strip()]
    for ser in tree.iter("{*}ser"):
        tx = ser.find("{*}tx")
        if tx is not None:
            (lines if named.get(ser) else numbers).extend(
                v.text for v in tx.iter("{*}v") if (v.text or "").strip()
            )
        default, points, code = value_labels(ser)
        for child in ser:
            name = local(child.tag)
            if name in ("cat", "xVal"):  # the categories of each series are mostly the same: shown once
                texts = ("{*}strCache", "{*}strLit", "{*}multiLvlStrCache")
                once(tuple(v.text or "" for c in child.iter(*texts) for v in c.iter("{*}v")), lines)
                caches = list(child.iter("{*}numCache", "{*}numLit"))
                found = tuple(v.text or "" for c in caches for v in c.iter("{*}v"))
                if found and ("numbers", found) not in seen:
                    seen.add(("numbers", found))
                    axis = category_axis(ser, tree) if name == "cat" else None
                    source = next(
                        (c.findtext("{*}formatCode") for c in caches if c.findtext("{*}formatCode")), None
                    )
                    drawn, shown = category_numbers([v for v in found if v.strip()], source, axis, date1904)
                    lines += drawn
                    numbers += shown
            elif name in ("val", "yVal"):
                for cache in child.iter("{*}numCache", "{*}numLit"):
                    source = cache.findtext("{*}formatCode")
                    found = [
                        (int(pt.get("idx", -1)), pt.findtext("{*}v"), pt.get("formatCode") or source)
                        for pt in cache.iterfind("{*}pt")
                        if (pt.findtext("{*}v") or "").strip()
                    ]
                    labelled(found, lambda i, d=default, p=points: p.get(i, d), code)
            elif name == "bubbleSize":
                numbers += [general(v.text) for v in child.iter("{*}v") if v.text and v.text.strip()]
    shown = {}  # chartEx: data id -> (points whose labels are hidden, format code) of a series that prints values
    for series in tree.iter("{*}series"):
        labels = series.find("{*}dataLabels")
        seen_as = labels.find("{*}visibility") if labels is not None else None
        data_id = attr(series.find("{*}dataId"), "val")
        if seen_as is not None and (seen_as.get("value") or "0") not in OFF and data_id is not None:
            fmt = labels.find("{*}numFmt")
            code = (
                attr(fmt, "formatCode")
                if fmt is not None and (attr(fmt, "sourceLinked") or "0") in OFF
                else None
            )
            hidden = {h.get("idx") for h in labels.iterfind("{*}dataLabelHidden")}
            shown[data_id] = (hidden, code)
    for dim in tree.iter("{*}strDim"):  # chartEx categories
        once(tuple(pt.text or "" for pt in dim.iter("{*}pt")), lines)
    for dim in tree.iter("{*}numDim"):
        data = dim.getparent()
        hidden, code = shown.get(data.get("id") if data is not None else None, (None, None))
        for lvl in dim.iterfind("{*}lvl"):
            found = [
                (pt.get("idx"), pt.text, lvl.get("formatCode"))
                for pt in lvl.iterfind("{*}pt")
                if (pt.text or "").strip()
            ]
            labelled(found, lambda i, h=hidden: h is not None and i not in h, code)
    return lines, numbers


def alt_texts(tree, tags):
    """The titles and descriptions (alt text) of pictures and shapes, which the program shows only on request."""
    return [v for el in tree.iter(*tags) for v in (attr(el, "title"), attr(el, "descr")) if v and v.strip()]


def smartart_lines(z, links, seen=None):
    """The text of SmartArt diagrams: the drawing that the program shows, or the data where no drawing was saved."""
    drawn = [p for kind, p in links if kind == "diagramDrawing" and p in z.namelist()]
    data = [p for kind, p in links if kind == "diagramData" and p in z.namelist()]
    lines = []
    for part in drawn or data:
        if seen is not None:
            if part in seen:
                continue
            seen.add(part)
        lines += drawing_lines(parse(z.read(part)))
    return lines


def number(n, fmt):
    """A list label's number in a numbering format of WordprocessingML or DrawingML."""
    if fmt in ("lowerLetter", "upperLetter"):
        letters = ""
        while n > 0:
            n, r = divmod(n - 1, 26)
            letters = chr(97 + r) + letters
        return letters.upper() if fmt == "upperLetter" else letters
    if fmt in ("lowerRoman", "upperRoman"):
        out = ""
        for value, digits in (
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ):
            while n >= value:
                out += digits
                n -= value
        return out.upper() if fmt == "upperRoman" else out
    if fmt == "decimalZero":
        return f"{n:02d}"
    return str(n)


# DOCX


class Numbering:
    """The labels of a document's numbered paragraphs (numbering.xml), counted as the program counts them."""

    def __init__(self, z, styles):
        self.nums, self.levels, self.counts = {}, {}, {}
        self.styles = styles
        if "word/numbering.xml" not in z.namelist():
            return
        tree = parse(z.read("word/numbering.xml"))
        for a in tree.iter("{*}abstractNum"):
            levels = {}
            for lvl in a.iter("{*}lvl"):
                start = attr(lvl.find("{*}start"), "val")
                levels[int(attr(lvl, "ilvl") or 0)] = (
                    int(start) if start and start.lstrip("-").isdigit() else 1,
                    attr(lvl.find("{*}numFmt"), "val") or "decimal",
                    attr(lvl.find("{*}lvlText"), "val") or "",
                )
            self.levels[attr(a, "abstractNumId")] = levels
        for n in tree.iter("{*}num"):
            overrides = {}
            for o in n.iter("{*}lvlOverride"):
                start = attr(o.find("{*}startOverride"), "val")
                if start and start.isdigit():
                    overrides[int(attr(o, "ilvl") or 0)] = int(start)
            self.nums[attr(n, "numId")] = (attr(n.find("{*}abstractNumId"), "val"), overrides)

    def label(self, para, pstyle):
        pr = para.find("{*}pPr/{*}numPr")
        if pr is not None:
            num, level = attr(pr.find("{*}numId"), "val"), attr(pr.find("{*}ilvl"), "val")
        elif pstyle in self.styles:
            num, level = self.styles[pstyle]
        else:
            return None
        if num in (None, "0") or num not in self.nums:
            return None
        abstract, overrides = self.nums[num]
        levels = self.levels.get(abstract, {})
        level = int(level or 0)
        if level not in levels:
            return None
        counts = self.counts.setdefault(num if overrides else abstract, {})
        counts[level] = counts.get(level, overrides.get(level, levels[level][0]) - 1) + 1
        for deeper in [k for k in counts if k > level]:
            del counts[deeper]
        _, fmt, text = levels[level]
        if fmt in ("bullet", "none"):
            return None

        def fill(m):
            at = int(m.group(1)) - 1
            first = overrides.get(at, levels.get(at, (1,))[0])
            return number(counts.get(at, first), levels.get(at, (1, "decimal", ""))[1])

        return re.sub(r"%([1-9])", fill, text)


def word_styles(z):
    """(hidden paragraph and character styles, the default paragraph style, {style: (numId, ilvl)})."""
    if "word/styles.xml" not in z.namelist():
        return set(), None, {}
    tree = parse(z.read("word/styles.xml"))
    own, base, numbered, default = {}, {}, {}, None
    for s in tree.iter("{*}style"):
        sid = attr(s, "styleId")
        if sid is None:
            continue
        if attr(s, "default") in ("1", "true") and attr(s, "type") == "paragraph":
            default = sid
        if s.find("{*}basedOn") is not None:
            base[sid] = attr(s.find("{*}basedOn"), "val")
        v = s.find("{*}rPr/{*}vanish")
        if v is not None:
            own[sid] = (attr(v, "val") or "1") not in OFF
        pr = s.find("{*}pPr/{*}numPr")
        if pr is not None:
            numbered[sid] = (attr(pr.find("{*}numId"), "val"), attr(pr.find("{*}ilvl"), "val"))
    v = tree.find("{*}docDefaults/{*}rPrDefault/{*}rPr/{*}vanish")
    hidden_default = v is not None and (attr(v, "val") or "1") not in OFF

    def hidden(sid, seen=()):
        if sid in own:
            return own[sid]
        if sid in base and base[sid] not in seen:
            return hidden(base[sid], (*seen, sid))
        return hidden_default

    return {sid for sid in set(own) | set(base) if hidden(sid)}, default, numbered


def shaded(el):
    shd = el.find("{*}shd") if el is not None else None
    return shd is not None and (attr(shd, "fill") or "auto").upper() not in ("AUTO", "FFFFFF")


def white_run(run, para, coloured):
    """White text on a page without colour, with no highlight or shading of its own and outside text boxes: its
    visibility is not settled by the file (it may stand on a picture)."""
    rpr = run.find("{*}rPr")
    color = rpr.find("{*}color") if rpr is not None else None
    if coloured or color is None:
        return False
    theme = attr(color, "themeColor")
    if (
        theme is not None
    ):  # a theme colour wins over the colour value; a shade darkens it, a tint keeps white white
        shade = attr(color, "themeShade")
        if theme not in ("background1", "light1") or (shade is not None and shade.upper() != "FF"):
            return False
    elif (attr(color, "val") or "").upper() != "FFFFFF":
        return False
    if (attr(rpr.find("{*}highlight"), "val") or "none") != "none" or shaded(rpr):
        return False
    if para is not None and shaded(para.find("{*}pPr")):
        return False
    if any(local(a.tag) == "txbxContent" for a in run.iterancestors()):
        return False
    return not any(shaded(cell.find("{*}tcPr")) for cell in run.iterancestors("{*}tc"))


def shown_run(run, pstyle, hidden_styles):
    v = run.find("{*}rPr/{*}vanish")
    if v is not None:
        return (attr(v, "val") or "1") in OFF
    if any(local(a.tag) in ("moveFrom", "del") for a in run.iterancestors()):
        return False
    rstyle = attr(run.find("{*}rPr/{*}rStyle"), "val")
    return rstyle not in hidden_styles and pstyle not in hidden_styles


def word_lines(tree, styles, numbering, kinds, coloured=False, pages=False):
    """The paragraphs of a WordprocessingML part as shown. White text and list labels go to their neutral kinds, and
    with `pages` the page numbers that the program makes on each page (PAGE, NUMPAGES, SECTIONPAGES) to labels."""
    hidden_styles, default_style, _ = styles
    lines = []
    for para in tree.iter("{*}p"):
        if local(para.tag) != "p":
            continue
        pstyle = attr(para.find("{*}pPr/{*}pStyle"), "val") or default_style
        pieces, fields = [], []  # fields: [instruction, in its result] of each complex field open
        for c in para.iter():
            name = local(c.tag)
            if name not in ("t", "br", "cr", "tab", "ptab", "noBreakHyphen", "fldChar", "instrText"):
                continue
            if next(c.iterancestors("{*}p"), None) is not para:
                continue
            if name == "fldChar":
                kind = attr(c, "fldCharType")
                if kind == "begin":
                    fields.append(["", False])
                elif kind == "separate" and fields:
                    fields[-1][1] = True
                elif kind == "end" and fields:
                    fields.pop()
                continue
            if name == "instrText":
                if fields:
                    fields[-1][0] += c.text or ""
                continue
            run = c.getparent()
            if local(run.tag) == "r" and not shown_run(run, pstyle, hidden_styles):
                continue
            if name == "t":
                page = pages and (
                    any(result and PAGE_FIELD.match(instr) for instr, result in fields)
                    or any(PAGE_FIELD.match(attr(f, "instr") or "") for f in c.iterancestors("{*}fldSimple"))
                )
                if page:
                    kinds["labels"].append(c.text or "")
                elif local(run.tag) == "r" and white_run(run, para, coloured):
                    kinds["white"].append(c.text or "")
                    pieces.append(" ")  # white text still takes its place on the line
                else:
                    pieces.append(c.text or "")
            elif name == "noBreakHyphen":
                pieces.append("-")
            else:
                pieces.append("\n" if name in ("br", "cr") else " ")
        text = "".join(pieces)
        if text.strip():
            if numbering is not None and (label := numbering.label(para, pstyle)):
                kinds["labels"].append(label)
            lines.append(text)
    return lines


def shown_parts(tree, links, even):
    """The header and footer parts that the sections show: the default ones, the first-page ones of a section with
    a title page and the even-page ones where the settings turn them on. A section without a part of its own of
    some type shows the one of the section before it."""
    current, shown = {}, set()
    for sect in tree.iter("{*}sectPr"):
        if any(local(a.tag) == "sectPrChange" for a in sect.iterancestors()):
            continue
        for ref in sect:
            name = local(ref.tag)
            if name in ("headerReference", "footerReference") and rid(ref) in links:
                current[name, attr(ref, "type") or "default"] = links[rid(ref)][1]
        title = sect.find("{*}titlePg")
        types = {"default"}
        if title is not None and (attr(title, "val") or "1") not in OFF:
            types.add("first")
        if even:
            types.add("even")
        shown.update(part for (_, kind), part in current.items() if kind in types)
    return shown


def docx(z):
    kinds = defaultdict(list)
    doc = "word/document.xml"
    tree = parse(z.read(doc))
    drop_fallbacks(tree)
    styles = word_styles(z)
    numbering = Numbering(z, styles[2])
    links = rels(z, doc)
    coloured = tree.find("{*}background") is not None
    kinds["body"] += word_lines(tree, styles, numbering, kinds, coloured)
    kinds["alt"] += alt_texts(tree, ("{*}docPr",))
    cited = {
        (local(r.tag).removesuffix("Reference"), attr(r, "id"))
        for r in tree.iter("{*}footnoteReference", "{*}endnoteReference")
    }
    settings = next((t for k, t in links.values() if k == "settings" and t in z.namelist()), None)
    flag = parse(z.read(settings)).find("{*}evenAndOddHeaders") if settings else None
    shown = shown_parts(tree, links, flag is not None and (attr(flag, "val") or "1") not in OFF)
    texts = set()
    for kind, part in sorted(set(links.values())):
        if part not in z.namelist():
            continue
        if kind in ("header", "footer"):
            if part not in shown:
                continue
            t = parse(z.read(part))
            drop_fallbacks(t)
            own = defaultdict(list)
            lines = word_lines(t, styles, None, own, pages=True)
            text = (kind, tuple(" ".join(line.split()) for line in lines))  # spacing makes no other text
            if text in texts:  # the same header or footer in another section: shown once
                continue
            texts.add(text)
            kinds["headers"] += lines
            for k, v in own.items():
                kinds[k] += v
            kinds["alt"] += alt_texts(t, ("{*}docPr",))
        elif kind in ("footnotes", "endnotes"):
            for note in parse(z.read(part)):
                if (local(note.tag), attr(note, "id")) in cited:
                    drop_fallbacks(note)
                    kinds["notes"] += word_lines(note, styles, None, kinds)
        elif kind == "comments":
            kinds["comments"] += word_lines(parse(z.read(part)), styles, None, defaultdict(list))
        elif kind in ("chart", "chartEx"):
            lines, numbers = chart_lines(z, part)
            kinds["charts"] += lines
            kinds["values"] += numbers
    kinds["smartart"] += smartart_lines(z, links.values())
    return kinds


# PPTX


def hidden_shape(el):
    nv = next((c for c in el if local(c.tag).startswith("nv")), None)
    c = nv.find("{*}cNvPr") if nv is not None else None
    return c is not None and c.get("hidden") in ("1", "true")


def outside(shape, width, height):
    """A shape that lies wholly outside the slide."""
    xfrm = next(iter(shape.iter("{*}xfrm")), None)
    off = xfrm.find("{*}off") if xfrm is not None else None
    ext = xfrm.find("{*}ext") if xfrm is not None else None
    if off is None or ext is None:
        return False
    try:
        x, y = int(off.get("x", 0)), int(off.get("y", 0))
        cx, cy = int(ext.get("cx", 0)), int(ext.get("cy", 0))
    except ValueError:
        return False
    return x >= width or y >= height or x + cx <= 0 or y + cy <= 0


AUTONUM = (
    ("arabic", "decimal"),
    ("alphaLc", "lowerLetter"),
    ("alphaUc", "upperLetter"),
    ("romanLc", "lowerRoman"),
    ("romanUc", "upperRoman"),
)


def autonumbers(tree, kinds):
    """The labels of automatically numbered paragraphs (a:buAutoNum), counted in each text body."""
    for body in tree.iter("{*}txBody"):
        counts = {}
        for p in body.iterfind("{*}p"):
            ppr = p.find("{*}pPr")
            level = int(ppr.get("lvl", 0)) if ppr is not None and ppr.get("lvl", "0").isdigit() else 0
            auto = ppr.find("{*}buAutoNum") if ppr is not None else None
            if auto is None:
                counts = {k: v for k, v in counts.items() if k < level}
                continue
            start = int(auto.get("startAt", 1)) if auto.get("startAt", "1").isdigit() else 1
            counts[level] = counts.get(level, start - 1) + 1
            counts = {k: v for k, v in counts.items() if k <= level}
            kind = auto.get("type", "arabicPeriod")
            fmt = next((f for prefix, f in AUTONUM if kind.startswith(prefix)), "decimal")
            if drawing_lines(p):
                kinds["labels"].append(number(counts[level], fmt))


def page_numbers(tree, kinds=None):
    """Takes the slide number fields out of a tree: page numbers that the program makes on each slide, neutral
    labels (in `kinds`, where given)."""
    for field in list(tree.iter("{*}fld")):
        if (field.get("type") or "").lower() == "slidenum":
            text = "".join(t.text or "" for t in field.iter("{*}t"))
            if kinds is not None and text.strip():
                kinds["labels"].append(text)
            field.getparent().remove(field)


def own_xfrm(shape):
    return next(
        (x for x in map(shape.find, ("{*}spPr/{*}xfrm", "{*}grpSpPr/{*}xfrm", "{*}xfrm")) if x is not None),
        None,
    )


def place(shape):
    """The box of a shape on the slide (x0, y0, x1, y1), or None where it takes its place from elsewhere."""
    xfrm = own_xfrm(shape)
    off = xfrm.find("{*}off") if xfrm is not None else None
    ext = xfrm.find("{*}ext") if xfrm is not None else None
    if off is None or ext is None:
        return None
    try:
        x, y = int(off.get("x", 0)), int(off.get("y", 0))
        return x, y, x + int(ext.get("cx", 0)), y + int(ext.get("cy", 0))
    except ValueError:
        return None


def opaque(shape, links):
    """A shape that hides what lies under its box: a rectangle, not turned, with a solid fill without transparency,
    or a JPEG picture (a format without transparency) drawn without transparency. Other fills and pictures may let
    something through, which the file does not settle."""
    xfrm, pr = own_xfrm(shape), shape.find("{*}spPr")
    if xfrm is None or (xfrm.get("rot") or "0") != "0" or pr is None:
        return False
    geometry = pr.find("{*}prstGeom")
    if geometry is None or geometry.get("prst") != "rect":
        return False
    if local(shape.tag) == "sp":
        fill = pr.find("{*}solidFill")
        return fill is not None and all((e.get("val") or "") == "100000" for e in fill.iter("{*}alpha"))
    if local(shape.tag) == "pic":
        blip = shape.find("{*}blipFill/{*}blip")
        if blip is None or blip.find("{*}alphaModFix") is not None:
            return False
        embed = next((v for k, v in blip.attrib.items() if k.endswith("}embed")), "")
        return links.get(embed, ("", ""))[1].lower().endswith((".jpg", ".jpeg"))
    return False


def covers(root, links, placeholders=True):
    """The boxes of the shapes of a slide (or of a layout, without its placeholders) that hide what lies under
    them."""
    tree = root.find("{*}cSld/{*}spTree")
    found = []
    for shape in tree if tree is not None else []:
        if not isinstance(shape.tag, str) or not opaque(shape, links):
            continue
        nv = next((c for c in shape if local(c.tag).startswith("nv")), None)
        if not placeholders and nv is not None and nv.find("{*}nvPr/{*}ph") is not None:
            continue
        box = place(shape)
        if box is not None:
            found.append(box)
    return found


def under(shape, views, width, height):
    """Whether a shape of a layout or master lies under a cover on every slide that shows it (`views`: the covers
    of each). Text that does not wrap may run out of its box, so then the cover must take the slide's width."""
    box = place(shape)
    if box is None or not views:
        return False
    x0, y0, x1, y1 = box
    body = shape.find("{*}txBody/{*}bodyPr")
    if body is not None and body.get("wrap") == "none":
        x0, x1 = 0, width
    x0, y0, x1, y1 = max(x0, 0), max(y0, 0), min(x1, width), min(y1, height)
    if x0 >= x1 or y0 >= y1:
        return False  # nothing of it on the slide, so nothing for a slide to cover
    return all(any(c[0] <= x0 and c[1] <= y0 and c[2] >= x1 and c[3] >= y1 for c in view) for view in views)


def drawn(tree, move=(1.0, 0.0, 1.0, 0.0), grouped=False):
    """The shapes of a slide in the order in which they are drawn, those of its groups one by one: [(shape, move,
    whether it stands in a group)]. `move` turns a place in the shape's group into one on the slide (x times the first
    plus the second, y times the third plus the fourth); it is None in a turned group."""
    for shape in tree:
        kind = local(shape.tag)
        if kind in ("AlternateContent", "Choice"):
            yield from drawn(shape, move, grouped)
        elif kind in ("sp", "pic", "graphicFrame"):
            yield shape, move, grouped
        elif kind == "grpSp":
            yield from drawn(shape, into_group(own_xfrm(shape), move), True)


def into_group(xfrm, move):
    """The `move` of the shapes of a group from that of the group itself and its xfrm (drawn())."""
    if xfrm is None or move is None:
        return move
    if (xfrm.get("rot") or "0") != "0":
        return None
    parts = [xfrm.find("{*}" + k) for k in ("off", "ext", "chOff", "chExt")]
    if any(part is None for part in parts):
        return move
    try:
        (x, y), (cx, cy), (child_x, child_y), (child_cx, child_cy) = (
            [float(part.get(k) or 0) for k in names]
            for part, names in zip(parts, (("x", "y"), ("cx", "cy")) * 2)
        )
    except ValueError:
        return None
    wide, high = cx / child_cx if child_cx else 1.0, cy / child_cy if child_cy else 1.0
    return (
        move[0] * wide,
        move[0] * (x - child_x * wide) + move[1],
        move[2] * high,
        move[2] * (y - child_y * high) + move[3],
    )


def spot(shape, move):
    """The box of a shape on the slide, through its groups and its own turn, or None where the file does not say."""
    box = place(shape) if move is not None else None
    if box is None:
        return None
    x0, x1 = (x * move[0] + move[1] for x in box[::2])
    y0, y1 = (y * move[2] + move[3] for y in box[1::2])
    try:
        turn = math.radians(float(own_xfrm(shape).get("rot") or 0) / 60000)
    except ValueError:
        return None
    wide = abs((x1 - x0) * math.cos(turn)) + abs((y1 - y0) * math.sin(turn))
    high = abs((x1 - x0) * math.sin(turn)) + abs((y1 - y0) * math.cos(turn))
    return (x0 + x1 - wide) / 2, (y0 + y1 - high) / 2, (x0 + x1 + wide) / 2, (y0 + y1 + high) / 2


def hides(shape, z, links, known):
    """Whether a shape of a slide hides what lies under its box: opaque(), or a picture in another format without one
    clear pixel (`known`: {picture: whether it has none}). A picture with a colour made clear hides nothing."""
    blip = shape.find("{*}blipFill/{*}blip") if local(shape.tag) == "pic" else None
    if blip is not None and any(local(c.tag) in ("alphaModFix", "clrChange") for c in blip):
        return False
    if opaque(shape, links):
        return True
    if blip is None:
        return False
    from PIL import Image

    xfrm, geometry = own_xfrm(shape), shape.find("{*}spPr/{*}prstGeom")
    if xfrm is None or (xfrm.get("rot") or "0") != "0" or geometry is None or geometry.get("prst") != "rect":
        return False
    embed = next((v for k, v in blip.attrib.items() if k.endswith("}embed")), "")
    target = links.get(embed, ("", ""))[1]
    if target not in known:
        try:
            with Image.open(io.BytesIO(z.read(target))) as picture:
                known[target] = picture.convert("RGBA").getchannel("A").getextrema()[0] == 255
        except Exception:  # noqa: BLE001 - a picture that Pillow cannot read hides nothing
            known[target] = False
    return known[target]


def covered(slide, z, links, width, height, known):
    """What a slide keeps under its shapes: the lines of the shapes that lie wholly under one later shape that hides
    them, or in a group wholly off the slide, and the ids of the charts that lie so. It reads the slide as slide_lines()
    leaves it, so that no line is here that the slide's own do not hold."""
    tree = slide.find("{*}cSld/{*}spTree")
    shapes = [
        (shape, spot(shape, move), grouped)
        for shape, move, grouped in drawn(tree if tree is not None else [])
    ]
    over = [(i, box) for i, (shape, box, _) in enumerate(shapes) if box and hides(shape, z, links, known)]
    lines, below, open_ = [], set(), set()
    for i, (shape, box, grouped) in enumerate(shapes):
        under_it = False
        if box is not None:
            x0, y0, x1, y1 = box
            body = shape.find("{*}txBody/{*}bodyPr")
            if body is not None and body.get("wrap") == "none" and body.find("{*}spAutoFit") is None:
                x0, x1 = 0, width  # text that does not wrap may run out of a box that was not fitted to it
            off = x1 <= 0 or x0 >= width or y1 <= 0 or y0 >= height
            x0, y0, x1, y1 = max(x0, 0), max(y0, 0), min(x1, width), min(y1, height)
            under_it = (off and grouped) or (
                x0 < x1
                and y0 < y1
                and any(
                    j > i and c[0] <= x0 + 1 and c[1] <= y0 + 1 and c[2] >= x1 - 1 and c[3] >= y1 - 1
                    for j, c in over
                )
            )
        charts = {rid(c) for c in shape.iter("{*}chart")} if local(shape.tag) == "graphicFrame" else set()
        (below if under_it else open_).update(charts)
        lines += drawing_lines(shape) if under_it else []
    return lines, below - open_


def slide_lines(slide, width, height, kinds):
    tree = slide.find("{*}cSld/{*}spTree")
    if tree is None:
        return []
    for el in list(tree.iter()):
        if el.getparent() is not None and isinstance(el.tag, str) and hidden_shape(el):
            el.getparent().remove(el)
    for shape in list(tree):
        if outside(shape, width, height):
            tree.remove(shape)
    autonumbers(tree, kinds)
    page_numbers(tree, kinds)
    return drawing_lines(tree)


def statics(root, width, height, views=()):
    """The shapes of a layout or master that are not placeholders, not hidden, not wholly off the slide and not
    under a cover on every slide that shows them (`views`): shown on each slide that uses it. Their slide number
    fields are left out: a page number of each slide."""
    tree = root.find("{*}cSld/{*}spTree")
    if tree is None:
        return []
    drop_fallbacks(tree)
    lines = []
    for shape in tree:
        nv = next((c for c in shape if local(c.tag).startswith("nv")), None)
        if (
            nv is None
            or nv.find("{*}nvPr/{*}ph") is not None
            or hidden_shape(shape)
            or outside(shape, width, height)
            or under(shape, views, width, height)
        ):
            continue
        page_numbers(shape)
        lines += drawing_lines(shape)
    return lines


def pptx(z):
    kinds = defaultdict(list)
    pres = parse(z.read("ppt/presentation.xml"))
    size = pres.find("{*}sldSz")
    width = int(size.get("cx", 9144000)) if size is not None else 9144000
    height = int(size.get("cy", 6858000)) if size is not None else 6858000
    links = rels(z, "ppt/presentation.xml")
    layouts, charts, art = [], set(), set()
    known = {}  # picture -> whether it has no clear pixel
    views = defaultdict(list)  # layout -> the covers of each slide that shows it
    for s in pres.iter("{*}sldId"):
        r = rid(s)
        if r not in links or links[r][1] not in z.namelist():
            continue
        part = links[r][1]
        slide = parse(z.read(part))
        if slide.get("show") in OFF:
            continue
        drop_fallbacks(slide)
        kinds["slides"] += slide_lines(slide, width, height, kinds)
        kinds["alt"] += alt_texts(slide, ("{*}cNvPr",))
        slide_links = rels(z, part)
        cover = covers(slide, slide_links)
        lines, below = covered(slide, z, slide_links, width, height, known)
        kinds["covered"] += lines
        for link, (kind, target) in slide_links.items():
            if target not in z.namelist():
                continue
            if kind == "slideLayout" and slide.get("showMasterSp") not in OFF:
                layouts += [] if target in layouts else [target]
                views[target].append(cover)
            elif kind in ("chart", "chartEx") and target not in charts:
                charts.add(target)
                lines, numbers = chart_lines(z, target)
                kinds["charts"] += lines
                kinds["values"] += numbers
                kinds["covered"] += lines if link in below else []
            elif kind == "notesSlide":
                notes = parse(z.read(target))
                for sp in notes.iter("{*}sp"):
                    ph = sp.find("{*}nvSpPr/{*}nvPr/{*}ph")
                    if ph is not None and ph.get("type") == "body":
                        kinds["notes"] += drawing_lines(sp)
            elif kind == "comments":
                kinds["comments"] += [t for t in parse(z.read(target)).itertext() if t.strip()]
        kinds["smartart"] += smartart_lines(z, slide_links.values(), art)
    masters, master_views = [], defaultdict(list)
    for layout in layouts:
        root = parse(z.read(layout))
        layout_links = rels(z, layout)
        kinds["master"] += statics(root, width, height, views[layout])
        if root.get("showMasterSp") not in OFF:
            own = covers(root, layout_links, placeholders=False)
            for k, t in layout_links.values():
                if k == "slideMaster":
                    masters += [] if t in masters else [t]
                    master_views[t] += [view + own for view in views[layout]]
    for master in masters:
        if master in z.namelist():
            kinds["master"] += statics(parse(z.read(master)), width, height, master_views[master])
    return kinds


# XLSX and XLSM


def column(ref):
    n = 0
    for ch in ref:
        if ch.isdigit():
            break
        n = n * 26 + ord(ch.upper()) - 64
    return n


def row_of(ref):
    digits = "".join(ch for ch in ref if ch.isdigit())
    return int(digits) if digits else 0


BUILTIN_DATES = frozenset((14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 30, 36, 45, 46, 47, 50, 57))


def is_date(code):
    """Whether a number format code shows a date or a time: a d, m, y, h or s outside quotes, escapes and
    brackets other than elapsed time."""
    code = re.sub(r'"[^"]*"|\\.|_.|\*.', "", code)
    code = re.sub(r"\[(?![hms]+\])[^\]]*\]", "", code, flags=re.IGNORECASE)
    return bool(re.search(r"[dmyhs]", code, flags=re.IGNORECASE)) and "general" not in code.lower()


def sheet_styles(z):
    """Per cell format (s): (general, date, native numerals, white text without a fill)."""
    if "xl/styles.xml" not in z.namelist():
        return [(True, False, False, False)]
    tree = parse(z.read("xl/styles.xml"))
    codes = {n.get("numFmtId"): n.get("formatCode", "") for n in tree.iter("{*}numFmt")}
    fonts = tree.find("{*}fonts")
    whites = []
    for font in fonts.iterfind("{*}font") if fonts is not None else []:
        color = font.find("{*}color")
        whites.append(
            color is not None
            and ((color.get("rgb") or "").upper()[-6:] == "FFFFFF" or color.get("theme") == "0")
        )
    fills = tree.find("{*}fills")
    empty = []
    for fill in fills.iterfind("{*}fill") if fills is not None else []:
        pattern = fill.find("{*}patternFill")
        empty.append(
            fill.find("{*}gradientFill") is None
            and (pattern is None or pattern.get("patternType", "none") == "none")
        )
    out = []
    xfs = tree.find("{*}cellXfs")
    for xf in xfs.iterfind("{*}xf") if xfs is not None else []:
        fid = xf.get("numFmtId", "0")
        code = codes.get(fid, "")
        builtin = fid.isdigit() and int(fid) < 164 and fid not in codes
        general = (fid == "0" and not code) or code.strip().lower() == "general"
        date = (builtin and int(fid) in BUILTIN_DATES) or (bool(code) and is_date(code))
        native = bool(re.search(r"\[(?:DBNum|NatNum)", code, flags=re.IGNORECASE))
        font, fill = int(xf.get("fontId", 0) or 0), int(xf.get("fillId", 0) or 0)
        white = font < len(whites) and whites[font] and (fill >= len(empty) or empty[fill])
        out.append((general, date, native, white))
    return out or [(True, False, False, False)]


def conditional_codes(z):
    """The number format code of each differential format (dxf) of a workbook's styles, or None."""
    if "xl/styles.xml" not in z.namelist():
        return []
    dxfs = parse(z.read("xl/styles.xml")).find("{*}dxfs")
    return [
        attr(d.find("{*}numFmt"), "formatCode") for d in (dxfs.iterfind("{*}dxf") if dxfs is not None else [])
    ]


def areas(sqref):
    """The ranges of a list of references (A1 C3:D9 E:E 4:4) as (first column, first row, last column, last row)."""
    found = []
    for ref in (sqref or "").replace("$", "").split():
        a, _, b = ref.partition(":")
        b = b or a
        found.append((column(a) or 1, row_of(a) or 1, column(b) or 16384, row_of(b) or 1048576))
    return found


class MissingSheet(Exception):
    """A visible sheet of a workbook for which LibreOffice wrote no file: the workbook has no reference (the status
    MissingSheet), for an empty sheet has a file too."""


@functools.lru_cache(maxsize=1)
def need_locale():
    """Stops the run where the locale that LibreOffice is given is not installed. LibreOffice then takes the ASCII
    locale "C" without a word: it prints "?" for every other letter of a sheet's name and writes no file for such a
    sheet, so the words of that sheet would be missing from the reference (CONDITIONS-032.md, 22 December 2026)."""
    held = locale.setlocale(locale.LC_ALL)
    try:
        locale.setlocale(locale.LC_ALL, LOCALE)
    except locale.Error:
        raise SystemExit(
            f"The locale {LOCALE} is not installed. LibreOffice needs it to write sheets whose names are not ASCII: "
            f"install it (Debian and Ubuntu: apt-get install locales, then locale-gen {LOCALE}) and start again."
        ) from None
    locale.setlocale(locale.LC_ALL, held)


def shown_values(path, scratch):
    """{sheet name: rows of shown values} of every sheet of a workbook, as LibreOffice exports them."""
    need_locale()
    profile = scratch / f"profile-{os.getpid()}"
    settings = profile / "user/registrymodifications.xcu"
    if not settings.exists():
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(PROFILE.replace("LINK_NEVER", LINK_NEVER), encoding="utf-8")
    work = Path(tempfile.mkdtemp(dir=scratch))
    home = scratch / "home"  # LibreOffice's caches and temporary files stay in the run's own folder
    home.mkdir(exist_ok=True)
    env = {
        **os.environ,
        "LANG": LOCALE,
        "LC_ALL": LOCALE,
        "HOME": str(home),
        "TMPDIR": str(work),
    }
    env |= {"XDG_CACHE_HOME": str(home / "cache"), "XDG_CONFIG_HOME": str(home / "config")}
    try:
        command = [
            SOFFICE,
            "-env:UserInstallation=" + profile.resolve().as_uri(),
            "--headless",
            "--norestore",
        ]
        command += ["--nolockcheck", "--convert-to", CSV_FILTER, "--outdir", str(work), str(path)]
        process = subprocess.Popen(
            command,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",  # as LOCALE says, whatever the locale of this process
            errors="replace",
            env=env,
            start_new_session=True,  # so that a file that takes too long stops with every process it started
        )
        try:
            stdout, stderr = process.communicate(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, 9)
            process.communicate()
            raise
        sheets = {}
        for line in (stdout + "\n" + stderr).splitlines():
            m = re.match(r"Writing sheet (.*) -> (.*\.csv)$", line.strip())
            if m and Path(m.group(2)).exists():
                sheets[m.group(1)] = Path(m.group(2))
        if not sheets:
            raise RuntimeError(f"LibreOffice wrote no sheet (exit {process.returncode})")
        csv.field_size_limit(1 << 30)
        out = {}
        for name, file in sheets.items():
            with file.open(encoding="utf-8", newline="") as f:
                out[name] = list(csv.reader(f))
        return out
    finally:
        shutil.rmtree(work, ignore_errors=True)


def size(value):
    """A number of the file, or None where it is missing or not a number."""
    try:
        return float(value) if value is not None else None
    except ValueError:
        return None


def sheet_cells(z, part, shown, styles, date1904, kinds, left, dxf_codes=()):
    """The shown cells of one visible worksheet, in rows; print headers to their neutral kind."""
    from lxml import etree

    hidden_cols, merged, conditional = set(), [], []
    safe = {"huge_tree": True, "resolve_entities": False, "no_network": True}
    tags = ("{*}col", "{*}mergeCell", "{*}headerFooter", "{*}conditionalFormatting")
    for _, e in etree.iterparse(z.open(part), events=("end",), tag=tags, **safe):
        name = local(e.tag)
        if name == "conditionalFormatting":  # of the sheet, or of Excel 2010 (x14) in its extensions
            codes = []
            for rule in e.iterfind("{*}cfRule"):
                own, i = rule.find("{*}dxf/{*}numFmt"), rule.get("dxfId") or ""
                code = attr(own, "formatCode") if own is not None else None
                if own is None and i.isdigit() and int(i) < len(dxf_codes):
                    code = dxf_codes[int(i)]
                codes += [code] if code else []
            if codes:
                conditional.append((areas(e.get("sqref") or e.findtext("{*}sqref")), codes))
        if name == "col" and e.get("min") and e.get("max"):
            if e.get("hidden") in ("1", "true") or size(e.get("width")) == 0:
                hidden_cols.update(range(int(e.get("min")), min(16384, int(e.get("max"))) + 1))
        elif name == "mergeCell" and ":" in e.get("ref", ""):
            merged.append(e.get("ref"))
        elif name == "headerFooter":
            for part_ in e:
                text = re.sub(
                    r'&"[^"]*"|&K(?:[0-9A-Fa-f]{6}|\d\d[+-]\d{3})|&[0-9]+|&[A-Za-z&]', " ", part_.text or ""
                )
                if text.strip():
                    kinds["print"].append(text)
        e.clear()
    covered = set()
    for ref in merged:
        a, b = ref.split(":", 1)
        c1, r1, c2, r2 = column(a), row_of(a), column(b), row_of(b)
        if (c2 - c1 + 1) * (r2 - r1 + 1) <= 1_000_000:
            covered.update((c, r) for r in range(r1, r2 + 1) for c in range(c1, c2 + 1) if (c, r) != (c1, r1))
    shared, at = {}, 0
    for _, e in etree.iterparse(z.open(part), events=("end",), tag="{*}row", **safe):
        # Addresses are optional: a row without one follows the row before it, a cell the cell before it.
        at, col = int(e.get("r")) if (e.get("r") or "").isdigit() else at + 1, 0
        zero = e.get("customHeight") in ("1", "true") and size(e.get("ht")) == 0
        if e.get("hidden") in ("1", "true") or zero:
            e.clear()
            continue
        line = []
        for c in e.iterchildren("{*}c"):
            ref = c.get("r", "")
            col, row = column(ref) or col + 1, row_of(ref) or at
            if col in hidden_cols or (col, row) in covered:
                continue
            values = shown[row - 1] if 0 < row <= len(shown) else []
            text = values[col - 1] if 0 < col <= len(values) else ""
            kind, v = c.get("t", "n"), c.findtext("{*}v")
            f = c.find("{*}f")
            formula = f.text if f is not None and f.text else ""
            if f is not None and f.get("t") == "shared" and f.get("si") is not None:
                formula = shared.setdefault(f.get("si"), formula) if formula else shared.get(f.get("si"), "")
            if not text.strip() and v in (None, ""):
                continue
            s = int(c.get("s", 0) or 0)
            general, date, native, white = styles[s] if s < len(styles) else styles[0]
            numeric = kind == "n" and v not in (None, "")
            if formula and VOLATILE.search(formula):
                reason = "volatile"
            elif kind == "e" and (v or "") not in CLASSIC_ERRORS:
                reason = "newer_error"
            elif re.fullmatch(r"Err:\d+", text.strip()):
                reason = "libreoffice_error"
            elif native and numeric:
                reason = "native_numerals"
            elif numeric and general and len(text.strip()) > 11:
                reason = "general_long"
            elif numeric and date and not date1904 and 0 <= (size(v) or 0) < 61:
                reason = "early_date"
            elif numeric and any(
                a <= col <= c and b <= row <= d for area, _ in conditional for a, b, c, d in area
            ):
                reason = "conditional_format"
            else:
                reason = ""
            if reason:
                # Left out and counted; what LibreOffice shows and the value stored are neither rewarded nor charged,
                # and for a conditional number format the value through each format that it may take.
                left[reason] += 1
                forms = [text, v or ""]
                if reason == "conditional_format":
                    for area, codes in conditional:
                        if any(a <= col <= c and b <= row <= d for a, b, c, d in area):
                            forms += [
                                (shown_date(v, k, date1904) if is_date(k) else shown_number(v, k)) or ""
                                for k in codes
                            ]
                kinds["left"].append("\t".join(forms))
            elif not text.strip():
                continue
            elif white:
                kinds["white"].append(text)
            else:
                line.append(text)
        if line:
            kinds["cells"].append("\t".join(line))
        e.clear()


def workbook(z, path, scratch):
    kinds, left = defaultdict(list), Counter()
    shown = shown_values(path, scratch)
    styles, dxf_codes = sheet_styles(z), conditional_codes(z)
    book = parse(z.read("xl/workbook.xml"))
    pr = book.find("{*}workbookPr")
    date1904 = pr is not None and pr.get("date1904") in ("1", "true")
    links = rels(z, "xl/workbook.xml")
    charts = set()
    for sheet in book.iter("{*}sheet"):
        r = rid(sheet)
        if sheet.get("state", "visible") != "visible" or r not in links or links[r][1] not in z.namelist():
            continue
        kind, part = links[r]
        sheet_links = rels(z, part)
        if kind in ("worksheet", "xlMacrosheet", "dialogsheet") and sheet.get("name") not in shown:
            raise MissingSheet(kind)
        if kind in ("xlMacrosheet", "dialogsheet"):
            rows = shown[sheet.get("name")]
            left["macro_sheet"] += sum(1 for row in rows for v in row if v.strip())
            kinds["left"].extend(
                "\t".join(v for v in row if v.strip()) for row in rows if any(v.strip() for v in row)
            )
            continue
        if kind == "worksheet":
            sheet_cells(z, part, shown[sheet.get("name")], styles, date1904, kinds, left, dxf_codes)
        for k2, t2 in sheet_links.values():
            if t2 not in z.namelist():
                continue
            if k2 == "drawing":
                drawing = parse(z.read(t2))
                drop_fallbacks(drawing)
                for el in list(drawing.iter()):
                    if el.getparent() is not None and isinstance(el.tag, str) and hidden_shape(el):
                        el.getparent().remove(el)
                for sp in drawing.iter("{*}sp"):
                    kinds["shapes"] += drawing_lines(sp)
                kinds["alt"] += alt_texts(drawing, ("{*}cNvPr",))
                for k3, t3 in rels(z, t2).values():
                    if k3 in ("chart", "chartEx") and t3 not in charts:
                        charts.add(t3)
                        lines, numbers = chart_lines(z, t3)
                        kinds["charts"] += lines
                        kinds["values"] += numbers
            elif k2 == "vmlDrawing":
                vml = z.read(t2).decode("utf-8", "replace")
                for shape in re.findall(r"<v:shape\b.*?</v:shape>", vml, flags=re.DOTALL | re.IGNORECASE):
                    what = re.search(r'ObjectType="(\w+)"', shape)
                    box = re.search(
                        r"<v:textbox\b[^>]*>(.*?)</v:textbox>", shape, flags=re.DOTALL | re.IGNORECASE
                    )
                    if what is None or what.group(1) == "Note" or box is None:
                        continue
                    text = re.sub(r"<[^>]*>", " ", box.group(1))
                    if text.strip():
                        kinds["controls"].append(text)
            elif k2 == "comments":  # the text of each comment, not the names of its authors
                for note in parse(z.read(t2)).iter("{*}comment"):
                    kinds["comments"].append("".join(t.text or "" for t in note.iter("{*}t")))
            elif k2 == "control":
                left["activex"] += 1
    return kinds, left


# HTML


# The labels of the WHATWG Encoding Standard (encoding.spec.whatwg.org, "Encodings"), each with the Python codec that
# decodes its encoding as a browser does: GBK by the gb18030 decoder, Big5 as Big5-HKSCS, Shift_JIS as windows-31J,
# EUC-KR as windows-949. The same table for every reader's page.
WHATWG = {
    "utf-8": "unicode-1-1-utf-8 unicode11utf8 unicode20utf8 utf-8 utf8 x-unicode20utf8",
    "cp866": "866 cp866 csibm866 ibm866",
    "iso8859_2": "csisolatin2 iso-8859-2 iso-ir-101 iso8859-2 iso88592 iso_8859-2 iso_8859-2:1987 l2 latin2",
    "iso8859_3": "csisolatin3 iso-8859-3 iso-ir-109 iso8859-3 iso88593 iso_8859-3 iso_8859-3:1988 l3 latin3",
    "iso8859_4": "csisolatin4 iso-8859-4 iso-ir-110 iso8859-4 iso88594 iso_8859-4 iso_8859-4:1988 l4 latin4",
    "iso8859_5": "csisolatincyrillic cyrillic iso-8859-5 iso-ir-144 iso8859-5 iso88595 iso_8859-5 iso_8859-5:1988",
    "iso8859_6": "arabic asmo-708 csiso88596e csiso88596i csisolatinarabic ecma-114 iso-8859-6 iso-8859-6-e "
    "iso-8859-6-i iso-ir-127 iso8859-6 iso88596 iso_8859-6 iso_8859-6:1987",
    "iso8859_7": "csisolatingreek ecma-118 elot_928 greek greek8 iso-8859-7 iso-ir-126 iso8859-7 iso88597 "
    "iso_8859-7 iso_8859-7:1987 sun_eu_greek",
    "iso8859_8": "csiso88598e csisolatinhebrew hebrew iso-8859-8 iso-8859-8-e iso-ir-138 iso8859-8 iso88598 "
    "iso_8859-8 iso_8859-8:1988 visual csiso88598i iso-8859-8-i logical",
    "iso8859_10": "csisolatin6 iso-8859-10 iso-ir-157 iso8859-10 iso885910 l6 latin6",
    "iso8859_13": "iso-8859-13 iso8859-13 iso885913",
    "iso8859_14": "iso-8859-14 iso8859-14 iso885914",
    "iso8859_15": "csisolatin9 iso-8859-15 iso8859-15 iso885915 iso_8859-15 l9",
    "iso8859_16": "iso-8859-16",
    "koi8_r": "cskoi8r koi koi8 koi8-r koi8_r",
    "koi8_u": "koi8-ru koi8-u",
    "mac_roman": "csmacintosh mac macintosh x-mac-roman",
    "cp874": "dos-874 iso-8859-11 iso8859-11 iso885911 tis-620 windows-874",
    "cp1250": "cp1250 windows-1250 x-cp1250",
    "cp1251": "cp1251 windows-1251 x-cp1251",
    "cp1252": "ansi_x3.4-1968 ascii cp1252 cp819 csisolatin1 ibm819 iso-8859-1 iso-ir-100 iso8859-1 iso88591 "
    "iso_8859-1 iso_8859-1:1987 l1 latin1 us-ascii windows-1252 x-cp1252",
    "cp1253": "cp1253 windows-1253 x-cp1253",
    "cp1254": "cp1254 csisolatin5 iso-8859-9 iso-ir-148 iso8859-9 iso88599 iso_8859-9 iso_8859-9:1989 l5 latin5 "
    "windows-1254 x-cp1254",
    "cp1255": "cp1255 windows-1255 x-cp1255",
    "cp1256": "cp1256 windows-1256 x-cp1256",
    "cp1257": "cp1257 windows-1257 x-cp1257",
    "cp1258": "cp1258 windows-1258 x-cp1258",
    "mac_cyrillic": "x-mac-cyrillic x-mac-ukrainian",
    "gb18030": "chinese csgb2312 csiso58gb231280 gb2312 gb_2312 gb_2312-80 gbk iso-ir-58 x-gbk gb18030",
    "big5hkscs": "big5 big5-hkscs cn-big5 csbig5 x-x-big5",
    "euc_jp": "cseucpkdfmtjapanese euc-jp x-euc-jp",
    "iso2022_jp": "csiso2022jp iso-2022-jp",
    "cp932": "csshiftjis ms932 ms_kanji shift-jis shift_jis sjis windows-31j x-sjis",
    "cp949": "cseuckr csksc56011987 euc-kr iso-ir-149 korean ks_c_5601-1987 ks_c_5601-1989 ksc5601 ksc_5601 "
    "windows-949",
}
# A page's own declaration of UTF-16 is read as UTF-8, and x-user-defined as windows-1252 (the standard's prescan of
# a <meta>); the labels of its replacement encoding name no text that can be read, so the page stays UTF-8.
WHATWG_META = {"utf-16": "utf-8", "utf-16be": "utf-8", "utf-16le": "utf-8", "x-user-defined": "cp1252"}
WHATWG_META |= dict.fromkeys(
    ("csunicode", "iso-10646-ucs-2", "ucs-2", "unicode", "unicodefeff", "unicodefffe"), "utf-8"
)
LABELS = {label: codec for codec, labels in WHATWG.items() for label in labels.split()} | WHATWG_META


def declared_charset(raw):
    """The character set that an HTML page declares, as a browser reads it: a byte-order mark, else a <meta> charset or
    an XML declaration in its first 4 KB, by the labels of the WHATWG Encoding Standard (LABELS). None without a known
    one."""
    import codecs

    for bom, name in (
        (codecs.BOM_UTF8, "utf-8"),
        (codecs.BOM_UTF16_LE, "utf-16"),
        (codecs.BOM_UTF16_BE, "utf-16"),
    ):
        if raw.startswith(bom):
            return name
    head = raw[:4096].decode("ascii", "replace")
    found = re.search(
        r"<meta[^>]*?charset\s*=\s*[\"']?\s*([A-Za-z0-9_.:-]+)", head, re.IGNORECASE
    ) or re.search(r"^\s*<\?xml[^>]*?encoding\s*=\s*[\"']([A-Za-z0-9_.:-]+)", head, re.IGNORECASE)
    if not found:
        return None
    return LABELS.get(found[1].strip().lower())


def page(path):
    """The kinds of text of an HTML page, read in the character set that it declares (UTF-8 without one)."""
    from lxml import html

    raw = path.read_bytes()
    encoding = declared_charset(raw)
    if encoding and encoding != "utf-8":
        raw = raw.decode(encoding, "replace").encode("utf-8")
    dom = html.fromstring(raw, parser=html.HTMLParser(encoding="utf-8", no_network=True))
    kinds = defaultdict(list)
    kinds["title"] += [t.text_content() for t in dom.iter("title")]
    for node in dom.xpath("//style|//script|//head|//template|//noscript"):
        node.drop_tree()
    hidden = []
    for el in dom.iter():
        if not isinstance(el.tag, str):
            continue
        style = re.sub(r"\s+", "", (el.get("style") or "").lower())
        if el.get("hidden") is not None or "display:none" in style or "visibility:hidden" in style:
            hidden.append(el)
    for el in hidden:
        if el.getparent() is not None:
            el.drop_tree()
    for el in dom.iter():  # alt text and the titles of elements (tooltips): shown on request
        if not isinstance(el.tag, str):
            continue
        image = el.tag in ("img", "area") or (el.tag == "input" and (el.get("type") or "").lower() == "image")
        if image and (el.get("alt") or "").strip():
            kinds["alt"].append(el.get("alt"))
        if (el.get("title") or "").strip():
            kinds["alt"].append(el.get("title"))
    for select in list(dom.iter("select")):
        options = list(select.iter("option"))
        chosen = [o for o in options if o.get("selected") is not None][:1] or options[:1]
        for o in options:
            if o not in chosen:
                kinds["options"].append(o.text_content())
                o.drop_tree()
    pieces, stack = [], [(dom, False)]
    while stack:
        el, done = stack.pop()
        block = isinstance(el.tag, str) and el.tag in BLOCKS
        if done:
            pieces.append("\n" if block else "")
            pieces.append(el.tail or "")
            continue
        stack.append((el, True))
        if not isinstance(el.tag, str):
            continue
        pieces.append("\n" if block else "")
        if el.tag == "input" and (el.get("type") or "").lower() in ("submit", "button", "reset"):
            pieces.append(f" {el.get('value') or ''} ")
        pieces.append(el.text or "")
        stack.extend((c, False) for c in reversed(el))
    kinds["body"].append("".join(pieces))
    return kinds


def seen_pdf():
    """The rule of the words a person sees in a PDF (seen_pdf.py), loaded by its path."""
    if "claims_seen_pdf" not in sys.modules:
        spec = importlib.util.spec_from_file_location("claims_seen_pdf", HERE / "seen_pdf.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["claims_seen_pdf"] = module
        spec.loader.exec_module(module)
    return sys.modules["claims_seen_pdf"]


def pdf_places(path, scratch):
    """Every word of a PDF where pdftotext puts it, with the reason it is not seen (seen_pdf.places)."""
    return seen_pdf().places(path, scratch, words)


def pdf(path, reference, scratch):
    """The kinds of a PDF: the old reference as it stands, the tokens nobody sees, those of the later copies of
    running heads and feet and the halves of the divided words, one word a line; with the unseen tokens by reason."""
    kinds, left = {"text": [reference], "unseen": [], "copies": []}, Counter()
    kinds["divided"] = [" ".join(pair) for pair in seen_pdf().divided(path, words)]
    for page_places in pdf_places(path, scratch):
        for place in page_places:
            if place["unseen"]:
                kinds["unseen"].append(" ".join(place["unseen"]))
                left[place["reason"] or "second paint"] += len(place["unseen"])
            if place["copies"]:
                kinds["copies"].append(" ".join(place["copies"]))
    return kinds, left


def added(path, fmt, kinds, scratch):
    """The kinds that rules 17 to 19 of CONDITIONS-040.md add to a reference made before them, {kind: text}: nothing else
    of the reference changes. Of a PDF, Poppler's words alone say it, unless a word of a later copy is also among the
    unseen ones: then the whole rule of the seen words is run again to tell which copy nobody sees."""
    more = {}
    if fmt == "pptx":
        with zipfile.ZipFile(path) as z:
            more["covered"] = pptx(z)["covered"]
    elif fmt == "pdf":
        rule = seen_pdf()
        pages = rule.printed(path)
        if not any(found for _, found, _ in pages) and words(kinds.get("text", "")):
            raise ValueError("Poppler finds no word in a file whose reference has some")
        later = rule.later_copies(pages, words)
        lines = [
            " ".join(words(found[j][4])) for (_, found, _), again in zip(pages, later) for j in sorted(again)
        ]
        if set(words(kinds.get("unseen", ""))) & set(words("\n".join(lines))):
            lines = [" ".join(w["copies"]) for page in pdf_places(path, scratch) for w in page if w["copies"]]
        more = {"copies": lines, "divided": [" ".join(pair) for pair in rule.divided(path, words)]}
    return {k: "\n".join(lines) for k, lines in more.items() if "".join(lines).strip()}


def build(job):
    """The reference of one file: (file, format, status, {kind: text}, {reason: count})."""
    path, fmt, scratch, *old = job
    try:
        left = Counter()
        if fmt == "pdf":
            if not old or old[0] is None:
                return path.name, fmt, "no reference", {}, {}
            folder, digest = old[0]
            work = Path(tempfile.mkdtemp(dir=scratch))
            try:
                kinds, left = pdf(path, blob(folder, path.name, digest), work)
            finally:
                shutil.rmtree(work, ignore_errors=True)
        elif fmt == "html":
            kinds = page(path)
        else:
            with zipfile.ZipFile(path) as z:
                if fmt == "docx":
                    kinds = docx(z)
                elif fmt == "pptx":
                    kinds = pptx(z)
                else:
                    kinds, left = workbook(z, path, scratch)
    except subprocess.TimeoutExpired:
        return path.name, fmt, "timeout", {}, {}
    except Exception as exc:  # noqa: BLE001 - a file without a reference is counted, not fatal
        return path.name, fmt, type(exc).__name__, {}, {}
    text = {k: "\n".join(v) for k, v in kinds.items() if "".join(v).strip()}
    unknown = set(text) - set(KINDS[fmt])
    if unknown:
        raise AssertionError(f"kinds outside KINDS: {unknown}")
    return path.name, fmt, "ok", text, dict(left)


NEIGHBOURS = ("compare", "score", "run", "sources")  # what engines/evaluate.py imports by plain names


def words(text, as_032=False):
    """The words of a text by the tokenizer of the rescored rule (rescore.py, rule `every`): markdown_words of
    engines/evaluate.py; `as_032` takes the marks of HTML that it knew when 0.3.2 was counted. It imports compare,
    score, run and sources by their plain names, and other folders of benchmarks/ have modules of those names, which
    one pytest process may hold already: they are set aside while it loads with its own folders first, and given back
    after, with sys.path as it was."""
    if "claims_evaluate" not in sys.modules:
        held = {n: sys.modules.pop(n) for n in NEIGHBOURS if n in sys.modules}
        path = list(sys.path)
        sys.path[:0] = [str(BASE / "engines"), str(BASE / "realworld")]
        os.environ.setdefault("CORPUS", str(BASE))
        try:
            spec = importlib.util.spec_from_file_location("claims_evaluate", BASE / "engines/evaluate.py")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            sys.modules["claims_evaluate"] = module
        finally:
            for n in NEIGHBOURS:
                sys.modules.pop(n, None)
            sys.modules.update(held)
            sys.path[:] = path
    evaluate = sys.modules["claims_evaluate"]
    return evaluate.markdown_words(text, evaluate.TAGS_032 if as_032 else evaluate.TAGS)


READERS = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")


def records(folder):
    """A reader's recorded runs by file (benchmark output/<reader>/worker-*.jsonl)."""
    rows = {}
    for path in sorted(Path(folder).glob("worker-*.jsonl")):
        for r in map(json.loads, path.read_text().splitlines()):
            rows[r["file"]] = r
    return rows


def blob(folder, name, digest):
    """An output kept as <name>.z, checked against its hash."""
    raw = zlib.decompress((Path(folder) / (name + ".z")).read_bytes())
    if hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError(f"corrupt output {name}")
    return raw.decode()


def trigrams(tokens):
    return Counter(zip(tokens, tokens[1:], tokens[2:], strict=False))


def measure(tokens, fmt, rendered, lines=None, old=False, as_032=False):
    """The measures of one reader's words against one file's reference, its kinds already in words; `lines` gives
    the words of each line of the kinds in LINE_ORDER, whose trigrams stay within a line. The tokens of an unseen kind
    leave the main kinds, which then have no places and no reading order; `old` keeps them, as the old reference
    has them. The tokens of an exempt kind leave the main kinds and are neutral, and a word that a kind of halves
    knows counts as its two halves; `as_032` does neither, by the rules of 0.3.2."""
    roles = KINDS[fmt]
    main = [t for k, role in roles.items() if role == MAIN for t in tokens.get(k, [])]
    shown = Counter(t for k, role in roles.items() if role in (MAIN, OWN) for t in tokens.get(k, []))
    # The files inside a document: neutral since rule 24, not by the first rule and not by the rules of 0.3.2.
    kinds = [k for k, role in roles.items() if role == NEUTRAL and not (k == INSIDE and (old or as_032))]
    neutral = Counter(t for k in kinds for t in tokens.get(k, []))
    unseen = UNSEEN in roles.values() and not old
    gone = (
        Counter(t for k, role in roles.items() if role == UNSEEN for t in tokens.get(k, []))
        if unseen
        else Counter()
    )
    free = Counter() if old or as_032 else exempt_tokens(tokens, fmt)
    neutral += free
    whole, found = Counter(main) - free, Counter(rendered)
    expected, shown = whole - gone, shown - free - gone
    if not (old or as_032):
        found = halved(found, tokens, fmt, expected)
    grams = Counter()
    for k, role in roles.items():
        if unseen:
            break
        if role == MAIN and lines is not None and k in lines:
            for line in lines[k]:
                grams.update(trigrams(line))
        elif role == MAIN:
            grams.update(trigrams(tokens.get(k, [])))
        elif role == EXEMPT and free:
            grams -= trigrams(tokens.get(k, []))
    numbers = Counter({t: n for t, n in expected.items() if t.isascii() and t.isdigit() and len(t) > 1})
    excused = ((found - shown) & neutral).total()
    reported = found.total() - excused
    hits, true, ordered = (
        (expected & found).total(),
        (shown & found).total(),
        (grams & trigrams(rendered)).total(),
    )
    row = {
        "expected": expected.total(),
        "reported": reported,
        "excused": excused,
        "matched": hits,
        "shown_matched": true,
        "order_expected": grams.total(),
        "order_matched": ordered,
        "number_expected": numbers.total(),
        "number_matched": (numbers & found).total(),
        "recall": round(hits / expected.total(), 8) if expected else "",
        "precision": round(true / reported, 8) if reported else 0,
        "order_recall": round(ordered / grams.total(), 8) if grams else "",
    }
    if UNSEEN in roles.values():
        row["unseen_printed"] = (whole & found).total() - hits if unseen else ""
    for k, role in roles.items():
        if role == OWN:
            own = Counter(tokens.get(k, []))
            row[f"{k}_expected"] = own.total()
            row[f"{k}_matched"] = (own & found).total()
    return row


def halved(found, tokens, fmt, expected):
    """The words of a text, those that it joins over the end of a line counted as their two halves (rule 19 of
    CONDITIONS-040.md): as often as the pages divide the word, as far as the text lacks a half, and only where it has
    the joined word more often than the pages show it in one piece. A text with the two halves stays as it is."""
    found = Counter(found)
    for halves in (tokens.get(k, []) for k, role in KINDS[fmt].items() if role == HALVES):
        for (a, b), n in Counter(zip(halves[::2], halves[1::2])).items():
            lacking = max(expected[a] - found[a], expected[b] - found[b])
            n = min(n, found[a + b] - expected[a + b], lacking)
            if n > 0:
                found[a + b] -= n
                found[a] += n
                found[b] += n
    return found


def exempt_tokens(tokens, fmt):
    """The tokens of the exempt kinds of a file's reference."""
    return Counter(t for k, role in KINDS[fmt].items() if role == EXEMPT for t in tokens.get(k, []))


def score_file(job):
    """Every reader on one file: [row]; none when the reference has no main words, or when nobody sees one of them
    (an empty reference, as for a file without words)."""
    name, fmt, path, outputs, *options = job
    old, as_032 = (bool(o) for o in (*options, False, False)[:2])
    reference = json.loads(zlib.decompress(Path(path).read_bytes()))
    tokens = {k: words(text, as_032) for k, text in reference["kinds"].items()}
    roles = KINDS[fmt]
    if not any(tokens.get(k) for k, role in roles.items() if role == MAIN):
        return []
    if not old:
        main = Counter(t for k, role in roles.items() if role == MAIN for t in tokens.get(k, []))
        gone = Counter(t for k, role in roles.items() if role == UNSEEN for t in tokens.get(k, []))
        gone += Counter() if as_032 else exempt_tokens(tokens, fmt)
        if not main - gone:
            return []
    lines = {
        k: [words(line, as_032) for line in text.split("\n")]
        for k, text in reference["kinds"].items()
        if k in LINE_ORDER
    }
    return [
        {
            "file": name,
            "format": fmt,
            "engine": engine,
            **measure(
                tokens, fmt, words(blob(folder, name, digest), as_032) if digest else [], lines, old, as_032
            ),
        }
        for engine, (folder, digest) in outputs.items()
    ]


def summary(rows):
    """Per reader and format: the means over files of words kept, words not invented and reading order, the numbers
    kept summed, and for a kind of its own the mean of its words kept over the files that have it."""
    groups = defaultdict(list)
    for r in rows:
        groups[r["engine"], r["format"]].append(r)
    out = []
    for (engine, fmt), part in sorted(groups.items()):
        ordered = [float(r["order_recall"]) for r in part if r["order_recall"] != ""]
        row = {
            "engine": engine,
            "format": fmt,
            "files": len(part),
            "recall": round(sum(float(r["recall"]) for r in part) / len(part), 6),
            "precision": round(sum(float(r["precision"]) for r in part) / len(part), 6),
            "order_recall": round(sum(ordered) / len(ordered), 6) if ordered else "",
            "number_matched": sum(r["number_matched"] for r in part),
            "number_expected": sum(r["number_expected"] for r in part),
            "excused": sum(r["excused"] for r in part),
        }
        if any(r.get("unseen_printed", "") != "" for r in part):
            row["unseen_printed"] = sum(r["unseen_printed"] or 0 for r in part)
        for k, role in KINDS[fmt].items():
            if role == OWN:
                having = [r for r in part if r.get(f"{k}_expected")]
                row[f"{k}_files"] = len(having)
                row[f"{k}_recall"] = (
                    round(sum(r[f"{k}_matched"] / r[f"{k}_expected"] for r in having) / len(having), 6)
                    if having
                    else ""
                )
        out.append(row)
    return out


def write_csv(path, rows):
    fields = list(dict.fromkeys(k for r in rows for k in r))
    with path.open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fields, lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def made_by(folder):
    """What made a folder of references (refs.json, written by refs): the rule (seen.py, or seen_first.py for the first
    version), the split and the formats."""
    path = folder / "refs.json"
    if not path.exists():
        raise SystemExit(f"{folder} does not say which rule and split made it: make its references again")
    return json.loads(path.read_text())


def joined_split(splits):
    """The split of several folders of references: their one split, or every file where the development files' and
    the held-out files' references come together (the held-out ones made before the frozen head)."""
    splits = set(splits)
    if splits == {"dev", "held"}:
        return "all"
    if len(splits) != 1 or splits == {"held"}:
        raise SystemExit(f"The folders of references cover other splits: {sorted(splits)}")
    return splits.pop()


def scored(jobs, parts):
    """The files that a score has rows for, in the jobs' order: a file whose reference is empty gets none
    (score_file()), and the record names the files of the rows."""
    return [job[0] for job, part in zip(jobs, parts) if part]


def score(a, data):
    """Every reader's output against the references of the folders `a.refs`; OUT/identity.json says what from."""
    import identity

    with (a.doctwill / "documents.csv").open(newline="", encoding="utf-8") as f:
        ours = {r["file"]: r for r in csv.DictReader(f)}
    made = {folder: made_by(folder) for folder in a.refs}
    split = joined_split(m["split"] for m in made.values())
    references = defaultdict(list)  # (format, rule) -> lines of (file, hash of its reference)
    recorded = {e: records(data / "output" / e) for e in READERS}
    jobs, missing = [], Counter()
    for folder in a.refs:
        with (folder / "references.csv").open(newline="", encoding="utf-8") as f:
            for ref in csv.DictReader(f):
                name, fmt = ref["file"], ref["format"]
                if ref["status"] != "ok":
                    missing[fmt] += 1
                    continue
                if name not in ours:
                    raise SystemExit(f"{a.doctwill} did not read {name}")
                outputs = {}
                for e in READERS:
                    r = recorded[e].get(name)
                    if r is None or r.get("status") == "not_applicable":
                        continue
                    outputs[e] = (data / "output" / e, r["sha"] if r.get("status") == "ok" else "")
                mine = ours[name]
                outputs["doctwill"] = (
                    a.doctwill / "text",
                    mine["output_sha256"] if mine["status"] == "ok" else "",
                )
                path = folder / "refs" / (name + ".json.z")
                rule = "old reference" if a.first and fmt == "pdf" else made[folder]["rule"]
                references[fmt, rule].append(f"{name}\t{identity.sha256(path)}")
                jobs.append((name, fmt, path, outputs, a.first, a.as_032))
    with ProcessPoolExecutor(a.jobs) as pool:
        parts = list(pool.map(score_file, jobs, chunksize=4))
    rows = [row for part in parts for row in part]
    files = scored(jobs, parts)
    a.out.mkdir(parents=True, exist_ok=True)
    write_csv(a.out / "files.csv", rows)
    write_csv(a.out / "formats.csv", summary(rows))
    (a.out / "missing.json").write_text(json.dumps({"no_reference": dict(missing)}, indent=1) + "\n")
    identity.write(
        a.out,
        "seen.py",
        split,
        files,
        corpus=identity.sha256(data / "corpus/manifest.jsonl"),
        texts=identity.texts(data / "output"),
        doctwill=identity.build(a.doctwill),
        references={  # one hash for the references of each format by each rule
            f"seen reference of {fmt} ({rule})": hashlib.sha256("\n".join(sorted(lines)).encode()).hexdigest()
            for (fmt, rule), lines in sorted(references.items())
        },
        rows="files.csv",
        checks={
            "no_reference": dict(missing),
            "empty_reference": len(jobs) - len(files),
            "rules": "0.3.2" if a.as_032 else "0.4.0",
        },
    )
    print(
        f"{len(files)} files scored, {len(jobs) - len(files)} with an empty reference, {sum(missing.values())} "
        f"without a reference {dict(missing)}"
    )


def add_file(job):
    """One stored reference with the kinds of rules 17 to 19 added(): (file, status, {kind: its words})."""
    path, fmt, source, target, scratch = job
    record = json.loads(zlib.decompress(source.read_bytes()))
    work = Path(tempfile.mkdtemp(dir=scratch))
    try:
        more = added(path, fmt, record["kinds"], work)
    except Exception as exc:  # noqa: BLE001 - the reference stays as it was, and the caller counts it
        shutil.copyfile(source, target)
        return path.name, type(exc).__name__, {}
    finally:
        shutil.rmtree(work, ignore_errors=True)
    record["kinds"] |= more
    target.write_bytes(zlib.compress(json.dumps(record).encode(), 6))
    return path.name, "ok", {k: len(words(v)) for k, v in more.items()}


def add(a, data):
    """The references of the folder `a.refs` with the kinds of rules 17 to 19 in `a.out`: PPTX and PDF files get them
    from the files themselves, those of the other formats are copied."""
    [folder] = a.refs
    made = made_by(folder)
    with (folder / "references.csv").open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    (a.out / "refs").mkdir(parents=True)
    scratch = a.out / "scratch"
    scratch.mkdir()
    jobs = []
    for r in rows:
        if r["status"] != "ok":
            continue
        name = r["file"] + ".json.z"
        if r["format"] in ("pptx", "pdf"):
            file = data / "corpus/files" / r["file"]
            jobs.append((file, r["format"], folder / "refs" / name, a.out / "refs" / name, scratch))
        else:
            shutil.copyfile(folder / "refs" / name, a.out / "refs" / name)
    with ProcessPoolExecutor(a.jobs) as pool:
        done = {name: (status, counts) for name, status, counts in pool.map(add_file, jobs)}
    shutil.rmtree(scratch, ignore_errors=True)
    kinds = sorted(k for f in ("pptx", "pdf") for k, role in KINDS[f].items() if role in (EXEMPT, HALVES))
    write_csv(
        a.out / "references.csv",
        [r | {f"words_{k}": done.get(r["file"], ("", {}))[1].get(k, "") for k in kinds} for r in rows],
    )
    status = dict(Counter(status for status, _ in done.values()))
    (a.out / "refs.json").write_text(json.dumps(made | {"added": {"kinds": kinds, "files": status}}) + "\n")
    if (folder / "cut.json").exists():
        shutil.copyfile(folder / "cut.json", a.out / "cut.json")
    print(f"{len(rows)} references, {len(jobs)} of PPTX and PDF files read again: {status}")


def interleaved(rows, word, formats):
    """The files in an order that a stop at any time leaves fair (decided on 17 December 2026, for the references of
    the held-out files made before the frozen head): each format's files sorted by the SHA-256 of `word:name`, and the
    formats taken in turn, one file each, in the order of `formats`. The rows of references.csv come in this order, so
    whatever is written of a format is the beginning of its own order."""
    by = {
        fmt: sorted(
            (r for r in rows if r["format"] == fmt),
            key=lambda r: hashlib.sha256(f"{word}:{r['file']}".encode()).hexdigest(),
        )
        for fmt in formats
    }
    out = []
    for i in range(max((len(v) for v in by.values()), default=0)):
        out += [v[i] for v in by.values() if i < len(v)]
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    refs = sub.add_parser("refs", help="the reference of every file of the split")
    refs.add_argument("out", type=Path)
    refs.add_argument("--split", choices=("dev", "held", "all"), default="dev")
    refs.add_argument("--formats", nargs="+", choices=FORMATS, default=list(FORMATS))
    refs.add_argument(
        "--order",
        help="a fixed word: the files in the order of interleaved(), so that a stop leaves the beginning of each "
        "format's order (the held-out files before the frozen head)",
    )
    refs.add_argument("--jobs", type=int, default=4)
    more = sub.add_parser("add", help="the kinds of rules 17 to 19 added to references made before them")
    more.add_argument("out", type=Path)
    more.add_argument("--refs", type=Path, nargs=1, required=True, help="a folder written by refs")
    more.add_argument("--jobs", type=int, default=4)
    scoring = sub.add_parser("score", help="every reader's output against the references")
    scoring.add_argument("out", type=Path)
    scoring.add_argument("--refs", type=Path, nargs="+", required=True, help="folders written by refs")
    scoring.add_argument("--doctwill", type=Path, required=True, help="read.py run: documents.csv and text/")
    scoring.add_argument("--jobs", type=int, default=4)
    scoring.add_argument(
        "--first",
        action="store_true",
        help="score PDF against the old reference as it stands, the first version",
    )
    scoring.add_argument(
        "--as-032",
        action="store_true",
        help="count by the rules of 0.3.2, without rules 16 to 19 of CONDITIONS-040.md",
    )
    a = p.parse_args()
    if a.command == "refs" and {"xlsx", "xlsm"} & set(a.formats):
        need_locale()
    sys.path[:0] = [str(BASE)]
    from local_data import root

    data = root() / "benchmark-0.2.0.dev7"
    if a.command in ("score", "add"):
        return score(a, data) if a.command == "score" else add(a, data)
    manifest = [json.loads(s) for s in (data / "corpus/manifest.jsonl").read_text().split("\n") if s.strip()]
    chosen = [
        r
        for r in manifest
        if r["format"] in a.formats and (a.split == "all" or (r["sha256"][0] in DEV) == (a.split == "dev"))
    ]
    if a.order:
        chosen = interleaved(chosen, a.order, a.formats)
    (a.out / "refs").mkdir(parents=True, exist_ok=True)
    (a.out / "refs.json").write_text(
        json.dumps(
            {
                "rule": Path(sys.argv[0]).name,
                "split": a.split,
                "formats": list(a.formats),
                "order": a.order,
                "files": len(chosen),
                "per_format": dict(Counter(r["format"] for r in chosen)),
            }
        )
        + "\n"
    )
    scratch = a.out / "scratch"
    scratch.mkdir(exist_ok=True)
    old = {}
    if "pdf" in a.formats:  # the old reference of each PDF, from which the words nobody sees leave
        with (data / "refs/references.csv").open(newline="", encoding="utf-8") as f:
            old = {
                r["file"]: (data / "refs", r["hash"])
                for r in csv.DictReader(f)
                if r["reference"] == "ok" and r["hash"]
            }
    jobs = [
        (
            data / "corpus/files" / r["file"],
            r["format"],
            scratch,
            old.get(r["file"]) if r["format"] == "pdf" else None,
        )
        for r in chosen
    ]
    every_kind = sorted({k for f in a.formats for k in KINDS[f]})
    reasons = seen_pdf().REASONS if "pdf" in a.formats else ()
    fields = [
        "file",
        "format",
        "status",
        *(f"words_{k}" for k in every_kind),
        *(f"left_{k}" for k in LEFT_OUT),
        *(f"unseen_{k.replace(' ', '_')}" for k in reasons),
    ]
    with (a.out / "references.csv").open("w", newline="") as f, ProcessPoolExecutor(a.jobs) as pool:
        w = csv.DictWriter(f, fields, lineterminator="\n")
        w.writeheader()
        for name, fmt, status, text, left in pool.map(build, jobs, chunksize=1):
            if status == "ok":
                record = {"format": fmt, "kinds": text, "left_out": left}
                (a.out / "refs" / (name + ".json.z")).write_bytes(
                    zlib.compress(json.dumps(record).encode(), 6)
                )
            prefix = "unseen_" if fmt == "pdf" else "left_"
            w.writerow(
                {"file": name, "format": fmt, "status": status}
                | {f"words_{k}": len(words(v)) for k, v in text.items()}
                | {prefix + k.replace(" ", "_"): n for k, n in left.items()}
            )
            f.flush()
    shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()
