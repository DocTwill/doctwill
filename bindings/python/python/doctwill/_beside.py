"""A table or chart that is smaller than one search unit shares its passage with the text beside it.

Alone, such a table tells its reader little: what it shows, for which time and in which unit stands in the lines beside
it, and those lines lack the table that they speak of. The table takes whole paragraphs while the passage fits in one
search unit, the nearest ones above and below it in turn. Text of another section or slide joins only when all of it
fits, so that no section loses some of its lines to a table that it does not speak of.

A few words that are left between two tables introduce the table below them, however large it is. Where no table
follows, they go to the one above.

A title that the document does not mark as a heading, such as a bold line, goes with the text or the table below it: no
table takes it without them, and a table that takes a text also takes the titles right above that text.

A chart is read as its names and values are, in rows, so all this holds for it too.

Small tables that follow each other then share one passage, each with its text and below its heading, while all fits in
one search unit: a page shows them together, and one alone tells little. Not so tables that only their amounts tell
apart: the search finds each by its rows (`_row_units`).

The passage stays that of its first table, with the table's kind, rows and cells. `places` tells where each block stands,
and `more` has the rows of the other tables.
"""

from __future__ import annotations

from collections import Counter

from ._figures import moved
from ._index import FIGURES
from ._native import _plain_index_rows, count_tokens
from ._units import FEW, UNIT, _announces, find


class _Text:
    """Text that moves as a whole, such as a paragraph: the heading line above it, the slide that shows it, and its
    blocks with their sources and their places in the text."""

    __slots__ = ("head", "ids", "places", "slide", "sources", "text")

    def __init__(self, head, slide, text, ids, sources, places):
        self.head, self.slide, self.text = head, slide, text
        self.ids, self.sources, self.places = ids, sources, places

    @property
    def first(self):
        """Its heading line, its slide and its first block."""
        return self.head, self.slide, self.ids[0]

    @property
    def last(self):
        return self.head, self.slide, self.ids[-1]

    def announces(self):
        """Whether it is a title of what stands below it."""
        return "\n" not in self.text and _announces(self.text, count_tokens)


