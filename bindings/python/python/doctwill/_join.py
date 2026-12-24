"""Join neighbouring passages of one area while they fit, so that no heading, line or table row stands alone.

A joined passage cites every block of its parts once, in order. Only context that the chunker repeated at
the start of a part is left out when the passage carries it already: the heading path of the same section,
or the heading and header of the same table and the titles above its rows. A part that only draws a rule, such
as a line of asterisks between two pages, is left out, so that it does not cut the passages around it. A writer
draws rules with white space, punctuation and the ASCII signs = ~ + | ^ and the grave accent; every other sign
is text, such as Braille, mathematics, emoji, ratings, ballot boxes, currency and music, and stays. No document
loses all its parts so, and no heading: a rule under a heading goes only where another part of its section shows
it.

A title that the document does not mark as a heading, such as a bold line, starts the next passage where the text
that it announces does not fit into this one.
"""

from __future__ import annotations

import re
import unicodedata

from ._beside import beside, cut, headless, paragraphs, stands, titles
from ._figures import moved
from ._index import _ADDRESS, heading_text, path_line
from ._line_budget import LineBudget
from ._merged import title_lines
from ._native import count_tokens
from ._units import _announces

# One passage of these kinds is one addressable unit with its own citation: a worksheet row, grid or
# sheet, a formula, a JSON record, a procedure, a form control or a drawing element. The notes on the cells of a
# sheet have a passage of their own, too.
_ALONE = frozenset(
    {
        "row",
        "grid",
        "sheet",
        "formula",
        "record",
        "procedure",
        "control",
        "cad",
        "video",
        "audio",
        "media",
        "note",
    }
)
# These join only parts of themselves.
_WHOLE = frozenset({"table", "chart", "image"})
_RULE = re.compile(r"\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?")
# A letter that no cell address holds: a quick look that spares nearly every table the search for addresses.
_WORD = re.compile(r"[^\W\d_RC]")
# Signs of ASCII that draw rules besides punctuation: = ~ + | ^ `.
_DRAWING = frozenset("=~+|^`")


