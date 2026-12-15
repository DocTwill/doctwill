"""Derive the report only from the published metric ledgers. No document text is embedded."""

import argparse
import csv
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent


def data(folder, name):
    with (folder / (name + ".csv")).open(encoding="utf8") as f:
        return list(csv.DictReader(f))


def total(items, key):
    return sum(int(r.get(key) or 0) for r in items)


def physical(folder):
    current = [row for n in ("government", "rich", "civil") for row in data(folder, n)]
    old = data(folder, "regression")
    binary = data(folder, "legacy")
    for group, rows in (("new", current), ("previous", old), ("all", current + old)):
        for ext in ("doc", "docx", "pptx", "xlsx", "xlsm", "xls", "dxf", "dwg"):
            docs = [r for r in rows if r["ext"] == ext]
            if not docs:
                continue
            ref = (
                docs
                if ext != "doc"
                else [
                    r
                    for r in binary
                    if group == "all" or r["group"] == ("fresh" if group == "new" else "previous")
                ]
            )
            for key, matched, expected in [
                ("read", sum(r["load"] == "ok" for r in docs), len(docs)),
                ("whole_table", total(ref, "tables_exact"), total(ref, "populated")),
                ("cell", total(ref, "position_matched"), total(ref, "position_expected")),
                ("span", total(ref, "spans_matched"), total(ref, "spans_expected")),
                ("figure", total(ref, "picture_matched"), total(ref, "picture_expected")),
                ("chart", total(ref, "chart_matched"), total(ref, "chart_expected")),
                ("series", total(ref, "series_matched"), total(ref, "series_expected")),
                ("point_exact", total(ref, "points_matched"), total(ref, "points_expected")),
                ("point_binary", total(ref, "point_binary_match"), total(ref, "points_expected")),
                ("levels", total(ref, "levels_matched"), total(ref, "levels_expected")),
                ("fallback", total(ref, "fallback_present"), total(ref, "fallback_picture")),
                ("formula", total(ref, "formula_matched"), total(ref, "formula_expected")),
                ("procedure", total(ref, "procedure_matched"), total(ref, "procedure_expected")),
                ("button", total(ref, "button_matched"), total(ref, "button_expected")),
                ("geometry", total(ref, "matched"), total(ref, "reference")),
                ("labels", total(ref, "string_matched"), total(ref, "string_expected")),
                ("entity", total(ref, "annotation_matched"), total(ref, "annotation_expected")),
                ("insert", total(ref, "insert_matched"), total(ref, "insert_expected")),
                ("matrix", total(ref, "transform_matched"), total(ref, "transform_expected")),
            ]:
                if expected:
                    yield [group, ext, key, matched, expected]


def report(folder, dest, ingestion=HERE.parent / "extraction/results"):
    dest.mkdir(parents=True, exist_ok=True)
    table = list(physical(folder))
    with (dest / "summary.csv").open("w", newline="", encoding="utf8") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["cohort", "format", "metric", "matched", "expected"])
        w.writerows(table)
    pairs = data(folder, "pairs")
    paper_count = len({r["paper"] for r in pairs})
    payload = {
        "metrics": table,
        "papers": paper_count,
        "files": len(data(folder, "papers"))
        + sum(len(data(folder, n)) for n in ("government", "rich", "civil")),
        "tests": [
            [t["dimension"], t["metric"], int(t["passed"]), int(t["expected"])]
            for t in data(folder, "metrics")
        ],
        "pairs": [
            [k, sum(int(r[k]) for r in pairs if r["truth"] == t), sum(r["truth"] == t for r in pairs)]
            for k, t in (
                ("both_tables", "1"),
                ("graph_link", "1"),
                ("caption_candidate", "1"),
            )
        ],
    }
    payload["pairs"].append(
        [
            "false_link",
            sum(int(r["caption_candidate"]) for r in pairs if r["truth"] == "0"),
            sum(r["truth"] == "0" for r in pairs),
        ]
    )
    payload["pairs"].append(
        [
            "graph_false_link",
            sum(int(r["graph_link"]) for r in pairs if r["truth"] == "0"),
            sum(r["truth"] == "0" for r in pairs),
        ]
    )
    payload["benchmark"] = [
        {
            "engine": r["engine"],
            "seconds": float(r["seconds"]),
            "recall": float(r["recall_pct"]),
            "peak": float(r["peak_rss_mib"]),
        }
        for r in data(folder, "engines")
        if r["format"] == "all"
    ]
    sizes = data(ingestion, "budgets")
    payload["budgets"] = [v for v in sizes if v["format"] == "all"]
    payload["formats"] = data(ingestion, "formats")
    payload["retrieval"] = [v for v in data(ingestion, "retrieval") if v["split"] != "dev"]
    long = data(ingestion, "long-records")
    payload["long"] = {}
    for size in sorted({v["budget"] for v in long}, key=int):
        group = [v for v in long if v["budget"] == size]
        payload["long"][size] = [total(group, "complete"), len(group)]
    template = (HERE / "template.html").read_text(encoding="utf8")
    (dest / "report.html").write_text(
        template.replace("/*RESULTS*/", json.dumps(payload, ensure_ascii=False).replace("</", "<\\/")),
        encoding="utf8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--folder", type=Path, default=HERE / "results")
    parser.add_argument("--out", type=Path, default=HERE)
    parser.add_argument("--ingestion", type=Path, default=HERE.parent / "extraction/results")
    a = parser.parse_args()
    report(a.folder, a.out, a.ingestion)