def beside(parts, lookup, max_size, measure):
    """The parts of a document, each as (chunk, area, heading line), after each small table took the text beside it."""
    found = [
        (i, area)
        for i, (_, area, _) in enumerate(parts)
        if area and area[0] == "part" and lookup[area[1]].kind in FIGURES
    ]
    if not found:
        return parts
    # The prose of the sheet, layout or layer that holds each table. A table in several parts is a large one.
    areas = Counter(area for _, area in found)
    whole = {i for i, area in found if areas[area] == 1}
    places = {}
    # Only try to take text on a side that has any. Often hundreds of tables stand
    # directly one after another, without even one paragraph between them.
    prose = {-1: [], 1: []}
    for i, _ in found:
        if i not in whole:
            continue
        source = parts[i][0].sources[0]
        place = ("prose", source.get("sheet"), source.get("layout"), source.get("layer"))
        above = i > 0 and parts[i - 1][1] == place
        below = i + 1 < len(parts) and parts[i + 1][1] == place
        if above or below or i - 1 in whole or i + 1 in whole:
            places[i] = place
        if above:
            prose[-1].append(i)
        if below:
            prose[1].append(i)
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
                texts[j] = paragraphs(lookup, *parts[j])
            if texts[j]:
                yield j, texts[j]
            j += step

    def goes_on(i, j, left):
        """Whether more of the same place and slide stands below these texts, which stand below table i."""
        j += 1
        if j == len(parts) or parts[j][1] is None:
            return False
        source = parts[j][0].sources[0]
        return left[-1].slide == source.get("slide") and places[i][1:] == (
            source.get("sheet"),
            source.get("layout"),
            source.get("layer"),
        )

    def given(i):
        """Table i as (chunk, heading line, texts above it, texts below it)."""
        return parts[i][0], parts[i][2], *tables[i]

    def take(i, step, chosen, limit):
        """Whether table i took these texts, which it does where its passage then has at most `limit` tokens."""
        side = tables[i][step > 0]
        shown = parts[i][2], parts[i][0].sources[0].get("slide"), parts[i][0].block_ids[0]
        if side:
            shown = side[0].first if step < 0 else side[-1].last
        size, last = sizes[i], side[-1].text if side else parts[i][0].text
        for text in chosen[::step]:
            above, below = (text.last, shown) if step < 0 else (shown, text.first)
            size += parted(text.text if step < 0 else last, above, below)
            last = text.text
            if text.head is not None and not stands(lookup, above, below):
                size += count(text.head) + 1
            shown = text.first if step < 0 else text.last
            size += count(text.text) + 1
        if size > limit or (adds_up and size > max_size):
            return False
        before = side[:]
        side[:] = [*chosen, *side] if step < 0 else [*side, *chosen]
        if not adds_up and measure(_shared(lookup, given(i)).text) > max_size:
            side[:] = before
            return False
        sizes[i] = size
        return True

    def nearest(i, step):
        """Take the nearest paragraph of this section and slide or a whole neighbouring section.
        Return whether there can be more to take on the next turn."""
        j, left = next(near(i, step), (None, None))
        if left is None:
            return False
        chunk, _, head = parts[i]
        whole = (left[0].head, left[0].slide) != (head, chunk.sources[0].get("slide"))
        if step < 0:
            chosen = slice(0 if whole else len(left) - 1 - titles(left[:-1]), None)
        else:
            end = len(left) if whole else 1
            while end < len(left) and left[end - 1].announces():
                end += 1
            if end == len(left) and goes_on(i, j, left):
                end -= titles(left)
            chosen = slice(end)
        if not (selected := left[chosen]) or not take(i, step, selected, UNIT):
            return False
        del left[chosen]
        j += step
        return bool(left) or 0 <= j < len(parts) and parts[j][1] == places[i]

    # In turns, so that each table gets what stands right above it and right below it before any gets more.
    turns = [(i, step) for step, side in prose.items() for i in side if sizes[i] < UNIT]
    while turns:
        turns = [turn for turn in turns if nearest(*turn)]
    # A few words that are left between two tables introduce the one below, or else belong to the one above.
    for step, side in prose.items():
        for i in side:
            left, size = [], 0
            for _, part in near(i, step):
                left.append(part)
                size += sum(count(text.text) + 1 for text in part)
                if size >= FEW:
                    break
            if not 0 < size < FEW:
                continue
            chosen = [text for part in (left[::-1] if step < 0 else left) for text in part]
            if take(i, step, chosen, max_size):
                for part in left:
                    part.clear()
    # Titles that are left right above a table announce it, whatever its size.
    for i in prose[-1]:
        _, left = next(near(i, -1), (None, None))
        if left and left[-1].slide == parts[i][0].sources[0].get("slide"):
            chosen = left[len(left) - titles(left) :]
            if chosen and take(i, -1, chosen, max_size):
                del left[-len(chosen) :]

    # Small tables that follow each other, but none whose index text says the same as that of another one.
    alike = {}
    for i in small if len(small) > 1 else ():
        # What was read in a picture has a passage of its own.
        if lookup[parts[i][1][1]].kind == "table" and not parts[i][0].figures:
            alike.setdefault(_plain_index_rows(parts[i][0].text), []).append(i)
    joins = {i for i, *others in alike.values() if not others}

    def follows(i, group):
        """The tokens of a passage of these tables with table i, which stands below them, where it has room for all."""
        chunk, _, head = parts[group[-1]]
        slide, side = chunk.sources[0].get("slide"), tables[group[-1]][1]
        above = side[-1].last if side else (head, slide, chunk.block_ids[-1])
        last = side[-1].text if side else chunk.text
        chunk, _, head = parts[i]
        below = (
            tables[i][0][0].first
            if tables[i][0]
            else (head, chunk.sources[0].get("slide"), chunk.block_ids[0])
        )
        if places[i] != places[group[-1]] or slide != chunk.sources[0].get("slide"):
            return None
        size = sizes[group[0]] + 1 + parted(last, above, below) + sizes[i]
        if below[0] is not None and stands(lookup, above, below):
            size -= count(below[0]) + 1
        if size > UNIT or (adds_up and size > max_size):
            return None
        if not adds_up and measure(_shared(lookup, *map(given, group), given(i)).text) > max_size:
            return None
        return size

    groups, group = {i: [i] for i in tables}, []
    for i, (_, area, _) in enumerate(parts):
        if i in texts and not texts[i]:
            continue
        if i not in joins:
            group = []
        elif group and (size := follows(i, group)):
            sizes[group[0]] = size
            group.append(i)
            del groups[i]
        else:
            group = groups[i]

    out = []
    for i, (chunk, area, head) in enumerate(parts):
        if i in groups:
            if len(groups[i]) > 1 or any(tables[i]):
                chunk = _shared(lookup, *map(given, groups[i]))
        elif i in tables:
            continue
        elif i in texts:
            if not texts[i]:
                continue
            if sum(len(text.ids) for text in texts[i]) < len(chunk.block_ids):
                chunk = cut(chunk, head, texts[i])
        out.append((chunk, area, head))
    return out


