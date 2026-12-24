"""Structured evidence for single-chunk readers. This module never calls a model."""

from __future__ import annotations

import json
import re
from bisect import bisect_left, bisect_right
from collections import defaultdict
from functools import cached_property, partial
from pathlib import Path

from ._beside import apart
from ._convert import MIN_SIZE, _least
from ._index import _TABLE as _TABLES
from ._index import FIGURES, headed, path_line, project, tables_of, typed_to_fit, unsigned
from ._native import (
    Loader,
    _fits_bytes,
    _formula_text,
    _json,
    _json_left,
    _json_within,
    _value_text,
    cad_lettering,
)
from ._units import _whole
from .layers import ChunkPacket
from .layout import DocumentGraph, LayoutChunk, _native_graph, _pages, _split, read_layout
from .structure import naming_tables


def _encode(payload):
    text = _json(payload)
    if text is not None:
        return text
    # A value that only this encoder knows how to write, or refuses.
    return json.dumps(payload, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def _fits(payload, limit, measure):
    bounded = getattr(measure, "_byte_bound", False)
    counter = getattr(measure, "_counter", None) if bounded else None
    if counter is not None:
        # Nothing for a value whose JSON only the Python encoder knows, or refuses.
        found = counter.fits_json(payload, limit)
        if found is not None:
            return found
    elif bounded and _fits_bytes(payload, limit):
        return True
    text = _encode(payload)
    if bounded:
        if len(text.encode()) <= limit:
            return True
        if counter is not None:
            return counter.fits(text, limit)
    return measure(text) <= limit


def _left(payload, limit, measure):
    """How many bytes of its budget the JSON of a packet leaves at least. None where it may take more, or where the
    budget counts something else. What the packet gets later is then measured alone (`_json_left`)."""
    return _json_left(payload, limit) if getattr(measure, "_byte_bound", False) else None


def _halves(text, pieces):
    """The text cut in two between the two halves of its cited pieces, each half with the heading above it.

    A passage is a heading and its pieces, one line apart; one that joins several passages also carries the
    heading of each later part above that part. The second half repeats the heading that stands nearest above
    it. None unless every piece is found in order on whole lines, with nothing after the last one.
    """
    mid = len(pieces) // 2
    body = "\n".join(pieces)
    if text.endswith(body):
        prefix = text.removesuffix(body)
        return [prefix + "\n".join(pieces[:mid]), prefix + "\n".join(pieces[mid:])]
    spans, at = [], 0
    for piece in pieces:
        start = text.find(piece, at)
        while start >= 0 and not (
            (start == 0 or text[start - 1] == "\n")
            and (start + len(piece) == len(text) or text[start + len(piece)] == "\n")
        ):
            start = text.find(piece, start + 1)
        if start < 0:
            return None
        spans.append(start)
        at = start + len(piece)
    if text[at:].strip():
        return None
    cut = spans[mid - 1] + len(pieces[mid - 1])
    head = text[cut : spans[mid]].strip("\n") or text[: spans[0]].rstrip("\n")
    return [text[:cut], (head + "\n" if head else "") + text[spans[mid] :]]


def _heading(packet):
    """Where a packet's text starts after the heading line that names its place, which is no lettering."""
    text = packet["text"]
    first = text.split("\n", 1)[0]
    return len(first) + 1 if headed(packet, first) else 0


def _piece(text, body, at, cut):
    """Where a piece of `body` that is cut over several passages stands in `text`, from the start of a line
    at or after `at`: its place there, its start in `body` and its length. The piece starts where the last
    piece found ended, or is that piece again. (-1, 0, 0) where neither stands there."""
    for first in dict.fromkeys(cut):
        probe = body[first : first + 64]
        start = text.find(probe, at) if probe else -1
        while start >= 0:
            size = min(len(text) - start, len(body) - first)
            if (start == 0 or text[start - 1] == "\n") and text.startswith(body[first : first + size], start):
                return start, first, size
            start = text.find(probe, start + 1)
    return -1, 0, 0


def _rows(packet):
    """The places of the words in capitals of a table drawn in a drawing, below its heading: its rows are
    lettering, cell by cell, and so is the piece of a long row that a passage holds."""
    text = packet["text"]
    start = _heading(packet)
    if not start:
        row = re.search(r"^\|", text, re.MULTILINE)
        if row is None:
            return []
        start = row.start()
    return [(start + a, start + b) for a, b in cad_lettering(text[start:], "TABLE")]


def _lower(text, places):
    """`text` with the words at `places` in lower case, character for character, so that each place in the
    text stays where it was. A letter that would become two keeps its case."""
    out, at = [], 0
    for a, b in places:
        word = text[a:b]
        low = word.lower()
        if len(low) != len(word):
            low = "".join(c.lower() if len(c.lower()) == 1 else c for c in word)
        out += (text[at:a], low)
        at = b
    out.append(text[at:])
    return "".join(out)


_MEMBER = ("id", "handle", "kind", "subtype", "layout", "layer", "parent", "block", "definition")
# Bytes of one value of an object that each packet of the object repeats. A
# longer value, such as the points of a long outline, stays in doc.cad.
_REPEATED = 1024


def _surely_longer(value, limit):
    """Whether the JSON of a value, as _encode writes it, is longer than limit characters, by a lower bound of its
    length that stops as soon as it passes the limit: each string counts its characters and quotes, each other value
    the fewest characters it can take, each list and object its brackets and separators. False decides nothing: then
    the value is measured. A long outline is thus not written out for each packet that cites it."""
    total = 0
    stack = [value]
    while stack:
        item = stack.pop()
        if isinstance(item, str):
            total += len(item) + 2
        elif isinstance(item, dict):
            total += 1 + 2 * len(item)
            for key, child in item.items():
                total += len(key) + 2 if isinstance(key, str) else 3
                stack.append(child)
        elif isinstance(item, list | tuple):
            total += 1 + max(len(item), 1)
            stack.extend(item)
        elif isinstance(item, float):
            total += 3
        elif isinstance(item, bool) or item is None:
            total += 4
        else:
            total += 1
        if total > limit:
            return True
    return False


def _repeatable(value):
    """Whether each packet can repeat a value: whether its JSON, as _encode writes it, is at most _REPEATED
    characters long. A string that holds nothing JSON escapes is measured by its length; a list or object is first
    bounded from below; anything else is written out and measured."""
    if (found := _json_within(value, _REPEATED)) is not None:
        return found
    if isinstance(value, str):
        if len(value) + 2 > _REPEATED:
            return False
        if value.isascii() and value.isprintable() and '"' not in value and "\\" not in value:
            return True
    elif isinstance(value, list | tuple | dict) and _surely_longer(value, _REPEATED):
        return False
    return len(_encode(value)) <= _REPEATED


def _short(fields, omitted, path=""):
    """The fields whose values each packet can repeat; the paths of the others go to omitted."""
    if _json_within(fields, _REPEATED):
        return dict(fields)
    out = {}
    for key, value in fields.items():
        if _repeatable(value):
            out[key] = value
        elif isinstance(value, dict):
            out[key] = _short(value, omitted, f"{path}{key}.")
        else:
            omitted.append(path + key)
    return out


def _place(cell):
    """Where a cell begins. The cells of a table come in this order."""
    return cell["row"], cell["column"]


def _cells_in(cells, rows, columns, most):
    """The cells that begin in these rows, from the first to the last one, and stand in these ranges of columns or
    reach into them. None where they are more than `most`."""
    first, last = rows
    if columns is None:
        start = bisect_left(cells, (first, 0), key=_place)
        end = bisect_left(cells, (last + 1, 0), start, key=_place)
        return cells[start:end] if end - start <= most else None
    if last - first >= most:
        # A passage of some columns leaves out the rows without a value there.
        return None
    found, end = [], 0
    for row in range(first, last + 1):
        for left, right in columns:
            start = bisect_left(cells, (row, left), end, key=_place)
            if start > end:
                before = cells[start - 1]
                start -= before["row"] == row and before["column"] + before["colspan"] > left
            end = bisect_right(cells, (row, right), start, key=_place)
            if len(found) + end - start > most:
                return None
            found += cells[start:end]
    return found


def _selected_cells(cells, rows, columns, most, slices):
    if not slices or len(slices) == 1:
        return _cells_in(cells, rows, columns, most)
    selected = {}
    for span, group in slices:
        part = _cells_in(cells, span, group, most)
        if part is None:
            return None
        for cell in part:
            selected[_place(cell)] = cell
            if len(selected) > most:
                return None
    return [selected[k] for k in sorted(selected)]


def _without_cells(packet):
    """The same without the cells of the tables whose rows the text shows. They only use the room that is left."""
    found = tables_of(packet)
    if not any("rows" in table and "cells" in table for table in found):
        return None
    data, *further = (
        {key: value for key, value in table.items() if key != "cells" or "rows" not in table}
        for table in found
    )
    if further:
        data["further"] = further
    return {**packet, "data": data}


def _once(packet):
    """The same with one citation for all texts of a picture that follow each other: they have the same place."""
    kept, last = [], None
    for entry in packet["evidence"]:
        place = {k: v for k, v in entry.items() if k not in {"id", "kind", "span"}}
        if "reading" in entry and "table_index" not in entry and place == last:
            if "span" in entry:
                kept[-1]["span"] = [kept[-1]["span"][0], entry["span"][1]]
            continue
        kept.append(dict(entry))
        last = place
    return {**packet, "evidence": kept}


def _table_numbers(chunk):
    """The native tables that a passage shows, by their number."""
    return (source["table_index"] for source in chunk.sources if source.get("table_index") is not None)


def _lead(nodes, chunk):
    """The block that places a passage in the outline: its table or chart, where the text beside it shares the
    passage, else its first block that is not the header or footer of a Word document, which has no place there,
    or its first block when it holds nothing else."""
    blocks = [nodes[key] for key in chunk.block_ids]
    if chunk.places:
        found = next((b for b in blocks if b.kind in FIGURES), None)
        if found is not None:
            return found
    return next((b for b in blocks if b.kind not in {"header", "footer"}), blocks[0])


def _about(value):
    """What a cell shows, in words about a program: a local file has lost its folders."""
    return _value_text(value) if isinstance(value, str) else value


def _category(kind):
    if kind in {"procedure", "control", "formula", "code"}:
        return "program"
    if kind == "cad":
        return "drawing"
    if kind in {"grid", "row", "table", "record"}:
        return "data"
    if kind in {"image", "image_description", "chart", "ocr", "video", "audio", "media"}:
        return "media"
    return "prose"


class _Native:
    """The objects of a drawing's native model (`doc.cad["native"]["entities"]`) by handle, as `(type, fields)`,
    each turned into Python when a packet first asks for it. A drawing past the object bound keeps no native model."""

    def __init__(self, doc):
        self._doc = doc
        # As a dict filled in order would hold them: a later object with the same handle wins.
        self._at = {format(h, "X"): i for i, h in enumerate(doc._cad_handles()) if h is not None}
        self._read = {}

    def __contains__(self, handle):
        return handle in self._at

    def __getitem__(self, handle):
        found = self._read.get(handle)
        if found is None:
            found = self._read[handle] = next(iter(self._doc._cad_entity(self._at[handle]).items()))
        return found


class AgentDocument:
    """One parsed document, its source graph, and individually citable evidence packets."""

    def __init__(self, doc, graph, _meta=None):
        self._meta = doc.metadata if _meta is None else _meta
        if graph.digest != self._meta["sha256"]:
            raise ValueError("Document changed during layout extraction")
        self.document = doc
        self.graph = graph
        self._nodes = {b.id: b for b in graph.blocks}
        self._ids = {b.id: f"g{i}" for i, b in enumerate(graph.blocks, 1)}
        # The places of the words that the index form of each lettering block lowers, found once.
        self._lettering_words = {}
        self._links = defaultdict(list)
        self._cells = {}
        for edge in graph.relations:
            self._links[edge["source"]].append(edge)
        for b in graph.blocks:
            if b.kind != "row":
                continue
            grid = self._nodes[b.parent]
            for letter, value in zip(
                b.attributes.get("letters", grid.attributes["letters"]), b.attributes["values"], strict=True
            ):
                if value:
                    self._cells[b.source["sheet"].casefold(), f"{letter}{b.attributes['row']}"] = (b, value)
        self._tables, self._shown = graph._tables or doc._table_layout(), graph._shown
        # The later parts of tables over pages, and the parts that name their columns.
        self._naming = {}
        if graph._tables or graph._shown:
            self._naming = naming_tables(graph, self._nodes)
        # A drawing's occurrences; its native model is read object by object, as packets cite them.
        self._occurrences = doc._cad_occurrences()
        self._native = None

    @cached_property
    def _formulas(self):
        # A graph of macros and controls has no physical rows to look up.
        return {(cell["sheet"].casefold(), cell["cell"]): cell for cell in self._meta.get("formulas", [])}

    def _table_cells(self, index):
        """A table cut into whole rows without spans already gives each value in its text."""
        table = self._tables[index]
        if "cells" not in table:
            table["cells"] = self.document._table_cells(index)
        return table["cells"]

    @property
    def _entities(self):
        """Native entities by handle, indexed when a packet first needs one."""
        if self._native is None:
            self._native = _Native(self.document)
        return self._native

    def to_dict(self, *, graph_aided=False):
        """The Rust envelope plus typed, explicitly linked layout nodes."""
        result = self.document.to_agent()
        result["layout"] = {
            "nodes": [
                {
                    "id": self._ids[b.id],
                    "kind": b.kind,
                    "source": b.source,
                    "parent": self._ids.get(b.parent),
                    "text": b.text,
                    "attributes": b.attributes,
                }
                for b in self.graph.blocks
            ],
            "relations": [
                {**edge, "source": self._ids[edge["source"]], "target": self._ids[edge["target"]]}
                for edge in self.graph.relations
            ],
            "warnings": self.graph.warnings,
        }
        if graph_aided:
            result["layout"]["outline"] = [
                {**n, "id": self._ids[n["id"]], "parent": self._ids.get(n["parent"])}
                for n in self.graph.outline()
            ]
        return result

    def _row(self, node, loc):
        grid = self._nodes[node.parent]
        letters = node.attributes.get("letters", grid.attributes["letters"])
        allowed = set(loc.get("columns", letters))
        fields = []
        for i, (col, v) in enumerate(zip(letters, node.attributes["values"], strict=True)):
            if not v or col not in allowed:
                continue
            address = col + str(node.attributes["row"])
            item = {"cell": address, "value": v}
            if not grid.attributes.get("physical"):
                item["field"] = grid.attributes["columns"][i]
            if address in node.attributes.get("formulas", {}):
                item["value_source"] = "cached" if v != "[no cached result]" else "missing"
            fields.append(item)
        return fields

    def _drawing(self, loc):
        if self._occurrences is None or "element" not in loc:
            return None
        occurrences = self._occurrences
        item = occurrences[loc["element"] - 1]
        chain = []
        owner = item["parent"]
        while owner is not None:
            parent = occurrences[owner - 1]
            chain.append(
                {k: parent[k] for k in ("id", "handle", "block", "array", "attributes", "transform")}
            )
            owner = parent["parent"]
        omitted = []
        out = {
            "units": self._meta.get("cad_units") or "unspecified",
            "occurrence": _short(item, omitted),
            "ancestors": list(reversed(chain)),
            "coordinates": "world fields are in layout space; transform maps definition to layout",
        }
        if "world" not in item and "transform" not in item and item["handle"] in self._entities:
            name, fields = self._entities[item["handle"]]
            local = {k: v for k, v in fields.items() if k != "common"}
            out["definition"] = {"type": name, "local": _short(local, omitted, "definition.")}
        if omitted:
            # Each packet of a long object would repeat these; they are whole in doc.cad.
            out["omitted"] = {"fields": omitted, "whole_in": f"doc.cad occurrences[{item['id'] - 1}]"}
        return out

    def _dependencies(self, b, addr=None):
        refs = []
        for edge in self._links[b.id]:
            if edge["type"] not in ("depends_on", "read", "write", "reference", "plots"):
                continue
            if addr is not None and edge.get("cell") != addr:
                continue
            key = edge["sheet"].casefold(), edge["range"].replace("$", "").upper()
            ref = {
                "relation": edge["type"],
                "sheet": edge["sheet"],
                "range": edge["range"],
                "reference": edge["reference"],
            }
            target = self._cells.get(key)
            if target is not None:
                row, value = target
                ref.update(id=self._ids[row.id], value=_about(value))
                if key in self._formulas:
                    ref["value_source"] = "cached"
            else:
                ref.update(id=self._ids[edge["target"]], value_source="range or unavailable")
            refs.append(ref)
        return refs

    def _program(self, b, addresses=None):
        if b.kind in ("control", "procedure"):
            todo = [b]
            seen = set()
            nodes = []
            while todo and len(nodes) < 16:
                node = todo.pop(0)
                if node.id in seen:
                    continue
                seen.add(node.id)
                edges = [e for e in self._links[node.id] if e["type"] in ("calls", "invokes")]
                nodes.append(
                    {
                        "id": self._ids[node.id],
                        "kind": node.kind,
                        "source": node.source,
                        "summary": node.attributes.get("summary") or node.text,
                        "references": self._dependencies(node),
                        "targets": [self._ids[e["target"]] for e in edges],
                        "unresolved": node.attributes.get("unresolved", 0)
                        or int(node.kind == "control" and not edges),
                    }
                )
                todo.extend(self._nodes[e["target"]] for e in edges)
            return {
                "mode": "static",
                "executed": False,
                "nodes": nodes,
                "partial": bool(todo) or any(n["unresolved"] for n in nodes),
            }
        if b.kind not in ("formula", "row"):
            return None
        row = b
        if b.kind == "formula":
            row = next(self._nodes[e["target"]] for e in self._links[b.id] if e["type"] == "result_of")
            addresses = {b.source["cell"]}
        cells = []
        for addr, expr in row.attributes.get("formulas", {}).items():
            if addresses is not None and addr not in addresses:
                continue
            key = row.source["sheet"].casefold(), addr
            item = self._formulas.get(key, {})
            inputs = self._dependencies(row, addr)
            dynamic = addr in row.attributes.get("dynamic_references", [])
            unresolved = [
                _formula_text(ref)
                for ref in row.attributes.get("references", {}).get(addr, [])
                if not any(r["reference"] == ref for r in inputs)
            ]
            cells.append(
                {
                    "cell": addr,
                    "sheet": row.source["sheet"],
                    "expression": expr and _formula_text(expr),
                    "cached": _about(item.get("cached")),
                    "inputs": inputs,
                    "dynamic": dynamic,
                    "unresolved": unresolved,
                }
            )
        if not cells:
            return None
        return {
            "mode": "static",
            "executed": False,
            "formulas": cells,
            "partial": any(
                c["dynamic"]
                or c["unresolved"]
                or c["cached"] is None
                or any("value" not in ref for ref in c["inputs"])
                for c in cells
            ),
        }

    def _packet(self, chunk, number, most=None):
        """The packet of a passage. With `most`, it never has room for more cells of a table than that."""
        b = _lead(self._nodes, chunk)
        path = []
        parent = b.parent
        while parent:
            n = self._nodes[parent]
            if n.text:
                path.append(n.text)
            parent = n.parent
        path.reverse()
        text = chunk.text
        if b.kind in {"formula", "procedure", "control"} and (told := [_value_text(t) for t in path]) != path:
            # The title of a table can be the path of a file.
            first, rest = path_line(path) + "\n", path_line(told) + "\n"
            text = rest + text.removeprefix(first) if text.startswith(first) else text
            path = told
        item = {
            "schema": "doctwill.chunk.v1",
            "id": f"c{number}",
            "document": {"name": self.graph.filename, "sha256": self.graph.digest},
            "category": _category(b.kind),
            "kind": b.kind,
            "context": path,
            "text": text,
            "evidence": [
                {"id": self._ids[key], **loc} for key, loc in zip(chunk.block_ids, chunk.sources, strict=True)
            ],
            "limitations": [],
        }
        if chunk.places:
            # A table and the text beside it: each block says what it is and where it stands in the text.
            for key, entry in zip(chunk.block_ids, item["evidence"], strict=True):
                entry.update(kind=self._nodes[key].kind, span=list(chunk.places[key]))
        if chunk.figures:
            item["figures"] = [dict(figure) for figure in chunk.figures]
        # Save counts alongside the document identity before sizing
        # the packet, never in index text, context or citations.
        hidden = self._meta.get("hidden_content")
        if hidden and (hidden.get("notes") or hidden.get("comments")):
            item["document"]["hidden_content"] = dict(hidden)
        if self._meta.get("incomplete"):
            item["limitations"].append("partial document")
        if b.kind == "row":
            cells = self._row(b, chunk.sources[0])
            item["data"] = {"sheet": b.source["sheet"], "cells": cells}
            if identity := chunk.sources[0].get("identity_cell"):
                keys = self._row(b, {"columns": [identity.rstrip("0123456789")]})
                if len(keys) == 1 and keys[0]["cell"] == identity:
                    item["data"]["identity"] = keys[0]
            scope = {c["cell"] for c in cells}
        else:
            scope = None
        program = self._program(b, scope)
        if program:
            item["program"] = program
            if program["partial"]:
                item["limitations"].append("unresolved or unavailable inputs; do not infer runtime results")
        if b.kind == "cad":
            drawing = self._drawing(chunk.sources[0])
            if drawing:
                item["drawing"] = drawing
                unique = dict.fromkeys(loc["element"] for loc in chunk.sources if "element" in loc)
                current = drawing["occurrence"]["id"]
                # The other objects of the packet by name; their values are in its text and in doc.cad.
                drawing["members"] = [
                    {k: o[k] for k in _MEMBER if k in o}
                    for o in (self._occurrences[i - 1] for i in unique if i != current)
                ]
                if (
                    drawing["occurrence"].get("parent") is None
                    and drawing["occurrence"].get("kind") in ("MINSERT", "INSERT")
                    and all(loc.get("insert") == current for loc in chunk.sources)
                ):
                    drawing["scope"] = "single block placement"

        if b.kind in {"table", "grid"}:
            shown = [(b, chunk.rows, chunk.columns)]
            shown += [(self._nodes[key], *ends) for key, ends in (chunk.more or {}).items()]
            # Of several small tables, each is told by its own lines.
            data = [
                self._table_data(
                    table,
                    *ends,
                    text[slice(*chunk.places[table.id])] if chunk.more else chunk.text,
                    most,
                    (chunk._slices or {}).get(table.id),
                )
                for table, *ends in shown
            ]
            item["data"] = data[0]
            if data[1:]:
                item["data"]["further"] = data[1:]
        if b.kind == "record":
            parts = [self._nodes[key] for key in chunk.block_ids]
            if len(parts) > 1 and "\n".join(p.text for p in parts) == chunk.text:
                # Neighbouring records of one array or stream share the passage, each whole.
                try:
                    item["data"] = [json.loads(p.text) for p in parts]
                except ValueError:
                    item["limitations"].append("unparsed record")
                return item
            if not chunk.text.endswith(b.text):
                # The complete object can be huge and would assert fields outside this fragment.
                item["limitations"].append("partial record")
                return item
            try:
                item["data"] = json.loads(b.text.removeprefix("```json\n").removesuffix("\n```"))
            except ValueError:
                item["limitations"].append("unparsed record")
        return item

    def _table_data(self, b, rows, columns, text, most, slices):
        """What the packet of a table tells about it: its number and size, the rows that name its columns, the rows
        that the text shows and their cells."""
        data = {
            "addresses": "one-based table-local coordinates",
            "parent_cell": b.attributes.get("parent_cell"),
        }
        index = b.source.get("table_index")
        named = self._naming.get(b.id)
        if index is None or index >= len(self._tables):
            if rows:
                # A table without native cells still names the rows that the passage shows.
                data["rows"] = list(rows)
                if (table := self._shown.get(b.id)) and not named:
                    data["header_rows"] = table["header_rows"]
            return data
        table = self._tables[index]
        data.update(table=f"table:{index + 1}", shape=[table["rows"], table["columns"]])
        names = self._nodes[named].source.get("table_index") if named else table["header_table"]
        if names is not None:
            data.update(header_rows=[], header_table=f"table:{names + 1}")
        elif not named and not table["repeats"]:
            data["header_rows"] = table["header_rows"]
        if rows:
            first, last = data["rows"] = list(rows)
            if table["merges"] or last - first + 1 == table["rows"]:
                # Each cell takes at least a letter and the space before it. Of a row in several
                # passages, one can show less than that.
                shown = len(text) // 2
                cells = self._table_cells(index) or []
                cells = _selected_cells(
                    cells, rows, columns, shown if most is None else min(shown, most), slices
                )
                if cells is not None:
                    data["cells"] = cells
        elif coords := {(int(m[1]), int(m[2])) for m in re.finditer(r"R(\d+)C(\d+)(?::R\d+C\d+)?=", text)}:
            data["cells"] = [
                cell for cell in (self._table_cells(index) or ()) if (cell["row"], cell["column"]) in coords
            ]
        elif b.text in text and (cells := self._table_cells(index)):
            data["cells"] = cells
        if parent := data["parent_cell"]:
            # Each of many tables in the rows of one looks for its own cell.
            owner = self._table_cells(parent["table_index"]) or []
            at = bisect_left(owner, _place(parent), key=_place)
            found = at < len(owner) and _place(owner[at]) == _place(parent)
            data["parent_text"] = owner[at]["text"] if found else None
        return data

    def _apart(self, item, chunk, max_size, text_budget, measure):
        """The packets of small tables and the text beside them where one has no room for the citations and cells of all:
        those of each table and of each text above, between and below them."""
        for number, part in enumerate(apart(chunk, _lead(self._nodes, chunk).id), 1):
            piece = {**self._packet(part, 0), "id": f"{item['id']}.{number}"}
            yield from self._fit(piece, max_size, text_budget, measure, block_ids=part.block_ids)

    def _fit(self, item, max_size, text_budget, measure, *, force_split=False, block_ids=()):
        if not force_split and _fits(item, max_size, measure):
            yield item
            return
        if plain := _without_cells(item):
            yield from self._fit(plain, max_size, text_budget, measure)
            return
        # A dense PDF can have dozens of small independently cited blocks in
        # 256 tokens. Partition only when the original text can be reconstructed
        # exactly. Keep each block with its location and repeat the shared heading.
        if len(block_ids) > 1 and item["category"] in {"prose", "drawing"}:
            blocks = [self._nodes[key] for key in block_ids]
            texts = _halves(item["text"], [b.line for b in blocks])
            if texts and all(_category(b.kind) == item["category"] for b in blocks):
                mid = len(blocks) // 2
                parts = [slice(None, mid), slice(mid, None)]
                if all(measure(text) <= text_budget for text in texts):
                    for number, part in enumerate(parts, 1):
                        segment = {
                            **item,
                            "id": f"{item['id']}.{number}",
                            "kind": blocks[part][0].kind,
                            "text": texts[number - 1],
                            "evidence": item["evidence"][part],
                            "limitations": list(item["limitations"]),
                        }
                        if item["category"] == "drawing":
                            # Recompute the placement and ancestors for this subset only.
                            section = blocks[part]
                            segment = self._packet(
                                LayoutChunk(
                                    texts[number - 1],
                                    list(block_ids[part]),
                                    [b.source for b in section],
                                    section[0].parent,
                                    0,
                                ),
                                0,
                            )
                            segment["id"] = f"{item['id']}.{number}"
                        yield from self._fit(
                            segment, max_size, text_budget, measure, block_ids=block_ids[part]
                        )
                    return
        # Keep each calculated value together with its own dependencies. Partition
        # wide rows by cell, retaining the identifier and the original row citation.
        cells = item.get("data", {}).get("cells", []) if item["kind"] == "row" else []
        if len(cells) > 1 and not item["evidence"][0].get("part"):
            pivot = (len(cells) + 1) // 2
            key = item["data"].get("identity", cells[0])
            for part, selected in enumerate((cells[:pivot], cells[pivot:]), 1):
                packet = {
                    **item,
                    "id": f"{item['id']}.{part}",
                    "data": {**item["data"], "cells": selected},
                    "limitations": list(item["limitations"]),
                }
                addresses = {c["cell"] for c in selected}
                ref = item["evidence"][0]
                packet["evidence"] = [
                    {
                        **ref,
                        "range": selected[0]["cell"] + ":" + selected[-1]["cell"],
                        "columns": [c["cell"].rstrip("0123456789") for c in selected],
                    }
                ]
                if key["cell"] not in addresses and len(key["value"]) <= 100:
                    packet["data"]["identity"] = key
                else:
                    packet["data"].pop("identity", None)

                def describe(cell):
                    return (cell["field"] + ": " if "field" in cell else "") + cell["value"]

                row = " | ".join(map(describe, selected))
                prefix = item["data"]["sheet"] + "\n"
                if (
                    "identity" in packet["data"]
                    and measure(prefix + describe(key) + " | " + row) <= text_budget
                ):
                    row = describe(key) + " | " + row
                packet["text"] = prefix + row
                if measure(packet["text"]) > text_budget:
                    packet["text"] = row
                if "program" in item:
                    formulas = [c for c in item["program"]["formulas"] if c["cell"] in addresses]
                    if formulas:
                        packet["program"] = {**item["program"], "formulas": formulas}
                    else:
                        packet.pop("program")
                yield from self._fit(packet, max_size, text_budget, measure)
            return
        optional = ("drawing", "context", "program", "data")
        # A tab can share one token with fifteen others, but each costs a token
        # in JSON. When even the bare passage overflows, cut its text again
        # counting both forms. Only a single unplaced citation covers every part.
        text = item["text"]
        if (
            getattr(measure, "_counter", None) is not None
            and len(item["evidence"]) == 1
            and "span" not in item["evidence"][0]
            and not item.get("figures")
            and len(text) > text_budget
            and not _fits({k: v for k, v in item.items() if k not in optional}, max_size, measure)
            and measure(_encode(text)) > text_budget
        ):

            def escaped(part):
                return max(measure(part), measure(_encode(part)))

            for number, part in enumerate(_split(text, "", text_budget, escaped), 1):
                packet = {
                    **item,
                    "id": f"{item['id']}.{number}",
                    "text": part,
                    "evidence": [dict(item["evidence"][0])],
                    "limitations": list(item["limitations"]),
                }
                yield from self._fit(packet, max_size, text_budget, measure)
            return
        item["limitations"].append("incomplete evidence: increase max_size before answering")
        for field in optional:
            if field not in item:
                continue
            item.pop(field)
            if _fits(item, max_size, measure):
                break
        if not _fits(item, max_size, measure):
            raise ValueError("max_size cannot hold the text and its citations")
        yield item

    def chunks(
        self,
        max_size=4096,
        *,
        measure=len,
        category=None,
        max_text_size=None,
        graph_aided=False,
        index_titles=False,
        pack_neighbors=False,
        _kinds=None,
        _sheet_columns=None,
    ):
        """Yield evidence packets within a compact JSON budget.

        measure defaults to character count. max_size defaults to 4096 and must
        be at least 12. max_text_size defaults to one third of max_size and
        must be at least 4. Select data, program, drawing, prose or media with
        category. Set graph_aided for context nodes and pack_neighbors to join
        compatible short passages.
        """
        if category is not None and category not in {"data", "program", "drawing", "prose", "media"}:
            raise ValueError("Unknown agent category")
        # The text gets at most a third of the packet, and four tokens hold any character.
        if max_text_size is not None:
            max_text_size = _least(
                max_text_size,
                "max_text_size",
                "a third of max_size",
                what="the most that a packet's text measures",
            )
        max_size = _least(max_size, "max_size", 4096, 3 * MIN_SIZE, what="the most that a packet measures")
        text_budget = min(max_size // 3, max_text_size if max_text_size is not None else max_size // 3)
        # The names of its fields alone take more than ten letters or tokens of each cell.
        known = measure is len or getattr(measure, "_counter", None) is not None
        most = max_size // 10 if known else None
        # Where the next piece of each lettering block cut over several packets starts, and the last one.
        cuts = {}
        for i, chunk in enumerate(
            self.graph.chunks(
                max_size=text_budget,
                measure=measure,
                pack_rows=False,
                graph_aided=graph_aided,
                index_titles=index_titles,
                pack_neighbors=pack_neighbors,
                _kinds=_kinds,
            ),
            1,
        ):
            if category and _category(_lead(self._nodes, chunk).kind) != category:
                continue
            item = self._packet(chunk, i, most)
            # A cell address is a citation, not a term describing the subject.
            # Keep it on the same packet without making every column a search term.
            if item["kind"] == "row" and "part" not in chunk.sources[0]:
                data = item["data"]
                cells = data["cells"]
                if cells and not any("field" in c for c in cells):
                    view = [data["identity"], *cells] if "identity" in data else cells
                    compact = data["sheet"] + "\n" + " | ".join(c["value"] for c in view)
                    if measure(compact) <= text_budget:
                        item["text"] = compact
            titled = tall = False
            if self._tables:
                tables = [self._tables[t] for t in _table_numbers(chunk) if t < len(self._tables)]
                titled, tall = (any(table[key] for table in tables) for key in ("titled", "tall"))
            left = _left({**item, "index_text": item["text"]} if chunk.places else item, max_size, measure)
            if left is None and chunk.figures:
                # A figure stays whole, also where its cells or its many citations have no room.
                for lighter in (_without_cells, _once):
                    if not _fits({**item, "index_text": item["text"]}, max_size, measure):
                        item = lighter(item) or item
            if left is not None:
                fitted = (item,)
                if chunk.places:
                    # That index text goes again, at least a byte for each of its characters.
                    left += len(item["text"])
            elif not chunk.places:
                fitted = self._fit(item, max_size, text_budget, measure, block_ids=chunk.block_ids)
            elif _fits({**item, "index_text": item["text"]}, max_size, measure):
                fitted = (item,)
            else:
                fitted = self._apart(item, chunk, max_size, text_budget, measure)
            for packet in fitted:
                if graph_aided or index_titles:
                    # An already-split row must never index a sibling column's value.
                    packets = self._with_context(packet, chunk, max_size, text_budget, measure, left)
                else:
                    packets = ((packet, left),)
                for ready, rest in packets:
                    ready = ChunkPacket(
                        ready, text_budget, titled=titled, tall=tall, headings=self.graph._headings
                    )
                    ready._left = rest
                    if _sheet_columns is not None and chunk._slices:
                        # Keep the column slices until the finished packet can take links.
                        # Even a table that dropped its optional cells still cites its rows.
                        for block, source in zip(chunk.block_ids, chunk.sources, strict=True):
                            index = source.get("table_index")
                            if index is not None and (spans := chunk._slices.get(block)):
                                _sheet_columns[ready["id"], f"table:{index + 1}"] = spans
                    yield self._lettered(ready, chunk, max_size, measure, cuts)

    def _lettered(self, packet, chunk, budget, measure, cuts):
        """Where most words that a drawing writes are in capitals, the convention of drawings, the index text
        writes them in lower case, as people search for them. Text and evidence keep them."""
        if self._meta.get("cad_lettering") != "capitals":
            return packet
        text = packet["text"]
        if packet.get("category") == "drawing":
            places = self._placed(packet, chunk, cuts)
        elif packet.get("kind") in _TABLES and all(
            e.get("type") == "cad" for e in packet.get("evidence") or [{}]
        ):
            places = _rows(packet)
        else:
            return packet
        if not places:
            return packet
        index = packet.get("index_text")
        plain = project(packet, text)
        # The text in its index form, place for place: a unit cut from the text takes the same stretch of it.
        packet._lettering = _lower(text, places)
        if index is None:
            return packet
        if index in (text, plain):
            # The index text is the text or its projection, so it is made again from the text in index form.
            packet["index_text"] = project(packet, text) if index == plain else packet._lettering
        elif text in index:
            packet["index_text"] = index.replace(text, packet._lettering, 1)
        else:
            return packet
        if packet._left is not None:
            # The other index text goes, at least a byte for each of its characters.
            left = packet._left + len(index)
            packet._left = _json_left({"index_text": packet["index_text"]}, left)
        if packet._left is None and not _fits(packet, budget, measure):
            packet["index_text"] = index
        return packet

    def _placed(self, packet, chunk, cuts):
        """The places in a drawing packet's text of the words that the index form of its lettering writes in
        lower case. A block stands in the text whole, or as the piece of it that follows the piece before."""
        text = packet["text"]
        keys = {self._ids[k]: k for k in chunk.block_ids}
        at = _heading(packet)
        places = []
        for entry in packet["evidence"]:
            key = keys.get(entry.get("id"))
            words = self._words(key) if key is not None else None
            if not words or not words[0]:
                continue
            body = self._nodes[key].text
            start = text.find(body, at)
            while start >= 0 and not _whole(text, start, start + len(body)):
                start = text.find(body, start + 1)
            first, size = 0, len(body)
            if start < 0:
                cut = cuts.get(key, (0, 0))
                start, first, size = _piece(text, body, at, cut)
                if start < 0:
                    continue
                if first == cut[0]:
                    cuts[key] = (first + size, first)
            starts, ends = words
            i = bisect_right(ends, first)
            while i < len(starts) and starts[i] < first + size:
                places.append(
                    (start + max(starts[i], first) - first, start + min(ends[i], first + size) - first)
                )
                i += 1
            at = start + size
        return places

    def _words(self, key):
        """The starts and ends of the words that the index form of a lettering block writes in lower case."""
        words = self._lettering_words.get(key)
        if words is None:
            node = self._nodes[key]
            found = (
                cad_lettering(node.text, node.source.get("entity") or "")
                if node.kind == "cad" and node.text
                else []
            )
            words = self._lettering_words[key] = ([a for a, _ in found], [b for _, b in found])
        return words

    def _with_context(self, packet, chunk, budget, text_budget, measure, left=None):
        """Include only grounded context that fits after preserving all primary evidence. Each packet comes with what it
        leaves of its budget (`_left`), as the one given does."""
        refs = [{**ref, "id": self._ids[ref["id"]]} for ref in chunk.context_nodes]
        if packet["category"] in {"prose", "drawing"} and len(packet["evidence"]) != len(chunk.block_ids):
            # A local cross-reference cannot follow a sibling into another packet.
            refs = [
                r
                for r in refs
                if r["signal"] != "xref" or (r.get("mention") and r["mention"] in packet["text"])
            ]
            # A physical fallback must refer to this segment's first block.
            first = packet["evidence"][0]
            refs = [
                {
                    **r,
                    "id": first["id"],
                    "kind": packet["kind"],
                    "source": {k: v for k, v in first.items() if k != "id"},
                }
                if r["signal"] == "source"
                else r
                for r in refs
            ]
        if packet["kind"] == "row":
            cells = {c["cell"] for c in packet.get("data", {}).get("cells", ())}
            refs = [
                r
                for r in refs
                if (not r.get("cell") or r["cell"] in cells) and set(r.get("key_cells", ())).issubset(cells)
            ]
        index = chunk.index_text if chunk.text == packet["text"] else packet["text"]
        # A repeated row identity is reader context. Keep the original compact
        # physical fields as search terms, without overweighting that identity
        # once for every fragment of a wide row.
        if (
            packet["kind"] == "row"
            and packet["evidence"][0].get("identity_cell")
            and not packet["evidence"][0].get("part")
        ):
            data = packet.get("data", {})
            values = data.get("cells", ())
            if values and all("field" not in c for c in values):
                passage = data["sheet"] + "\n" + " | ".join(c["value"] for c in values)
                if measure(passage) <= text_budget:
                    index = passage
        if packet["kind"] == "row":
            labels = [r["value"] for r in refs if r["signal"] == "row_label" and r.get("value")]
            if len(labels) == 1:
                linked = labels[0] + " · " + index
                if measure(linked) <= text_budget:
                    index = linked
        index = unsigned(index, self.graph._headings)
        plain = project(packet, index)
        # Spacing can cost a tokenizer more than the marks it replaces, and `10^2` more than `10²`. The view
        # must fit the same budget, and the packet takes the original text before it gives up any context.
        if plain != index and measure(plain) > text_budget:
            read = partial(project, packet)
            plain = typed_to_fit(index, read, lambda view: measure(view) <= text_budget) or index
        views = [plain, index] if plain != index else [index]
        for view in views:
            extra = {"context_nodes": refs, "index_text": view}
            rest = None if left is None else _json_left(extra, left)
            if rest is not None or _fits({**packet, **extra}, budget, measure):
                yield {**packet, **extra}, rest
                return
        if plain := _without_cells(packet):
            yield from self._with_context(plain, chunk, budget, text_budget, measure)
            return
        # Do not sacrifice a primary cell or its formula for optional breadcrumbs.
        if _fits({**packet, "context_nodes": refs}, budget, measure):
            yield {**packet, "context_nodes": refs}, None
            return

        # Keep each cited value together with its address and key provenance.
        # Reserve space for the omission count before adding redundant labels.
        def priority(i):
            ref = refs[i]
            if "value" in ref and "source" in ref:
                return 0, -i
            if ref["signal"] in {"xref", "continues", "caption"}:
                return 1, -i
            return 2, -i

        # Pack context nodes in priority order using per-item token estimates so large
        # reference lists stay linear instead of re-encoding the full packet per candidate.
        exact = getattr(measure, "_counter", None) or measure
        base = {**packet, "context_nodes": [], "context_omitted": len(refs)}
        chosen = {}
        if _fits(base, budget, measure):
            used = exact(_encode(base))
            order = sorted(range(len(refs)), key=priority)
            kept_order = []
            resyncs = 0
            last_resync_used = -1
            for i in order:
                ref = refs[i]
                options = [ref]
                if "value" in ref and "source" in ref:
                    options.append({k: v for k, v in ref.items() if k not in ("kind", "title")})
                else:
                    options.append({k: ref[k] for k in ("id", "title", "signal") if k in ref})
                picked = None
                for option in options:
                    step = exact(_encode(option)) + 1
                    if used + step <= budget:
                        picked = (option, step)
                        break
                if picked is None and resyncs < 3 and chosen and used != last_resync_used:
                    trial = {
                        **packet,
                        "context_nodes": [chosen[n] for n in sorted(chosen)],
                        "context_omitted": len(refs) - len(chosen),
                    }
                    real = exact(_encode(trial))
                    resyncs += 1
                    last_resync_used = real
                    if real < used:
                        used = real
                        for option in options:
                            step = exact(_encode(option)) + 1
                            if used + step <= budget:
                                picked = (option, step)
                                break
                if picked is not None:
                    chosen[i], step = picked
                    used += step
                    kept_order.append(i)
                elif used >= budget - 4:
                    break
            while chosen:
                trial = {
                    **packet,
                    "context_nodes": [chosen[n] for n in sorted(chosen)],
                    "context_omitted": len(refs) - len(chosen),
                }
                if _fits(trial, budget, measure):
                    break
                chosen.pop(kept_order.pop())
        compact = [chosen[n] for n in sorted(chosen)]
        # A workbook row with lots of formula edges can still be partitioned.
        # Split only when the complete primary record itself was not clipped.
        if (
            not compact
            and packet["kind"] == "row"
            and len(packet.get("data", {}).get("cells", ())) > 1
            and not packet["evidence"][0].get("part")
        ):
            for part in self._fit(packet, budget, text_budget, measure, force_split=True):
                yield from self._with_context(part, chunk, budget, text_budget, measure)
            return
        limited = {**packet, "context_nodes": compact, "context_omitted": len(refs) - len(compact)}
        if _fits(limited, budget, measure):
            yield limited, None
        elif _fits({**packet, "context_omitted": len(refs)}, budget, measure):
            yield {**packet, "context_omitted": len(refs)}, None
        else:
            # No extra space. A caller can detect the fallback from missing context_nodes.
            yield packet, None


def read_agent(path, *, include_workflows=False, sheet_mode="tables", ocr=None):
    """Read a local file into an AgentDocument with a layout graph and evidence packets.

    Choose sheet_mode="tables" for inferred grids or "physical" for original
    XLSX and XLSM rows. Use include_workflows=True for static workbook analysis.
    OCR is off by default. Keep an accurate file extension for layout selection.
    """
    path = Path(path)
    ext = path.suffix.lower()
    if sheet_mode != "tables" and ext not in {".xlsx", ".xlsm"}:
        raise ValueError("physical rows require XLSX or XLSM")
    loader = Loader(
        include_workflows=include_workflows,
        include_formulas=True,
        include_table_cells=True,
        image_references=ext == ".pdf",
        ocr=None if ext == ".pptx" else ocr,
    )
    if ext in {".ods", ".xls"}:
        from .layout import _held

        # As in the passages of ingest(), the links on the cells of a worksheet give their words alone.
        doc, _ = loader._noted(path.name, _held(path), False)
    else:
        doc = loader.load(path)
    if ext in {".xlsx", ".xlsm"}:
        from .layout import _digest, _sheets

        graph = DocumentGraph(path.name, _digest(path))
        _sheets(graph, path, include_workflows, sheet_mode, native=doc)
    elif ext == ".pptx":
        graph = read_layout(path, include_workflows=include_workflows, sheet_mode=sheet_mode, ocr=ocr)
    else:
        graph = DocumentGraph(path.name, doc.metadata["sha256"])
        if ext in {".docx", ".pdf"}:
            _pages(graph, path, ocr, doc)
        else:
            _native_graph(graph, path, ocr, doc)
    return AgentDocument(doc, graph)
