"""Check table coordinates and downstream TeamSync output on the generated cases."""

import argparse
import csv
import hashlib
import json
import zlib
from pathlib import Path

import doctwill


def check_table(path, case):
    doc = doctwill.load(path, include_table_cells=True)
    assert "Verified by treasury" in doc.content
    (table,) = doc.tables
    parents = case["parents"]
    start = 3 if parents else 2
    values = {(c["row"], c["column"]): c["text"] for c in table["cells"]}
    assert table["columns"] == len(case["headers"]) + 1 and table["rows"] == len(case["data"]) + start - 1
    assert {(m["row"], m["column"], m["rowspan"], m["colspan"]) for m in table["merges"]} == {
        (1, 2 + 2 * i, 1, 2) for i in range(len(parents))
    }
    for i, title in enumerate(parents):
        assert values[1, 2 + 2 * i] == title
    for i, name in enumerate(case["headers"], 2):
        assert values[start - 1, i] == name
    for i, row in enumerate(case["data"], start):
        assert [values[i, j] for j in range(1, len(row) + 1)] == row


def score(chunks, case):
    # A value anywhere in a file is weak evidence. Measure progressively
    # stronger conditions without imposing either renderer's syntax.
    counts = [0, 0, 0, 0]
    for row in case["data"]:
        for i, value in enumerate(row[1:]):
            counts[0] += 1
            containing = [c for c in chunks if value in c]
            counts[1] += bool(containing)
            together = [
                c for c in containing if any(row[0] in line and value in line for line in c.splitlines())
            ]
            counts[2] += bool(together)
            labels = [case["headers"][i]]
            if case["parents"]:
                labels.append(case["parents"][i // 2])
            counts[3] += any(all(label in c for label in labels) for c in together)
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument("runs", nargs="*")
    args = parser.parse_args()
    rows = []
    cases = list(map(json.loads, (args.dataset / "manifest.jsonl").read_text().splitlines()))
    for case in cases:
        path = args.dataset / "files" / case["file"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != case["sha256"]:
            raise ValueError("Input changed")
        check_table(path, case)
        for run in args.runs:
            record = args.dataset / "evidence" / run / (case["file"] + ".z")
            chunks = json.loads(zlib.decompress(record.read_bytes()))
            rows.append((run, case["seed"], len(case["parents"]), *score(chunks, case)))
    print(len(cases), "native grids matched")
    for name in args.runs:
        print(name, [sum(row[j] for row in rows if row[0] == name) for j in range(3, 7)])
    if rows:
        with (args.dataset / "comparisons.csv").open("w", newline="") as f:
            w = csv.writer(f)
            w.writerow(["run", "seed", "spanning_headers", "total", "present", "same_row", "with_headers"])
            w.writerows(rows)


if __name__ == "__main__":
    main()
