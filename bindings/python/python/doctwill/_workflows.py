"""Static workbook evidence. Ambiguous or external references never acquire a local target."""

import re
from collections import defaultdict

# The button's anchor and source lines belong to the citation. Repeating
# them in a short index text can make a button match every cell lookup.
_ANCHOR = re.compile(r" at [A-Z]{1,3}\d+ on sheet ")
_REGION = re.compile(
    r"the (?:region around|range from) \$?[A-Z]{1,3}\$?\d+(?: down to the end of the region)? on "
)


def _view(proc, procedures):
    """Describe the actions first, with the exact caption and code identifiers.
    Only collapse address lists whose owner is known. Keep the complete text
    and references in the cited passage, including values and conditions.
    """
    lines = []
    refs = defaultdict(dict)
    for ref in proc["references"]:
        if ref["sheet"]:
            refs[ref["line"]].setdefault(ref["access"], ref)
    expanded = set()
    for step in proc["steps"]:
        action = step["action"]
        if action in {"exit", "toggle_filter"} and len(proc["steps"]) > 1:
            continue
        text = step["text"]
        if action in {"read", "write", "clear", "filter", "toggle_filter", "paste", "sort", "copy"}:
            target, mark, value = text.partition("“")
            if ref := refs[step["line"]].get(action):
                target = target.replace(f"{ref['sheet']}!{ref['address']}", ref["sheet"], 1)
            target = _REGION.sub("cells on ", target)
            text = target + mark + value
        if action == "filter" and " by field " in text:
            area, _, key = text.partition(" by field ")
            # Recorded filter sequences repeat the same region and differ only
            # by column. The evidence retains every numbered field in order.
            if "“" not in key:
                text = area
        if step["condition"]:
            text = f"Conditional action · {text}"
        lines.append(text)
        if proc["entry"] and "target" in step and step["target"] not in expanded:
            helper = procedures[step["target"]]
            if helper is not proc and helper["steps"]:
                lines.append(helper["summary"])
            expanded.add(step["target"])
    for start in proc["triggers"]:
        if start != "from Excel’s Macros dialog":
            lines.append(_ANCHOR.sub(" · ", start.removeprefix("when you click the ")))
    lines.append(f"Excel VBA macro {proc['module']}.{proc['name']}")
    return "\n".join(dict.fromkeys(lines))


def macro_index(chunks, lookup, measure, budget):
    """Only index complete procedures. A split must never refer to an action outside the passage."""
    for chunk in chunks:
        if lookup[chunk.block_ids[0]].kind != "procedure":
            continue
        blocks = [lookup[key] for key in chunk.block_ids]
        if not chunk.text.endswith("\n".join(b.text for b in blocks)):
            continue
        index = "\n".join(b.attributes["search"] for b in blocks)
        if measure(index) <= budget:
            chunk.index_text = index


def add_workflows(graph, inventory):
    roots = {b.source["sheet"]: b.id for b in graph.blocks if b.kind == "sheet"}
    owners = inventory.get("code_names", {})
    procedures = inventory["procedures"]
    ids = []
    bound = {(c.get("module"), c.get("procedure")) for c in inventory["controls"]}
    for proc in procedures:
        module, name = proc["module"], proc["name"]
        sheet = owners.get(module)
        loc = {"module": module, "procedure": name, "lines": [proc["start_line"], proc["end_line"]]}
        if sheet:
            loc["sheet"] = sheet
        bid = graph.add(
            "procedure",
            proc["description"],
            loc,
            roots.get(sheet),
            **{k: v for k, v in proc.items() if k not in {"kind", "description"}},
            declaration=proc["kind"],
            helper=not proc["entry"],
            search=_view(proc, procedures),
            empty=not (proc["steps"] or proc["dynamic_lines"] or (module, name) in bound),
        )
        ids.append(bid)

    # Rust resolved the exact target, including module scope and ambiguous names.
    # Repeating a lookup by bare name here could connect an external call to a local procedure.
    by_name = {}
    for proc, bid in zip(procedures, ids, strict=True):
        by_name[proc["module"], proc["name"]] = bid
        for target in dict.fromkeys(s["target"] for s in proc["steps"] if "target" in s):
            graph.link(bid, "calls", ids[target])
    for control in inventory["controls"]:
        label, target, sheet = control["label"], control["target"], control["sheet"]
        proc_id = by_name.get((control.get("module"), control.get("procedure")))
        loc = {"sheet": sheet, "control": label}
        if cell := control.get("cell"):
            loc["cell"] = cell
        bid = graph.add(
            "control",
            f"{label or 'Control'} → {target}",
            loc,
            roots.get(sheet),
            target=target,
            described=bool(proc_id),
        )
        if proc_id:
            graph.link(bid, "invokes", proc_id)
        else:
            graph.warnings.append(f"Unresolved procedure reference: {target}")


