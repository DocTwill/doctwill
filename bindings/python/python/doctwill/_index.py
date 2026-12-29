"""What an encoder reads for one evidence packet. The packet's own text is never edited here."""

from __future__ import annotations

import re
from itertools import groupby

from ._native import (
    _costly_signs,
    _held_signs,
    _plain_index_rows,
    _plain_index_text,
    _released_signs,
    _typed_scripts,
    _typed_signs,
    count_tokens,
    index_rows,
    index_text,
)

# Two spaces keep a cell boundary for encoders that read spacing, and cost the others nothing.
GAP = "  "
# Marks in these are syntax or data. A worksheet row names its values (`Load: 44 | Cost: 9`), and
# there a pipe did no measurable harm.
LITERAL = {"code", "procedure", "control", "formula", "record", "row", "rule", "note", "workbook"}
# In these `<sup>` is what the file says. In a note it is the look of a letter.
CODED = LITERAL - {"note"}
# These hold what a sheet shows beside its values. There `²` is a raised 2 as anywhere else, and in code it is a character.
_SAID = {"control", "record", "row", "rule", "workbook"}
_TABLE = {"table", "table_header", "table_row", "grid"}
# A small one of these shares its passage with the text beside it (`_beside`).
FIGURES = frozenset({"table", "chart"})
_ADDRESS = re.compile(r"(?:^|(?<= ))R[1-9]\d*C[1-9]\d*(?::R[1-9]\d*C[1-9]\d*)?=", re.MULTILINE)
# A link target is where a click leads, not a word of the passage: `[label](https://...)` keeps its label, and
# its title where that says more. The target is told by how it begins, since text can hold brackets of its own, or
# by the ending of a file, `page.html`. In a template a name in braces or between `*|` and `|*` stands for it. One to
# a place in the same file stays. A link without a label, such as an icon's, keeps its target: it is the only word
# there is.
_TARGET = (
    r"\(((?:[A-Za-z][A-Za-z0-9+.-]+:|\.{0,2}/|\?|\{\{|\*\\?\|)(?:[^()\s]|\([^()\s]*\)){0,2048}"
    r"|[^()\s#?]{1,200}\.[A-Za-z]{2,5}(?:[?#](?:[^()\s]|\([^()\s]*\)){0,2048})?)"
    r"(?:\s+\"([^\"\n]*)\")?\)"
)
_LINK = re.compile(r"!?\[([^\[\]\n]*)\]" + _TARGET)
_AFTER = re.compile(r"(?<=\])" + _TARGET)
# The sign of a picture that the caller gets: `![a pump](img-3f9c2a81b04d.png)`. What describes the picture is text.
_PICTURE = re.compile(
    r"(?:^!\[\]\(img-[0-9a-f]{12}\.png\)(?:\n+|\Z))|!\[((?:(?!!\[)[^\n])*?)\]\(img-[0-9a-f]{12}\.png\)",
    re.MULTILINE,
)
_FENCE = re.compile(r"^\s*(```|~~~)")
_SIGNS = re.compile(r"#{1,6} ")
_EMPTY = re.compile(r"\n{2,}")


def heading_text(line: str) -> str:
    """A heading line without the signs of its level."""
    signs = _SIGNS.match(line)
    return line[signs.end() :] if signs else line


def unsigned(text: str, headings) -> str:
    """A text without the signs of the headings in it. They tell a reader how deep a heading stands, and no question asks
    for them. `headings` are the heading lines of the document: another line that starts with such a sign, such as
    `# 3 of 4`, keeps it."""
    if not headings or "# " not in text:
        return text
    parts, done, at = [], 0, 0
    while True:
        end = text.find("\n", at)
        line = text[at:] if end < 0 else text[at:end]
        if line in headings:
            parts.append(text[done:at])
            done = at + len(line) - len(heading_text(line))
        # Most lines begin with a letter.
        at = text.find("\n#", at) + 1
        if not at:
            return "".join([*parts, text[done:]]) if parts else text


def signs(packet: dict) -> set[str]:
    """The heading lines of a stored packet that start with the signs of their level: its index text gives them without."""
    text = packet.get("text") or ""
    if "# " not in text or (not text.startswith("#") and "\n#" not in text):
        return set()
    index = set((packet.get("index_text") or "").split("\n"))
    lines = {line for line in text.split("\n") if _SIGNS.match(line)} - index
    return {line for line in lines if _typed_scripts(heading_text(line)) in index or headed(packet, line)}


def path_line(titles) -> str:
    """The headings above a text as one line. A title that its section says again right below it stands there once."""
    return " › ".join([title for title, _ in groupby(titles)])


