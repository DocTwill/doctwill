"""Draw the first covered Excel case from actual exports. Optionally bundle the synthetic evidence."""

import argparse
import csv
import hashlib
import json
import zlib
from html import escape
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from merged_score import markdown_tables


def figure(expected, outputs):
    gold = {s: (r, c, h, w) for r, c, h, w, s in expected[2]}
    width, height = 46, 25
    parts = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1260" height="684" viewBox="0 0 1260 684" role="img">',
        "<title>Excel table from covered-00 with original row and column coordinates</title>",
        '<rect width="1260" height="684" fill="#fafaf8"/>',
    ]

    def label(x, y, s, size=15, color="#182838", weight=400, anchor="start"):
        parts.append(
            f'<text x="{x}" y="{y}" font-family="Arial, sans-serif" font-size="{size}" font-weight="{weight}" fill="{color}" text-anchor="{anchor}">{escape(str(s))}</text>'
        )

    def rect(x, y, w, h, fill, stroke="none"):
        parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{fill}" stroke="{stroke}"/>')

    label(32, 34, "XLSX    /    COVERED-00     ·     MARKDOWN EXPORTS", 14, "#486074", 700)
    label(32, 77, f"Both exports kept all {len(gold)} values. Which ones kept their ranges?", 32, weight=700)
    label(32, 107, "The worksheet has 17 rows and 12 columns. Some lie entirely inside merged cells.", 19)
    for x, (name, version, body) in zip((60, 680), outputs, strict=True):
        n, m, cells = next(markdown_tables(body))
        correct = sum(gold.get(t) == (r, c, h, w) for r, c, h, w, t in cells)
        if {t for *_, t in cells if t} != set(gold):
            raise ValueError("Example no longer preserves all values")
        label(x, 151, f"{name} {version}", 21, weight=700)
        label(x + 12 * width, 151, f"{n} × {m}      {correct}/{len(gold)} exact", 18, anchor="end")
        y = 190
        for j in range(12):
            label(x + (j + 0.5) * width, y - 8, chr(65 + j), 13, "#43596c", 600, "middle")
        for i in range(17):
            label(x - 11, y + i * height + 17, i + 1, 13, "#43596c", 600, "end")
        rect(x, y, 12 * width, 17 * height, "#e4e9ec")
        for r, c, h, w, t in cells:
            ok = gold.get(t) == (r, c, h, w)
            rect(
                x + c * width,
                y + r * height,
                w * width,
                h * height,
                "#d4efe5" if ok else "#ffe1ce",
                "#ffffff",
            )
            label(
                x + (c + w / 2) * width,
                y + (r + h / 2) * height + 4,
                t,
                11,
                "#114f45" if ok else "#862f0d",
                600,
                "middle",
            )
    for x, color, legend in [
        (60, "#d4efe5", "Correct position and span"),
        (370, "#ffe1ce", "Moved or resized"),
        (680, "#e4e9ec", "Outside the exported grid"),
    ]:
        rect(x, 644, 18, 18, color)
        label(x + 27, 659, legend, 16)
    return "\n".join(parts + ["</svg>"]) + "\n"


def exported(runs, row):
    path = runs / row["mode"] / row["engine"] / (row["sha256"] + "." + row["ext"] + ".z")
    data = zlib.decompress(path.read_bytes())
    if hashlib.sha256(data).hexdigest() != row["output_sha256"]:
        raise ValueError(f"Output changed in {path}")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("inputs", "runs", "results"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--bundle", type=Path)
    args = parser.parse_args()
    with (args.results / "details.csv").open() as stream:
        rows = list(csv.DictReader(stream))
    truth = json.loads((args.inputs / "truth.json").read_text())
    example = []
    for engine, name in [("doctwill", "DocTwill"), ("doc2mark", "doc2mark")]:
        r = next(
            r
            for r in rows
            if r["case"] == "covered-00"
            and r["ext"] == "xlsx"
            and r["mode"] == "md"
            and r["engine"] == engine
        )
        example.append((name, r["version"], exported(args.runs, r).decode()))
    svg = figure(truth["covered-00"], example)
    (args.results / "example.svg").write_text(svg)
    if args.bundle:
        with ZipFile(args.bundle, "x", ZIP_DEFLATED) as archive:
            archive.writestr("example.svg", svg)
            for name in ("details.csv", "summary.csv", "office.csv", "chunks.csv", "public.jsonl"):
                if (args.results / name).exists():
                    archive.write(args.results / name, name)
            for row in map(json.loads, (args.inputs / "manifest.jsonl").read_text().splitlines()):
                data = (args.inputs / "files" / row["file"]).read_bytes()
                if hashlib.sha256(data).hexdigest() != row["sha256"]:
                    raise ValueError("Input changed")
                archive.writestr(f"{row['case']}/input.{row['ext']}", data)
            for case, grid in truth.items():
                if not case.startswith("warmup"):
                    archive.writestr(f"{case}/expected.json", json.dumps(grid))
            for r in rows:
                if r["status"] == "ok":
                    ext = "md" if r["mode"] == "md" else "json"
                    archive.writestr(f"{r['case']}/{r['ext']}/{r['engine']}.{ext}", exported(args.runs, r))
            archive.writestr(
                "README.md",
                """# DocTwill merged-table benchmark

Start with example.svg and covered-00/input.xlsx. Open covered-00/xlsx/ to compare exported Markdown and native grids. Each case includes its source formats and expected.json. Grid arrays contain the row count, column count and cells. Each cell has a zero-based row and column, height, width and text. Native exports contain a list of grids. Markdown is saved verbatim.

The 154 synthetic inputs include ten plain controls. The separate public Office audit contains links and counts only. See https://github.com/DocTwill/doctwill/tree/main/benchmarks/engines/merged for methodology and reproduction.
""",
            )


if __name__ == "__main__":
    main()
