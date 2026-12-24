"""Static workbook evidence. Ambiguous or external references never acquire a local target."""

import re
from collections import defaultdict
from functools import lru_cache

from ._native import _value_text

# The button's anchor and source lines belong to the citation. Repeating
# them in a short index text can make a button match every cell lookup.
_ANCHOR = re.compile(r" at [A-Z]{1,3}\d+ on sheet ")
# Behind the name of cells that call a function stands their address.
_CELLS = re.compile(r" \([A-Z]{1,3}\d+(?::[A-Z]{1,3}\d+)?\)(?=,| on sheet )")
_REGION = re.compile(
    r"the (?:region around|range from) \$?[A-Z]{1,3}\$?\d+(?: down to the end of the region)? on "
)


# What stands in brackets behind a name only says where the cells are.
_PLACE = re.compile(r" \((?:named range |columns? [A-Z]{1,3}\b|[^()!]*![A-Z]{1,3}\d)")
_ROW = re.compile(
    r"(\bcolumn [A-Z]{1,3}(?: of (?:sheet [^,()]+|the sheet in \w+))?), row [^,()]+(?: \(below[^()]*\))?"
)


_NAMED = re.compile(r"^named range ([^,()]+)")
_OF_SHEET = re.compile(r"\bof sheet ([^,()!]+?)(?:, row\b|,|$)")
_BANG_SHEET = re.compile(r"(?:^|, )([^,()!]+?)![A-Z]{1,3}\d")
_QUOTED = re.compile(r"(“[^”]*”)")
_COND_SPLIT = re.compile(r", (?:if |otherwise\b|for |while |until )")
_WORD = re.compile(r"\w+")
# A name that code writes as one word. A constant of Excel or Office is no name of the author's.
_CODE = re.compile(r"(?!(?:xl|mso|wd|ol|vb|pp|ad)[A-Z])(?:[A-Za-z]\w*[a-z0-9][A-Z]\w*|[A-Za-z]+\d*_\w+)")
# Conditions without words of their own: the step stands behind an early exit, or nothing tells what is tested.
_NO_WORDS = {"if this branch is taken", "if the condition holds"}
# A step in the description of a macro, with the line of the code at its end.
_STEP = re.compile(r" *• (.+?)(?: \(lines? \d+(?:–\d+)?\))?:?$")
# What a called macro does stands behind the step that names it.
_CALLED = re.compile(r" *\S+ \(lines \d+–\d+\)\. (.+)$")


@lru_cache(maxsize=4096)
def _spoken(name):
    """The words of a name that code writes as one: `ImportBankStatement`, `import_bank_statement`. People ask
    with these words, and a search by words cannot see them inside of the name. Empty for a single word."""
    words = [""]
    for i, c in enumerate(name):
        before, after = name[i - 1 : i], name[i + 1 : i + 2]
        if c == "_":
            words.append("")
            continue
        # A capital starts a word, but the last one of `PDFReport` belongs to the next word.
        capital = c.isupper() and before.isalpha() and (not before.isupper() or after.islower())
        if capital or before.isalnum() and c.isdigit() != before.isdigit():
            words.append("")
        words[-1] += c
    mixed = not name.isupper()
    words = [word if mixed and len(word) > 1 and word.isupper() else word.lower() for word in words if word]
    return " ".join(words) if len(words) > 1 else ""


@lru_cache(maxsize=4096)
def _told_name(word):
    return _spoken(word) if _CODE.fullmatch(word) else ""


def _told_names(lines):
    """The names in these lines in words, each once: `last row, unit price` for `lastRow` and `unit_price`. Texts in
    quotes are words already. The lines keep the names as the code writes them, for a search with the exact name."""
    # Repeated steps name the same variables. Keep their first appearance.
    words = {}
    for line in dict.fromkeys(lines):
        parts = _QUOTED.split(line)[::2] if "“" in line else (line,)
        for part in parts:
            words.update(dict.fromkeys(_WORD.findall(part)))
    return ", ".join(dict.fromkeys(filter(None, map(_told_name, words))))


