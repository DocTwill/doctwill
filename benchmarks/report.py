"""Assemble the offline report from aggregate ledgers. Never embed source text or private paths."""

import csv
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def data(name):
    with (ROOT / (name + ".csv")).open(encoding="utf-8") as f:
        return list(csv.DictReader(f))


def render():
    metrics = data("scores")
    base = "comparison/results/"
    detail = data(base + "full-summary")
    for r in detail:
        if int(r["attempted"]) != sum(int(r[k]) for k in ("nonempty", "empty", "failed", "timeouts")):
            raise ValueError("Unbalanced attempts")
    model = {
        "measurements": len(metrics),
        "areas": len({m["case"].split("/")[0] for m in metrics}),
        "cases": len({m["case"] for m in metrics}),
        "sweep": detail,
        "speed": data(base + "by-format"),
        "grids": data(base + "structure"),
        "papers": data(base + "papers-summary"),
        "qa": data("qa/results/formats"),
        "literal": [r for r in data("qa/results/literal") if r["mode"] == "all"],
        "dense": [r for r in data("chunking/multivector/results/summary") if r["case"] == "all"],
        "odf": data(base + "opendocument-sensitivity")[0],
        "sources": data(base + "source-paired"),
    }
    return (
        (ROOT / "dashboard.html.in")
        .read_text()
        .replace("/*METRICS*/", json.dumps(model, separators=(",", ":")).replace("</", "<\\/"))
    )


if __name__ == "__main__":
    (ROOT / "report.html").write_text(render(), encoding="utf-8")