def titles(texts):
    """How many of the last texts announce what stands below them."""
    for n, text in enumerate(reversed(texts)):
        if not text.announces():
            return n
    return len(texts)


def stands(lookup, above, below):
    """Whether the heading line of a block stands for the one below it too, both given as (heading line, slide, block): it
    does in one section. Each slide begins with its title. The same words can name another section, such as two evenings of
    a programme with the same title, or one room of a house after the other."""
    return above[:2] == below[:2] and _section(lookup, above[2]) == _section(lookup, below[2])


def parted(text, above, below):
    """Whether an empty line stands below a text: where another slide begins, both given as (heading line, slide, block),
    and below a row of a table. Markdown reads a line right below a row as one more row, whatever it says."""
    return above[1] != below[1] or text.startswith("|", text.rfind("\n") + 1)


def _section(lookup, key):
    """The heading above a block, or None."""
    seen = {key}
    while (key := lookup[key].parent) and key not in seen:
        if lookup[key].text:
            return key
        seen.add(key)
    return None


def cut(chunk, head, texts):
    """A chunk with only these of its texts below its heading line."""
    lines = [text.text for text in texts]
    ids = [key for text in texts for key in text.ids]
    sources = [source for text in texts for source in text.sources]
    body = "\n".join(lines if head is None else [head, *lines])
    return type(chunk)(body, ids, sources, chunk.parent, chunk.index)


def paragraphs(lookup, chunk, _, head):
    """The paragraphs of a chunk: its blocks, where they stand in it one below the other, else all of it as one."""
    body, slide = headless(chunk.text, head), chunk.sources[0].get("slide")
    pieces = [lookup[key].line for key in chunk.block_ids]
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
    """Where each block stands in a text: on its own lines, on the line above the rows of a table that joins it with
    others, such as the two lines of a caption, or in all of it where the text words it otherwise."""
    out, at = [], 0
    for key in keys:
        text = lookup[key].line
        start = find(body, text, at) if text else -1
        end = start + len(text)
        if start < 0:
            start, end = _line_with(body, text) if text and "\n" not in text else (0, len(body))
        else:
            at = max(at, end)
        out.append((start, end))
    return out


def _line_with(body, text):
    """The place of the line above the first row of a table that holds a text, or of all lines."""
    at = 0
    for line in body.split("\n"):
        if line.startswith(("|", "<")):
            break
        if text in line:
            return at, at + len(line)
        at += len(line) + 1
    return 0, len(body)


