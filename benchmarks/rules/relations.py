"""Formula, field and composite-key oracles. Expected results are built before parsing."""

import random
import re
from time import perf_counter

import doctwill
import xlsxwriter
from lexical import rank
from openpyxl import load_workbook
from openpyxl.utils import get_column_letter


def fixture(path, seed):
    rng = random.Random(seed)
    rows = [
        (site, f"{n:04}", rng.randrange(41000, 99999), rng.randint(2, 20))
        for n in range(12)
        for site in ("East", "West")
    ]
    rng.shuffle(rows)
    columns = ["Plant", "Item", "Cost", "Quantity", "Amount"]
    rng.shuffle(columns)
    col = {v: get_column_letter(i + 1) for i, v in enumerate(columns)}
    source = "Supplier's prices"
    expected = set()
    matches = {}
    with xlsxwriter.Workbook(path) as book:
        price = book.add_worksheet(source)
        orders = book.add_worksheet("Orders")
        guard = book.add_worksheet("Checks")
        hidden = book.add_worksheet("Archive")
        hidden.write_row("A1", ["Site", "Price"])
        hidden.write_row("A2", ["Ambiguous", 91])
        hidden.hide()
        # Shuffle both row and column order. Every Item is ambiguous without Plant.
        data = []
        for site, item, cost, qty in rows:
            data.append(
                [
                    {"Plant": site, "Item": item, "Cost": cost, "Quantity": qty, "Amount": 0}[c]
                    for c in columns
                ]
            )
        price.add_table(
            0,
            0,
            len(data),
            len(columns) - 1,
            {"name": "Catalog", "columns": [{"header": c} for c in columns], "data": data},
        )
        for n, (_, _, cost, qty) in enumerate(rows, 2):
            addr = col["Amount"] + str(n)
            price.write_formula(addr, "=Catalog[[#This Row],[Cost]]*[@Quantity]", None, cost * qty)
            for key in ("Quantity", "Cost"):
                expected.add((source, addr, source, col[key] + str(n)))
        orders.write_row(0, 0, ["Ticket", "Branch", "SKU", "Amount"])
        order = list(range(len(rows)))
        rng.shuffle(order)
        for n, k in enumerate(order, 2):
            site, item, cost, qty = rows[k]
            ticket = f"PO{seed:02}{n:04}"
            orders.write_row(n - 1, 0, [ticket, site, item])
            address = col["Amount"] + str(k + 2)
            orders.write_formula(n - 1, 3, "='Supplier''s prices'!" + address, None, cost * qty)
            expected.add(("Orders", f"D{n}", source, address))
            matches[n] = (ticket, col["Cost"] + str(k + 2), str(cost))
        guard.write_row("A1", ["Reason", "Result"])
        for i, f in enumerate(
            [
                "=INDIRECT(A2)",
                "='[other.xlsx]Orders'!A2",
                "=Archive!B2",
                "=SUM(Catalog[Missing])",
                "=OFFSET(Orders!D2,1,0)",
                "=SUM(Catalog[Cost])",
            ],
            1,
        ):
            guard.write_row(i, 0, [f"Control {i}"])
            guard.write_formula(i, 1, f, None, 0)
        expected.add(("Checks", "B7", source, f"{col['Cost']}2:{col['Cost']}{len(rows) + 1}"))
    return expected, matches


