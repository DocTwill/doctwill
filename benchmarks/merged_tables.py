"""Reproducible mixed row/column span benchmark with independent Office and PDF writers."""

import argparse
import json
import random
import re
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
from pathlib import Path

FORMATS = ("xlsx", "docx", "pptx", "pdf")


def plan(seed):
    """Rectangular tiling. Guarantee all three merge shapes, with random placement and sizes."""
    rng = random.Random(seed)
    n, m = rng.randint(7, 15), rng.randint(6, 10)
    free = {(r, c) for r in range(n) for c in range(m)}
    cells = []

    def add(r, c, h, w):
        tile = {(i, j) for i in range(r, r + h) for j in range(c, c + w)}
        if not tile <= free:
            return False
        free.difference_update(tile)
        text = f"V{r + 1:02}{c + 1:02}"
        cells.append((r, c, h, w, text))
        return True

    # Leave one observable edge on every grid line. Otherwise a PDF has
    # no way to distinguish a row fully covered by merges from a wider row.
    for h, w in [(2, 2), (2, 1), (1, 2)]:
        options = [(i, j) for i in range(n - h + 1) for j in range(m - w + 1)]
        rng.shuffle(options)
        for i, j in options:
            if add(i, j, h, w):
                break
    for r, c in sorted(free):
        if (r, c) not in free:
            continue
        if rng.random() < 0.47:
            for _ in range(6):
                if add(r, c, rng.randint(1, 4), rng.randint(1, 4)):
                    break
        if (r, c) in free:
            add(r, c, 1, 1)
    # Each true boundary must occur at least once on a ruled page.
    if len({r for r, *_ in cells}) != n or len({c for _, c, *_ in cells}) != m:
        return plan(seed + 100000)
    return n, m, sorted(cells)


def covered_axes(seed):
    """Duplicate rows and columns inside spans. Office stores the hidden boundaries explicitly."""
    return expand_axes(plan(seed), seed)


def expand_axes(data, seed):
    n, m, cells = data
    rng = random.Random(4290 + seed)
    row = rng.randrange(1, n - 1)
    col = rng.randrange(1, m - 1)

    def edge(i, cut, limit):
        return i + int(i > cut) + int(i == limit)

    result = []
    for r, c, h, w, text in cells:
        y, x = edge(r, row, n), edge(c, col, m)
        result.append((y, x, edge(r + h, row, n) - y, edge(c + w, col, m) - x, text))
    return n + 2, m + 2, result


def write(path, data, seed):
    n, m, cells = data
    if path.suffix == ".xlsx":
        import xlsxwriter

        with xlsxwriter.Workbook(path) as book:
            sheet = book.add_worksheet("Matrix")
            border = book.add_format({"border": 1, "align": "center", "valign": "vcenter"})
            for r, c, h, w, text in cells:
                if w * h > 1:
                    sheet.merge_range(r, c, r + h - 1, c + w - 1, text, border)
                else:
                    sheet.write(r, c, text, border)
    elif path.suffix == ".docx":
        import docx

        doc = docx.Document()
        tab = doc.add_table(rows=n, cols=m)
        tab.style = "Table Grid"
        grid = tab._cells
        for r, c, h, w, text in cells:
            cell = grid[r * m + c]
            if h * w > 1:
                cell = cell.merge(grid[(r + h - 1) * m + c + w - 1])
            cell.text = text
        doc.save(path)
    elif path.suffix == ".pptx":
        from pptx import Presentation
        from pptx.util import Inches, Pt

        deck = Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        tab = slide.shapes.add_table(n, m, Inches(0.3), Inches(0.3), Inches(9.4), Inches(6.9)).table
        for r, c, h, w, text in cells:
            cell = tab.cell(r, c)
            if h * w > 1:
                cell.merge(tab.cell(r + h - 1, c + w - 1))
            cell.text = text
            cell.text_frame.paragraphs[0].font.size = Pt(9)
        deck.save(path)
    elif path.suffix == ".pdf":
        from reportlab.pdfgen.canvas import Canvas

        page = Canvas(str(path), pagesize=(640, 620), invariant=1)
        page.setFont("Helvetica", 10)
        for r, c, h, w, text in cells:
            x, y = 20 + c * 58, 590 - (r + h) * 32
            width, height = w * 58, h * 32
            if seed % 2:
                page.rect(x, y, width, height, fill=0, stroke=1)
            else:
                page.line(x, y, x + width, y)
                page.line(x, y + height, x + width, y + height)
                page.line(x, y, x, y + height)
                page.line(x + width, y, x + width, y + height)
            page.drawCentredString(x + width / 2, y + height / 2 - 3, text)
        page.save()


def html_grid(text):
    from lxml.html import fromstring

    table = fromstring(text)
    rows = table.xpath(".//tr")
    occupied = set()
    cells = []
    for i, row in enumerate(rows):
        j = 0
        for cell in row.xpath("./td|./th"):
            while (i, j) in occupied:
                j += 1
            h, w = int(cell.get("rowspan", 1)), int(cell.get("colspan", 1))
            cells.append((i, j, h, w, cell.text_content().strip()))
            for r in range(i, i + h):
                for c in range(j, j + w):
                    if (r, c) in occupied:
                        raise ValueError("overlapping spans")
                    occupied.add((r, c))
            j += w
    return cells