def join(graph, chunks, max_size, measure):
    """Join each chunk to the passage before while both belong to one area and their text fits max_size. A small
    table takes the text beside it first (`_beside`)."""
    if len(chunks) < 2:
        # Most small files are one passage.
        for chunk in chunks:
            chunk.index = 0
        return chunks
    from .layout import LayoutChunk

    lookup = {b.id: b for b in graph.blocks}
    parts = []
    for chunk in chunks:
        area = _area(lookup, chunk)
        head = _head(lookup, chunk)
        body = headless(chunk.text, head)
        if area is not None and area[0] == "part" and not _WORD.search(body):
            # An empty table with merged cells says no more than one that is only drawn.
            body = _ADDRESS.sub("", body)
        parts.append((chunk, area, head, area is not None and _drawn(body)))
    # A rule goes, unless the document has nothing else.
    if all(rule for *_, rule in parts):
        parts = [(chunk, area, head, False) for chunk, area, head, _ in parts]
    # A rule under a heading, such as a dash that is a section's only line, would take the heading with it: it
    # goes only where another part of its section shows that heading, so that no passage loses a line that the
    # document shows.
    shown = {(chunk.parent, head) for chunk, _, head, rule in parts if head is not None and not rule}
    parts = [
        (chunk, area, head)
        for chunk, area, head, rule in parts
        if not (rule and (head is None or (chunk.parent, head) in shown))
    ]
    # Retain the first chunk as received. A second chunk opens private
    # lists for the join, so later extensions need no more prefix copies.
    out, lines, told = [], [], set()
    # The places of the figures in the passage, and the number of its characters.
    figures, long = [], 0
    # The heading line of the last part, its slide and its last block: each slide begins with its title, below an empty
    # line.
    area_of_last = previous = named = None
    budget = LineBudget(measure, max_size)

    def finish():
        if len(lines) > 1:
            first = out[-1]
            text = "\n".join(lines)
            shown = figures or None
            out[-1] = LayoutChunk(
                text,
                ids,
                sources,
                first.parent,
                first.index,
                rows=rows,
                columns=columns,
                figures=shown,
                _slices=slices or None,
            )

    parts = _titled(beside(parts, lookup, max_size, measure), lookup)
    for n, (chunk, area, head, announced) in enumerate(parts):
        last = head, chunk.sources[-1].get("slide"), chunk.block_ids[-1]
        if _same(area, area_of_last):
            if named is None:
                named = _last_names(lines[0]) if area[0] == "part" else ""
            slide = chunk.sources[0].get("slide")
            start = head, slide, chunk.block_ids[0]
            same_head = stands(lookup, previous, start) and head
            extra = _rest(chunk.text, area, lines[0], same_head, told, named, chunk._above)
            if slide != previous[1]:
                extra = f"\n{extra}"
            # Titles leave the passage where the text below them fits below them, but not here.
            text = ""
            if announced:
                below, _, line, _ = parts[n + 1]
                start = line, last[1], below.block_ids[0]
                text = _rest(below.text, area, "", stands(lookup, last, start) and head, told)
            leaves = (
                announced
                and measure(f"{chunk.text}\n{text}") <= max_size
                and measure("\n".join([*lines, extra, text])) > max_size
            )
            if not leaves and budget.fits(lines, extra):
                if len(lines) == 1:
                    first = out[-1]
                    ids, sources = list(first.block_ids), list(first.sources)
                    seen = set(ids)
                    rows, columns = first.rows, first.columns
                    slices = {k: list(v) for k, v in (first._slices or {}).items()}
                lines.append(extra)
                long += 1 + len(extra)
                figures += moved(chunk.figures, long - len(chunk.text))
                if area[0] == "part":
                    told.update(title_lines(extra))
                    named = _last_names(extra) or named
                for key, source in zip(chunk.block_ids, chunk.sources, strict=True):
                    if key not in seen:
                        seen.add(key)
                        ids.append(key)
                        sources.append(source)
                if rows and chunk.rows:
                    # Each column group can start at the header again. A group
                    # with only headings must not shorten the range already cited.
                    key = chunk.block_ids[0]
                    if key in slices or chunk._slices:
                        regions = slices.setdefault(key, [(rows, columns)])
                        regions.extend((chunk._slices or {}).get(key) or [(chunk.rows, chunk.columns)])
                    here, following = sources[0], chunk.sources[0]
                    if "last_row" in following and "last_row" in here:
                        sources[0] = {
                            **here,
                            "row": min(here["row"], following["row"]),
                            "last_row": max(here["last_row"], following["last_row"]),
                        }
                    elif "last_row" in following:
                        sources[0] = {**here, "last_row": following["last_row"]}
                    rows = min(rows[0], chunk.rows[0]), max(rows[1], chunk.rows[1])
                    columns = _both(columns, chunk.columns)
                else:
                    rows = None
                previous = last
                continue
        finish()
        out.append(chunk)
        area_of_last, previous = area, last
        lines, figures, long = [chunk.text], list(chunk.figures or ()), len(chunk.text)
        told = set(title_lines(chunk.text)) if area and area[0] == "part" else set()
        named = None
        budget.clear()
    finish()
    for i, chunk in enumerate(out):
        chunk.index = i
    return out


def _both(columns, more):
    """The columns that two parts of a table show, as ranges from left to right, or None where one shows all."""
    if columns is None or more is None:
        return None
    out = []
    for first, last in sorted({*columns, *more}):
        if out and first <= out[-1][1] + 1:
            out[-1] = out[-1][0], max(out[-1][1], last)
        else:
            out.append((first, last))
    return out


def _titled(parts, lookup):
    """The parts as (chunk, area, heading line, whether it is a title of the part below it): a title at the end of a
    part is one of its own where more of the same area follows, on the same slide."""
    out = []
    for n, (chunk, area, head) in enumerate(parts):
        texts, below = (), parts[n + 1] if n + 1 < len(parts) else None
        if (
            area is not None
            and area[0] == "prose"
            and below is not None
            and _same(below[1], area)
            and below[0].sources[0].get("slide") == chunk.sources[-1].get("slide")
            and _announces(chunk.text[chunk.text.rfind("\n") + 1 :], count_tokens)
        ):
            texts = paragraphs(lookup, chunk, area, head)
        if count := texts and titles(texts):
            if count < len(texts):
                out.append((cut(chunk, head, texts[:-count]), area, head, False))
            chunk = cut(chunk, head, texts[-count:])
        out.append((chunk, area, head, bool(count)))
    return out


