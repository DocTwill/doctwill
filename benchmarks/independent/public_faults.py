"""What the readers get wrong in the two PDF benchmarks, counted from their saved outputs and scores.

  PYTHON benchmarks/independent/public_faults.py tables DATA OUT/parsebench-2 READER [READER ...]
  python benchmarks/independent/public_faults.py headings BENCHMARK OUT [READER ...]

PYTHON is the interpreter with the parse_bench package (it holds pypdfium2). The points are the benchmarks' own. The
kinds of fault are ours. A page of ParseBench 2 with a table stands in the first kind that fits:

  no text layer        the PDF gives fewer than 20 characters
  letters without name a tenth or more of the letters have fonts that do not say which letter they draw (MarkItDown prints
                       "(cid:12)" for them)
  no table             the reader writes no table
  part as text         under half of the points and under 80% of the rows, and at least a tenth of the reference's words
                       stand outside the reader's tables
  rows joined          under half of the points and under 80% of the rows, and at least 85% of the words are in the tables
  other fault          under half of the points
  small fault          half of the points or more
  right                all points
"""

from __future__ import annotations

import argparse
import json
import re
from collections import Counter
from difflib import SequenceMatcher
from html.parser import HTMLParser
from pathlib import Path

KINDS = (
    "no text layer",
    "letters without name",
    "no table",
    "part as text",
    "rows joined",
    "other fault",
    "small fault",
    "right",
)
HEADING = re.compile(r"^#{1,6}\s+(.*)$", re.MULTILINE)


class Rows(HTMLParser):
    """The rows of all tables that hold a word."""

    def __init__(self, text):
        super().__init__()
        self.rows, self.inside = [], False
        self.feed(text)

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.inside = True
        elif tag == "tr" and self.inside:
            self.rows.append("")

    def handle_endtag(self, tag):
        if tag == "table":
            self.inside = False

    def handle_data(self, data):
        if self.inside and self.rows:
            self.rows[-1] += data

    def count(self):
        return sum(bool(row.strip()) for row in self.rows)


def nameless(text):
    """The share of the letters in MarkItDown's text that are codes, because the font does not name them."""
    rest, codes = re.subn(r"\(cid:\d+\)", "", text)
    return codes / max(codes + len(re.sub(r"\W", "", rest)), 1)


def words(text, inside):
    tables = re.findall(r"<table.*?</table>", text, re.DOTALL)
    part = " ".join(tables) if inside else re.sub(r"<table.*?</table>", " ", text, flags=re.DOTALL)
    return Counter(re.findall(r"\w+", re.sub(r"<[^>]+>", " ", part).lower()))


def kind(points, text, reference, characters, codes):
    """The kind of fault of one page. `codes` is the share of its letters that have no name."""
    if characters < 20:
        return "no text layer"
    if codes >= 0.1:
        return "letters without name"
    if "<table" not in text:
        return "no table"
    if points >= 0.5:
        return "small fault" if points < 0.9995 else "right"
    if Rows(text).count() < 0.8 * Rows(reference).count():
        want, own, rest = words(reference, True), words(text, True), words(text, False)
        total = sum(want.values()) or 1
        if sum((want & own).values()) >= 0.85 * total:
            return "rows joined"
        if sum(((want - own) & rest).values()) >= 0.1 * total:
            return "part as text"
    return "other fault"


def markdown(out, subset, reader, name):
    path = out / subset / reader / subset / f"{name}.result.json"
    saved = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    return (saved.get("output") or saved).get("markdown") or ""


def tables(data, out, readers):
    import pypdfium2

    slots = json.loads((out / "_score" / readers[0] / "_next_score.json").read_text())["dimensions"][
        "tables"
    ]["slots"]
    plain = next(p.parent.name for p in (out / "_score").glob("markitdown*/_next_score.json"))
    lost, pages = {r: Counter() for r in readers}, {r: Counter() for r in readers}
    whole = {}
    for slot in slots:
        subset = slot["subset"]
        points = {}
        for r in readers:
            report = json.loads((out / subset / r / "_evaluation_report.json").read_text())[
                "per_example_results"
            ]
            points[r] = {
                c["test_id"].split("/", 1)[1]: next(
                    (float(m["value"]) for m in c["metrics"] if m["metric_name"] == slot["metric"]), 0.0
                )
                for c in report
            }
        for name in sorted(points[readers[0]]):
            with pypdfium2.PdfDocument(data / subset / f"{name}.pdf") as pdf:
                characters = len(pdf[0].get_textpage().get_text_range().strip())
            reference = json.loads((data / subset / f"{name}.test.json").read_text())["expected_markdown"]
            codes = nameless(markdown(out, subset, plain, name))
            for r in readers:
                k = kind(points[r][name], markdown(out, subset, r, name), reference, characters, codes)
                pages[r][k] += 1
                lost[r][k] += 100 * slot["weight"] * (1 - points[r][name]) / len(points[r])
                whole.setdefault((subset, name), {})[r] = (k, points[r][name])
    print("| kind of fault | " + " | ".join(readers) + " |\n|---|" + "---:|" * len(readers))
    for k in KINDS[:-1]:
        print(f"| {k} | " + " | ".join(f"{lost[r][k]:.1f} ({pages[r][k]:,})" for r in readers) + " |")
    print("| points left | " + " | ".join(f"{100 - sum(lost[r].values()):.1f}" for r in readers) + " |")
    weight = {s["subset"]: s["weight"] for s in slots}
    for other in readers[1:]:
        both = {}
        for (subset, _), by in whole.items():
            if not {by[readers[0]][0], by[other][0]} & set(KINDS[:4]):
                both.setdefault(subset, []).append((by[readers[0]][1], by[other][1]))
        share = sum(weight[s] for s in both)
        first, second = (
            sum(weight[s] * sum(v[i] for v in p) / len(p) for s, p in both.items()) / share for i in (0, 1)
        )
        print(
            f"\n{sum(map(len, both.values())):,} pages on which both {readers[0]} and {other} write the whole table: "
            f"{100 * first:.1f} and {100 * second:.1f}"
        )


def same(a, b):
    a, b = (re.sub(r"\W+", " ", s.lower()).strip() for s in (a, b))
    return a == b or SequenceMatcher(None, a, b).ratio() > 0.85


def headings(benchmark, out, readers):
    found = {r: Counter() for r in readers}
    for path in sorted((benchmark / "ground-truth" / "markdown").glob("*.md")):
        wanted = [h.strip(" *") for h in HEADING.findall(path.read_text(encoding="utf-8"))]
        for r in readers:
            own = HEADING.findall((out / r / "markdown" / path.name).read_text(encoding="utf-8"))
            for h in wanted:
                found[r]["number" if h[:1].isdigit() else "word", any(same(o, h) for o in own)] += 1
    print(
        "| headings that | in the reference | "
        + " | ".join(readers)
        + " |\n|---|---:|"
        + "---:|" * len(readers)
    )
    for k in ("number", "word"):
        total = sum(found[readers[0]][k, x] for x in (True, False))
        print(f"| begin with a {k} | {total} | " + " | ".join(str(found[r][k, True]) for r in readers) + " |")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=("tables", "headings"))
    p.add_argument("data", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("readers", nargs="+")
    a = p.parse_args()
    {"tables": tables, "headings": headings}[a.what](a.data, a.out, a.readers)


if __name__ == "__main__":
    main()