def measure(path, seed):
    expected, matches = fixture(path, seed)
    start = perf_counter()
    graph = doctwill.read_layout(path)
    parsed = perf_counter()
    nodes = {b.id: b for b in graph.blocks}
    actual = {
        (nodes[e["source"]].source["sheet"], e["cell"], e["sheet"], e["range"])
        for e in graph.relations
        if e["type"] == "depends_on"
    }
    stat = graph.link_records(
        "Orders", "Supplier's prices", keys={"Branch": "Plant", "SKU": "Item"}, fields=["Cost"]
    )
    linked = perf_counter()
    baseline = graph.chunks(256, pack_rows=False)
    cut = perf_counter()
    enriched = graph.chunks(256, pack_rows=False, graph_aided=True)
    done = perf_counter()
    if len(baseline) != len(enriched) or any(
        (c.text, c.sources, c.block_ids) != (d.index_text, d.sources, d.block_ids)
        for c, d in zip(baseline, enriched, strict=True)
    ):
        raise ValueError("Changed primary evidence")
    questions = [f"Orders {ticket} supplier cost" for ticket, _, _ in matches.values()]
    order = rank([c.index_text for c in enriched], questions)
    scopes = 0
    wrong = 0
    plain = 0
    graph_hits = 0
    joined = set()
    for c in enriched:
        row = nodes[c.block_ids[0]]
        if row.source.get("sheet") != "Orders" or row.kind != "row":
            continue
        n = row.attributes["row"]
        ticket, cell, cost = matches[n]
        refs = [r for r in c.context_nodes if r["signal"] == "lookup"]
        for r in refs:
            if (r["source"].get("sheet"), r["source"].get("cell"), r.get("field"), r.get("value")) == (
                "Supplier's prices",
                cell,
                "Cost",
                cost,
            ):
                joined.add(c.index)
            else:
                wrong += 1
        if any(
            r["signal"] == "depends_on"
            and r.get("field") == "Amount"
            and r.get("value_source") == "cached"
            and r.get("value") == row.attributes["values"][-1]
            for r in c.context_nodes
        ):
            scopes += 1
    for (_, (ticket, _, cost)), indices in zip(matches.items(), order, strict=True):
        plain += any(
            ticket in baseline[j].text and re.search(r"(?<!\d)" + cost + r"(?!\d)", baseline[j].text)
            for j in indices[:5]
        )
        graph_hits += any(ticket in enriched[j].text and j in joined for j in indices[:5])
    # A non-unique single key must not silently choose a supplier.
    refused = graph.link_records("Orders", "Supplier's prices", keys={"SKU": "Item"}, fields=["Cost"])
    metrics = (
        seed,
        len(expected),
        len(expected & actual),
        len(actual - expected),
        len(expected - actual),
        len(matches),
        stat["linked"],
        len(joined),
        wrong,
        scopes,
        refused["ambiguous"],
        plain,
        graph_hits,
    )
    return metrics, [
        1000 * (b - a) for a, b in [(start, parsed), (parsed, linked), (linked, cut), (cut, done)]
    ]


DIRECT = re.compile(r"^=(?:(?:'((?:[^']|'')+)'|([^'!\[\]:]+))!)?(\$?[A-Za-z]{1,3}\$?\d+)$")


def public_links(path):
    # Independent syntax oracle for direct references only. Expressions, ranges,
    # implicit sheet groups and external links are excluded before evaluation.
    book = load_workbook(path, read_only=False, keep_links=False, data_only=False)
    expected = set()
    try:
        sheets = {s.title.casefold(): s for s in book.worksheets if s.sheet_state == "visible"}
        hidden = {
            name: {
                n
                for dim in s.column_dimensions.values()
                if dim.hidden and dim.min and dim.max
                for n in range(dim.min, dim.max + 1)
            }
            for name, s in sheets.items()
        }

        def visible(sheet, cell):
            return (
                cell.value is not None
                and cell.column not in hidden[sheet.title.casefold()]
                and not getattr(sheet.row_dimensions.get(cell.row), "hidden", False)
            )

        for ws in sheets.values():
            for cell in list(ws._cells.values()):
                if cell.data_type != "f" or not isinstance(cell.value, str) or not visible(ws, cell):
                    continue
                m = DIRECT.fullmatch(cell.value)
                if not m:
                    continue
                name = (m[1] or m[2] or ws.title).replace("''", "'").casefold()
                if name not in sheets:
                    continue
                pos = m[3].replace("$", "").upper()
                if not visible(sheets[name], sheets[name][pos]):
                    continue
                expected.add((ws.title, cell.coordinate, name, pos))
    finally:
        book.close()
    graph = doctwill.read_layout(path, sheet_mode="physical")
    nodes = {b.id: b for b in graph.blocks}
    valid_sources = {t[:2] for t in expected}
    found = set()
    for edge in graph.relations:
        if edge["type"] != "depends_on":
            continue
        src = (nodes[edge["source"]].source["sheet"], edge["cell"])
        if src in valid_sources:
            found.add((*src, edge["sheet"].casefold(), edge["range"].replace("$", "").upper()))
    bound = set()
    for c in graph.chunks(512, pack_rows=False, graph_aided=True):
        for r in c.context_nodes:
            if r["signal"] == "depends_on" and r.get("value") is not None and "cell" in r["source"]:
                src = (c.sources[0]["sheet"], r["cell"])
                if src in valid_sources:
                    bound.add((*src, r["source"]["sheet"].casefold(), r["source"]["cell"]))
    for category in ["same", "cross"]:
        gold = {e for e in expected if (e[0].casefold() == e[2]) == (category == "same")}
        scope = {e[:2] for e in gold}
        yield (
            path.name,
            category,
            len(gold),
            len(gold & found),
            len(gold & bound),
            len({x for x in found if x[:2] in scope} - gold),
            len(gold - found),
        )