def resolve_links(graph, inventory, definitions, visibility):
    """Link formulas, chart series and literal VBA references without expanding ranges."""
    from bisect import bisect_left

    from ._associations import structured_range
    from .workbook.package import range_position

    def overlaps(numbers, start, end):
        i = bisect_left(numbers, start)
        return i < len(numbers) and numbers[i] <= end

    tables = defaultdict(list)
    for b in graph.blocks:
        if b.kind == "grid":
            tables[b.source["sheet"].casefold()].append((b.id, range_position(b.source["range"])))
    names = defaultdict(list)
    for d in inventory.get("named_ranges", ()):
        names[(d["scope"] or "").casefold(), d["name"].casefold()].append(d)
    cache = {}
    for b in graph.blocks:
        refs = (
            [
                ("depends_on", addr, ref)
                for addr, values in b.attributes.get("references", {}).items()
                if addr not in b.attributes.get("dynamic_references", ())
                for ref in values
            ]
            if b.kind == "row"
            else []
        )
        if b.kind == "chart":
            refs.extend(
                ("plots", None, ref) for series in b.attributes["series"] for ref in series.values() if ref
            )
        if b.kind == "procedure":
            refs.extend(
                (ref["access"], None, ref["sheet"] + "!" + ref["address"])
                for ref in b.attributes["references"]
                if ref["sheet"]
            )
        for kind, addr, ref in refs:
            if "[" in ref:
                resolved = structured_range(ref, b.source.get("sheet", ""), addr, definitions)
                if not resolved:
                    b.attributes.setdefault("unresolved_references", []).append(ref)
                    continue
                sheet, cells = resolved
                sep = True
            else:
                sheet, sep, cells = ref.rpartition("!")
            sheet = sheet.strip("'").replace("''", "'") if sep else b.source.get("sheet", "")
            key = sheet.casefold(), cells
            if key not in cache:
                values = names.get((key[0], cells.casefold()), names.get(("", cells.casefold()), []))
                if len(values) == 1:
                    sheet, cells = values[0]["sheet"], values[0]["address"]
                area = range_position(cells.replace("$", "").upper()) if len(values) < 2 else None
                if area and sheet.casefold() in visibility:
                    rows, cols = visibility[sheet.casefold()]
                    if overlaps(rows, area[0], area[2]) or overlaps(cols, area[1], area[3]):
                        area = None
                matches = []
                if area:
                    y, x, bottom, right = area
                    matches = [
                        bid
                        for bid, box in tables.get(sheet.casefold(), [])
                        if box and box[0] <= y <= bottom <= box[2] and box[1] <= x <= right <= box[3]
                    ]
                cache[key] = (matches[0] if len(matches) == 1 else None, sheet, cells)
            target, owner, area = cache[key]
            if target:
                graph.link(b.id, kind, target, cell=addr, reference=ref, sheet=owner, range=area)
            else:
                b.attributes.setdefault("unresolved_references", []).append(ref)


def formula_evidence(graph):
    """Index cell dependencies separately so the result and inputs retain their own citations."""
    lookup = {b.id: b for b in graph.blocks}
    targets = defaultdict(list)
    for edge in graph.relations:
        if edge["type"] == "depends_on":
            targets[edge["source"], edge["cell"]].append(edge)
    for (source, addr), refs in targets.items():
        row = lookup[source]
        grid = lookup[row.parent]
        column = addr.rstrip("0123456789")
        letters = row.attributes.get("letters", grid.attributes["letters"])
        if column not in letters:
            continue
        i = letters.index(column)
        sheet = row.source["sheet"]
        field = column if grid.attributes.get("physical") else grid.attributes["columns"][i]
        value = row.attributes["values"][i]
        key = row.attributes["values"][0]
        dependencies = []
        for ref in refs:
            label = f"{ref['sheet']}!{ref['range']}"
            if ref["reference"] not in (ref["range"], label):
                label = f"{ref['reference']} ({label})"
            dependencies.append(label)
        description = f"{sheet}!{addr} · {key} · {field} = {value} ← " + ", ".join(
            dict.fromkeys(dependencies)
        )
        bid = graph.add(
            "formula",
            description,
            {"sheet": sheet, "cell": addr, "table": grid.source["range"]},
            grid.id,
            cached=value != "[no cached result]",
        )
        graph.link(bid, "result_of", source)
        for edge in refs:
            graph.link(
                bid,
                "depends_on",
                edge["target"],
                cell=addr,
                reference=edge["reference"],
                sheet=edge["sheet"],
                range=edge["range"],
            )