def _brief(text, seen_sheets=None):
    """A step or a condition with each named range and first mention of each sheet in place of its address."""
    if " (" not in text and "column " not in text:
        return text
    start = 0
    while match := _PLACE.search(text, start):
        depth, end = 0, match.start() + 1
        while end < len(text):
            depth += (text[end] == "(") - (text[end] == ")")
            end += 1
            if depth == 0:
                break
        inner = text[match.start() + 2 : end - 1]
        kept = []
        if m := _NAMED.match(inner):
            kept.append(m[1].strip())
        sheet = ""
        if m := _OF_SHEET.search(inner):
            sheet = m[1].strip()
        elif m := _BANG_SHEET.search(inner):
            cand = m[1].strip()
            if not cand.startswith(("column", "named range")):
                sheet = cand
        if sheet and sheet not in kept and (seen_sheets is None or sheet not in seen_sheets):
            kept.append(sheet)
            if seen_sheets is not None:
                seen_sheets.add(sheet)
        note = f" ({', '.join(kept)})" if kept else ""
        text = text[: match.start()] + note + text[end:]
        start = match.start() + len(note)
    return _ROW.sub(r"\1", text)


def _view(proc, procedures):
    """Describe the actions, loops and conditions with the exact caption, named ranges and sheet names.
    Only collapse address lists whose owner is known. Keep the complete text
    and references in the cited passage, including rows and the values of variables.
    """
    lines = []
    refs = defaultdict(dict)
    for ref in proc["references"]:
        if ref["sheet"]:
            refs[ref["line"]].setdefault(ref["access"], ref)
    expanded = set()
    seen_conds = set()
    seen_sheets = set()
    for step in proc["steps"]:
        action = step["action"]
        if action in {"exit", "toggle_filter"} and len(proc["steps"]) > 1:
            continue
        raw = step["text"]
        if action == "flow" or step.get("covered") or raw == "otherwise":
            continue
        text = _brief(raw, seen_sheets)
        if m := _OF_SHEET.search(text):
            seen_sheets.add(m[1].strip())
        if action == "if":
            seen_conds.add(raw)
        if action in {"read", "write", "clear", "filter", "toggle_filter", "paste", "sort", "copy"}:
            parts = _QUOTED.split(text)
            if ref := refs[step["line"]].get(action):
                # Words in quotes are data, also where they look like an address.
                whole = f"{ref['sheet']}!{ref['address']}"
                parts[::2] = [part.replace(whole, ref["sheet"]) for part in parts[::2]]
                seen_sheets.add(ref["sheet"])
            parts[::2] = [_REGION.sub("cells on ", part) for part in parts[::2]]
            text = "".join(parts)
        if action == "filter" and " by field " in text:
            area, _, key = text.partition(" by field ")
            # Recorded filter sequences repeat the same region and differ only
            # by column. The evidence retains every numbered field in order.
            if (field := key.removesuffix(" for all values")).isdigit():
                # Without a criterion all rows show again, which a person can ask for.
                text = area + key[len(field) :]
        if step["condition"] and action != "if":
            # A single-line `If cond Then action` stores its condition only on this step.
            lead = _COND_SPLIT.split(step["condition"], 1)[0]
            if lead.startswith("if ") and lead not in seen_conds and lead not in _NO_WORDS:
                text = f"{_brief(lead, seen_sheets)}, {text}"
        lines.append(text)
        if proc["entry"] and "target" in step and step["target"] not in expanded:
            helper = procedures[step["target"]]
            if helper is not proc and helper["steps"]:
                lines.append(_brief(helper["summary"], seen_sheets))
            expanded.add(step["target"])
    told = _told_names(lines)
    for start in proc["triggers"]:
        if start != "from Excel’s Macros dialog":
            lines.append(_CELLS.sub("", _ANCHOR.sub(" on sheet ", start)))
    lines += [*_names(proc["module"], proc["name"]), told]
    return "\n".join(dict.fromkeys(filter(None, lines)))


