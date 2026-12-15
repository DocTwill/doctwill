"""Offline retrieval check. Generate inputs, export with one installation at a time, then score."""

import argparse
import json
import math
import random
import re
import time
from collections import Counter
from pathlib import Path

BUDGET = 256
STRIDE = 208


def generate(root, project):
    import xlsxwriter

    rng = random.Random(884539)
    values = iter(rng.sample(range(10001, 99999), 500))
    queries = []
    root.mkdir(exist_ok=True, parents=True)

    def ask(domain, filename, query, answer, *scope):
        queries.append(
            {"domain": domain, "file": filename, "query": query, "answer": str(answer), "scope": scope}
        )

    # Paired scopes have identical terminology and distinct answers.
    file = "prices.html"
    parts = ["<h1>Wholesale catalogue</h1>"]
    for currency in ("USD", "EUR"):
        parts.append(f'<table><caption>Supply terms {currency}</caption><thead><tr><th rowspan="2">Item</th>')
        parts.extend(f'<th colspan="2">{year}</th>' for year in (2025, 2026))
        parts.append("</tr><tr><th>Net<th>Discount<th>Net<th>Discount</thead><tbody>")
        for n in range(10):
            sku = f"AX{n:03}"
            parts.append(f"<tr><td>{sku}")
            for year in (2025, 2026):
                price = next(values)
                parts.append(f"<td>{price}<td>{rng.randrange(2, 13)}%")
                if year == 2026:
                    ask(
                        "financial",
                        file,
                        f"Supply terms {currency} {sku} {year} Net",
                        price,
                        sku,
                        currency,
                        str(year),
                    )
        parts.append("</tbody></table>")
    (root / file).write_text("".join(parts))

    file = "policies.txt"
    parts = []
    for i in range(20):
        section = "Article " + str(310 + i)
        threshold = next(values)
        parts.extend(
            [
                section,
                "The carrier shall retain the original consignment and its supporting receipts.",
                "The shipment is eligible only when approved by the responsible agent.",
                f"Exception for bonded goods: the insured amount must exceed {threshold} pesos.",
            ]
        )
        ask("legal", file, f"{section} exception bonded goods insured amount pesos", threshold, section)
    (root / file).write_text("\n".join(parts))

    for kind in ("patent", "research", "technical"):
        file = kind + ".xml"
        parts = ["<document>"]
        for i in range(18):
            amount = next(values)
            if kind == "patent":
                ident = str(100 + i)
                parts.append(
                    f'<claim num="{ident}"><claim-text>The substrate of claim 1, wherein a peripheral channel surrounds the insulating region and the support structure has a minimum aperture of {amount} nm.</claim-text></claim>'
                )
                ask(kind, file, f"claim {ident} peripheral channel aperture", amount, ident)
            elif kind == "research":
                ident = f"S{i:03}"
                parts.append(
                    f"<sec><title>Cohort {ident}</title><p>All measurements use the same calibration curve and reference instrument.</p><p>Observed conductivity at the endpoint was {amount} μS cm<sup>−1</sup>.</p></sec>"
                )
                ask(kind, file, f"Cohort {ident} observed endpoint conductivity", amount, ident, "μS")
            else:
                ident = f"T{i:03}"
                parts.append(
                    f"<section><title>Assembly {ident}</title><para>Use the specified insulated coupling on the pressure regulator. Verify each joint before recording the final calibration.</para><para>Rated pressure {amount} kPa.</para></section>"
                )
                ask(kind, file, f"Assembly {ident} rated pressure", amount, ident, "kPa")
        (root / file).write_text("".join(parts) + "</document>")

    file = "orders.xlsm" if project else "orders.xlsx"
    with xlsxwriter.Workbook(root / file) as book:
        if project and book.add_vba_project(str(project)) != 0:
            raise ValueError("Unavailable VBA project")
        for plant in ("Tainan", "Osaka", "Austin"):
            ws = book.add_worksheet(plant)
            ws.write_row("A1", ["WorkOrder", "Lot", "ETA", "Quantity", "Unit", "Status"])
            for i in range(20):
                order = f"WO{i:03}"
                amount = next(values)
                ws.write_row(
                    i + 1, 0, [order, f"LOT{i:03}", f"2027-02-{i + 1:02}", amount, "kg", "confirmed"]
                )
                ask("ERP", file, f"{plant} {order} confirmed Quantity", amount, plant, order, "kg")
        data = book.add_worksheet("Totals")
        data.write_row("A1", ["WorkOrder", "Open"])
        data.write_row("A2", ["WO000", ""])
        data.write_formula(
            "B2",
            "=Tainan!D2+Osaka!D2+Austin!D2",
            None,
            sum(int(q["answer"]) for q in queries if q["domain"] == "ERP" and "WO000" in q["query"]),
        )
    file = "bom.dxf"
    records = [(0, "SECTION"), (2, "ENTITIES")]
    for site in ["Port", "Plant"]:
        for i in range(12):
            part = f"MX{i:02}"
            lot = next(values)
            records.extend(
                [
                    (0, "INSERT"),
                    (8, site),
                    (2, "Bearing"),
                    (66, 1),
                    (0, "ATTRIB"),
                    (2, "Part"),
                    (1, part),
                    (0, "ATTRIB"),
                    (2, "Lot"),
                    (1, lot),
                    (0, "SEQEND"),
                ]
            )
            ask("CAD", file, f"{site} Bearing {part} Lot", lot, site, part)
    records.extend([(0, "ENDSEC"), (0, "EOF")])
    (root / file).write_text("".join(f"{k}\n{v}\n" for k, v in records))
    (root / "questions.json").write_text(json.dumps(queries, ensure_ascii=False, indent=2))


