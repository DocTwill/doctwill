"""A table that is smaller than one search unit shares its passage with the text beside it.

Alone, such a table tells its reader little: what it shows, for which time and in which unit stands in the lines beside
it, and those lines lack the table that they speak of. The table takes whole paragraphs while the passage fits in one
search unit, the nearest ones above and below it in turn. Text of another section or slide joins only when all of it
fits, so that no section loses some of its lines to a table that it does not speak of.

A few words that are left between two tables introduce the table below them, however large it is. Where no table
follows, they go to the one above.

The passage stays that of its table, with the table's kind, rows and cells. `places` tells where each block stands.
"""

from __future__ import annotations

from collections import Counter

from ._units import FEW, UNIT, find


class _Text:
    """Text that moves as a whole, such as a paragraph: the heading line above it, the slide that shows it, and its
    blocks with their sources and their places in the text."""

    __slots__ = ("head", "ids", "places", "slide", "sources", "text")

    def __init__(self, head, slide, text, ids, sources, places):
        self.head, self.slide, self.text = head, slide, text
        self.ids, self.sources, self.places = ids, sources, places


def beside(parts, lookup, max_size, measure):
    """The parts of a document, each as (chunk, area, heading line), after each small table took the text beside it."""
    found = [
        (i, area)
        for i, (_, area, _) in enumerate(parts)
        if area and area[0] == "part" and lookup[area[1]].kind == "table"
    ]
    if not found:
        return parts
    # The prose of the sheet, layout or layer that holds each table. A table in several parts is a large one.
    areas = Counter(area for _, area in found)
    places = {}
    for i, area in found:
        source = parts[i][0].sources[0]
        place = ("prose", source.get("sheet"), source.get("layout"), source.get("layer"))
        if areas[area] == 1 and any(
            part[1] == place for part in (*parts[max(i - 1, 0) : i], *parts[i + 1 : i + 2])
        ):
            places[i] = place
    if not places:
        return parts
    tables = {i: ([], []) for i in places}
    # Tokens line by line, so that the texts of a passage add up. Any other measure needs the whole text.
    count = getattr(measure, "_line_tokens", None)
    adds_up = count is not None
    if not adds_up:
        from .ingestion import _Tokens

        count = _Tokens().lines
    texts = {}
    sizes = {i: count(parts[i][0].text) for i in tables}
    small = [i for i in tables if sizes[i] < UNIT]

    def near(i, step):
        """The parts with text left above (-1) or below (1) table i, up to the next part that is no text of its place."""
        j = i + step
        while 0 <= j < len(parts) and parts[j][1] == places[i]:
            if j not in texts:
                texts[j] = _texts(lookup, *parts[j])
            if texts[j]:
                yield texts[j]
            j += step

    def take(i, step, chosen, limit):
        """Whether table i took these texts, which it does where its passage then has at most `limit` tokens."""
        side = tables[i][step > 0]
        shown = (side[0] if step < 0 else side[-1]).head if side else parts[i][2]
        size = sizes[i]
        for text in chosen[::step]:
            if text.head is not None and text.head != shown:
                size += count(text.head) + 1
            shown = text.head
            size += count(text.text) + 1
        if size > limit or (adds_up and size > max_size):
            return False
        before = side[:]
        side[:] = [*chosen, *side] if step < 0 else [*side, *chosen]
        if not adds_up and measure(_shared(lookup, *parts[i], *tables[i]).text) > max_size:
            side[:] = before
            return False
        sizes[i] = size
        return True

    def nearest(i, step):
        """Whether table i took the nearest text above or below it: a paragraph of its own section and slide, or all
        that stands there of another one."""
        left = next(near(i, step), None)
        if left is None:
            return False
        chunk, _, head = parts[i]
        if (left[0].head, left[0].slide) != (head, chunk.sources[0].get("slide")):
            chosen = slice(None)
        else:
            chosen = slice(-1, None) if step < 0 else slice(1)
        if not take(i, step, left[chosen], UNIT):
            return False
        del left[chosen]
        return True

    # In turns, so that each table gets what stands right above it and right below it before any gets more.
    turns = [(i, step) for step in (-1, 1) for i in small]
    while turns:
        turns = [turn for turn in turns if nearest(*turn)]
    # A few words that are left between two tables introduce the one below, or else belong to the one above.
    for step in (-1, 1):
        for i in tables:
            left, size = [], 0
            for part in near(i, step):
                left.append(part)
                size += sum(count(text.text) + 1 for text in part)
                if size >= FEW:
                    break
            chosen = [text for part in (left[::-1] if step < 0 else left) for text in part]
            if 0 < size < FEW and take(i, step, chosen, max_size):
                for part in left:
                    part.clear()

    out = []
    for i, (chunk, area, head) in enumerate(parts):
        if i in tables and any(tables[i]):
            chunk = _shared(lookup, chunk, area, head, *tables[i])
        elif i in texts:
            if not texts[i]:
                continue
            if sum(len(text.ids) for text in texts[i]) < len(chunk.block_ids):
                lines = [text.text for text in texts[i]]
                ids = [key for text in texts[i] for key in text.ids]
                sources = [source for text in texts[i] for source in text.sources]
                body = "\n".join(lines if head is None else [head, *lines])
                chunk = type(chunk)(body, ids, sources, chunk.parent, chunk.index)
        out.append((chunk, area, head))
    return out


