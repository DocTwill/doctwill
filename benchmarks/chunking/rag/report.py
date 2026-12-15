"""Build a portable, offline report from aggregate counts, without raw documents."""

import csv
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent


def build():
    tables = {}
    for name in (
        "matrix",
        "retrieval",
        "question-types",
        "native",
        "generation",
        "journals",
        "images",
        "timing",
        "paired",
        "projection",
        "../facets/results/candidate/facets",
        "../cad/results/summary",
        "../cad/results/latency",
    ):
        with (HERE / "results" / (name + ".csv")).open(newline="", encoding="utf8") as f:
            fields, *rows = csv.reader(f)
        if name == "retrieval":
            rows = [r for r in rows if r[2:4] == ["format", "all"]]
        if not rows or any(len(row) != len(fields) for row in rows):
            raise ValueError(name)
        tables[Path(name).name] = [fields, *rows]
    payload = json.dumps(tables, ensure_ascii=False, separators=(",", ":")).replace("<", r"\u003c")
    return (HERE / "dashboard.html.in").read_text().replace("/*DATA*/", payload)


if __name__ == "__main__":
    (HERE / "report.html").write_text(build(), encoding="utf8")