def headed(packet: dict, line: str) -> bool:
    """Whether the first line of a passage is the heading line that names its place."""
    path = packet.get("context") or ()
    return bool(path) and heading_text(line) in (path_line(path), *path)


def lettered(packet, text: str) -> str:
    """The packet's text with a drawing's lettering in its index form (`ChunkPacket._lettering`), where `text`
    is that text, and any other text as it is."""
    lettering = getattr(packet, "_lettering", None)
    return lettering if lettering is not None and text == packet.get("text") else text


def figures(packet: dict):
    """The place [start, end) of each table, or of all charts of a slide, in a passage that shows several small tables or
    the text beside one (`_beside`), else nothing. A title of a table can be a table of its own within the place of it."""
    kind = packet.get("kind")
    evidence = packet.get("evidence") or ()
    if kind not in FIGURES or "kind" not in next(iter(evidence), {}):
        return []
    found = []
    for start, end in (e["span"] for e in evidence if e["kind"] == kind and "span" in e):
        if found and (kind == "chart" or start < found[-1][1]):
            found[-1][1] = max(end, found[-1][1])
        else:
            found.append([start, end])
    return found


# The line below the title of a figure that several passages share, for its reader and for the model that gets it.
PART = "Part {} of {} of the same picture"
# A line in bold type and nothing else, as the reader writes the title inside a figure.
BOLD = re.compile(r"\*\*(?:(?!\*\*)[^\n])+\*\*")
# So many short lines between the title and the table of a figure, such as the unit of its values, name its rows too.
_LINES = 3


def named_by(texts, first, short):
    """Those of the texts above a table of a figure that name it: its own title in bold type with the few short lines
    below it, or for the first table of the figure such lines alone."""
    at = next((n for n in reversed(range(len(texts))) if BOLD.fullmatch(texts[n])), None)
    if at is not None and short(texts[at]):
        below = texts[at + 1 :]
        return texts[at:] if len(below) <= _LINES and all(map(short, below)) else [texts[at]]
    return texts if first and at is None and len(texts) <= _LINES and all(map(short, texts)) else []


def _undivided(packet: dict, text: str) -> str:
    """The text without the lines that say which part of a figure it is: nobody asks for these."""
    for figure in packet.get("figures") or ():
        if "parts" in figure:
            line = PART.format(figure["part"], figure["parts"])
            text = "\n".join(own for own in text.split("\n") if own != line)
    return text


def tables_of(packet: dict):
    """What a packet tells about each table that it shows. The data of a record are its own fields, of any names."""
    data = packet.get("data")
    if packet.get("kind") not in {"table", "grid"} or not isinstance(data, dict):
        return []
    return [data, *data.get("further", ())]


def shared(packet: dict):
    """The place [start, end) from the first to the last of these, or None."""
    found = figures(packet)
    return [found[0][0], found[-1][1]] if found else None


def projections(packet: dict):
    """What drops the marks from the prose and from the table rows of a packet's text. The lines of a text file are
    the author's own Markdown, escapes and all. Any other text stands in a packet as its file has it."""
    if next(iter(packet.get("evidence") or ()), {}).get("type") == "lines":
        return index_text, index_rows
    return _plain_index_text, _plain_index_rows


def typed(packet, text):
    """The text of a packet with its raised and lowered figures as people type them. All else stays."""
    kind = packet.get("kind")
    if kind in _SAID:
        return _typed_signs(text)
    return text if kind is None or kind in CODED else _typed_scripts(text)


def typed_to_fit(text, read, fits):
    """What `read` makes of a text for a search when not all of that `fits`: as many characters as there is room for are
    typed, as in `10^2` and `m2`, and the others stay `10²` and `㎡`. None where not even one more fits."""
    found, low, high = None, 0, _costly_signs(text)
    while low < high:
        first = (low + high) // 2
        view = _released_signs(read(_held_signs(text, first)))
        if fits(view):
            found, low = view, first + 1
        else:
            high = first
    return found


def project(packet: dict, text: str) -> str:
    """Drop the marks that only lay out a packet's text. Unknown structure is returned as it is."""
    headings = getattr(packet, "_headings", ())
    text = unsigned(lettered(packet, text), headings)
    prose, rows = projections(packet)
    kind = packet.get("kind")
    # Without a kind, a line of code can look exactly like a table row.
    if kind is None or kind in LITERAL:
        return typed(packet, text)
    if "figures" in packet:
        text = _undivided(packet, text)
    # CAD lettering and object records contain literal text, never Markdown links.
    if kind != "cad":
        text = unlinked(text)
    places = figures(packet)
    if places:
        # The empty lines between a table and its text have no word.
        text = _EMPTY.sub("\n", text)
    if kind not in _TABLE:
        return prose(text)
    if not places:
        return _tabular(packet, text, rows)
    # Text beside a table is no row of it, also where it holds a bar, such as `Report 2024 | page 7`.
    gaps = zip([0, *(end for _, end in places)], [*(start for start, _ in places), None], strict=True)
    told = unlinked(unsigned("".join(packet["text"][a:b] for a, b in gaps), headings))
    parts = []
    for beside, lines in groupby(text.split("\n"), set(told.split("\n")).__contains__):
        part = "\n".join(lines)
        if beside:
            parts.append(prose(part))
        elif part.strip(" |:-\n"):
            parts.append(_tabular(packet, part, rows))
    return "\n".join(parts)