def _drawn(text):
    """True when text only draws: white space, punctuation (Unicode categories P and Z) and = ~ + | ^ `."""
    if text[:1].isalnum():
        return False
    return all(c.isspace() or c in _DRAWING or unicodedata.category(c)[0] in "PZ" for c in text)


def _same(area, other):
    """Whether two parts can share a passage: those of one table, and the text of one place with the figures there."""
    if area is None or other is None:
        return False
    return area == other or area[1:] == other[1:] and {area[0], other[0]} == {"prose", "figure"}


def _area(lookup, chunk):
    if chunk.figures and len(chunk.figures) == 1 and "part" in chunk.figures[0]:
        # The parts of a figure that is longer than a passage are as long as they can be.
        return None
    block = lookup[chunk.block_ids[0]]
    if chunk.figures:
        table = next((key for key in chunk.places or () if lookup[key].kind in _WHOLE), None)
        if table is not None:
            return ("part", table)
    if block.kind in _ALONE:
        return None
    if block.kind in _WHOLE:
        return ("part", chunk.block_ids[0])
    source = chunk.sources[0]
    kind = "figure" if chunk.figures else "code" if block.kind == "code" else "prose"
    # Pages and slides join: a slide that holds only its title, or a page that holds one line, says too
    # little to be found alone.
    return (
        kind,
        source.get("sheet"),
        source.get("layout"),
        source.get("layer"),
    )


def _head(lookup, chunk):
    """The heading path above the text of a chunk, when the chunker put it there. A heading can have several lines."""
    path = []
    parent = lookup[chunk.block_ids[0]].parent
    seen = set()
    while parent and parent not in seen:
        seen.add(parent)
        node = lookup[parent]
        if node.text:
            path.append(node.text)
        parent = node.parent
    if not path:
        return None
    text = heading_text(chunk.text)
    # The line of the whole path begins with the outermost title.
    for head in (path_line(reversed(path)), *path) if text.startswith(path[-1]) else path[:-1]:
        if text.startswith(head) and text[len(head) : len(head) + 1] == "\n":
            return chunk.text[: len(chunk.text) - len(text) + len(head)]
    return None


def _last_names(text):
    """The line above the last rule line of the Markdown tables in a text, which names the columns of the rows at its
    end, or ""."""
    at = text.rfind("\n| --- |")
    return text[text.rfind("\n", 0, at) + 1 : at] if at > 0 else ""


def _rest(text, area, first, head, told, named="", above=None):
    """The text of the next part without the leading context that the passage gives already: `head` is its heading line
    where the part above has the same one. `told` are the titles over the whole width of a table that stand in the
    passage: they name the rows below them up to the next one. `named` is the line with the names of the columns of its
    last rows: the part of another group of columns keeps its own, below an empty line, which ends the rows above.
    Below the first `above` lines, where that is known, stands the text of a row that is cut, all of it."""
    if area[0] == "part":
        lines = text.split("\n")
        # Parts of one table repeat its heading and header. Stop after a Markdown rule: a data row
        # below it may well equal another one.
        shown = first.split("\n")
        same, most = 0, min(len(lines), len(shown)) - 1
        if above is not None:
            most = min(most, above)
        while same < most and lines[same] == shown[same]:
            same += 1
            if _RULE.fullmatch(shown[same - 1].strip()):
                if named and same > 1 and shown[same - 2] != named:
                    same -= 2
                break
        if same + 1 < len(lines) and lines[same].startswith("|") and _RULE.fullmatch(lines[same + 1].strip()):
            return "\n".join(["", *lines[same:]])
        while same < len(lines) - 1 and lines[same] in told:
            same += 1
        return "\n".join(lines[same:])
    return headless(text, head) if head else text
