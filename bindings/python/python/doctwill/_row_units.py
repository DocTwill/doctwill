"""Use the amounts to distinguish rows when different tables would get one identical vector."""

from __future__ import annotations

from ._convert import DEFAULT_SIZE
from ._index import passage
from ._native import _table_values
from ._units import NAMES, UNIT, counter

# A short table occupies about one prose unit (four characters per token). Keep this
# row-by-row expansion local so a sheet of amounts cannot generate one vector per row.
_SHORT = 4 * UNIT


def separate_tables(packets):
    """Compare only tables small enough to be indexed as a whole, in the same document.
    The passage index stays compact. Search a row with its values only when the usual
    projection would make the entire table indistinguishable from another one.
    """
    groups = {}
    for packet in packets:
        if packet.get("kind") == "table" and len(packet["text"]) <= _SHORT and packet._units is None:
            groups.setdefault(passage(packet), []).append(packet)
    # One shared allowance prevents both a single repeated table and many unrelated
    # pairs from multiplying the document index. Leave small documents one packet.
    count = counter()
    planned = []
    extra = 0
    allowance = DEFAULT_SIZE
    original = None
    for index, group in groups.items():
        if len(group) < 2 or all(p["text"] == group[0]["text"] for p in group[1:]):
            continue
        compact = count(index)
        if compact > UNIT:
            continue
        for packet, header, rows in _tied(group):
            names = packet["text"].rsplit("\n", len(rows) + 1)[0]
            if count(names) > NAMES:
                continue
            prefix = names[: names.rfind("\n") + 1] + header + "\n"
            # A newline separates the o200k pieces of the heading and the row.
            # Count the repeated prefix once, before building any row units.
            cost = count(prefix)
            bodies = [count(row) for row in rows]
            if cost + max(bodies) > UNIT:
                continue
            extra += cost * len(rows) + sum(bodies) - compact
            if extra > allowance and original is None:
                original = _original_tokens(packets, count)
                allowance = max(DEFAULT_SIZE, original)
            if extra > allowance:
                return
            planned.append((packet, prefix, names, rows))
    for packet, prefix, names, rows in planned:
        packet._units = _row_units(packet, prefix, names, rows)


def _tied(group):
    """Once a second distinct set of values appears, charge rows as we go so a large group can stop early."""
    first = None
    copies = []
    distinct = False
    for packet in group:
        # Only a complete table with a single source can give every row that same citation.
        if len(packet["evidence"]) != 1 or packet._lettering:
            continue
        found = _table_values(packet["text"])
        if not found:
            continue
        if not distinct:
            if first is None:
                first = found
            if found == first:
                copies.append(packet)
                continue
            distinct = True
            for previous in copies:
                yield previous, *first
        yield packet, *found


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


def _row_units(packet, prefix, names, rows):
    """The first row includes any title, the column names and the rule. Later rows repeat the names."""
    lines = packet["text"].split("\n")
    cited = [packet["evidence"][0]["id"]]
    units = []
    at = len(names) + len(lines[-len(rows) - 1]) + 2
    for body, row in zip(rows, lines[-len(rows) :], strict=True):
        index = prefix + body
        end = at + len(row)
        units.append((index, at if units else 0, end, cited, names if units else ""))
        at = end + 1
    return units
