"""JSON records as passages that read like records.

A JSON array of objects gives one record block per element, and JSON Lines one per line; any other JSON
document is one block. Neighbouring records of one array or stream join while they fit, so that small
siblings share a passage. A value too large for one passage is cut between its elements or members, never
inside a key, a string or a number. The pieces keep whole lines, so that in order they give back the text.

The index text of a passage names where each record stands, its JSONPath, and then its keys with their
values, one per line, without the quotes, braces and commas of the syntax: `$[23]`, then `name: Clinic`.
Nested keys are named from the record down, `label.en: Title`. The passage text stays the source text.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field

_FENCE = "```json\n"
_TOKEN = re.compile(
    r'[ \t\r\n]*(?:([{}\[\],:])|("(?:[^"\\]|\\.)*")|(-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?|true|false|null))',
    re.DOTALL,
)
# A string without escapes or control characters, whose value is the text between its quotes.
_PLAIN = re.compile(r'"[^"\\\x00-\x1f]*"')


def _string(token):
    """The value of a JSON string token. Most have no escape, and their value needs no decoder."""
    return token[1:-1] if _PLAIN.fullmatch(token) else json.loads(token)


@dataclass
class Node:
    """One JSON value at [start, end) of the text. Items are (key or index, node, offset where the item
    starts: its key in an object)."""

    kind: str
    start: int
    end: int = 0
    token: str = ""
    items: list = field(default_factory=list)


def scan(text, start=0, end=None):
    """The JSON value in text[start:end] with the places of all its values, or None when that text is
    not exactly one JSON value."""
    end = len(text) if end is None else end
    pos, stack, found, key, expect_key, colon, comma = start, [], [], None, False, False, False
    while True:
        m = _TOKEN.match(text, pos, end)
        if not m:
            if text[pos:end].strip():
                return None
            break
        mark, string, scalar = m.groups()
        at = m.start(1) if mark else m.start(2) if string is not None else m.start(3)
        pos = m.end()
        node = None
        # A key needs its colon, a colon its value, and a comma one more item.
        if (key is not None) != colon and mark != ":":
            return None
        if comma and mark in ("}", "]", ","):
            return None
        comma = mark == ","
        if mark in ("{", "["):
            node = Node("object" if mark == "{" else "array", at)
        elif mark in ("}", "]"):
            kind = "object" if mark == "}" else "array"
            if not stack or stack[-1].kind != kind or key is not None:
                return None
            stack.pop().end = pos
            expect_key = False
            continue
        elif mark == ",":
            if not stack or key is not None:
                return None
            expect_key = stack[-1].kind == "object"
            continue
        elif mark == ":":
            if key is None or colon:
                return None
            colon = True
            continue
        elif string is not None and expect_key:
            try:
                key = (_string(string), at)
            except ValueError:
                return None
            expect_key = False
            continue
        else:
            node = Node("scalar", at, pos, string if string is not None else scalar)
        if not stack:
            if found:
                return None
            found.append(node)
        elif stack[-1].kind == "object":
            if key is None:
                return None
            stack[-1].items.append((key[0], node, key[1]))
            key, colon = None, False
        else:
            stack[-1].items.append((len(stack[-1].items), node, at))
        if node.kind != "scalar":
            stack.append(node)
            expect_key = node.kind == "object"
    if stack or not found:
        return None
    return found[0]


def value(token):
    """A scalar as a reader writes it: a string without its quotes and escapes."""
    if token.startswith('"'):
        try:
            return " ".join(_string(token).split())
        except ValueError:
            # A string that JSON does not allow, such as one with a raw tab: the text between its quotes.
            return " ".join(token[1:-1].split())
    return token


def name(path):
    """The JSONPath of keys and indexes, as `$.resources[0].fields`."""
    return "$" + "".join(f"[{p}]" if isinstance(p, int) else f".{p}" for p in path)


def lines(node, key=None, depth=0):
    """Each value under a node as `key: value`. A key whose value holds keys of its own stands once on a
    line, and those keys follow it, indented, as YAML writes them: a name repeated on every line would
    outweigh the values that it names."""
    pad = "  " * depth
    if node.kind == "scalar":
        yield f"{pad}{key}: {value(node.token)}" if key is not None else pad + value(node.token)
    elif not node.items:
        if key is not None:
            yield f"{pad}{key}:"
    elif node.kind == "array" and all(item.kind == "scalar" for _, item, _ in node.items):
        joined = ", ".join(value(item.token) for _, item, _ in node.items)
        yield f"{pad}{key}: {joined}" if key is not None else pad + joined
    else:
        if key is not None:
            yield f"{pad}{key}:"
            depth += 1
        for inner, item, _ in node.items:
            yield from lines(item, f"[{inner}]" if isinstance(inner, int) else str(inner), depth)


def view(parts):
    """The index text of JSON values given as (path, node): the path of each value, then its keys and
    values. Members of one object follow the path of that object once. A path of None names nothing."""
    out, owner = [], None
    for path, node in parts:
        if path is None:
            owner = None
            out.extend(lines(node))
        elif path and not isinstance(path[-1], int):
            if owner != path[:-1]:
                out.append(name(path[:-1]))
                owner = path[:-1]
            out.extend(lines(node, str(path[-1])))
        else:
            owner = None
            if node.kind == "scalar":
                out.append(f"{name(path)}: {value(node.token)}")
            else:
                out.append(name(path))
                out.extend(lines(node))
    return "\n".join(out)


def record(block):
    """(path, node) of a JSON record block: one element of the document's top array, one line of JSON
    Lines, or a whole JSON document in its fence. None for any other block."""
    if block.kind != "record" or not block.text:
        return None
    text, source = block.text, block.source
    element = source.get("element")
    if isinstance(element, int) and element >= 1:
        path, start, end = [element - 1], 0, len(text)
    elif source.get("first") is not None:
        path, start, end = None, 0, len(text)
    elif text.startswith(_FENCE) and text.endswith("\n```"):
        path, start, end = [], len(_FENCE), len(text) - 4
    else:
        return None
    node = scan(text, start, end)
    return None if node is None else (path, node)


def siblings(a, b):
    """Two record blocks of one array or one stream, the second straight after the first. A record that
    could not be read between them breaks the run, so that a passage stays one stretch of the source."""
    x, y = a.source, b.source
    if a.parent != b.parent or (x.get("element") is None) != (y.get("element") is None):
        return False
    if x.get("element") is not None:
        return y["element"] == x["element"] + 1
    if x.get("first") is not None and y.get("first") is not None:
        return y["first"] == x.get("last", x["first"]) + 1
    return True


def passages(records, budget, room, measure, join=True):
    """Passages of consecutive JSON records, given as (block, its `record()`), as (text, blocks, index
    text or None). With `join`, whole records join while their text fits `budget` and their index text
    fits `room`. A record that does not fit alone is cut between its items; one that cannot be cut so is
    returned alone without index text."""
    out, group, views, used, shown = [], [], [], 0, 0

    def close():
        nonlocal group, views, used, shown
        if group:
            # The view of a whole record does not depend on its neighbours: the passage's is theirs in order.
            out.append(("\n".join(b.text for b in group), list(group), "\n".join(v for v in views if v)))
        group, views, used, shown = [], [], 0, 0

    for block, (path, node) in records:
        own = view([(path, node)])
        cost, seen = measure(block.text), measure(own)
        if cost <= budget and seen <= room:
            if group and (not join or used + 1 + cost > budget or shown + 1 + seen > room):
                close()
            group.append(block)
            views.append(own)
            used += cost + (1 if used else 0)
            shown += seen + (1 if shown else 0)
            continue
        close()
        cut = pieces(block.text, node, path, budget, room, measure)
        if cut is None:
            out.append((block.text, [block], None))
            continue
        for start, end, held in cut:
            text = block.text[start:end]
            shown_text = view(held) if held else None
            if measure(text) > budget or (shown_text is not None and measure(shown_text) > room):
                out.append((text, [block], None))
            else:
                out.append((text, [block], shown_text or None))
    close()
    return out


def pieces(text, node, path, budget, room, measure):
    """Cut the lines of a JSON value between its items so that each piece fits. Returns (start, end,
    parts) for each piece, where parts are the (path, node) of the whole items it holds, or None when an
    item too large to fit cannot be cut on whole lines. The pieces cover every line of the text."""
    starts = [0, *(m.end() for m in re.finditer("\n", text))]

    def line(offset):
        lo, hi = 0, len(starts) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if starts[mid] <= offset:
                lo = mid
            else:
                hi = mid - 1
        return lo

    def end_of(n):
        return len(text) if n + 1 >= len(starts) else starts[n + 1] - 1

    atoms = []

    def walk(where, item, first, last):
        if item.kind == "scalar" or not item.items:
            atoms.append((first, last, where, item, None, None))
            return True
        cost = measure(text[starts[first] : end_of(last)])
        if cost <= budget:
            seen = measure(view([(where, item)]))
            if seen <= room:
                atoms.append((first, last, where, item, cost, seen))
                return True
        spans = [(line(at), line(child.end - 1)) for _, child, at in item.items]
        if spans[0][0] <= first or spans[-1][1] >= last:
            return False
        if any(a <= b for (a, _), (_, b) in zip(spans[1:], spans[:-1], strict=True)):
            return False
        atoms.append((first, spans[0][0] - 1, None, None, None, None))
        inner = [] if where is None else where
        for (key, child, _), (a, b) in zip(item.items, spans, strict=True):
            if not walk([*inner, key], child, a, b):
                return False
        atoms.append((spans[-1][1] + 1, last, None, None, None, None))
        return True

    top, bottom = line(node.start), line(node.end - 1)
    atoms.append((0, top - 1, None, None, None, None))
    if not walk(path, node, top, bottom):
        return None
    atoms.append((bottom + 1, len(starts) - 1, None, None, None, None))
    out, first, last, parts, used, shown = [], None, None, [], 0, 0
    for a, b, where, item, cost, seen in atoms:
        if a > b:
            continue
        if cost is None:
            cost = measure(text[starts[a] : end_of(b)])
        if seen is None:
            seen = measure(view([(where, item)])) if item is not None else 0
        if first is not None and (used + 1 + cost > budget or (seen and shown + 1 + seen > room)):
            out.append((first, last, parts))
            first, parts, used, shown = None, [], 0, 0
        if first is None:
            first, used, shown = a, cost, seen
        else:
            used += 1 + cost
            shown += (1 + seen) if seen else 0
        last = b
        if item is not None:
            parts.append((where, item))
    if first is not None:
        out.append((first, last, parts))
    return [(starts[a], end_of(b), parts) for a, b, parts in out]
