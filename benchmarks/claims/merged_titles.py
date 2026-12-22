"""The generous reading of titles: rule 15 of CONDITIONS-032.md, the paragraph of 23 December.

merged_cells.py does not count a heading that an output writes in a line of its own above a table, because the line does not
say over which columns it stood. `generous()` rewrites an output so that the same program reads it the other way: such a
line covers every column of the table. It becomes a row of the table that holds its text in each of them. This holds for

- the last lines of text above a table, up to three (empty lines, remarks and pictures do not count),
- a table that holds a single text, for the next table,
- the title of a passage of ingest() (`Report!A3:F7 › Applicant`), and a line of its own between the rows of a worksheet.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from merged_cells import BAR, SHEET, bars, html_tables

NOTE = re.compile(r"\s*(?:<!--.*?-->|!\[[^\]]*\]\([^)]*\))?\s*")
TABLE = re.compile(r"<(/?)table\b[^>]*(?<!/)>", re.IGNORECASE)
TAG = re.compile(r"<[^>]+>")
LINES, LONG = 3, 400  # so many lines above a table; a longer one is a paragraph


def titles(lines):
    """The last lines of text of these, without the marks of a heading; a line with a bar ends the search."""
    out = []
    for line in reversed(lines):
        if NOTE.fullmatch(line):
            continue
        if "|" in line or len(out) == LINES or len(line) > LONG:
            break
        out.append(line.strip().strip("#*_ ").strip())
    return [x for x in reversed(out) if x]


def row(text, width):
    return " | ".join([text] * width)


def outermost(text):
    """(start, end) of each table of the text that stands in no other one."""
    depth = start = 0
    for m in TABLE.finditer(text):
        if not m.group(1):
            if not depth:
                start = m.start()
            depth += 1
        elif depth:
            depth -= 1
            if not depth:
                yield start, m.end()


def over(text):
    """An output in Markdown, with HTML tables or pipe tables."""
    out, above, at = [], [], 0

    def lines(part):
        nonlocal above
        found, i = part.split("\n"), 0
        while i < len(found):
            end = i
            if found[i].lstrip().startswith("|"):
                while end < len(found) and "|" in found[end]:
                    end += 1
                width = max(len(bars(x)) for x in found[i:end])
                out.extend(f"| {row(x, width)} |" for x in titles(above))
                above = []
            else:
                end += 1
                above.append(found[i])
            out.extend(found[i:end])
            i = end

    for start, end in outermost(text):
        lines(text[at:start])
        table, at = text[start:end], end
        inside, width = table.index(">") + 1, html_tables(table)[0][-1].width
        rows = "".join("<tr>" + f"<td>{x}</td>" * width + "</tr>" for x in titles(above))
        out.append(table[:inside] + rows + table[inside:])
        texts = [x for x in TAG.split(table) if x.strip()]
        above = [texts[0].replace("\n", " ")] if len(texts) == 1 else []
    lines(text[at:])
    return "\n".join(out)


def passage(text, kind=None):
    if kind == "table":
        return over(text)
    if kind not in (None, "row"):
        return text  # words about a workbook, no table
    blocks = []
    for block in re.split(r"\n\s*\n", text):
        lines = block.split("\n")
        place, above = [], []
        if SHEET.fullmatch(lines[0].strip()):
            place, lines = lines[:1], lines[1:]
            above = place[0].split(" \u203a ")[1:]
        width = max((len(BAR.split(x)) for x in lines), default=1)
        if width > 1:
            place += [row(x.replace("|", "\\|"), width) for x in above]
            alone = (bool(x.strip()) and ": " not in x and len(BAR.split(x)) == 1 for x in lines)
            lines = [row(x, width) if one else x for x, one in zip(lines, alone, strict=True)]
        blocks.append("\n".join([*place, *lines]))
    return "\n\n".join(blocks)


def generous(body, form="markdown"):
    """The output in the generous reading; tables as data have no lines above them and stay as they are."""
    if form == "structured":
        return body
    if form == "passages":
        found = json.loads(body)
        return json.dumps([passage(p) if isinstance(p, str) else [p[0], passage(p[1], p[0])] for p in found])
    return over(body)