def follow(graph, chunks, index, budget, measure, hops):
    """Breadth-first traversal with explicit target scope. Never expand an entire worksheet range."""
    from .workbook.package import range_position

    by_id = defaultdict(list)
    for c in chunks:
        for ident in c.block_ids:
            by_id[ident].append(c)
        if c.parent:
            by_id[c.parent].append(c)
    links = defaultdict(list)
    for e in graph.relations:
        links[e["source"]].append(e)
    found = [chunks[index]]
    used = {index}
    frontier = found[:]
    visited = set()
    for _ in range(hops):
        nxt = []
        for current in frontier:
            for key in current.block_ids:
                if key in visited:
                    continue
                visited.add(key)
                for edge in links[key]:
                    if edge["type"] == "xref" and edge["mention"] not in current.text:
                        continue
                    if edge["type"] in {"lookup", "depends_on"}:
                        coords = edge.get("key_cells") or ([edge["cell"]] if edge.get("cell") else [])
                        if any(
                            loc.get("columns")
                            and any(c.rstrip("0123456789") not in loc["columns"] for c in coords)
                            for loc in current.sources
                        ):
                            continue
                    bounds = (
                        range_position(edge["range"].replace("$", "").upper()) if edge.get("range") else None
                    )
                    for candidate in by_id.get(edge["target"], ()):
                        if candidate.index in used:
                            continue
                        if bounds:

                            def contains(loc, bounds=bounds, owner=edge["sheet"]):
                                area = range_position(loc.get("range", ""))
                                return (
                                    area
                                    and loc.get("sheet", "").casefold() == owner.casefold()
                                    and area[0] <= bounds[2]
                                    and area[2] >= bounds[0]
                                    and area[1] <= bounds[3]
                                    and area[3] >= bounds[1]
                                )

                            if not any(contains(loc) for loc in candidate.sources):
                                continue
                        if measure("\n\n".join(c.text for c in [*found, candidate])) <= budget:
                            found.append(candidate)
                            used.add(candidate.index)
                            nxt.append(candidate)
        frontier = nxt
        if not frontier:
            break
    return found


def link_row_labels(graph, groups):
    """Reuse only the label on the exact visible row attested by a local calculation."""
    if not groups:
        return
    from ._columns import get_column_letter
    from .workbook.package import range_position

    # Multiple tables on the same sheet can cover overlapping ranges. Resolve
    # each address against exactly one row or abstain. Never copy sibling data.
    requests = defaultdict(list)
    for item in groups:
        for row in item["rows"]:
            requests[item["sheet"], row].append(item)
    grids = {b.id: b for b in graph.blocks if b.kind == "grid"}
    owners = defaultdict(list)
    for b in graph.blocks:
        if b.kind != "row":
            continue
        key = b.source["sheet"], b.attributes["row"]
        if key in requests:
            grid = grids[b.parent]
            if grid.attributes.get("physical") or "merged_html" in grid.attributes:
                continue
            area = range_position(b.source["range"])
            if area:
                owners[key].append((b, area))
    for key, items in requests.items():
        sheet, number = key
        for item in items:
            left = item["label_column"]
            first = item["calculation_column"]
            labels = [b for b, area in owners[key] if area[1] <= left <= area[3]]
            targets = [b for b, area in owners[key] if area[1] == first and area[3] <= item["end_column"]]
            if len(labels) != 1 or len(targets) != 1 or targets[0] is labels[0]:
                continue
            label, target = labels[0], targets[0]
            if get_column_letter(first) + str(number) not in target.attributes.get("formulas", {}):
                continue
            grid = grids[label.parent]
            letter = get_column_letter(left)
            address = letter + str(number)
            if letter not in grid.attributes["letters"] or address in label.attributes.get("derived", ()):
                continue
            idx = grid.attributes["letters"].index(letter)
            value = label.attributes["values"][idx]
            if not value or len(value) > 240:
                continue
            target.attributes["row_label"] = {"cell": address, "value": value}
            graph.link(target.id, "row_label", label.id, address=address, value=value, sheet=sheet)
