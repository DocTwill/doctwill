"""Single-hit feasibility at different record lengths. No ranking or model is involved."""

import argparse
import csv
import html
import json
import random
import re
from pathlib import Path
from tempfile import TemporaryDirectory

import doctwill
import docx
import pptx
import xlsxwriter
from pptx.util import Inches

LABELS = ["Work order", "Inspection history", "Disposition"]


def write_all(folder, row):
    rows = [LABELS, row]
    word = docx.Document()
    table = word.add_table(rows=2, cols=3)
    slides = pptx.Presentation()
    slide = slides.slides.add_slide(slides.slide_layouts[6])
    grid = slide.shapes.add_table(2, 3, Inches(0), Inches(0), Inches(9), Inches(6)).table
    with xlsxwriter.Workbook(folder / "log.xlsx") as book:
        sheet = book.add_worksheet("Inspections")
        for i, values in enumerate(rows):
            sheet.write_row(i, 0, values)
            for j, value in enumerate(values):
                table.cell(i, j).text = value
                grid.cell(i, j).text = value
    word.save(folder / "log.docx")
    slides.save(folder / "log.pptx")
    with (folder / "log.csv").open("w", newline="") as f:
        csv.writer(f).writerows(rows)
    (folder / "log.jsonl").write_text(json.dumps(dict(zip(LABELS, row, strict=True))) + "\n")
    (folder / "log.html").write_text(
        "<table>"
        + "".join(
            "<tr>" + "".join("<td>" + html.escape(c) + "</td>" for c in values) + "</tr>" for values in rows
        )
        + "</table>"
    )


def run(folder):
    rng = random.Random(791005)
    # Growth is in the number of events. No input is calibrated against a tokenizer.
    for n in [4, 8, 16, 32, 64, 128, 256, 512]:
        order = f"WO{rng.getrandbits(48):012X}"
        verdict = f"OK{rng.getrandbits(40):010X}"
        marks = [f"QC{x:03d}V{rng.randrange(100000, 1000000)}" for x in range(n)]
        lines = [f"Station {i} check {m} signed." for i, m in enumerate(marks)]
        write_all(folder, [order, " ".join(lines), verdict])
        for size in (256, 2048, 4096):
            for item in doctwill.ingest(folder, **({} if size == 4096 else {"chunk_size": size})):
                required = set(marks) | {order, verdict}
                packets = [set(re.findall("[A-Z0-9]+", p["text"])) for p in item.chunks if p["evidence"]]
                yield {
                    "format": item.format,
                    "events": n,
                    "budget": size,
                    "chunks": len(item.chunks),
                    "both_ends": int(any({order, verdict} <= t for t in packets)),
                    "complete": int(any(required <= t for t in packets)),
                    "across_packets": int(required <= set().union(*packets)),
                }


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("output", type=Path)
    with TemporaryDirectory() as tmp:
        results = list(run(Path(tmp)))
    with cli.parse_args().output.open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(results[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(results)
    for size in (256, 2048, 4096):
        group = [r for r in results if r["budget"] == size]
        print(
            size, len(group), [sum(r[k] for r in group) for k in ("both_ends", "complete", "across_packets")]
        )
