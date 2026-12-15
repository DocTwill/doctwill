"""Deterministic workbook joins. Source coordinates are always local to the input graph."""

import re
from collections import defaultdict
from collections.abc import Mapping

from .workbook.package import cell_position, range_position


def table_definitions(package, relationships):
    """Read the explicit ListObject schema using the same bounded package reader."""
    result = []
    for rel in relationships.values():
        if rel.kind != "table" or rel.external or rel.target not in package:
            continue
        meta = {}
        columns = []

        def start(tag, attrs, meta=meta, columns=columns):
            if tag == "table":
                meta.update(attrs)
            elif tag == "tableColumn" and len(columns) <= 16384:
                columns.append(attrs.get("name", "").casefold())

        package.walk(rel.target, start)
        bounds = range_position(meta.get("ref", ""))
        name = meta.get("displayName") or meta.get("name")
        if (
            not name
            or not bounds
            or not all(columns)
            or len(set(columns)) != len(columns)
            or bounds[3] - bounds[1] + 1 != len(columns)
        ):
            continue
        header = meta.get("headerRowCount", "1")
        totals = meta.get("totalsRowCount", "0")
        if header in ("0", "1") and totals in ("0", "1"):
            result.append((name.casefold(), bounds, int(header), int(totals), tuple(columns)))
    return tuple(result)


def structured_range(expr, sheet, addr, definitions):
    """Resolve one column or a same-row structured reference. Never evaluate a formula."""
    from openpyxl.utils import get_column_letter

    table, _, selector = expr.partition("[")
    pos = cell_position(addr or "")
    if not pos or not selector or "!" in expr:
        return None
    y, x = pos
    selector = "[" + selector
    local = re.fullmatch(
        r"\[@(?:\[([^\[\]]+)\]|([^\[\]]+))\]|\[\[#This Row\],\[([^\[\]]+)\]\]", selector, re.IGNORECASE
    )
    col = re.fullmatch(r"\[([^#@\[\]][^\[\]]*)\]|\[\[#Data\],\[([^\[\]]+)\]\]", selector, re.IGNORECASE)
    if not (local or col):
        return None
    field = next(v.casefold() for v in (local or col).groups() if v)
    matches = []
    for owner, key, box, header, totals, names in definitions:
        top, left, bottom, right = box
        inside = (
            sheet.casefold() == owner.casefold()
            and top + header <= y <= bottom - totals
            and left <= x <= right
        )
        if (table and key != table.casefold()) or ((local or not table) and not inside):
            continue
        if field not in names:
            continue
        letter = get_column_letter(left + names.index(field))
        first, last = (y, y) if local else (top + header, bottom - totals)
        if first > last:
            continue
        matches.append((owner, f"{letter}{first}" if first == last else f"{letter}{first}:{letter}{last}"))
    return matches[0] if len(matches) == 1 else None


def link_records(graph, source, target, *, keys, fields, source_table=None, target_table=None):
    """Join visible rows by explicitly named fields. No positional or fuzzy matching."""
    if not isinstance(keys, Mapping) or not keys or len(set(keys.values())) != len(keys):
        raise ValueError("Expected a nonempty one-to-one mapping of field names")
    if isinstance(fields, str) or not fields or len(set(fields)) != len(fields):
        raise ValueError("Select unique destination fields")

    def select(sheet, ref, names):
        grids = [
            b
            for b in graph.blocks
            if b.kind == "grid"
            and b.source.get("sheet") == sheet
            and (ref is None or b.source["range"] == ref)
            and not b.attributes.get("physical")
        ]
        if len(grids) != 1:
            raise ValueError("Select a unique visible table by sheet and range")
        grid = grids[0]
        header = grid.attributes["columns"]
        if any(header.count(n) != 1 for n in names):
            raise ValueError("Missing or ambiguous field")
        return grid, {n: header.index(n) for n in names}

    left, src = select(source, source_table, keys)
    right, dst = select(target, target_table, [*keys.values(), *fields])
    if left.id == right.id:
        raise ValueError("Select two distinct tables")

    def cell(grid, b, i):
        return grid.attributes["letters"][i] + str(b.attributes["row"])

    def identity(grid, b, indices):
        attrs = b.attributes
        if attrs.get("summary"):
            return None
        parts = []
        for i in indices:
            key = cell(grid, b, i)
            v = attrs["values"][i]
            if (
                not v.strip()
                or key in attrs.get("formulas", {})
                or key in attrs.get("derived", ())
                or v == "[no cached result]"
            ):
                return None
            category = attrs["key_types"][i] if "key_types" in attrs else "s"
            if category == "-":
                return None
            parts.append((category, v))
        return tuple(parts)

    index = {}
    right_keys = [dst[k] for k in keys.values()]
    for b in graph.blocks:
        if b.kind == "row" and b.parent == right.id:
            ident = identity(right, b, right_keys)
            if ident:
                index[ident] = b if ident not in index else None
    stats = {"linked": 0, "missing": 0, "ambiguous": 0, "invalid": 0}
    known = {
        (r["source"], r["target"], tuple(r["key_cells"]), r["range"])
        for r in graph.relations
        if r["type"] == "lookup"
    }
    for row in graph.blocks:
        if row.kind != "row" or row.parent != left.id:
            continue
        ident = identity(left, row, src.values())
        if ident is None:
            stats["invalid"] += 1
            continue
        if ident not in index:
            stats["missing"] += 1
            continue
        match = index[ident]
        if match is None:
            stats["ambiguous"] += 1
            continue
        owners = [cell(left, row, i) for i in src.values()]
        targets = [cell(right, match, i) for i in right_keys]
        for name in fields:
            pos = cell(right, match, dst[name])
            token = (row.id, match.id, tuple(owners), pos)
            if token in known:
                continue
            known.add(token)
            graph.link(
                row.id,
                "lookup",
                match.id,
                sheet=target,
                range=pos,
                key_cells=owners,
                target_keys=targets,
                field=name,
            )
        stats["linked"] += 1
    return stats


def visible_cells(graph, lookup):
    """Index only requested scalar coordinates. Never enumerate cells in a range."""
    wanted = defaultdict(set)
    for e in graph.relations:
        if e["type"] not in ("depends_on", "lookup"):
            continue
        address = e["range"].replace("$", "").upper()
        point = cell_position(address)
        if point:
            wanted[e["sheet"].casefold(), point[0]].add(address)
    if not wanted:
        return {}
    cells = {}
    for row in graph.blocks:
        if row.kind != "row":
            continue
        attrs = row.attributes
        key = row.source["sheet"].casefold(), attrs["row"]
        if key not in wanted:
            continue
        grid = lookup[row.parent]
        letters = attrs.get("letters", grid.attributes["letters"])
        for i, (letter, value) in enumerate(zip(letters, attrs["values"], strict=True)):
            address = f"{letter}{key[1]}"
            if address not in wanted[key] or not value or address in attrs.get("derived", ()):
                continue
            ref = {"id": row.id, "kind": "row", "source": {"sheet": row.source["sheet"], "cell": address}}
            if not grid.attributes.get("physical"):
                ref["field"] = grid.attributes["columns"][i]
            if value != "[no cached result]":
                ref["value"] = value
                ref["value_source"] = "cached" if address in attrs.get("formulas", {}) else "literal"
            else:
                ref["value_source"] = "missing"
            token = key[0], address
            cells[token] = ref if token not in cells else None
    return cells
