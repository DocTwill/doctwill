"""What was read in one picture stays together: its title, its text, its tables, the links of a diagram, its last lines.

A figure is one thing for its reader, however many blocks its text has. So a passage holds all of it where that fits,
with the caption that the document gives it. Where it does not fit below the text above it, it begins a new passage.

A figure that is longer than a passage is cut between its paragraphs and between the rows of its tables. Each part
begins with the title of the figure, says which part of it it is, and has the names of the columns above its rows.

A page that was read as a whole is a page of the document, and a file that is a picture is the document itself: both
are cut as any other.
"""

from __future__ import annotations

from ._index import BOLD, PART, named_by
from ._units import FEW

# The place of a figure and its caption: they never stand on two slides or sheets.
_PLACE = ("slide", "sheet", "layout", "layer")
_MARGINS = frozenset({"header", "footer"})


class Figure:
    """The blocks of one picture in their order, its title, and the captions of the document above and below it."""

    __slots__ = ("above", "below", "blocks", "reading", "title")

    def __init__(self, reading):
        self.reading, self.blocks, self.above, self.below, self.title = reading, [], [], [], None


def of(graph, captions, blank):
    """The figures of a document by the ID of their first block, and the captions that go with them. `captions` has the
    block that names each table or picture, and `blank` the tables without text."""
    figures, order = {}, []
    for block in graph.blocks:
        reading = block.source.get("reading")
        if not block.text or block.id in blank or block.kind == "notes":
            continue
        if reading not in graph._figures:
            # The header and the footer of a Word document part no figure from its caption.
            if block.kind not in _MARGINS:
                order.append(block)
            continue
        if reading not in figures:
            figures[reading] = Figure(reading)
            if block.kind not in _MARGINS:
                order.append(figures[reading])
        figures[reading].blocks.append(block)
    own = {block.id for figure in figures.values() for block in figure.blocks}
    taken = {caption.id for key, caption in captions.items() if key not in own}
    at = {part.id: n for n, part in enumerate(order) if not isinstance(part, Figure)}
    for figure in figures.values():
        first = figure.blocks[0]
        figure.title = first if BOLD.fullmatch(first.text) else None
    for n, figure in enumerate(order):
        if not isinstance(figure, Figure):
            continue
        named = [captions[block.id] for block in figure.blocks if block.id in captions]
        for caption in dict.fromkeys(caption.id for caption in named if caption.id not in own | taken):
            taken.add(caption)
            if caption in at:
                (figure.above if at[caption] < n else figure.below).append(order[at[caption]])
    for caption, figure, below in _beside(order, taken):
        if not (figure.above or figure.below):
            (figure.below if below else figure.above).append(caption)
    return {figure.blocks[0].id: figure for figure in figures.values()}


def _beside(order, taken):
    """The captions right above and below the figures that have none yet, as (caption, figure, whether it is below).
    Captions and figures take turns: a row of them that begins with a caption and ends with a figure has each caption
    above its figure, and in any other row it stands below, as most documents have it."""

    def turn(part):
        if isinstance(part, Figure):
            return "figure"
        return "caption" if part.kind == "caption" and part.id not in taken else None

    def place(part):
        source = part.blocks[0].source if isinstance(part, Figure) else part.source
        return [source.get(key) for key in _PLACE]

    row = []
    for part in [*order, None]:
        kind = turn(part) if part is not None else None
        if row and kind and kind != turn(row[-1]) and place(part) == place(row[-1]):
            row.append(part)
            continue
        above = len(row) > 1 and turn(row[0]) == "caption" and turn(row[-1]) == "figure"
        for n, one in enumerate(row):
            if turn(one) != "figure":
                continue
            other = n - 1 if above else n + 1
            if 0 <= other < len(row):
                yield row[other], one, not above
        row = [part] if kind else []


class _Passage:
    """The text of a passage while it grows, with the place of each block that it cites."""

    def __init__(self, lines):
        self.text, self.places, self.sources, self.tables = "\n".join(lines), {}, {}, {}
        self.start = None

    def add(self, text, block=None, source=None, rows=None, columns=None):
        # Markdown reads a line right below a row of a table as one more row.
        row = self.text.startswith("|", self.text.rfind("\n") + 1)
        gap = "" if not self.text else "\n\n" if row else "\n"
        start = len(self.text) + len(gap)
        self.text = f"{self.text}{gap}{text}"
        if self.start is None:
            self.start = start
        if block is not None and block.id not in self.places:
            self.places[block.id] = start, len(self.text)
            self.sources[block.id] = source or block.source
            if rows:
                self.tables[block.id] = rows, columns

    def chunk(self, figure, parent, **part):
        from .layout import LayoutChunk

        (rows, columns), *_ = [*self.tables.values(), (None, None)]
        shown = {"reading": figure.reading, "span": [self.start, len(self.text)]}
        if title := figure.title or next(iter([*figure.above, *figure.below]), None):
            shown["title"] = title.text.split("\n", 1)[0].strip("*")
        return LayoutChunk(
            self.text,
            list(self.places),
            list(self.sources.values()),
            parent,
            0,
            rows=rows,
            columns=columns,
            places=dict(self.places) if self.tables or part else None,
            more=dict(list(self.tables.items())[1:]) or None,
            figures=[{**shown, **part}],
        )