def export(root, questions, mode):
    import doctwill

    rows = []
    errors = {}
    start = time.perf_counter()
    for name in sorted({q["file"] for q in questions}):
        path = root / name
        try:
            if mode in {"graph", "physical"}:
                graph = doctwill.read_layout(
                    path, include_workflows=True, sheet_mode="physical" if mode == "physical" else "tables"
                )
                chunks = graph.chunks(BUDGET, pack_rows=False)
                assert all(c.block_ids and c.sources for c in chunks)
                texts = [c.text for c in chunks]
            else:
                content = doctwill.load(path).content
                texts = [content[i : i + BUDGET] for i in range(0, len(content), STRIDE)]
            assert all(len(s) <= BUDGET for s in texts)
            rows.extend((name, s) for s in texts)
        except Exception as error:
            if isinstance(error, AssertionError):
                raise
            errors[name] = type(error).__name__
    elapsed = time.perf_counter() - start
    (root / f"{mode}.json").write_text(
        json.dumps({"version": doctwill.__version__, "chunks": rows, "errors": errors})
    )
    print(
        mode, len(rows), "chunks", sum(len(s) for _, s in rows), "characters", round(elapsed, 3), "s", errors
    )


def terms(text):
    return re.findall(r"[^\W_]+", text.casefold())


def score(root, questions, mode):
    rows = json.loads((root / f"{mode}.json").read_text())["chunks"]
    tokens = [Counter(terms(s)) for _, s in rows]
    df = Counter(w for item in tokens for w in item)
    sizes = [sum(t.values()) for t in tokens]
    avg = sum(sizes) / max(len(sizes), 1) or 1
    results = []
    for q in questions:

        def relevance(index, q=q):
            return sum(
                math.log(1 + (len(rows) - df[w] + 0.5) / (df[w] + 0.5))
                * tf
                * 2.2
                / (tf + 1.2 * (0.25 + 0.75 * sizes[index] / avg))
                for w in terms(q["query"])
                if (tf := tokens[index][w])
            )

        candidates = (
            range(len(rows))
            if q["domain"] != "public"
            else [i for i, r in enumerate(rows) if r[0] == q["file"]]
        )
        ranked = sorted(candidates, key=relevance, reverse=True)[:5]

        def hit(i, q=q):
            name, body = rows[i]
            return (
                name == q["file"]
                and q["answer"] in tokens[i]
                and all(s.casefold() in body.casefold() for s in q["scope"])
            )

        results.append(
            {
                "domain": q["domain"],
                "query": q["query"],
                "answer1": any(q["answer"] in tokens[i] and rows[i][0] == q["file"] for i in ranked[:1]),
                "hit1": any(map(hit, ranked[:1])),
                "hit5": any(map(hit, ranked)),
                "wrong1": bool(ranked)
                and q["answer"] not in tokens[ranked[0]]
                and bool(
                    set(tokens[ranked[0]]) & {a["answer"] for a in questions if a["domain"] == q["domain"]}
                ),
            }
        )
    for group in sorted({q["domain"] for q in questions}) + ["all"]:
        subset = [r for r in results if group == "all" or r["domain"] == group]
        print(
            mode,
            group,
            len(subset),
            *[sum(r[key] for r in subset) for key in ("answer1", "hit1", "hit5", "wrong1")],
        )
    (root / f"hits-{mode}.json").write_text(json.dumps(results, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("mode", choices=["generate", "release", "flat", "graph", "physical", "score"])
    parser.add_argument("--project", type=Path, help="Optional local macro project for XLSM packaging only")
    a = parser.parse_args()
    if a.mode == "generate":
        generate(a.root, a.project)
    else:
        queries = json.loads((a.root / "questions.json").read_text())
        if a.mode == "score":
            for arm in ("release", "flat", "graph", "physical"):
                if (a.root / f"{arm}.json").exists():
                    score(a.root, queries, arm)
        else:
            export(a.root, queries, a.mode)
