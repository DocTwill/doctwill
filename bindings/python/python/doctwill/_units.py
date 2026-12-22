"""Search units: small stretches of one passage, each with its own index text, citations and place.

A passage can hold up to `chunk_size` tokens, which suits the model that reads it, while an encoder finds a
short stretch better than a long one. A unit is at most `UNIT` tokens of index text. It ends where a block,
a table row or a line ends, and a heading starts a new unit once the current one is half full. A unit never
holds two slides: a presentation shows one slide at a time, and its writer gives each slide one point. Each
unit repeats what a reader of that stretch alone would miss: the document title, the heading above it, the
column names of its table and the title of the group that its first row belongs to. A passage that fits in one
unit and shows at most one slide is that unit.

A hit on a unit gives a reader its excerpt: the names that its stretch needs and lacks, on lines of their own, then
the stretch itself. Prose needs the heading above it. A row of a table needs what names its table and its column
names, the line that the passage writes them on, by which the index text found the unit. The stretch of an excerpt
is the unit's own, widened with the lines around it in its passage until the excerpt holds about one unit of
tokens: a unit is cut small so that the search finds it, and a reader of one hit also needs the lines beside it.
"""

from __future__ import annotations

import itertools
import re
from collections import defaultdict

from ._index import _ADDRESS, LITERAL, passage, project, table, unlinked
from ._native import _shorter_names, _TokenCounter, count_tokens, token_ends
from ._title import shows
from ._workflows import stretch_view

# Tokens of index text in one unit, the same for every format.
UNIT = 384
# A title takes at most this share of a unit, so that it cannot outweigh a short stretch.
_SHARE = 4
_PIPE = re.compile(r"(?<!\\)\|")
# Tokens of names that an excerpt repeats above its stretch: half a unit, the room that a unit gives the column
# names of its table, so that a reader sees each name that the search found it by. A title or heading that does
# not fit beside them goes first.
NAMES = UNIT // 2
# Tokens that an excerpt holds with its names: a hit gives as much text as the search reads for one unit.
EXCERPT = UNIT
_LETTER = re.compile(r"[^\W\d_]")
# The most characters of a title or label of rows that units repeat, as in passages.
_LABEL = 120
# Bytes of a macro's description that a hit gives as a whole, about 512 tokens in any script. The index text of a
# macro is much shorter than its description, so that a long one would fit in one unit, and a reader of the hit would
# lose its last steps.
MACRO = 2048
# The end of a sentence, where a piece of a line at the end of an excerpt is cut first.
_SENTENCE = re.compile(r"[.!?](?=\s)|[。！？]")
# Characters per token that no text exceeds in practice: a stretch longer than this many characters for each
# token of room is measured from one end only, so that a line of a megabyte is not counted for every unit in it.
_WIDEST = 32


# A count of tokens is kept for one passage: its lines are counted for the units that its text is cut into and again
# for the excerpts that widen them. These limits bound what one passage may keep, also one handed in from outside
# ingest(); past them, a count is made without being kept. Counts are exact either way.
_KEPT_ENTRIES = 1 << 16
_KEPT_CHARACTERS = 1 << 24
_ordinary = count_tokens


def counter():
    """count_tokens for one passage, each text counted once while the limits allow; `token_ends` with it."""
    kept: dict[str, int] = {}
    held = 0
    # Distinct rows often share the same words and punctuation. Reuse
    # exact tokenizer pieces within this passage, even on a whole-line miss.
    count = _TokenCounter() if count_tokens is _ordinary else count_tokens

    def measure(value):
        nonlocal held
        found = kept.get(value)
        if found is None:
            found = count(value) if value else 0
            if len(kept) < _KEPT_ENTRIES and held + len(value) <= _KEPT_CHARACTERS:
                kept[value] = found
                held += len(value)
        return found

    measure.token_ends = token_ends
    return measure