def passages(figure, heading, max_size, measure, cut):
    """The passages of a figure below its heading line: one that holds all of it, or its parts where it is longer than
    `max_size`. `cut` gives the parts of a table of at most so many tokens, or None for a text."""
    from .layout import _split

    # Tokens line by line, so that the texts of a passage add up. A caller's measure can count something else.
    count = getattr(measure, "_line_tokens", None) or measure
    parent = figure.blocks[0].parent
    lines = [*figure.above, *figure.blocks, *figure.below]
    # All of it in one passage.
    whole = _Passage([heading] if heading else [])
    for block in lines:
        parts = cut(block, max_size)
        if parts is None:
            whole.add(block.text, block)
        elif len(parts) == 1:
            whole.add(parts[0].text, block, parts[0].sources[0], parts[0].rows, parts[0].columns)
        elif parts:
            break
        if count(whole.text) > max_size:
            break
    else:
        return [whole.chunk(figure, parent)]

    # What each part begins with: the captions of the document, the title, and which part it is. The title has the first
    # right to the room. A long caption stands only once.
    captions, most = [*figure.above, *figure.below], max_size // 8
    names = [block for block in captions if count(block.text) <= most]
    names = names if count("\n".join(block.text for block in names)) <= most else []
    names += [figure.title] if figure.title else captions[:1] if not names else []
    told = [block.text if count(block.text) <= most else _start(block.text, most, count) for block in names]
    top = [heading] if heading and count("\n".join([heading, *told])) <= max_size // 4 else []
    room = max(max_size - count("\n".join([*top, *told, PART.format(999, 999)])) - 2, max_size // 4)
    shown = {block.id for block, text in zip(names, told, strict=True) if text == block.text}
    rest = [block for block in lines if block.id not in shown]
    tables = [n for n, block in enumerate(rest) if cut(block, max_size) is not None]
    first, final = (tables[0], tables[-1]) if tables else (None, None)
    tables, parts, above = set(tables), _Parts(room, count), []
    for n, block in enumerate(rest):
        if n not in tables:
            above.append(block.text)
            whole = count(block.text) <= room
            for text in [block.text] if whole else _split(block.text, "", room, measure, sentences=True):
                parts.put(text.strip("\n"), block)
            continue
        led = named_by(above, n == first, lambda text: count(text) < FEW)
        led = led if parts.size(led) <= room // 4 else []
        above = []
        pieces = cut(block, max(room - parts.used, room // 4))
        if len(pieces) > 1:
            # A few lines above the rows and below them stay with the first and the last ones.
            behind = [other.text for other in rest[n + 1 :]] if n == final else []
            last = parts.size(behind) if parts.size(behind) <= room // 4 else 0
            if parts.used > parts.size(led) + room // 4:
                parts.turn(led, room // 4)
            pieces = cut(block, max(room - max(parts.used, parts.size(led)) - last - 2, room // 4))
        for k, piece in enumerate(pieces):
            if k or parts.full(piece.text):
                parts.turn(() if k else led, parts.size([piece.text]))
            # What names the rows stands above them in each part.
            for text in led:
                if all(text != own for own, *_ in parts.all[-1]):
                    parts.put(text, None)
            parts.put(piece.text, block, piece.sources[0], piece.rows, piece.columns)

    found = [part for part in parts.all if part]
    out = []
    for n, part in enumerate(found, 1):
        passage = _Passage(top)
        for text, block in zip(told, names, strict=True):
            # The first part cites the title. In the others it only says what they are part of.
            passage.add(text, block if n == 1 and block.id in shown else None)
        passage.add(PART.format(n, len(found)))
        for text, *place in part:
            passage.add(text, *place)
        out.append(passage.chunk(figure, parent, part=n, parts=len(found)))
    return out


class _Parts:
    """The parts of a figure while they are filled: each a list of (text, block, source, rows, columns)."""

    def __init__(self, room, count):
        self.room, self.count, self.all, self.used = room, count, [[]], 0

    def size(self, texts):
        return sum(self.count(text) + 2 for text in texts)

    def turn(self, names=(), size=0):
        """Begins the next part. What names the text that comes goes with it where there is room for both: a title, and
        the lines in `names`. The text takes `size` tokens."""
        last = self.all[-1]
        if all(block is None for _, block, *_ in last):
            # Lines that only stand again above rows are no part of their own.
            last.clear()
            self.used = 0
            return
        at = len(last)
        while at and (last[at - 1][0] in names or BOLD.fullmatch(last[at - 1][0])):
            at -= 1
        carried = last[at:]
        del last[at:]
        if not last or self.size(text for text, *_ in carried) + size > self.room:
            last += carried
            carried = []
        if last:
            self.all.append([])
        self.all[-1] += carried
        self.used = self.size(text for text, *_ in carried)

    def full(self, text):
        """Whether the last part has no room for the text."""
        return self.used and self.used + self.size([text]) > self.room

    def put(self, text, *place):
        """The text goes on in the last part, or begins the next one."""
        if self.full(text):
            self.turn(size=self.size([text]))
        self.all[-1].append((text, *place))
        self.used += self.size([text])


def _start(text, size, measure):
    """The first line of a title, or its first words where that is longer than `size`."""
    from .layout import _split

    line = text.split("\n", 1)[0]
    if measure(line) <= size:
        return line
    bold = "**" if BOLD.fullmatch(line) else ""
    words = next(_split(line.strip("*"), "", max(1, size - 4), measure)).rstrip()
    return f"{bold}{words}…{bold}"


def moved(figures, by):
    """The same places in a text that has so many characters more above them."""
    return [{**figure, "span": [at + by for at in figure["span"]]} for figure in figures or ()]
