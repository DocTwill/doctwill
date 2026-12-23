"""Use the amounts to distinguish rows when different tables would get one identical vector."""

from __future__ import annotations

from collections import Counter

from ._convert import DEFAULT_SIZE
from ._index import figures, passage, projections, unlinked, unsigned
from ._native import _table_values, _typed_scripts
from ._units import NAMES, UNIT, counter, units
from .structure import rule_names

# A short table occupies about one prose unit (four characters per token). Keep this
# row-by-row expansion local so a sheet of amounts cannot generate one vector per row.
_SHORT = 4 * UNIT


def separate_tables(packets):
    """Compare only tables small enough to be indexed as a whole, in the same document.
    The passage index stays compact. Search a row with its values only when the usual
    projection would make the entire table indistinguishable from another one.
    """
    if sum(packet.get("kind") == "table" for packet in packets) < 2:
        return
    groups = {}
    for table in _small(packets):
        groups.setdefault(table.index, []).append(table)
    # One shared allowance prevents both a single repeated table and many unrelated
    # pairs from multiplying the document index. Leave small documents one packet.
    count = counter()
    planned = []
    extra = 0
    allowance = DEFAULT_SIZE
    original = None
    for index, group in groups.items():
        if len(group) < 2 or all(t.text == group[0].text for t in group[1:]):
            continue
        compact = count(index)
        if compact > UNIT:
            continue
        for table, header, rows in _tied(group):
            names = table.text.rsplit("\n", len(rows) + 1)[0]
            if count(names) > NAMES:
                continue
            prefix = names[: names.rfind("\n") + 1] + header + "\n"
            # A newline separates the o200k pieces of the heading and the row.
            # Count the repeated prefix once, before building any row units.
            cost = count(prefix)
            bodies = [count(row) for row in rows]
            bodies[-1] += count(table.below)
            if cost + max(bodies) > UNIT:
                continue
            extra += cost * len(rows) + sum(bodies) - compact
            if extra > allowance and original is None:
                original = _original_tokens(packets, count)
                allowance = max(DEFAULT_SIZE, original)
            if extra > allowance:
                return
            planned.append((table, prefix, names, rows))
    for table, prefix, names, rows in planned:
        table.packet._units = [*table.before, *_row_units(table, prefix, names, rows), *table.after]


class _Table:
    """A table that one search unit holds: the index text of that unit and its text down to the last row. Beside text,
    `start` tells where it starts in the packet, `heading` what the unit repeats above it, `below` the few words that
    the unit holds below the table, and `before` and `after` are the other units. `cited` are the blocks of the first
    row, of the rows and of the last row, or none where the rows cannot be cited one by one."""

    __slots__ = ("after", "before", "below", "cited", "heading", "index", "packet", "start", "text")

    def __init__(self, packet, index, cited, text, start=0, heading="", below="", before=(), after=()):
        self.packet, self.index, self.cited, self.text = packet, index, cited, text
        self.start, self.heading, self.below = start, heading, below
        self.before, self.after = before, after


def _small(packets):
    """The tables of a document that are small enough to be indexed as a whole."""
    found, beside = [], []
    for packet in packets:
        if packet.get("kind") == "table" and len(packet["text"]) <= _SHORT and packet._units is None:
            places = figures(packet)
            if not places:
                found.append(packet)
            elif len(places) == 1 and not packet._lettering:
                # No table that shares its passage with others has the index text of another one (`_beside`).
                beside.append((packet, places[0]))
    for packet in found:
        # Only a complete table with a single source can give every row that same citation.
        ids = [e["id"] for e in packet["evidence"]]
        yield _Table(
            packet,
            passage(packet),
            (ids,) * 3 if len(ids) == 1 and not packet._lettering else None,
            packet["text"],
        )
    if not beside:
        return
    # The units of a table beside text are cut only where another table has the same columns, and rows with the same
    # words for the search.
    tables = [(p, p["text"]) for p in found] + [(p, p["text"][slice(*place)]) for p, place in beside]
    names = [rule_names(text) for _, text in tables]
    often = Counter(names)
    words = [
        _words(*table) if header and often[header] > 1 else None
        for table, header in zip(tables, names, strict=True)
    ]
    often = Counter(filter(None, words))
    for (packet, (a, b)), said in zip(beside, words[len(found) :], strict=True):
        text = packet["text"]
        pieces = units(packet) if often[said] > 1 else ()
        for k, (index, start, end, ids, heading) in enumerate(pieces):
            if not (start <= a and b <= end):
                continue
            places = {e["id"]: e["span"][0] for e in packet["evidence"] if e["id"] in ids}
            table = [e["id"] for e in packet["evidence"] if e["kind"] == "table"]
            first = [key for key in places if places[key] < b]
            last = table + [key for key in places if places[key] >= b]
            yield _Table(
                packet,
                index,
                (first, table, last),
                text[start:b],
                start,
                heading,
                text[b:end],
                pieces[:k],
                pieces[k + 1 :],
            )


def _words(packet, text):
    """What the search reads of the rows of a table, which is the same in two units that read alike."""
    rows = "\n".join(line for line in text.split("\n") if line.startswith("|"))
    return projections(packet)[1](unlinked(rows))


def _tied(group):
    """Once a second distinct set of values appears, charge rows as we go so a large group can stop early."""
    first = None
    copies = []
    distinct = False
    for table in group:
        if table.cited is None:
            continue
        found = _table_values(table.text)
        if not found:
            continue
        if not distinct:
            if first is None:
                first = found
            if found == first:
                copies.append(table)
                continue
            distinct = True
            for previous in copies:
                yield previous, *first
        yield table, *found


def _original_tokens(packets, count):
    """The unexpanded search index. A single-source table that fits has just its compact unit."""
    total = 0
    for packet in packets:
        if packet.get("kind") == "table" and len(packet["evidence"]) == 1 and packet._units is None:
            compact = count(passage(packet))
            if compact <= UNIT:
                total += compact
                continue
        total += sum(count(u["text"]) for u in packet.units)
    return total


def _row_units(table, prefix, names, rows):
    """The first row includes any title, the column names and the rule. Later rows repeat the names."""
    lines = table.text.split("\n")
    heading = table.heading + "\n" if table.heading else ""
    searched = _typed_scripts(unsigned(heading, table.packet._headings) + prefix)
    first, cited, last = table.cited
    units = []
    at = len(names) + len(lines[-len(rows) - 1]) + 2
    for body, row in zip(rows, lines[-len(rows) :], strict=True):
        start, at = at, at + len(row) + 1
        index = searched + body
        if not units:
            units.append((index, table.start, table.start + at - 1, first, table.heading))
        elif len(units) < len(rows) - 1:
            units.append((index, table.start + start, table.start + at - 1, cited, heading + names))
        else:
            end = table.start + at - 1 + len(table.below)
            below = table.below.replace("\n\n", "\n", 1)
            units.append((index + below, table.start + start, end, last, heading + names))
    return units