def _tabular(packet, text, rows):
    """The rows of a table without the marks between their cells."""
    # A Markdown row starts with a pipe. The other two table forms never do.
    if not re.search(r"^\|", text, re.MULTILINE):
        if _ADDRESS.search(text):
            return _typed_scripts(_placed(text))
        if "slide" in next(iter(packet.get("evidence", ())), {}):
            return _slide(text) or _typed_scripts(text)
    return rows(text)


def passage(packet: dict) -> str:
    """The stored index text, or the same view of a packet that had no room to repeat itself."""
    if packet.get("index_text"):
        return pictured(packet["index_text"], packet)
    text = pictured(packet["text"], packet)
    plain = project(packet, text)
    if plain == text:
        return plain
    # Spacing can cost a tokenizer slightly more than the pipe it replaces.
    text = typed(packet, text)
    return plain if count_tokens(plain) <= count_tokens(text) else text


def table(packet: dict, header: str, lines: list[str]) -> tuple[str, list[str]]:
    """The column names of a Markdown table, if it has any, and the lines that follow them."""
    text = "\n".join([header, "| --- |", *lines])
    plain = project(packet, text)
    if plain == text:
        return header, lines
    body = plain.split("\n")
    return (body[0], body[1:]) if re.search(r"\w", header) else ("", body)


def pictured(text, packet=None):
    """Remove generated picture ids. Code, drawing objects and records carry literal strings."""
    if "](img-" not in text or packet and packet.get("kind") in {"cad", "code", "record"}:
        return text
    return _PICTURE.sub(lambda sign: sign[1] or "", text)


def unlinked(text):
    """Links without their targets, outside fenced code. A label of its own brackets loses them too."""
    if "](" not in text:
        return text
    text = pictured(text)
    lines, code = text.split("\n"), False
    for i, line in enumerate(lines):
        if _FENCE.match(line):
            code = not code
        elif not code and "](" in line:
            line = _LINK.sub(_label, line)
            if "](" in line:
                # A link can hold a picture.
                line = _AFTER.sub(
                    lambda target: _title("", target[2]) + _apart(target), _LINK.sub(_label, line)
                )
            lines[i] = line
    return "\n".join(lines)


def _label(link):
    label = link[1] if link[1].strip() else link[2]
    return label + _title(label, link[3]) + _apart(link)


def _title(label, title):
    """The title of a link behind its label, unless the label holds it."""
    words = " ".join((title or "").split())
    return f' "{words}"' if words and words.casefold() not in " ".join(label.split()).casefold() else ""


def _apart(link):
    """The entries of a menu can follow each other without a space, and only their brackets part their words."""
    return " " if link.string.startswith(("[", "!["), link.end()) else ""


def _placed(text):
    """The rows of a table with merged cells, which its passages write as `Load R3C2=44 | Cost R3C3=9`: the names and
    values only, `Load 44  Cost 9`. An address tells where a cell stands. No question asks for it, and all addresses
    together are a third of such a text. An empty cell tells nothing. A pipe inside a value stays."""
    lines = []
    for line in text.split("\n"):
        fields = []
        for part in line.split(" | "):
            place = _ADDRESS.search(part)
            if place or not fields:
                a, b = place.span() if place else (0, 0)
                fields.append([part[:a], part[b:]])
            else:
                fields[-1][1] += " | " + part
        shown = [name + value for name, value in fields if value.strip()]
        if shown or not line:
            lines.append(GAP.join(shown))
    return "\n".join(lines)


def _slide(text):
    """Slide tables join raw cells with a pipe. Trust it only if every row has the same width."""
    rows = [line.split(" | ") for line in text.split("\n")]
    if len({len(row) for row in rows if len(row) > 1}) != 1 or sum(len(row) > 1 for row in rows) < 2:
        return _plain_index_text(text)
    return _typed_scripts(
        "\n".join(filter(None, (GAP.join(cell for cell in row if cell.strip()) for row in rows)))
    )
