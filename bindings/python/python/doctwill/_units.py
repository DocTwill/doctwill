"""Search units: small stretches of one passage, each with its own index text, citations and place.

A passage can hold up to `chunk_size` tokens, which suits the model that reads it, while an encoder finds a
short stretch better than a long one. A unit is at most `UNIT` tokens of index text. It ends where a block,
a table row or a line ends, and a heading starts a new unit once the current one is half full. A unit never
holds two slides: a presentation shows one slide at a time, and its writer gives each slide one point. Each
unit repeats what a reader of that stretch alone would miss: the document title, the heading above it, the
column names of its table and the title of the group that its first row belongs to. A part of a row that is
longer than a unit has the names of its own columns and says which row it is. A passage that fits in one unit
and shows at most one slide is that unit.

A hit on a unit gives a reader its excerpt: the names that its stretch needs and lacks, on lines of their own, then
the stretch itself. Prose needs the heading above it. A row of a table needs what names its table and its column
names, the line that the passage writes them on, by which the index text found the unit. The stretch of an excerpt
is the unit's own, widened with the lines around it in its passage until the excerpt holds about one unit of
tokens: a unit is cut small so that the search finds it, and a reader of one hit also needs the lines beside it.
The parts of a passage that is not longer than an excerpt are one unit, if all of them are short (`told`).
"""

from __future__ import annotations

import itertools
import re
from bisect import bisect_left, bisect_right
from collections import defaultdict
from functools import reduce

from ._index import (
    _ADDRESS,
    BOLD,
    CODED,
    LITERAL,
    PART,
    figures,
    headed,
    heading_text,
    named_by,
    passage,
    project,
    projections,
    shared,
    table,
    tables_of,
    typed,
    typed_to_fit,
    unlinked,
    unsigned,
)
from ._merged import TITLE, wide
from ._native import (
    _costly_signs,
    _held_signs,
    _released_signs,
    _shorter_names,
    _TokenCounter,
    _typed_scripts,
    count_tokens,
    token_ends,
)
from ._title import shows
from ._workflows import stretch_view

# Tokens of index text in one unit, the same for every format.
UNIT = 384
# A title takes at most this share of a unit, so that it cannot outweigh a short stretch.
_SHARE = 4
# Text beside a table of fewer tokens is found with its table: it is too short to be a unit.
FEW = UNIT // 8
_PIPE = re.compile(r"(?<!\\)\|")
# How a row begins that goes on with the label above it: with an empty cell, or with one that a long label covers. In a
# cell of a passage `←` or `↑` alone says that a merged cell reaches there from the left or from above.
_OPEN = ("|  |", "| ↑ |")
_COVERED = re.compile(r"(?<=\| )[←↑](?= \|)")
_CUT = re.compile(r"(?:<[^<>]*|\\)$")
# Tokens of names that an excerpt repeats above its stretch: half a unit, the room that a unit gives the column
# names of its table, so that a reader sees each name that the search found it by. A title or heading that does
# not fit beside them goes first.
NAMES = UNIT // 2
# Tokens that an excerpt holds with its names: a hit gives as much text as the search reads for one unit.
EXCERPT = UNIT
_LETTER = re.compile(r"[^\W\d_]")
# Raised or lowered text whose tag has no end, or is cut in two itself.
_TORN = re.compile(r"<(?:s(?:u(?:[bp](?:>(?:(?!</su[bp]>).)*)?)?)?)?$")
# The end of a sentence. A number or a small letter behind the sign goes on with it, as in "No. 7" or "e.g. a pump", and
# a point behind one letter or a short number is no end, as in "J. Doe" or "2. Pumps". The sign stands first and the
# looks behind follow it, so that a search goes from sign to sign and tries nothing at the letters between them.
_SENTENCE = re.compile(
    r"[.!?…。！？](?:(?<![。！？])(?<!\b\w\.)(?<!\b\d\d\.)[\"'”’»)\]*_]*\s+(?=(\S))|(?<=[。！？])[”’」』）]*)"
)
# The signs that end a sentence or a part of one.
_ENDS = (".", "!", "?", "…", ",", ";", "。", "！", "？", "，", "；")
# The most characters of a title or label of rows that units repeat, and the most titles that follow each other as the
# levels of one, as in passages.
_LABEL = 120
_LEVELS = 3
# Bytes of a macro's description that a hit gives as a whole, about 512 tokens in any script. The index text of a
# macro is much shorter than its description, so that a long one would fit in one unit, and a reader of the hit would
# lose its last steps.
MACRO = 2048
# Characters per token that no text exceeds in practice: a stretch longer than this many characters for each
# token of room is measured from one end only, so that a line of a megabyte is not counted for every unit in it.
_WIDEST = 32


# A count of tokens is kept for one passage: its lines are counted for the units that its text is cut into and again
# for the excerpts that widen them. These limits bound what one passage may keep, also one handed in from outside
# ingest(); past them, a count is made without being kept. Counts are exact either way.
_KEPT_ENTRIES = 1 << 16
_KEPT_CHARACTERS = 1 << 24
_ordinary = count_tokens


def counter(headings=()):
    """count_tokens for one passage, each text counted once while the limits allow; `token_ends` with it. A line that is one
    of the `headings` counts without its signs: a unit is as long as its index text may be, which has none."""
    kept: dict[str, int] = {}
    held = 0
    # Distinct rows often share the same words and punctuation. Reuse
    # exact tokenizer pieces within this passage, even on a whole-line miss.
    count = _TokenCounter() if count_tokens is _ordinary else count_tokens

    def measure(value):
        nonlocal held
        if value in headings:
            value = heading_text(value)
        found = kept.get(value)
        if found is None:
            found = count(value) if value else 0
            if len(kept) < _KEPT_ENTRIES and held + len(value) <= _KEPT_CHARACTERS:
                kept[value] = found
                held += len(value)
        return found

    # A packet that is much longer than an excerpt needs only a yes/no
    # answer. Stop at the first token beyond the limit and reuse that
    # answer when several hits widen into the same passage.
    if count_tokens is _ordinary:
        last = None

        def fits(value, limit):
            nonlocal last
            if last is not None and last[0] is value and last[1] == limit:
                return last[2]
            projected = heading_text(value) if value in headings else value
            known = kept.get(projected)
            result = known <= limit if known is not None else count.fits(projected, limit)
            last = (value, limit, result)
            return result

        measure.fits = fits
    measure.token_ends = token_ends
    return measure


def place(packet, texts) -> bool:
    """Give each cited block the place of its text in the packet text, as `span` [start, end), when every
    cited block with text stands there whole, on whole lines and in citation order. `texts` maps
    citation IDs to block text. A packet with any block found elsewhere gets no span at all."""
    text = packet["text"]
    if shared(packet) is not None:
        # The passage was put together from its blocks, each with its place.
        return True
    found, at, size = [], 0, len(text)
    for entry in packet.get("evidence", ()):
        body = texts.get(entry.get("id"))
        if not body:
            continue
        start = text.find(body, at)
        end = start + len(body)
        # The same as `_whole`, which is asked for so many blocks nowhere else.
        if start >= 0 and ((start and text[start - 1] != "\n") or (end < size and text[end] != "\n")):
            start = find(text, body, start + 1)
            end = start + len(body)
        if start < 0:
            return False
        found.append((entry, start, end))
        at = end
    for entry, start, end in found:
        entry["span"] = [start, end]
    return bool(found)


def find(text, body, at=0):
    """Where `body` stands in `text` on whole lines, from `at` on, or -1."""
    start = text.find(body, at)
    while start >= 0 and not _whole(text, start, start + len(body)):
        start = text.find(body, start + 1)
    return start


def _whole(text, start, end):
    return (start == 0 or text[start - 1] == "\n") and (end == len(text) or text[end] == "\n")