@lru_cache(maxsize=1)
def encoder():
    import tiktoken

    return tiktoken.encoding_for_model("gpt-4o")


def token_count(text):
    return len(encoder().encode_ordinary(text))


def chunk_errors(parts, cells):
    expected = {}
    for r, c, h, w, text in cells:
        start = f"R{r + 1}C{c + 1}"
        limit = f":R{r + h}C{c + w}" if h * w > 1 else ""
        expected[text] = start + limit
    found = {}
    for part in parts:
        if token_count(part) > 256:
            return "over budget"
        for ref, value in re.findall(r"(R[0-9]+C[0-9]+(?::R[0-9]+C[0-9]+)?)=(V[0-9]{4})", part):
            if value in found:
                return f"duplicate anchor {value}"
            found[value] = ref
    if expected != found:
        return f"lost or moved {list(expected.items() - found.items())[:3]}"


def check(path, data):
    import doctwill

    n, m, cells = data
    doc = doctwill.load(path, include_table_cells=True)
    if len(doc.tables) != 1:
        return f"table count {len(doc.tables)}"
    tab = doc.tables[0]
    if (tab["rows"], tab["columns"]) != (n, m):
        return f"shape {tab['rows']}x{tab['columns']} expected {n}x{m}"
    wanted = [(r + 1, c + 1, h, w) for r, c, h, w, _ in cells if w * h > 1]
    got = [(item["row"], item["column"], item["rowspan"], item["colspan"]) for item in tab["merges"]]
    if sorted(wanted) != sorted(got):
        return (
            f"spans missing {sorted(set(wanted) - set(got))[:3]} extra {sorted(set(got) - set(wanted))[:3]}"
        )
    structured = [
        (v["row"] - 1, v["column"] - 1, v["rowspan"], v["colspan"], v["text"]) for v in tab["cells"]
    ]
    if structured != cells:
        return "structured cell mismatch"
    actual = html_grid(doc.content[doc.content.index("<table>") :])
    if actual != cells:
        return f"cells missing {sorted(set(cells) - set(actual))[:2]} extra {sorted(set(actual) - set(cells))[:2]}"

    parts = doctwill.split_table_text(
        doc.content, max_size=256, measure=token_count, split_text=lambda text: [text]
    )
    if error := chunk_errors(parts, cells):
        return "saved text: " + error
    graph = doctwill.read_layout(path)
    chunks = graph.chunks(256, measure=token_count)
    if error := chunk_errors([c.text for c in chunks], cells):
        return "graph: " + error
    if any(not c.sources or len(c.sources) != len(c.block_ids) for c in chunks):
        return "missing graph sources"


def evaluate(args):
    root, seed, formats, covered = args
    data = covered_axes(seed) if covered else plan(seed)
    prefix = root / (("covered-" if covered else "grid-") + f"{seed:04d}")
    prefix.with_suffix(".json").write_text(json.dumps(data))
    errors = {}
    for fmt in formats:
        path = prefix.with_suffix("." + fmt)
        if not path.is_file():
            write(path, data, seed)
        try:
            error = check(path, data)
        except Exception as exc:  # noqa: BLE001 - retain failed inputs for inspection
            error = f"{type(exc).__name__}: {exc}"
        if error:
            errors[fmt] = error
    return {
        "seed": seed,
        "shape": data[:2],
        "anchors": len(data[2]),
        "merges": Counter(
            "both" if w > 1 and h > 1 else "horizontal" if w > 1 else "vertical"
            for r, c, h, w, t in data[2]
            if w * h > 1
        ),
        "errors": errors,
    }


def main():
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("--count", type=int, default=250)
    p.add_argument("--start", type=int, default=0)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--tag", default="results")
    p.add_argument("--formats", nargs="+", choices=FORMATS, default=FORMATS)
    p.add_argument("--covered", action="store_true")
    args = p.parse_args()
    if args.covered:
        args.formats = [fmt for fmt in args.formats if fmt != "pdf"]
        if not args.formats:
            p.error("No explicit grid lines remain for the covered axes in PDF")
    args.root.mkdir(exist_ok=True, parents=True)
    with ProcessPoolExecutor(args.jobs) as pool:
        jobs = [
            (args.root, seed, args.formats, args.covered)
            for seed in range(args.start, args.start + args.count)
        ]
        records = list(pool.map(evaluate, jobs))
    (args.root / (args.tag + ".json")).write_text(json.dumps(records, indent=2))
    for fmt in args.formats:
        failures = [(r["seed"], r["errors"][fmt]) for r in records if fmt in r["errors"]]
        print(fmt, len(records) - len(failures), "of", len(records), failures[:3])
    if any(r["errors"] for r in records):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