def _texts(lookup, chunk, _, head):
    """The paragraphs of a chunk: its blocks, where they stand in it one below the other, else all of it as one."""
    body, slide = headless(chunk.text, head), chunk.sources[0].get("slide")
    pieces = [lookup[key].text for key in chunk.block_ids]
    if "\n".join(pieces) != body or len(set(chunk.block_ids)) < len(pieces):
        return [
            _Text(head, slide, body, chunk.block_ids, chunk.sources, _places(lookup, chunk.block_ids, body))
        ]
    return [
        _Text(head, slide, text, [key], [source], [(0, len(text))])
        for key, source, text in zip(chunk.block_ids, chunk.sources, pieces, strict=True)
    ]


def headless(text, head):
    """The text of a chunk below its heading, which is None where it has none."""
    return text if head is None else text[len(head) + 1 :]


def _places(lookup, keys, body):
    """Where each block stands in a text: on its own lines, or in all of it where the text words it otherwise."""
    out, at = [], 0
    for key in keys:
        text = lookup[key].text
        start = find(body, text, at) if text else -1
        out.append((start, start + len(text)) if start >= 0 else (0, len(body)))
        at = max(at, start + len(text))
    return out


def _shared(lookup, chunk, _, head, above, below):
    """The chunk of a table with the texts above and below it, each under its own heading line."""
    own = headless(chunk.text, head)
    # The table stands with all that its chunk shows of it, such as a caption, which has its own lines there.
    others = chunk.block_ids[1:]
    table = _Text(
        head, None, own, chunk.block_ids, chunk.sources, [(0, len(own)), *_places(lookup, others, own)]
    )
    lines, places, sources, at, shown = [], {}, [], 0, None
    for text in (*above, table, *below):
        if text.head is not None and text.head != shown:
            lines.append(text.head)
            at += len(text.head) + 1
        shown = text.head
        for key, source, (a, b) in zip(text.ids, text.sources, text.places, strict=True):
            if key not in places:
                places[key] = (at + a, at + b)
                sources.append(source)
        lines.append(text.text)
        at += len(text.text) + 1
    return type(chunk)(
        "\n".join(lines),
        list(places),
        sources,
        chunk.parent,
        chunk.index,
        rows=chunk.rows,
        places=places,
    )


def apart(chunk, table):
    """The text above the table, the table and the text below it as chunks of their own, each with the heading line
    that stands above it."""
    from .layout import LayoutChunk

    start, end = chunk.places[table]
    sides = {}
    for key, source in zip(chunk.block_ids, chunk.sources, strict=True):
        at = chunk.places[key][0]
        sides.setdefault((at >= start) + (at > end), []).append((key, source))
    at, head = 0, ""
    for side, cited in sides.items():
        lines = []
        for key, _ in cited:
            a, b = chunk.places[key]
            if a > at:
                head = chunk.text[at : a - 1]
            if head and (a > at or not lines):
                lines.append(head)
            if a >= at:
                lines.append(chunk.text[a:b])
                at = b + 1
        yield LayoutChunk(
            "\n".join(lines),
            [key for key, _ in cited],
            [source for _, source in cited],
            chunk.parent,
            chunk.index,
            rows=chunk.rows if side == 1 else None,
        )
