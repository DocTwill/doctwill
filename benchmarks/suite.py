"""Score a benchmark category or the whole published suite. Never refit a reader or call a model."""

import argparse
import csv
import io
import json
import sys
from collections import Counter
from functools import cache
from pathlib import Path

ROOT = Path(__file__).resolve().parent
AREAS = (
    "extraction",
    "structure",
    "relationships",
    "chunking",
    "domains",
    "performance",
    "comparison",
    "ocr",
)


@cache
def read(relative):
    source = (ROOT / relative).resolve()
    if not source.is_relative_to(ROOT):
        raise ValueError("Paths must stay under benchmarks")
    if source.suffix == ".json":
        return [json.loads(source.read_text())]
    with source.open(encoding="utf8", newline="") as f:
        return list(csv.DictReader(f))


def field(row, key):
    for part in key.split("."):
        row = row[part]
    return row


def value(group, column):
    if column == "#rows":
        return len(group)
    if column.startswith("unique:"):
        return len({field(r, column[7:]) for r in group})
    if column.startswith("mean:"):
        return sum(float(field(r, column[5:])) for r in group) / len(group)
    if column.startswith("eq:"):
        _, key, wanted = column.split(":", 2)
        return sum(field(r, key) == wanted for r in group)
    return sum(float(field(r, column)) for r in group)


def score(config):
    for check in config["checks"]:
        rows = [
            r
            for r in read(check["source"])
            if all(
                str(field(r, k)) in (v if isinstance(v, list) else [v])
                for k, v in check.get("where", {}).items()
            )
        ]
        if not rows or len(rows) != check["rows"]:
            raise ValueError(
                f"{config['name']} expected {check['rows']} rows from {check['source']}, observed {len(rows)}"
            )
        for key, measure, denominator, unit in check["metrics"]:
            actual = value(rows, measure)
            total = value(rows, denominator) if denominator else None
            if total is not None and not 0 <= actual <= total:
                raise ValueError((key, actual, total))
            yield [
                key,
                f"{actual:.8f}".rstrip("0").rstrip("."),
                "" if total is None else int(total),
                "" if not total else f"{100 * actual / total:.4f}",
                unit,
                check["source"],
                len(rows),
            ]


def cases():
    for area in AREAS:
        entries = sorted((ROOT / area).rglob("case.json"))
        if not entries:
            raise ValueError(f"Empty area {area}")
        for item in entries:
            config = json.loads(item.read_text())
            if config["name"] != item.parent.relative_to(ROOT).as_posix():
                raise ValueError(item)
            yield item.parent, config


def render(header, rows):
    stream = io.StringIO()
    w = csv.writer(stream, lineterminator="\n")
    w.writerow(header)
    w.writerows(rows)
    return stream.getvalue()


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("case", nargs="?", default="all")
    cli.add_argument("--list", action="store_true")
    cli.add_argument(
        "--record", action="store_true", help="Refresh derived scores only, never modify evidence"
    )
    cli.add_argument("--out", type=Path, help="Write a new flat CSV with the selected scores")
    args = cli.parse_args()
    selected = [
        (folder, c) for folder, c in cases() if args.case in ("all", c["name"], c["name"].split("/")[0])
    ]
    if not selected:
        cli.error("Unknown benchmark. See --list")
    if args.list:
        for _, c in selected:
            print(c["name"], c["description"])
        return
    header = ["metric", "observed", "denominator", "percent", "unit", "ledger", "records"]
    result = []
    for folder, c in selected:
        rows = list(score(c))
        if not rows or len(Counter(r[0] for r in rows)) != len(rows):
            raise ValueError(c["name"])
        path = folder / "scores.csv"
        snapshot = render(header, rows)
        if args.record:
            path.write_text(snapshot)
        if path.read_text() != snapshot:
            raise ValueError(f"Stale {path}. Verify the source ledgers first.")
        result.extend([[c["name"], *r] for r in rows])
        print(c["name"], len(rows), "metrics")
    if args.out:
        args.out.parent.mkdir(exist_ok=True, parents=True)
        args.out.write_text(render(["case", *header], result))
    if len(selected) == 1 and not args.out:
        sys.stdout.write(render(["case", *header], result))
    print(f"Verified {len(selected)} cases and {len(result)} measurements from existing ledgers.")


if __name__ == "__main__":
    main()