def _table(lookup, chunk, head):
    """The table of a chunk with all that the chunk shows of it, such as a caption, which has its own lines there. Several
    charts of a slide stand in one chunk: the first one ends where the next begins."""
    own, others = headless(chunk.text, head), chunk.block_ids[1:]
    slide = chunk.sources[0].get("slide")
    if chunk.places:
        # A figure knows the place of each of its blocks.
        above = len(chunk.text) - len(own)
        places = [(a - above, b - above) for a, b in map(chunk.places.get, chunk.block_ids)]
        return _Text(head, slide, own, chunk.block_ids, chunk.sources, places)
    if not others:
        return _Text(head, slide, own, chunk.block_ids, chunk.sources, [(0, len(own.rstrip("\n")))])
    places = _places(lookup, others, own)
    charts = (a for key, (a, _) in zip(others, places, strict=True) if a and lookup[key].kind in FIGURES)
    end = len(own[: min(charts, default=len(own))].rstrip("\n"))
    return _Text(head, slide, own, chunk.block_ids, chunk.sources, [(0, end), *places])


def _shared(lookup, *tables):
    """One chunk for tables that follow each other, each given as (chunk, heading line, texts above it, texts below it):
    each text stands under its own heading line."""
    first = tables[0][0]
    texts, figures, more, slices = [], [], {}, {}
    for chunk, head, above, below in tables:
        table = _table(lookup, chunk, head)
        if above:
            texts.extend((text, None) for text in above)
        texts.append((table, chunk))
        if below:
            texts.extend((text, None) for text in below)
        if chunk is not first:
            more[chunk.block_ids[0]] = chunk.rows, chunk.columns
        more.update(chunk.more or {})
        slices.update(chunk._slices or {})
    lines, places, sources, at, shown = [], {}, [], 0, (None, None, first.block_ids[0])
    for text, chunk in texts:
        if lines and parted(lines[-1], shown, text.first):
            lines.append("")
            at += 1
        if text.head is not None and not stands(lookup, shown, text.first):
            lines.append(text.head)
            at += len(text.head) + 1
        shown = text.last
        for key, source, (a, b) in zip(text.ids, text.sources, text.places, strict=True):
            if key not in places:
                places[key] = (at + a, at + b)
                sources.append(source)
        if chunk is not None and chunk.figures:
            figures += moved(chunk.figures, at - (len(chunk.text) - len(text.text)))
        lines.append(text.text)
        at += len(text.text) + 1
    return type(first)(
        "\n".join(lines),
        list(places),
        sources,
        first.parent,
        first.index,
        rows=first.rows,
        columns=first.columns,
        places=places,
        more=more or None,
        _slices=slices or None,
        figures=figures or None,
    )


def apart(chunk, table):
    """The texts and the tables of a passage as chunks of their own, each with the heading line that stands above it.
    `table` is the first table."""
    from .layout import LayoutChunk

    tables = {table: (chunk.rows, chunk.columns), **(chunk.more or {})}
    spots = [chunk.places[key] for key in tables]
    # Odd ones hold a table, the others the text above, between or below them.
    sides = {}
    for key, source in zip(chunk.block_ids, chunk.sources, strict=True):
        at = chunk.places[key][0]
        sides.setdefault(sum((at >= a) + (at > b) for a, b in spots), []).append((key, source))
    shown = list(tables.values())
    at, head = 0, ""
    for side, cited in sides.items():
        lines = []
        for key, _ in cited:
            a, b = chunk.places[key]
            # What stands between two blocks: an empty line, a heading line, or one below the other.
            gap = chunk.text[at:a]
            named = gap.strip("\n")
            head = named or head
            if lines and gap.startswith("\n"):
                lines.append("")
            if head and (named or not lines):
                lines.append(head)
            if a >= at:
                lines.append(chunk.text[a:b])
                at = b + 1
        rows, columns = shown[side // 2] if side % 2 else (None, None)
        yield LayoutChunk(
            "\n".join(lines),
            [key for key, _ in cited],
            [source for _, source in cited],
            chunk.parent,
            chunk.index,
            rows=rows,
            columns=columns,
            _slices=chunk._slices if rows else None,
        )