def units(packet, primary=None, size=UNIT, measure=None):
    """The units of a packet as (index text, start, end, citation IDs, names), in passage order. `names` are the
    lines that an excerpt repeats above the stretch, or "". `measure` counts tokens (`counter()`): one counter
    shared with the excerpts of the same passage counts each of its lines once."""
    text = packet["text"]
    primary = passage(packet) if primary is None else primary
    evidence = packet.get("evidence", ())
    ids = list(dict.fromkeys(e["id"] for e in evidence if e.get("id")))
    # The slide of each placed block: a presentation shows one slide at a time, so no unit holds two. The speaker
    # notes of a slide are a place of their own beside it, so they are found apart from what the slide shows.
    slide = {
        e["id"]: (e["slide"], e.get("type") == "notes")
        for e in evidence
        if "span" in e and e.get("slide") is not None
    }
    # A passage that shows the text beside its table: the search finds each of them for itself. Several small tables are
    # found together.
    spot, spots = shared(packet), figures(packet)
    # What was read in one picture is one thing, with its table and all other words.
    drawn = [figure["span"] for figure in packet.get("figures") or ()]
    if spot is not None and drawn:
        around = [(a, b) for a, b in drawn if a <= spot[0] and spot[1] <= b]
        spot = list(around[0]) if around else spot
    long = packet.get("kind") == "procedure" and len(text.encode()) > MACRO
    marked = getattr(packet, "_headings", ())
    plain = unsigned(text, marked)
    merged = packet.get("kind") == "table" and _ADDRESS.search(text) is not None
    # The index text of a table leaves out its marks and amounts. A hit gives them, so that they count too. A macro is
    # searched by the short words for its steps, and its hit gives the code.
    fits = not long and all(
        len(t.encode()) <= size or count_tokens(t) <= size
        for t in ((primary, plain) if packet.get("kind") != "procedure" and primary != plain else (primary,))
    )
    fits = fits and len(set(slide.values())) < 2
    if fits and (spot is None or len(spots) > 1):
        return [(primary, 0, len(text), ids, "")]
    # Long lines are cut where their tokens end (`token_ends`); each piece is counted once, while it is cut.
    tokens = measure or counter(marked)

    # A drawing's lettering in its index form, place for place (`ChunkPacket._lettering`): a unit takes its
    # stretch from it, so that a line cut between units is lowered as the whole line is.
    lettering = getattr(packet, "_lettering", None) or text
    lines, start = [], 0
    for line in text.split("\n"):
        lines.append((start, start + len(line)))
        start += len(line) + 1
    owner = [None] * len(lines)
    spans = [(e["span"], e["id"]) for e in evidence if "span" in e]
    # Blocks with one place: the first one owns its lines, and a unit that cites it cites the others too. Such are a
    # table and a title that it words otherwise.
    alike = {}
    for span, key in spans:
        alike.setdefault(tuple(span), []).append(key)
    others = {keys[0]: keys for keys in alike.values() if len(keys) > 1}
    for (a, b), (key, *_) in alike.items():
        # A caption stands within the lines of its table, which the packet cites before it.
        k = bisect_left(lines, (a,))
        while k < len(lines) and lines[k][1] <= b:
            owner[k] = key
            k += 1
    # A list of contents that fills a unit is found apart from the text beside it, so that it hides no text and can be
    # ranked behind it. The titles of a shorter one, alone in a unit, would come before the sections that they name.
    lists = [list_ for list_ in packet.get("contents") or () if count_tokens(text[slice(*list_)]) >= size]
    ends_of = [b for _, b in lists]
    listed = [
        (at := bisect_left(ends_of, b)) < len(lists) and lists[at][0] <= a
        for a, b in (lines if lists else ())
    ]
    # The first line of the table, or the heading line right above it, and the first line below the table. That heading
    # names the text below the table too.
    top, below, over = 0, len(lines), ""
    borders = ()
    if spot is not None:
        top = next(i for i, (a, _) in enumerate(lines) if a >= spot[0])
        below = next((i for i, (a, b) in enumerate(lines) if spot[1] < a < b), below)
        borders = top, below
        # The heading of the slide before, above an empty line, is not that of the table.
        named = next(
            (i for i in reversed(range(top)) if owner[i] is None and (slide or lines[i][0] < lines[i][1])),
            None,
        )
        if named is not None:
            over = text[slice(*lines[named])]
        # The line right above the table is its title.
        alone = top == 1 or owner[top - 2] != owner[top - 1]
        if top and named != top - 1 and alone and 0 < tokens(text[slice(*lines[top - 1])]) < FEW:
            top -= 1
        top -= named is not None and named == top - 1
        # A few words, such as a source, stay with their table.
        if count_tokens(text[: lines[top][0]]) < FEW:
            top = 0
        if below < len(lines) and count_tokens(text[lines[below][0] :]) < FEW:
            below = len(lines)
        if fits and not top and below == len(lines):
            return [(primary, 0, len(text), ids, "")]
    # The first line of each figure, and its title with the lines that say what its values are. A unit that begins within
    # the figure has them above it.
    pictures = _pictures(packet, text, lines, size, tokens) if drawn else {}
    # Each Markdown table of the passage, by its rule line, and the table that each of its rows belongs to.
    table_of, headers = _tables(lettering, lines, borders)
    # They have no text, whether the row above them names columns or not.
    rules = set(headers)
    # Markdown puts a row above every rule line. In a table without names it is one like all others, and names nothing.
    for start, end in _unnamed(packet, spots):
        if len(spots) < 2:
            start, end = lines[top][0], lines[below - 1][1]
        inside = [i for i, (a, b) in enumerate(lines) if start <= a and b <= end]
        for i in inside:
            table_of[i] = inside[0] if text.startswith("|", *lines[i]) else None
            headers.pop(i, None)
    # The column names of a table repeat on every unit of its rows, in at most half of it.
    columns = {r: _shorter(header, size // 2, tokens) for r, header in headers.items()}
    # An excerpt gives them as the passage writes them, also where a drawing is searched in lower case.
    written = {r: text[lines[r - 1][0] : lines[r - 1][1]] for r in headers}
    # The lines that name a table's columns and the rule below them, which a unit of its rows repeats.
    marks = {i for r in headers for i in (r - 1, r)}
    # A table near the start: the lines above it name it too. The table of a worksheet can have many of them, since its
    # titles stand above each other.
    rule = next((r for r in headers if r >= top), None) if not pictures else None
    if rule is not None and rule >= top + 6:
        rows = any(text.startswith("|", a) for a, _ in lines[top : rule - 1])
        sheet = packet.get("kind") == "table" and any(e.get("type") == "sheet" for e in evidence)
        rule = rule if sheet and not rows else None
    # Rows that go on from a table on an earlier page without names of their own repeat the names of that table,
    # which the packet cites as context.
    if goes_on := _continued(packet, text, lines, table_of, headers):
        first, last, names = goes_on
        table_of[first : last + 1] = [-1] * (last + 1 - first)
        columns[-1] = _shorter(names, size // 2, tokens)
        written[-1] = names
    titled, tall = (getattr(packet, name, False) for name in ("_titled", "_tall"))
    groups, held, ends = _groups(text, lines, table_of, written, titled, tall, size // _SHARE, tokens)
    # A label merged down the first column starts a group. The passage can repeat it
    # on each row, so use the source cell to recognize labels and the change of word
    # to recognize their boundaries. Ordinary repeated values are not groups.
    row_labels = set()
    if tall and not merged and len(spots) <= 1:
        for data in tables_of(packet):
            heading_rows = set(data.get("header_rows") or ())
            row_labels.update(
                f"| {cell['text']} |"
                for cell in data.get("cells") or ()
                if cell.get("column") == 1
                and cell.get("rowspan", 1) > 1
                and cell.get("row") not in heading_rows
                and cell.get("text")
                and len(cell["text"]) <= _LABEL
            )
    # Procedure and source blocks start with a header and trigger preamble. Repeat that preamble on
    # later search units so every split stretch keeps the macro name, what starts it, and any active
    # enclosing condition or loop header.
    proc_headers = _procedure_headers(packet, text, lines, size // 4, tokens)
    proc_scopes, proc_openers = _procedure_scopes(packet, text, lines, proc_headers, size // 3, tokens)
    # A title stays with the rows below it, and with the text that it announces.
    titles = set()
    if packet.get("kind") not in {"procedure", "code"}:
        titles = {
            i
            for i, line in enumerate(lines)
            if table_of[i] is None and _announces(text[slice(*line)], tokens)
        }
    proc_openers = {*proc_openers, *held, *titles}
    if merged:
        # A title, and the line with the labels of a row in a merged table, stay with the values below them.
        placed = [_ADDRESS.search(text, a, b) for a, b in lines]
        groups, wide_titles = _titles(packet, text, lines, placed, size // _SHARE, tokens)
        labels = (i for i in range(len(lines) - 1) if placed[i + 1] and not placed[i])
        proc_openers = {*proc_openers, *wide_titles, *labels}
        groups = {i: names for i, names in groups.items() if top <= i < below}
    # A line without a cited block of its own is context: a heading line, or the header of a table. One that takes half a
    # unit is text, such as a paragraph that the file holds in its heading. Where the places of the blocks are not
    # known, as in a passage that begins inside a paragraph, the signs of a heading tell it.
    headings = () if spans else marked
    context = [
        a < b
        and (
            (i == 0 and headed(packet, text[:b]))
            or bool(spans and owner[i] is None and 2 * tokens(text[a:b]) < size)
            or text[a:b] in headings
            or (rule is not None and top <= i <= rule)
            or i in marks
            or i in proc_headers
        )
        for i, (a, b) in enumerate(lines)
    ]
    # The titles of a figure, and within it, with the lines that name rows: they go with the lines below them, and the
    # title of the figure stands above them.
    entitled = {i for picture in pictures.values() for i in picture.names}
    for i in entitled:
        context[i] = True
    for start, picture in pictures.items():
        ends[start] = picture.end
    title = (packet.get("document") or {}).get("title") or ""
    named = tokens(title) + 1 if title else 0

    def table_at(i):
        """The table whose names a unit that starts at line i repeats: that of the line, or that of rows that go on
        from an earlier page when only context, such as the heading above them, stands between."""
        if (
            goes_on
            and table_of[i] is None
            and i < goes_on[0]
            and all(context[j] for j in range(i, goes_on[0]))
        ):
            return -1
        return table_of[i]

    beside = {}

    def beside_heading(rule):
        """The column names of a table for an excerpt. The heading above them has up to a third of the room, unless
        they need all of it."""
        if (rule, heading) not in beside:
            line, most = written[rule], NAMES - 1
            left = most - (min(tokens(heading) + 1, NAMES // 3) if heading else 0)
            beside[rule, heading] = _shorter(line, left, tokens) or _shorter(line, most, tokens)
        return beside[rule, heading]

    known = {}

    def parts(i, a):
        """Cuts a table row that does not fit in a unit with the names of its columns. The cuts are between its cells,
        from `a` on. Gives for each part its start and end, the names of its columns and the row for the index, the
        same names for an excerpt, and the cells that say which row it is where the part does not hold them. Empty
        cells need no names in the index. A cell that is longer than a unit is cut between words."""
        first, last = lines[i]
        own = table_at(i)
        if own not in known:
            plain = written.get(own, "")
            head = headers.get(own) or plain
            pipes = _cells(head)
            known[own] = _between(head, pipes), _between(plain, _cells(plain)), _counts(head, pipes, tokens)
        names, plain, names_to = known[own]
        row = lettering[first:last]
        pipes = _cells(row)
        cells = ["" if cell in ("←", "↑") else cell for cell in _between(row, pipes)]
        cells_to, count = _counts(row, pipes, tokens), len(pipes) - 1
        # The cells that say which row it is, of the passage and of the index: up to the first one with a word, or the
        # first alone, such as a year. A long one ends early. Several stand side by side, as a region and its goods, where
        # a cell without words follows them.
        few = next((k for k, p in enumerate(pipes[1:4], 1) if _LETTER.search(row, pipes[k - 1], p)), 1)
        few = next((k for k, cell in enumerate(cells[:4]) if k >= few and not _LETTER.search(cell)), few)
        labels = [
            [
                _shorter(line[: pipes[k]] + "|", size // 8, tokens) if any(cells[:k]) else ""
                for k in range(few + 1)
            ]
            for line in (text[first:last], row)
        ]
        names = names + [""] * (count - len(names))
        plain = plain + [""] * (count - len(plain))
        names_to = names_to + (names_to[-1:] or [0]) * (count + 1 - len(names_to))
        # A part needs the names of its own columns only, not those of all. In an excerpt they have the room that the
        # heading and the group leave.
        most = room + (tokens(columns[own]) + 1 if columns.get(own) else 0) - 4
        lead = min(tokens(heading) + 1, NAMES // 3) if heading else 0
        lead += tokens(groups[i]) + 1 if i in groups else 0
        at, start = min(max(0, bisect_right(pipes, a - first) - 1), count - 1), a
        while at < count:
            if not cells[at]:
                at += 1
                start = first + pipes[at]
                continue
            keys = min(few, at)
            which, key = labels[0][keys], labels[1][keys]
            label = tokens(key) if key else 0
            limit = max(NAMES // 2, NAMES - 8 - lead - label)
            free = most - label - (names_to[keys] - names_to[0])
            whole = text.startswith("|", start)
            end = at + 1
            while whole and end < count and names_to[end + 1] - names_to[at] <= limit:
                if names_to[end + 1] - names_to[at] + cells_to[end + 1] - cells_to[at] + 4 > free:
                    break
                end += 1
            stop = first + pipes[end] if end < count else last
            held = [c for c in range(at, end) if cells[c]]
            line = shown = ""
            if any(re.search(r"\w", names[c]) for c in held):
                held = [*range(keys if key else 0), *held]
                line = _shorter(_row(names[c] for c in held), size // 2, tokens)
                shown = _shorter(_row(plain[at:end]), limit + 4, tokens)
            left = max(8, most - label - (tokens(line) + 1 if line else 0))
            whole = whole and cells_to[end] - cells_to[at] < left
            for x, y in [(start, stop)] if whole else _pieces(text, start, stop, left, tokens):
                body = cells[at:end] if whole else [lettering[x:y].strip(" |")]
                yield x, y, line, (key[:-1] or "") + _row(filter(None, body)), shown, which
            at, start = end, stop

    result = []
    taken = {" ".join(primary.split())}
    current, above, heading, room = [], "", "", size
    # The heading above each line. A unit that takes a title along from the one before it starts at that title, and the
    # heading below the title is not above it.
    stood = {}
    # A line costs its own tokens and one separator. Charge the separator
    # after the last line too, as required by the fit tests below.
    used = 0

    def ruled(piece):
        """Whether a piece of a unit is the rule of a table alone. The rows below it can be one piece with it."""
        return piece[5] in rules and piece[1] == lines[piece[5]][1]

    def flush(part=None):
        nonlocal current, used
        # A stretch without text, such as the empty line after a passage's last line break, is no unit. Nor is the rule
        # below a row that ends the unit before it.
        bare = all(map(ruled, current))
        if not bare and text[current[0][0] : current[-1][1]].strip():
            a, b = current[0][0], current[-1][1]
            owners = dict.fromkeys(s[3] for s in current if s[3])
            cited = list(dict.fromkeys(k for key in owners for k in others.get(key, (key,)))) or ids
            stretch = lettering[a:b]
            # The heading above may be the title itself, or a path that starts with it, or hold the title together
            # with the first line of the stretch.
            lead = [title] if title and not shows(f"{heading}\n{stretch}", title) else []
            if lead and len(stretch.encode()) < _SHARE * len(title.encode()):
                lead = []
            # A part of a macro is searched by the short words for its steps, as a whole macro is.
            steps = stretch_view(f"{heading}\n{stretch}") if packet.get("kind") == "procedure" else ""
            found = "\n".join([*lead, steps]) if steps else ""
            # The layer builder drops a unit with the words of another one or of the whole macro. Steps that stand
            # twice in a macro keep the lines of its code, which tell them apart. The names of a macro in words can
            # also cost more than the line numbers that stay out.
            key = " ".join(found.split())
            if found and (key in taken or count_tokens(found) > size):
                found = ""
            taken.add(key)
            lead += [heading] if heading else []
            # The names of the table whose rows the unit starts with, not those of a table above it.
            own = table_at(current[0][5])
            names, inside = columns.get(own, ""), groups.get(current[0][5], "")
            if part:
                names, stretch, shown, label = part
            # The tokens of the stretch with what leads it, from the counts of its lines.
            named_by = [x for x in (*lead, names, inside) if x]
            held = tokens(stretch) + 1 if part else sum(seg[2] + 1 for seg in current)
            bound = held + sum(tokens(x) + 1 for x in named_by) - 1
            # The excerpt of a row repeats what names its table and its column names, the line that the passage
            # writes them on; the rule line below them names nothing. Prose continues the heading above it; the
            # title says which document, which the packet says already.
            if part:
                # A line of its own says which row it is, and the names stand right above their values.
                kept = _names([*lead, *filter(None, [inside, label, shown])], tokens)
            else:
                repeated = [*lead, beside_heading(own)] if names else [heading] if heading else []
                kept = "\n".join(filter(None, [_names(repeated, tokens), inside]))
            found = found or _compose(packet, stretch, lead, names, inside, bound, size)
            result.append((found, a, b, cited, kept))
        current = []
        used = 0

    def carry_heading(shown=()):
        """Keep the trailing context or dangling procedure condition in order, with its measured cost, but no line of
        the blocks in `shown`."""
        nonlocal current, used
        split = len(current)
        while (
            split
            and (current[split - 1][4] or current[split - 1][5] in proc_openers)
            and current[split - 1][3] not in shown
        ):
            split -= 1
        carry = current[split:]
        del current[split:]
        flush()
        if carry:
            begin(carry[0][5])
            current = carry
            used = sum(s[2] + 1 for s in current)

    def begin(i):
        """The room of a unit that starts at line i, after the heading above it, unless the unit starts
        with one of its own or that heading is long, and the column names of its table."""
        nonlocal heading, room
        if i in proc_scopes and not context[i]:
            heading = proc_scopes[i]
        else:
            # The names of columns are no heading.
            own = context[i] and i not in marks and not (i == top and owner[i]) and i not in entitled
            higher = above and stood.get(i, above)
            heading = "" if own or tokens(higher) > size // 4 else higher
        room = size - named - (tokens(heading) + 1 if heading else 0)
        names = columns.get(table_at(i), "")
        room -= tokens(names) + 1 if names else 0
        room -= tokens(groups[i]) + 1 if i in groups else 0

    def is_row(i):
        """Whether a line is a row of a table with several cells."""
        return table_at(i) is not None and not context[i] and _several(text, *lines[i])

    # The tables with so many columns that no unit has room for all their names: their rows are cut too.
    crowded = {r for r, line in columns.items() if not line and re.search(r"\w", written[r])}

    def filled(i, a, b):
        """The end of the piece of line i, from `a` on, that fills the current unit: whole sentences, or whole cells of a
        row. A piece of a sentence or cell fills it only where the unit has too few words of its own and is not half
        full of titles; otherwise the end is `a`."""
        left = room - used - 1
        if left < 8:
            return a
        cut = next(_pieces(text, a, b, left, tokens))[1]
        if is_row(i):
            pipes = _cells(text[a:b])
            return a + (pipes[bisect_right(pipes, cut - a) - 1] or cut - a)
        if cut == b:
            return b
        own = sum(seg[2] + 1 for seg in current if not seg[4] and seg[5] not in titles)
        return sentence_end(text, a, cut) or (a if own >= FEW or 2 * used >= size else cut)

    def fits_whole(i):
        """Whether the rows that go on with line i fit in a unit together with it, but not in the current one."""
        need = 0
        for k in range(i, ends[i]):
            need += tokens(text[slice(*lines[k])]) + 1
            if need > room:
                return False
        return used + need > room

    def showing():
        """The slide of the current unit's last block that has one."""
        return next((slide[s[3]] for s in reversed(current) if s[3] in slide), None)

    # The figure of the line, and the heading above it, which is that of the text below it again.
    picture, outside = None, ""
    for i, (a, b) in enumerate(lines):
        if a == b and owner[i] is None and (slide or spot is not None or pictures):
            # The empty line between two slides, or between a table and its text, is part of neither.
            continue
        n = tokens(text[a:b])
        if i and i in (top, below):
            other = owner[i] in slide and showing() not in (None, slide[owner[i]])
            # Between a list and a table, headings alone are no unit.
            if not (listed and i == top and all(s[4] or s[5] in titles for s in current)):
                flush()
            above = "" if other else over
        if picture and i >= picture.end:
            # A unit that begins within a figure ends with it.
            if current and current[0][5] > picture.first:
                flush()
            above, picture = outside if i != below or not over else above, None
        if i in pictures:
            picture, outside = pictures[i], above
        if current and owner[i] in slide and showing() not in (None, slide[owner[i]]):
            # A new slide starts a new unit; a heading line at the end goes with the slide below it. A
            # slide has its own title: a heading above an earlier slide is not repeated above it.
            above = ""
            carry_heading(slide)
        if (
            current
            and listed
            and a < b
            and listed[i] != listed[current[-1][5]]
            and (listed[i] or 4 * used >= size)
        ):
            # A heading above a list goes with it, and its last few lines with the text below them.
            carry_heading()
        if current and i in ends and (2 * used >= size or i in pictures) and fits_whole(i):
            # A question and its answers start a unit, rather than being cut, and so does a figure.
            carry_heading()
        if (
            row_labels
            and current
            and used >= size // _SHARE
            and table_of[i] in headers
            and table_of[i] == table_of[i - 1]
            and is_row(i)
            and (label := _label(text, a, b))
            and label in row_labels
            and label != _label(text, *lines[i - 1])
        ):
            flush()
        stood[i] = above
        if (
            current
            and owner[i] is not None
            and owner[i] == current[-1][3]
            and not context[i]
            and i not in proc_openers
            and current[-1][5] not in proc_headers
            and current[-1][5] not in proc_openers
            and used + n < room
            and table_at(i) not in crowded
        ):
            current[-1][1] = b
            current[-1][2] += n + 1
            used += n + 1
            continue
        apart = table_at(i) in crowded and is_row(i)
        if context[i] and current and not current[-1][4] and 2 * used >= size:
            if current[-1][5] in titles:
                carry_heading()
            # Titles alone can fill a unit too.
            if 2 * used >= size or used + n + 1 > room:
                flush()
        elif current and (n > room or apart or not headers) and is_row(i) and all(map(ruled, current)):
            # The rule below a row that is longer than a unit has no text.
            current, used = [], 0
        elif current and apart:
            flush()
        elif (
            current
            and n > room
            and not context[i]
            and room - used - 1 >= 8
            and (all(s[4] for s in current) or not is_row(i))
        ):
            # A line longer than a unit fills the room left in this one, then goes on in units of its own: no unit
            # holds a heading, a running line or a short line alone above it. A row of a table joins only the names
            # above it.
            cut = filled(i, a, b)
            if cut == a:
                carry_heading()
                cut = filled(i, a, b) if current else a
            if cut > a:
                current.append([a, cut, tokens(text[a:cut]), owner[i], False, i])
            flush()
            if cut >= b:
                continue
            a, n = cut, tokens(text[cut:b])
        elif current and used + n + 1 > room:
            # A heading at the end goes with the text that follows it, with as much of it as there is room for.
            carry_heading()
            if current and used + n + 1 > room:
                cut = a if context[i] or i in titles or is_row(i) else filled(i, a, b)
                if cut > a:
                    current.append([a, cut, tokens(text[a:cut]), owner[i], False, i])
                flush()
                if cut >= b:
                    continue
                if cut > a:
                    a, n = cut, tokens(text[cut:b])
        if not current:
            begin(i)
        if not current and (n > room or a > lines[i][0] or apart) and is_row(i):
            for start, end, *part in parts(i, a):
                current = [[start, end, tokens(text[start:end]), owner[i], False, i]]
                flush(part)
        elif not current and n > room:
            for start, end in _pieces(text, a, b, max(room, 8), tokens):
                flush()
                current = [[start, end, tokens(text[start:end]), owner[i], False, i]]
            # The lines below join the last piece.
            used = current[0][2] + 1
        else:
            current.append([a, b, n, owner[i], context[i], i])
            used += n + 1
        if i in proc_headers:
            above = proc_headers[i]
        elif picture:
            above = picture.over(i, outside, size // 4, tokens)
        elif context[i] and i not in marks:
            # The lines between the start of a table and its names, such as its heading, its caption and its titles,
            # stand above its rows together. The nearest ones count most.
            joined = above and rule is not None and top < i < rule
            above = f"{above}\n{text[a:b]}" if joined else text[a:b]
            while "\n" in above and tokens(above) > size // 4:
                above = above.split("\n", 1)[1]
    flush()
    if len(result) > 1 and (headers or packet.get("kind") == "table"):
        _distinguish(result, primary, lettering, size, tokens)
    if packet.get("kind") not in CODED and ("<su" in text or not text.isascii()):
        # A unit that keeps its layout marks is still searched by `m2` and `10^3`, not by their tags or characters.
        result = [(_typed(index, size), *rest) for index, *rest in result]
    return result


class _Picture:
    """The lines of a figure in a passage: the one below its last, those that name what stands below them, and for each
    line what a unit that begins below it has to repeat."""

    __slots__ = ("above", "end", "first", "names")

    def __init__(self, first, end):
        self.first, self.end, self.names, self.above = first, end, {first}, []

    def over(self, i, heading, most, tokens):
        """What stands above a unit that begins below line i: the titles, and the heading of the section where at most
        `most` tokens hold all."""
        names = self.above[i - self.first]
        whole = f"{heading}\n{names}" if heading and names else heading or names
        return whole if tokens(whole) <= most else names


def _pictures(packet, text, lines, size, tokens):
    """The figures of a passage by their first line."""
    found = {}
    for figure in packet["figures"]:
        start, end = figure["span"]
        first = bisect_left(lines, (start,))
        last = next((i for i in range(first, len(lines)) if lines[i][0] >= end), len(lines))
        name = figure.get("title") or ""
        title = next((i for i in range(first, last) if name and name in text[slice(*lines[i])]), first)
        shown = text[slice(*lines[title])] if name else ""
        if tokens(shown) > size // 8:
            _, stop = next(_pieces(name, 0, len(name), size // 8 - 1, tokens))
            shown = f"{name[:stop].rstrip()}…"
        part = PART.format(figure.get("part"), figure.get("parts"))
        picture = found[first] = _Picture(first, last)
        # The texts since the title or the last row, by their lines, and what names the rows below them.
        since, led, tables, row = {}, [], 0, False
        for i in range(first, last):
            line = text[slice(*lines[i])]
            if line.startswith("|"):
                if not row:
                    tables += 1
                    led = named_by(list(since.values()), tables == 1, lambda line: tokens(line) < FEW)
                    # They stand right above the rows, or a title alone further up.
                    near = [*since][len(since) - len(led) :]
                    near = (
                        near if [since[k] for k in near] == led else [k for k in since if since[k] == led[0]]
                    )
                    picture.names.update(near)
                row = True
            elif line and line != part:
                if row:
                    since, led, row = {}, [], False
                if i > title:
                    since[i] = line
                    # A title within the figure stands above the text below it, too.
                    led = [line] if BOLD.fullmatch(line) and tokens(line) < FEW else led
            picture.above.append("\n".join(filter(None, [shown, *led])))
        picture.names.add(title)
    return found


def _typed(index, size):
    """An index text with its raised and lowered figures as people type them. `10^2` and `m2` can take a token more than
    `10²` and `㎡`, but not more than their tags: a full unit keeps such characters."""

    def fits(view):
        return count_tokens(view) <= size

    view = _typed_scripts(index)
    if view == index or not _costly_signs(index) or fits(view):
        return view
    view = typed_to_fit(index, _typed_scripts, fits)
    if view is None and "<su" in index:
        view = _released_signs(_typed_scripts(_held_signs(index, 0)))
    return view or index


def _procedure_headers(packet, text, lines, limit, tokens):
    """Map header and trigger lines of each macro or source block to the preamble repeated on later units."""
    kind = packet.get("kind")
    if kind not in {"procedure", "code"}:
        return {}
    headers = {}
    i = 0
    while i < len(lines):
        a, b = lines[i]
        line = text[a:b]
        if kind == "code" and line.startswith("Source of "):
            headers[i] = line
            i += 1
            continue
        if kind == "procedure" and line.startswith("Macro "):
            parts = [line]
            end = i + 1
            while end < len(lines):
                ca, cb = lines[end]
                nxt = text[ca:cb]
                if nxt.startswith(("Starts ", "Called by ", "Gets ", "Shares ")) or nxt.endswith(
                    ("that changed", "were selected", "were double-clicked", "were right-clicked")
                ):
                    if nxt != "Starts from Excel’s Macros dialog":
                        candidate = "\n".join([*parts, nxt])
                        if tokens(candidate) <= limit:
                            parts.append(nxt)
                    end += 1
                else:
                    break
            joined = "\n".join(parts)
            for j in range(i, end):
                headers[j] = joined
            i = end
            continue
        i += 1
    return headers


def _procedure_scopes(packet, text, lines, proc_headers, limit, tokens):
    """For each line inside a procedure block, compute the macro preamble plus active enclosing
    branch/loop opener lines (e.g. `• for ...:`, `• if ...:`) within `limit`, and return the set of
    block-opener line indexes so a split never strands an opener at the end of a unit."""
    if packet.get("kind") != "procedure":
        return {}, set()
    scopes = {}
    openers = set()
    base = ""
    stack: list[tuple[int, str]] = []
    for i, (a, b) in enumerate(lines):
        line = text[a:b]
        if i in proc_headers:
            base = proc_headers[i]
            if line.startswith("Macro "):
                stack.clear()
            continue
        stripped = line.lstrip(" ")
        if not stripped.startswith("• "):
            if base and tokens(base) <= limit:
                scopes[i] = base
            continue
        indent = len(line) - len(stripped)
        while stack and stack[-1][0] >= indent:
            stack.pop()
        if base or stack:
            chosen = []
            # Prefer innermost condition/loop headers first while keeping outer-to-inner order.
            for _, opener in reversed(stack):
                trial = "\n".join(([base] if base else []) + [opener, *chosen])
                if tokens(trial) <= limit:
                    chosen.insert(0, opener)
            joined = "\n".join(([base] if base else []) + chosen)
            if joined and tokens(joined) <= limit:
                scopes[i] = joined
        if stripped.rstrip().endswith(":"):
            openers.add(i)
            stack.append((indent, line))
    return scopes, openers


def _distinguish(pieces, primary, lettering, size, tokens):
    """Keep different runs of rows when their words alone would be merged by the layer builder."""
    groups = defaultdict(list)
    for i, (index, *_) in enumerate(pieces):
        groups[" ".join(index.split())].append(i)
    whole = " ".join(primary.split())
    for key, group in groups.items():
        if len(group) == 1 and key != whole:
            continue
        # Identical copies need no new index text. Only different source rows can disambiguate a tie.
        bodies = [lettering[slice(*pieces[i][1:3])] for i in group]
        if key != whole and len(set(bodies)) == 1:
            continue
        for i, body in zip(group, bodies, strict=True):
            if "|" not in body or not any(c.isdigit() for c in body):
                continue
            _, a, b, cited, names = pieces[i]
            # Keep the pipes here because dropping empty cells can make amounts in different columns tie again.
            body = _COVERED.sub("", body)
            index = f"{names}\n{body}" if names else body
            # Each source stretch already fits the token budget. A long display header can exceed
            # the index allowance, in which case it still stays with the excerpt.
            pieces[i] = (index if tokens(index) <= size else body, a, b, cited, names)


def heads(pieces, text):
    """Units that the native reader cut in `text`, as (index text, start, end, citation IDs, names). A unit that
    comes with its names keeps them. For the others, the reader puts the same names above the rows of every unit
    of a passage, such as the sheet: the lines that all their index texts start with. The first unit holds them in
    its stretch, and so does a unit whose stretch starts with them."""
    if all(len(piece) > 4 for piece in pieces):
        return [(*piece[:4], _given(piece[4])) for piece in pieces]
    lines = [piece[0].split("\n") for piece in pieces]
    common = []
    if len(pieces) > 1:
        for same in zip(*lines, strict=False):
            if any(line != same[0] for line in same):
                break
            common.append(same[0])
    # A unit of nothing but these names has no rows to put them above.
    common = common[: min(len(x) for x in lines) - 1] if lines else []
    found = []
    for index, start, end, cited, *given in pieces:
        names = _given(given[0]) if given else ""
        if not given and start > 0 and common:
            first = text[start:end].split("\n", 1)[0]
            names = _names([x for x in common if not first.startswith(x)], count_tokens)
        found.append((index, start, end, cited, names))
    return found


def _given(names):
    """Names that the native reader gives a unit, as lines."""
    return names if isinstance(names, str) else "\n".join(names or ())


def _names(parts, measure):
    """The names to put above a stretch, at most NAMES tokens of them. The nearest names are kept first: the
    column names of a row before the heading above its table, and that heading before the title."""
    kept, used = [], 0
    for part in reversed(parts):
        cost = measure(part) + 1
        if part and used + cost <= NAMES:
            kept.append(part)
            used += cost
    return "\n".join(reversed(kept))


def _shorter(header, room, measure):
    """A row of column names in at most `room` tokens, shortened where it takes more. Empty without room for all. Above
    the rows of each unit a name needs no address."""
    header = unlinked(header)
    if measure(header) <= room:
        return header
    names = _shorter_names(_row_cells(header), max(0, room))
    return f"| {' | '.join(names)} |" if names else ""


def _unnamed(packet, spots):
    """The places of the tables of a passage whose columns no row names, nor another table that they go on with. `spots`
    are the places of all."""
    places = spots or [[0, len(packet["text"])]]
    return [
        place
        for place, table in zip(places, tables_of(packet), strict=False)
        if table.get("header_rows") == [] and "header_table" not in table
    ]


def _tables(text, lines, borders=()):
    """The Markdown tables of a passage: for each line, the rule line of the table that it is a row of, or None;
    and for each rule line, the column names on the line above it. A table's rows follow its rule line, each
    starting with a pipe, until a line does not or another block starts at one of the `borders`."""
    table_of, headers, current = [None] * len(lines), {}, None
    for i, (a, b) in enumerate(lines):
        line = text[a:b]
        if current is not None and line.startswith("|") and i not in borders:
            table_of[i] = current
            continue
        current = None
        above = text[lines[i - 1][0] : lines[i - 1][1]] if i else ""
        if "|" in line and "-" in line and not line.strip(" |:-") and "|" in above and i - 1 not in headers:
            headers[i] = above
            current = i
    return table_of, headers


def _groups(text, lines, table_of, names, titled, tall, room, tokens):
    """For the rows of the Markdown tables of a passage, the rows that name their group, as a passage repeats them
    where it goes on with a table: the titles above them, the label that stands alone in its row, and what a row with
    an empty first cell goes on with: the label of the last row that has one, or all of that row where this one has a
    value below none of its cells, as an answer below its question. A table without `names` of its columns has no
    labels that stand alone. In a `tall` table, whose cells can reach down over several rows, a sign stands for the text
    above it, and a row that has some goes on with all of these. Also gives the lines that stay with the next one, which
    are the titles and the rows that others go on with, and for each of those rows the line behind the last one that does.

    A title is as wide as its table, which is `titled` then: nothing follows it, neither the empty cell behind a label
    nor the sign of the columns that a merged one covers. Titles that follow each other are the levels of one, unless
    they are so many that they make a list. The nearest ones that fit in `room` count, and a row that takes more is
    told by its label."""
    found, held, ends = {}, set(), {}
    known = {table for table, line in names.items() if len(line.replace("|", " ").split()) > 1}
    blank = "  |" if titled else ""
    table = None
    for i, (a, b) in enumerate(lines):
        if table_of[i] is None or _ruled(text[a:b]):
            continue
        named = table_of[i] in known
        if table_of[i] != table:
            table, titles, run, group, opening, above = table_of[i], [], 0, "", None, None
            tops = []
        # Rows that begin with an empty cell go on with the label above them.
        alone = "" if not titled and text.startswith("\n|  |", b) else _alone(text, a, b)
        if alone and titled and not _several(text, a, b):
            if not 0 < run < _LEVELS:
                titles = []
            if titles:
                found[i] = "\n".join(titles)
            titles = [*titles, alone]
            while len(titles) > 1 and sum(tokens(line) + 1 for line in titles) > room:
                titles = titles[1:]
            run, group, opening, above = run + 1, "", None, None
            held.add(i)
            continue
        run, whole, last = 0, "", ""
        if not named:
            alone = ""
        covered = opening is not None and not alone and text.startswith(_OPEN[1], a, b)
        start = _label(text, *lines[opening]) if covered else ""
        if covered and not start:
            start = _start(text, *lines[opening])
        elif not tall and not start.endswith("… |"):
            # Below a short text the sign is the text of the file.
            start = ""
        if alone:
            group, opening, above = "", None, None
        elif not start and not text.startswith(_OPEN[0], a, b):
            opening, above = i, None
        # A row of amounts without a label is a sum, and not one that belongs to the last label.
        elif opening is not None and (start or _LETTER.search(text, a, b)):
            if above is None:
                cells = _row_cells(text[slice(*lines[opening])])
                own = _begun(cells)
                # With nothing but a label it says no more than that.
                whole = _once(cells, own) if own - {0} else ""
                label = start or _label(text, *lines[opening])
                above = own, whole if tokens(whole) <= room else "", label and label + blank
                held.add(opening)
            ends[opening] = i + 1
            own, whole, last = above
            cells = _row_cells(text[a:b]) if whole else ()
            if any(cells[k] != "↑" and k not in own for k in _begun(cells)):
                last = whole
        if tall:
            tops, labels = _below(_row_cells(text[a:b]), tops)
            while len(labels) > 1 and tokens(_row(labels)) > room:
                labels = labels[: max((k for k, label in enumerate(labels[:-1]) if label), default=0) + 1]
            # The first label alone has the form that it has above rows that leave it out.
            if len(labels) > 1 and not (last and last == whole):
                last = _row(labels)
        if over := [line for line in (*titles, group, last) if line]:
            found[i] = "\n".join(over)
        if alone:
            # One sign says that it is merged over several columns.
            group = alone + (" ← |" if text.endswith("| ← |", a, b) else blank)
    return found, held, ends


def _below(cells, tops):
    """The texts that stand in a table row or above its signs, given those of the row before, and the ones above the signs,
    each in its place."""
    texts = [tops[k] if cell == "↑" and k < len(tops) else cell for k, cell in enumerate(cells)]
    texts = ["" if cell in ("←", "↑") else cell for cell in texts]
    labels = [unlinked(texts[k]) if cell == "↑" else "" for k, cell in enumerate(cells)]
    labels = [label if len(label) <= _LABEL else _brief(label[: _LABEL - 2]) for label in labels]
    while labels and not labels[-1]:
        labels.pop()
    return texts, labels


def _begun(cells):
    """The columns in which the cells of a table row begin. A text over several columns stands in each of them, or a
    sign does."""
    return {
        k
        for k, cell in enumerate(cells)
        if cell and not (k and (cell.startswith("←") or cell == cells[k - 1] and _LETTER.search(cell)))
    }


def _once(cells, begun):
    """A table row with each of its cells once, and with signs where they reach further: one is enough behind the last
    one."""
    end = max(begun) + 1
    end += end < len(cells) and bool(cells[end])
    return _row(cells[k] if k in begun else cells[k] and "←" for k in range(end))


# A cell of a merged table that the name of its column stands in front of.
_NAMED = re.compile(r"[^|\n] R[1-9]\d*C[1-9]\d*(?::R[1-9]\d*C[1-9]\d*)?=")


def _titles(packet, text, lines, placed, room, tokens):
    """For the lines of a table with merged cells, the titles above each of them, as the passage writes them, and the
    lines that hold titles: cells over the whole width of the table, as `_merged` reads them. Those above the names of
    its columns name the whole table, the others the rows below them, up to the next one. A passage that begins below
    a title repeats it, so that its text tells all titles of its rows. The nearest ones that fit in `room` count."""
    width = max(int(m[0][m[0].rindex("C") + 1 : -1]) for m in _ADDRESS.finditer(text))
    # Where the rows have names, titles from the first row on stand above the names. A part of a table on a later page
    # has the names of the first part: no names stand below the titles in its first rows.
    later = any(node.get("signal") == "continues" for node in packet.get("context_nodes") or ())
    top = 0 if later or not _NAMED.search(text) else 1
    whole, group, fresh = [], [], False
    above, held = {}, set()
    for i, (a, _) in enumerate(lines):
        cell = wide(text, a) if placed[i] else None
        if cell and 1 < width == cell[1]:
            if not fresh:
                group, fresh = [], True
            above[i] = (*whole, *group)
            own = group
            if cell[0] == top:
                own, top = whole, top + 1
            if 0 < len(cell[2]) <= TITLE:
                own.append(i)
                held.add(i)
            continue
        fresh = fresh and not placed[i]
        above[i] = (*whole, *group)
    told = {}
    for own in {*above.values()}:
        kept, left = [], room
        for title in reversed(own):
            line = text[slice(*lines[title])]
            left -= tokens(line) + 1
            if left < 0:
                break
            kept.append(line)
        told[own] = "\n".join(reversed(kept))
    return {i: told[own] for i, own in above.items() if told[own]}, held


def _alone(text, a, b):
    """The title of the rows below a table row that holds a short text in its first cell and nothing else."""
    pipe = _PIPE.search(text, a + 1, b)
    # Most rows have a second value, which is told without reading them to the end.
    if not pipe or pipe.end() < b and not text.startswith(("|  |", "| ← |"), pipe.start(), b):
        return ""
    if text[pipe.start() : b].strip("| ←"):
        return ""
    label = _label(text, a, b)
    return label if _LETTER.search(label) else ""


def _label(text, a, b):
    """The first cell of a table row as a row of its own, if it is short."""
    pipe = _PIPE.search(text, a + 1, min(b, a + 2 * _LABEL))
    if text.find("](", a, pipe.start() if pipe else min(b, a + 2 * _LABEL)) >= 0:
        cell, whole = _worded(text, a, b)
        cell = cell if whole else ""
    else:
        cell = text[a + 1 : pipe.start()].strip() if pipe else ""
    return f"| {cell} |" if 0 < len(cell) <= _LABEL else ""


def _start(text, a, b):
    """The start of the first cell of a table row, which is too long to be repeated, as a row of its own."""
    end = min(b, a + _LABEL)
    if text.find("](", a, end + _LABEL) < 0:
        return f"| {_brief(text[a + 1 : end].strip())} |"
    cell, whole = _worded(text, a, b)
    return f"| {cell if whole and len(cell) < _LABEL else _brief(cell[: _LABEL - 2])} |"


def _worded(text, a, b):
    """The first cell of a table row without the addresses of its links, which name no row, and whether all of it is
    here. An address can be longer than the words of the cell by far."""
    end = min(b, a + 40 * _LABEL)
    pipe = _PIPE.search(text, a + 1, end)
    return unlinked(text[a + 1 : pipe.start() if pipe else end].strip()), pipe is not None


def _brief(cell):
    """The start of a cell, which is too long to be repeated. No tag and no escape is cut in two."""
    return f"{_CUT.sub('', cell.rpartition(' ')[0] or cell)}…"


def _row(cells):
    return f"| {' | '.join(cells)} |"


def _counts(line, places, measure):
    """The tokens of a line before each of these places in it."""
    if ends := getattr(measure, "token_ends", None):
        stops = ends(line) if line else []
        return [bisect_left(stops, at) for at in places]
    return [measure(line[:at]) for at in places]


def _cells(line):
    """Where the pipes of a Markdown table row stand in it, between and around its cells; a pipe after a
    backslash is text of a cell."""
    return (
        [m.start() for m in _PIPE.finditer(line)]
        if line.startswith("|") and line.rstrip().endswith("|")
        else []
    )


def _row_cells(line):
    """The texts of the cells of a Markdown table row."""
    return _between(line, _cells(line))


def _several(text, a, b):
    """Whether a line is a row of a Markdown table with more than one cell."""
    while b > a and text[b - 1] == " ":
        b -= 1
    pipe = _PIPE.search(text, a + 1, b) if text.startswith("|", a, b) and text.endswith("|", a, b) else None
    return pipe is not None and pipe.end() < b


def _between(line, pipes):
    """The cells of a row: the text between each two of its pipes."""
    return [line[x + 1 : y].strip() for x, y in itertools.pairwise(pipes)]


def _continued(packet, text, lines, table_of, headers):
    """(first line, last line, column names) of the rows that a passage starts its first table with, where the
    reader links that table to one that it continues on an earlier page, and the rows name no columns of their
    own: no rule line below them, and no first row that repeats a name in its column. Else None."""
    names = next(
        (
            r["names"]
            for r in packet.get("context_nodes") or ()
            if r.get("signal") == "continues" and r.get("names")
        ),
        "",
    )
    rows = [i for i, (a, b) in enumerate(lines) if text[a:b].startswith("|")]
    if not names or not rows or table_of[rows[0]] is not None or rows[0] + 1 in headers:
        return None
    first = last = rows[0]
    while last + 1 < len(lines) and text[slice(*lines[last + 1])].startswith("|") and last + 2 not in headers:
        last += 1
    row = text[slice(*lines[first])]
    theirs, ours = _cells(names), _cells(row)
    if not theirs or len(theirs) != len(ours):
        return None
    if any(x and x == y for x, y in zip(_between(row, ours), _between(names, theirs), strict=True)):
        return None
    return first, last, names


def _announces(line, measure, most=UNIT // 2):
    """Whether a line announces what follows it: a short heading, or where the document does not mark it as one, a short
    line that is bold from end to end and no sentence, or a paragraph of fewer than `most` tokens with a colon at its
    end. A longer one says enough by itself, and what it introduces would have little room beside it in a unit."""
    line = line.strip()
    bare = line.rstrip("*_ ")
    colon = bare.endswith((":", "："))
    # A heading starts with a hash or an emphasis mark. Ordinary prose needs no
    # search for letters or bold spans unless it ends in a colon.
    if not colon and not line.startswith(("#", "*", "_")):
        return False
    if line.startswith("|") or not _LETTER.search(bare):
        return False
    if not colon:
        most = FEW
        plain = line.split("**")[::2]
        bold = len(plain) > 1 and not any(part.strip("*_ ") for part in plain) and not bare.endswith(_ENDS)
        if not bold and heading_text(line) == line:
            return False
    return len(line.encode()) < most or measure(line) < most


def _pieces(text, a, b, budget, measure):
    """Places that cut one long line where sentences end or else between words, each at most `budget` tokens of
    `measure`."""
    from .layout import _split

    at = a
    for part in _split(text[a:b], "", budget, measure, sentences=True):
        yield at, at + len(part)
        at += len(part)


def _within(text, limit, measure):
    fits = getattr(measure, "fits", None)
    return fits(text, limit) if fits is not None else measure(text) <= limit


def told(text, pieces, measure=count_tokens, slides=False):
    """The units `pieces` of a passage, as one unit where each of them would give a reader the whole passage.

    An excerpt gives the lines around its unit too, so that the parts of a short passage, such as a small table and the
    few lines that explain it, all give the same text: the second hit tells its reader nothing. A part that fills half
    a unit by itself is found better alone. The units of `slides` are never one: a slide has few words, which say best
    by themselves what it is about."""
    if slides or len(pieces) < 2 or len(text) > _WIDEST * EXCERPT:
        return pieces
    if not _within(text, EXCERPT, measure) or any(measure(piece[0]) >= UNIT // 2 for piece in pieces):
        return pieces
    return [reduce(_joined, pieces)]


def _joined(first, second):
    """Two units of a short passage that follow each other as one. What leads the second, such as the title and the
    names of its columns, stands once. The passage has all that an excerpt would put above it."""
    lines, more = first[0].split("\n"), second[0].split("\n")
    led = next((k for k, line in enumerate(more) if line not in lines), len(more))
    ids = list(dict.fromkeys([*first[3], *second[3]]))
    return "\n".join([*lines, *more[led:]]), first[1], second[2], ids, ""


def widen(text, start, end, names="", size=EXCERPT, measure=count_tokens, tall=False, sheet=False):
    """The stretch that an excerpt gives for the unit [start, end) of `text`, and the names to put above it.

    A passage that fits in an excerpt is given whole. In a longer one, whole lines around the unit join it, one below
    and one above in turn, while the names and the stretch hold at most `size` tokens and the lines above at most half
    of the room that the unit and its names leave; then a piece of the next line below fills what is left, cut at a
    sentence end, else between words. A title joins only with text below it. Rows above join only from the unit's own
    table, whose column names the names repeat: a row is never given without them, and a table above is not entered
    from below. In a `tall` table, whose cells can reach down over several rows, a row above does not join where its
    signs stand for other labels. Neither does a row of a `sheet` above one that begins a group. A line of the names
    that the lines above the unit show already is not repeated.
    Returns (start, end, names)."""
    if start == 0 and end == len(text):
        return start, end, names
    if len(text) <= _WIDEST * size and _within(text, size, measure):
        return 0, len(text), ""
    room = size - (measure(names) + 1 if names else 0) - measure(text[start:end])
    if room <= 0:
        return start, end, names
    # The lines above take at most half of the room. The names give what stands above a unit, its heading and its
    # column names, and the text that follows the found part keeps its share, also where the next line is long;
    # the found part then stands in the first half of what its excerpt adds.
    upper = room // 2
    top, bottom = start, end
    first = text[text.rfind("\n", 0, start) + 1 : _line_end(text, start)]
    after = text[_line_end(text, start) + 1 : _line_end(text, _line_end(text, start) + 1)]
    # The unit starts on a row of a table, not on its column names: the rows above it, up to its rule line, are
    # rows of the same table.
    in_rows = first.startswith("|") and not _ruled(first) and not _ruled(after)
    # The last of the names can be the title or label of the rows, or the row that they go on with. The row that has it
    # is the first one to join, so that no row of another group stands below it. For the same reason a title keeps the
    # rows above it out. The other names are those of the columns, if the table has some.
    # A sign says there that a cell is merged, where the row itself can have the text again.
    group = [line.partition("| ← |")[0] for line in names.split("\n") if line.startswith("|")]
    if len(group) != 1 or not _unruled(text, group[0], start):
        group = group[1:]

    def signed(at):
        """The columns in which the row there has nothing but the sign of a cell from above."""
        return {k for k, cell in enumerate(_row_cells(text[at : _line_end(text, at)])) if cell == "↑"}

    # Of the columns of the first row those whose signs stand for the labels among the names.
    signs = signed(text.rfind("\n", 0, start) + 1) if tall and in_rows and group else set()
    if signs:
        signs &= {k for k, label in enumerate(_row_cells(group[-1])) if label}
    if in_rows and _alone(first, 0, len(first)):
        in_rows = False

    # The names above a part of a row are those of its own cells, so that the part stays in them.
    upmost, downmost = 0, len(text)
    line, line_end = text.rfind("\n", 0, start) + 1, _line_end(text, start)
    part = in_rows and names and end <= line_end and end - start < line_end - line
    if part and _several(text, line, line_end):
        upmost = start
        while upmost > line and (text[upmost] != "|" or text[upmost - 1] == "\\"):
            upmost = max(line, text.rfind("|", line, upmost))
        after = _PIPE.search(text, end, line_end)
        downmost = after.start() if after and after.end() < line_end else line_end

    def above():
        if top <= upmost:
            return None
        if text[top - 1] != "\n":
            # The unit starts inside a long line: the rest of that line comes first.
            return max(upmost, text.rfind("\n", 0, top) + 1), top
        a = text.rfind("\n", 0, top - 1) + 1
        line = text[a : top - 1]
        if wide(text, top) and not wide(text, a):
            # A cell over the whole width of a table begins a group of rows: those above it are of another one.
            return None
        if sheet and _parted(line, text[top : _line_end(text, top)]):
            return None
        if line.startswith("|") and (not in_rows or _ruled(line)):
            return None
        if group and text.startswith(group[-1], top):
            return None
        # The last one to join is the row that has the text of such a label, and one with a sign for another label none.
        if tall and in_rows and not signs | signed(a) <= signed(top):
            return None
        # Rows without a label go on with one further up.
        if in_rows and line.startswith(_OPEN) and not text.startswith(_OPEN, top):
            return None
        return a, top - 1

    def below():
        a = bottom if bottom < len(text) and text[bottom] != "\n" else bottom + 1
        return (a, min(downmost, _line_end(text, a))) if a < downmost else None

    def cost(step, from_end, limit):
        a, b = step
        wide = _WIDEST * max(1, limit)
        if b - a > wide and measure(text[b - wide : b] if from_end else text[a : a + wide]) > limit:
            return limit + 1
        return measure(text[a:b]) + 1

    open_above, open_below, rest = True, True, None
    while open_above or open_below:
        if open_below:
            step = below()
            spent = cost(step, False, room) if step else 0
            if step is None or spent > room:
                open_below, rest = False, step
            else:
                bottom, room = step[1], room - spent
        if open_above:
            step = above()
            limit = min(room, upper)
            spent = cost(step, True, limit) if step else 0
            if step is None or spent > limit:
                open_above = False
            else:
                if not text[step[0] : step[1]].startswith("|"):
                    in_rows = False
                top, room, upper = step[0], room - spent, upper - spent
    if rest is not None and room - 1 >= 8:
        # The next line below is longer than what is left: a piece of it, as the fill of a unit takes one.
        stop = min(rest[1], rest[0] + _WIDEST * room)
        cut = next(_pieces(text, rest[0], stop, room - 1, measure))[1]
        whole = sentence_end(text, rest[0] + (cut - rest[0]) // 2, cut)
        cut = rest[0] + len(text[rest[0] : whole].rstrip()) if whole else cut
        # A line that begins with a long raised text can only be cut inside of it.
        torn = text.find("<su", rest[0], cut + 2) >= 0 and _TORN.search(text, rest[0], cut)
        bottom = bottom if torn else cut
    # A title says nothing without the text below it, and an empty line at the edge nothing at all.
    while top < start and text[top] == "\n":
        top += 1
    while (line := text.rfind("\n", end, bottom)) >= 0:
        last = text[line + 1 : bottom]
        if last and (bottom == len(text) or not _announces(last, measure, FEW)):
            break
        bottom = line
    shown = {line.strip() for line in text[top:start].split("\n")}
    kept = [part for part in names.split("\n") if part.strip() not in shown] if names else []
    if group and text.startswith(group[-1], top) and top < start:
        kept = [part for part in kept if part.partition("| ← |")[0] != group[-1]]
    elif signs and top < start and not signs & signed(top):
        kept = [part for part in kept if part != group[-1]]
    return top, bottom, "\n".join(kept)


def sentence_end(text, start, end):
    """The end of the last sentence that ends in text[start:end], behind the space that follows it, or None."""
    found = None
    for m in _SENTENCE.finditer(text, start, end + 1):
        if m.end() <= end and not (m[1] and (m[1].islower() or m[1].isnumeric())):
            found = m.end()
    return found


def _line_end(text, at):
    end = text.find("\n", at)
    return len(text) if end < 0 else end


def _parted(above, line):
    """Whether a row of a worksheet begins a group, so that the one above it is of another one: its value is alone, or
    it has one at the left where the other has none."""
    alone = " | " in above and " | " not in line
    return alone or above.startswith(" | ") and not line.startswith(" | ")


def _ruled(line):
    return "|" in line and "-" in line and not line.strip(" |:-")


def _unruled(text, line, end):
    """Whether the last row before `end` that starts with this line has no rule below it, so that it names no columns."""
    at = text.rfind("\n" + line, 0, end) + 1
    below = _line_end(text, at) + 1
    return text.startswith(line, at) and not _ruled(text[below : _line_end(text, below)])


def _compose(packet, stretch, lead, columns, inside, bound, size):
    """The index text of a unit of at most `size` tokens: what leads it, then its stretch without layout marks,
    unless dropping the marks costs more tokens than keeping them, which cost `bound` tokens. `inside` are the
    rows that name the group of its first row."""
    # The heading that a later unit repeats reads as it does in the first one.
    lead = [unsigned(line, getattr(packet, "_headings", ())) for line in lead]
    if packet.get("kind") not in LITERAL:
        # It can be a row of the table above the names of the columns, and a caption can have marks of its own.
        prose, rows = projections(packet)
        lead = [
            "\n".join(rows(part) if part.startswith("| ") else part for part in line.split("\n"))
            for line in lead
        ]
        lead = [prose(unlinked(line)) for line in lead]
    if inside:
        stretch = f"{inside}\n{stretch}"

    def read(stretch):
        if columns:
            named, rows = table(packet, columns, stretch.split("\n"))
            body = "\n".join([named, *rows]) if named else "\n".join(rows)
        else:
            body = project(packet, stretch)
        return "\n".join([*lead, body])

    view = read(stretch)
    plain = "\n".join([*lead, *([columns] if columns else []), stretch])
    if view == plain or (cost := count_tokens(view)) <= bound:
        return view
    # `10^2` and `m2` can take more than `10²` and `㎡`, and do so with the marks as well.
    marked = typed(packet, plain)
    if marked == plain:
        return plain
    if cost > size:
        return typed_to_fit(stretch, read, lambda view: count_tokens(view) <= size) or plain
    return view if cost <= count_tokens(marked) else plain