def place(packet, texts) -> bool:
    """Give each cited block the place of its text in the packet text, as `span` [start, end), when every
    cited block with text stands there whole, on whole lines and in citation order. `texts` maps
    citation IDs to block text. A packet with any block found elsewhere gets no span at all."""
    text = packet["text"]
    found, at = [], 0
    for entry in packet.get("evidence", ()):
        body = texts.get(entry.get("id"))
        if not body:
            continue
        start = text.find(body, at)
        while start >= 0 and not _whole(text, start, start + len(body)):
            start = text.find(body, start + 1)
        if start < 0:
            return False
        found.append((entry, start, start + len(body)))
        at = start + len(body)
    for entry, start, end in found:
        entry["span"] = [start, end]
    return bool(found)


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
    long = packet.get("kind") == "procedure" and len(text.encode()) > MACRO
    fits = not long and (len(primary.encode()) <= size or count_tokens(primary) <= size)
    if len(set(slide.values())) < 2 and fits:
        return [(primary, 0, len(text), ids, "")]
    # Long lines are cut where their tokens end (`token_ends`); each piece is counted once, while it is cut.
    tokens = measure or counter()

    # A drawing's lettering in its index form, place for place (`ChunkPacket._lettering`): a unit takes its
    # stretch from it, so that a line cut between units is lowered as the whole line is.
    lettering = getattr(packet, "_lettering", None) or text
    lines, start = [], 0
    for line in text.split("\n"):
        lines.append((start, start + len(line)))
        start += len(line) + 1
    owner = [None] * len(lines)
    spans = [(e["span"], e["id"]) for e in evidence if "span" in e]
    k = 0
    for (a, b), key in spans:
        while k < len(lines) and lines[k][0] < a:
            k += 1
        while k < len(lines) and lines[k][1] <= b:
            owner[k] = key
            k += 1
    path = packet.get("context") or []
    first = text[: lines[0][1]]
    # Each Markdown table of the passage, by its rule line, and the table that each of its rows belongs to.
    table_of, headers = _tables(lettering, lines)
    # The column names of a table repeat on every unit of its rows, in at most half of it.
    columns = {r: _shorter(header, size // 2, tokens) for r, header in headers.items()}
    # An excerpt gives them as the passage writes them, also where a drawing is searched in lower case.
    written = {r: text[lines[r - 1][0] : lines[r - 1][1]] for r in headers}
    # The lines that name a table's columns and the rule below them, which a unit of its rows repeats.
    marks = {i for r in headers for i in (r - 1, r)}
    # A table near the start: the lines above it name it too.
    rule = next((r for r in headers if r < 6), None)
    # Rows that go on from a table on an earlier page without names of their own repeat the names of that table,
    # which the packet cites as context.
    if goes_on := _continued(packet, text, lines, table_of, headers):
        first, last, names = goes_on
        table_of[first : last + 1] = [-1] * (last + 1 - first)
        columns[-1] = _shorter(names, size // 2, tokens)
        written[-1] = names
    groups = _groups(text, lines, table_of, written)
    # Procedure and source blocks start with a header and trigger preamble. Repeat that preamble on
    # later search units so every split stretch keeps the macro name, what starts it, and any active
    # enclosing condition or loop header.
    proc_headers = _procedure_headers(packet, text, lines, size // 4, tokens)
    proc_scopes, proc_openers = _procedure_scopes(packet, text, lines, proc_headers, size // 3, tokens)
    if packet.get("kind") == "table" and _ADDRESS.search(text):
        # The line with the titles and the name of a row in a merged table stays with the values below it.
        placed = [bool(_ADDRESS.search(text, a, b)) for a, b in lines]
        proc_openers = {*proc_openers, *(i for i in range(len(lines) - 1) if placed[i] < placed[i + 1])}
    # A line without a cited block of its own is context: a heading line, or the header of a table.
    context = [
        a < b
        and (
            (i == 0 and bool(path) and (first == " › ".join(path) or first in path))
            or bool(spans and owner[i] is None)
            or (rule is not None and i <= rule)
            or i in marks
            or i in proc_headers
        )
        for i, (a, b) in enumerate(lines)
    ]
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

    result = []
    taken = {" ".join(primary.split())}
    current, above, heading, room = [], "", "", size
    # A line costs its own tokens and one separator. Charge the separator
    # after the last line too, as required by the fit tests below.
    used = 0

    def flush():
        nonlocal current, used
        # A stretch without text, such as the empty line after a passage's last line break, is no unit.
        if current and text[current[0][0] : current[-1][1]].strip():
            a, b = current[0][0], current[-1][1]
            cited = list(dict.fromkeys(s[3] for s in current if s[3])) or ids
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
            # The tokens of the stretch with what leads it, from the counts of its lines.
            named_by = [x for x in (*lead, names, inside) if x]
            bound = sum(seg[2] + 1 for seg in current) + sum(tokens(x) + 1 for x in named_by) - 1
            # The excerpt of a row repeats what names its table and its column names, the line that the passage
            # writes them on; the rule line below them names nothing. Prose continues the heading above it; the
            # title says which document, which the packet says already.
            repeated = [*lead, beside_heading(own)] if names else [heading] if heading else []
            kept = "\n".join(filter(None, [_names(repeated, tokens), inside]))
            found = found or _compose(packet, stretch, lead, names, inside, bound)
            result.append((found, a, b, cited, kept))
        current = []
        used = 0

    def carry_heading():
        """Keep the trailing context or dangling procedure condition in order, with its measured cost."""
        nonlocal current, used
        split = len(current)
        while split and (current[split - 1][4] or current[split - 1][5] in proc_openers):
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
            heading = "" if context[i] or tokens(above) > size // 4 else above
        room = size - named - (tokens(heading) + 1 if heading else 0)
        names = columns.get(table_at(i), "")
        room -= tokens(names) + 1 if names else 0
        room -= tokens(groups[i]) + 1 if i in groups else 0

    def showing():
        """The slide of the current unit's last block that has one."""
        return next((slide[s[3]] for s in reversed(current) if s[3] in slide), None)

    for i, (a, b) in enumerate(lines):
        n = tokens(text[a:b])
        if current and owner[i] in slide and showing() not in (None, slide[owner[i]]):
            # A new slide starts a new unit; a heading line at the end goes with the slide below it. A
            # slide has its own title: a heading above an earlier slide is not repeated above it.
            above = ""
            carry_heading()
        if (
            current
            and owner[i] is not None
            and owner[i] == current[-1][3]
            and not context[i]
            and i not in proc_openers
            and current[-1][5] not in proc_headers
            and current[-1][5] not in proc_openers
            and used + n < room
        ):
            current[-1][1] = b
            current[-1][2] += n + 1
            used += n + 1
            continue
        if context[i] and current and not current[-1][4] and 2 * used >= size:
            flush()
        elif current and n > room and not context[i] and room - used - 1 >= 8:
            # A line longer than a unit fills the room left in this one, then goes on in units of its own: no unit
            # holds a heading, a running line or a short line alone above it.
            cut = next(_pieces(text, a, b, room - used - 1, tokens))[1]
            current.append([a, cut, tokens(text[a:cut]), owner[i], False, i])
            flush()
            if cut >= b:
                continue
            a, n = cut, tokens(text[cut:b])
        elif current and used + n + 1 > room:
            # A heading at the end goes with the text that follows it.
            carry_heading()
            if current and used + n + 1 > room:
                flush()
        if not current:
            begin(i)
        if not current and n > room:
            for start, end in _pieces(text, a, b, max(room, 8), tokens):
                current = [[start, end, tokens(text[start:end]), owner[i], False, i]]
                flush()
        else:
            current.append([a, b, n, owner[i], context[i], i])
            used += n + 1
        if i in proc_headers:
            above = proc_headers[i]
        elif context[i] and i not in marks:
            above = text[a:b]
    flush()
    if len(result) > 1 and (headers or packet.get("kind") == "table"):
        _distinguish(result, primary, lettering, size, tokens)
    return result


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
    """A row of column names in at most `room` tokens, shortened where it takes more. Empty without room for all."""
    if measure(header) <= room:
        return header
    names = _shorter_names(_between(header, _cells(header)), max(0, room))
    return f"| {' | '.join(names)} |" if names else ""


def _tables(text, lines):
    """The Markdown tables of a passage: for each line, the rule line of the table that it is a row of, or None;
    and for each rule line, the column names on the line above it. A table's rows follow its rule line, each
    starting with a pipe, until a line does not."""
    table_of, headers, current = [None] * len(lines), {}, None
    for i, (a, b) in enumerate(lines):
        line = text[a:b]
        if current is not None and line.startswith("|"):
            table_of[i] = current
            continue
        current = None
        above = text[lines[i - 1][0] : lines[i - 1][1]] if i else ""
        if "|" in line and "-" in line and not line.strip(" |:-") and "|" in above and i - 1 not in headers:
            headers[i] = above
            current = i
    return table_of, headers


def _groups(text, lines, table_of, names):
    """For the rows of the Markdown tables of a passage, the rows that name their group, as a passage repeats them
    where it goes on with a table: the title above them, which stands alone in its row, and the label of the rows
    above that a row with an empty first cell goes on with. A table without `names` of its columns has none."""
    found = {}
    known = {table for table, line in names.items() if len(line.replace("|", " ").split()) > 1}
    table = label = None
    title = above = ""
    for i, (a, b) in enumerate(lines):
        if table_of[i] not in known:
            continue
        if table_of[i] != table:
            table, label, title, above = table_of[i], None, "", ""
        if text.startswith("|  |", a, b):
            if label is not None:
                label, above = None, _label(text, *lines[label])
            # A row of amounts without a label is a sum, and not one that belongs to the last label.
            if above and _LETTER.search(text, a, b):
                found[i] = f"{title}\n{above}" if title else above
                continue
        elif not text.startswith("\n|  |", b) and (alone := _alone(text, a, b)):
            label, title, above = None, alone, ""
            continue
        else:
            label = i
        if title:
            found[i] = title
    return found


def _alone(text, a, b):
    """The title of the rows below a table row that holds a short text in its first cell and nothing else."""
    pipe = _PIPE.search(text, a + 1, b)
    # Most rows have a second value, which is told without reading them to the end.
    if not pipe or pipe.end() < b and not text.startswith("|  |", pipe.start(), b):
        return ""
    if text[pipe.start() : b].strip("| "):
        return ""
    label = _label(text, a, b)
    return label if _LETTER.search(label) else ""


def _label(text, a, b):
    """The first cell of a table row as a row of its own, if it is short."""
    pipe = _PIPE.search(text, a + 1, min(b, a + 2 * _LABEL))
    cell = text[a + 1 : pipe.start()].strip() if pipe else ""
    return f"| {cell} |" if 0 < len(cell) <= _LABEL else ""


def _cells(line):
    """Where the pipes of a Markdown table row stand in it, between and around its cells; a pipe after a
    backslash is text of a cell."""
    return (
        [m.start() for m in _PIPE.finditer(line)]
        if line.startswith("|") and line.rstrip().endswith("|")
        else []
    )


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


def _pieces(text, a, b, budget, measure):
    """Places that cut one long line between words, each at most `budget` tokens of `measure`."""
    from .layout import _split

    at = a
    for part in _split(text[a:b], "", budget, measure):
        yield at, at + len(part)
        at += len(part)


def widen(text, start, end, names="", size=EXCERPT, measure=count_tokens):
    """The stretch that an excerpt gives for the unit [start, end) of `text`, and the names to put above it.

    Whole lines around the unit join it, one below and one above in turn, while the names and the stretch hold at
    most `size` tokens and the lines above at most half of the room that the unit and its names leave; then a
    piece of the next line below fills what is left, cut at a sentence end, else between words. Rows above join
    only from the unit's own table, whose column names the names repeat: a row is never given without them, and a
    table above is not entered from below. A line of the names that the lines above the unit show already is not
    repeated. Returns (start, end, names)."""
    if start == 0 and end == len(text):
        return start, end, names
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
    # The last of the names can be the title or label of the rows. The row that has it is the first one to join, so
    # that no row of another group stands below it. For the same reason a title keeps the rows above it out.
    group = [line for line in names.split("\n") if line.startswith("|")][1:]
    if in_rows and _alone(first, 0, len(first)):
        in_rows = False

    def above():
        if top == 0:
            return None
        if text[top - 1] != "\n":
            # The unit starts inside a long line: the rest of that line comes first.
            return text.rfind("\n", 0, top) + 1, top
        a = text.rfind("\n", 0, top - 1) + 1
        line = text[a : top - 1]
        if line.startswith("|") and (not in_rows or _ruled(line)):
            return None
        if group and text.startswith(group[-1], top):
            return None
        # Rows without a label go on with one further up.
        if in_rows and line.startswith("|  |") and not text.startswith("|  |", top):
            return None
        return a, top - 1

    def below():
        a = bottom if bottom < len(text) and text[bottom] != "\n" else bottom + 1
        return (a, _line_end(text, a)) if a < len(text) else None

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
        ends = [m.end() for m in _SENTENCE.finditer(text, rest[0] + (cut - rest[0]) // 2, cut)]
        bottom = ends[-1] if ends else cut
    shown = {line.strip() for line in text[top:start].split("\n")}
    kept = [part for part in names.split("\n") if part.strip() not in shown] if names else []
    if group and text.startswith(group[-1], top) and top < start:
        kept = [part for part in kept if part != group[-1]]
    return top, bottom, "\n".join(kept)


def _line_end(text, at):
    end = text.find("\n", at)
    return len(text) if end < 0 else end


def _ruled(line):
    return "|" in line and "-" in line and not line.strip(" |:-")


def _compose(packet, stretch, lead, columns, inside, bound):
    """The index text of a unit: what leads it, then its stretch without layout marks, unless dropping the
    marks costs more tokens than keeping them, which cost `bound` tokens. `inside` are the rows that name the
    group of its first row."""
    if packet.get("kind") not in LITERAL:
        # The heading that a later unit repeats reads as it does in the first one.
        lead = [unlinked(line) for line in lead]
    if inside:
        stretch = f"{inside}\n{stretch}"
    if columns:
        named, rows = table(packet, columns, stretch.split("\n"))
        body = "\n".join([named, *rows]) if named else "\n".join(rows)
    else:
        body = project(packet, stretch)
    view = "\n".join([*lead, body])
    plain = "\n".join([*lead, *([columns] if columns else []), stretch])
    return view if view == plain or count_tokens(view) <= bound else plain
