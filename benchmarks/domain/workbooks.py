"""Build independent, file-scoped row lookup probes from cached public XLSM cells."""

import argparse
import hashlib
import json
import re
from collections import Counter
from pathlib import Path

from openpyxl import load_workbook


def probes(path):
    book = load_workbook(path, read_only=False, data_only=True, keep_links=False)
    try:
        for ws in book.worksheets:
            if ws.sheet_state != "visible" or ws.max_row * ws.max_column > 2_000_000:
                continue
            hidden = {
                i
                for d in ws.column_dimensions.values()
                if d.hidden and d.min and d.max
                for i in range(d.min, d.max + 1)
            }
            candidates = []
            for i, row in enumerate(ws.iter_rows(), 1):
                if not row or getattr(ws.row_dimensions.get(i), "hidden", False):
                    continue
                items = [c.value for c in row if c.column not in hidden and c.value is not None]
                label = next(
                    (
                        v.strip()
                        for v in items
                        if isinstance(v, str) and 5 <= len(v.strip()) <= 72 and re.search(r"[^\W\d_]", v)
                    ),
                    None,
                )
                if not label:
                    continue
                amount = next(
                    (
                        str(int(v))
                        for v in items
                        if type(v) in (int, float)
                        and 10 <= v < 1e10
                        and int(v) == v
                        and str(int(v)) not in label
                        and str(int(v)) not in ws.title
                    ),
                    None,
                )
                if amount:
                    candidates.append((label, amount))
            counts = Counter(label for label, _ in candidates)
            pool = [p for p in candidates if counts[p[0]] == 1]
            pool.sort(key=lambda v: hashlib.sha256((ws.title + v[0]).encode()).digest())
            for label, amount in pool[:5]:
                yield {
                    "domain": "public",
                    "file": path.name,
                    "query": ws.title + " " + label,
                    "scope": [ws.title, label],
                    "answer": amount,
                }
    finally:
        book.close()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    rows = []
    for f in sorted([*args.root.glob("*.xlsm"), *args.root.glob("*.xlsx")]):
        rows.extend(probes(f))
    (args.root / "questions.json").write_text(json.dumps(rows, ensure_ascii=False))
    print(len(rows), "probes", len({x["file"] for x in rows}), "workbooks")