def _names(module, name):
    # `Module1` says nothing, `modBankImport` can say more than the name of the macro.
    owner = "" if module[-1:].isdigit() else _spoken(module)
    return [f"Excel VBA macro {module}.{name}", *filter(None, [_spoken(name), owner])]


def stretch_view(text):
    """The short words of `_view` for a stretch of a description: its steps, what starts the macro and what it is
    called. Lines of another kind stay out. Empty where the stretch has no step."""
    steps, starts, names, seen = [], [], [], set()
    for line in text.split("\n"):
        if match := _STEP.match(line):
            if match[1] != "otherwise":
                steps.append(_brief(match[1], seen))
        elif match := _CALLED.match(line):
            steps.append(_brief(match[1], seen))
        elif line.startswith("Macro ") and " (lines " in line:
            module, _, name = line[len("Macro ") :].partition(" (lines ")[0].partition(".")
            names = _names(module, name)
        elif line.startswith("Starts ") and line != "Starts from Excel’s Macros dialog":
            starts.append(_CELLS.sub("", _ANCHOR.sub(" on sheet ", line[len("Starts ") :])))
    lines = [*steps, *starts, *names, _told_names(steps)]
    return "\n".join(dict.fromkeys(filter(None, lines))) if steps else ""


def macro_index(chunks, lookup, measure, budget):
    """Index a procedure by its short words. A split must never refer to an action outside the passage."""
    for chunk in chunks:
        if lookup[chunk.block_ids[0]].kind not in {"procedure", "code"}:
            continue
        blocks = [lookup[key] for key in chunk.block_ids]
        if not all("search" in b.attributes for b in blocks):
            continue
        if not chunk.text.endswith("\n".join(b.text for b in blocks)):
            if len(blocks) == 1 and blocks[0].kind == "procedure":
                index = stretch_view(chunk.text)
                if index and measure(index) <= budget:
                    chunk.index_text = index
            continue
        index = "\n".join(b.attributes["search"] for b in blocks)
        if measure(index) <= budget:
            chunk.index_text = index


def add_source(graph, inventory, size, measure):
    """The code that the caller asked for, each procedure with its line numbers behind its description."""
    owners = inventory.get("code_names", {})
    described = {
        (b.source["module"], b.source["procedure"]): b for b in graph.blocks if b.kind == "procedure"
    }
    roots = {b.source["sheet"]: b.id for b in graph.blocks if b.kind == "sheet"}
    parts = [(p["module"], "", p["lines"][0], p["source"]) for p in inventory.get("declarations", ())]
    parts += [
        (p["module"], p["name"], p["start_line"], p["source"])
        for p in inventory["procedures"]
        if "source" in p
    ]
    for module, name, first, source in parts:
        what = f"macro {module}.{name}" if name else f"module {module}, outside of its procedures"
        lines = [f"{n} | {line}" for n, line in enumerate(source.split("\n"), first)]
        while lines:
            # A long procedure is cut between its lines, and each part says which lines it has.
            room, count = size - 64, 0
            while count < len(lines) and (room := room - measure(lines[count] + "\n")) >= 0:
                count += 1
            count = max(count, 1)
            last = first + count - 1
            loc = {"module": module, "lines": [first, last]}
            if name:
                loc["procedure"] = name
            if sheet := owners.get(module):
                loc["sheet"] = sheet
            title = f"Source of {what}, lines {first}–{last}"
            bid = graph.add(
                "code",
                "\n".join([title, *lines[:count]]),
                loc,
                roots.get(sheet),
                language="vba",
                search=f"Source code of Excel VBA {what}",
            )
            if owner := described.get((module, name)):
                graph.link(bid, "source_of", owner.id)
            lines, first = lines[count:], last + 1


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
            **{k: v for k, v in proc.items() if k not in {"kind", "description", "source"}},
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
        loc = {"control": label}
        if sheet:
            loc["sheet"] = sheet
        if tab := control.get("tab"):
            loc["tab"] = tab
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
        key, field, value = (_value_text(str(text)) for text in (key, field, value))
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
