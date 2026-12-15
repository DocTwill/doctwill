"""Generate labeled financial tables with no external data or model calls."""

import argparse
import hashlib
import json
import random
from pathlib import Path


def create(path: Path, seed: int):
    from reportlab.pdfgen.canvas import Canvas

    rng = random.Random(seed)
    column_count = rng.choice([4, 6, 8])
    first = seed % 2 == 0
    n = rng.randint(4, 12)
    spacing = rng.uniform(16, 21)
    gap = rng.uniform(67, 85)
    page = Canvas(str(path), pagesize=(780, 530), invariant=True)
    page.setFont("Helvetica-Bold", 15)
    page.drawString(40, 480, f"Quarterly totals {seed + 1}")
    right = [208 + gap * i for i in range(column_count)]
    page.setFont("Helvetica", 10)
    cols = (
        ["Amount", "Rate"] * (column_count // 2) if first else [f"Unit {i + 1}" for i in range(column_count)]
    )
    parents = [f"Area {i + 1}" for i in range(column_count // 2)]
    y = 424
    if first:
        for i, label in enumerate(parents):
            page.drawCentredString((right[2 * i] + right[2 * i + 1]) / 2 - 19, y + spacing, label)
    else:
        page.drawString(40, y, "Branch")
    for i, label in enumerate(cols):
        page.drawRightString(right[i], y, label)
    data = []
    for j in range(n):
        y -= spacing
        words = [f"Region {chr(65 + j)}"]
        page.drawString(40, y + rng.uniform(-0.3, 0.3), words[0])
        for i, x in enumerate(right):
            value = rng.randrange(10000, 99000)
            label = f"{value:,}.00" if i % 2 == 0 else f"{value / 1000:.3f}%"
            page.drawRightString(x + rng.uniform(-0.5, 0.5), y + rng.uniform(-0.2, 0.2), label)
            words.append(label)
        data.append(words)
    page.drawString(40, y - 55, "Verified by treasury")
    page.save()
    return {"headers": cols, "parents": parents if first else [], "data": data}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    files = args.out / "files"
    files.mkdir(parents=True, exist_ok=True)
    with (args.out / "manifest.jsonl").open("w") as manifest:
        for i in range(32):
            path = files / f"case{i}.pdf"
            case = create(path, i)
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            name = digest + ".pdf"
            path.replace(files / name)
            print(json.dumps(dict(file=name, sha256=digest, ext="pdf", seed=i, **case)), file=manifest)


if __name__ == "__main__":
    main()
