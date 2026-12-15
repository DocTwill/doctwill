"""Write matched tables with known ground truth before any engine sees them."""

import argparse
import hashlib
import json
import random
import re
import sys
from html import escape
from io import BytesIO
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from merged_tables import FORMATS, expand_axes, write

OFFICE = tuple(f for f in FORMATS if f != "pdf")
ALL = (*OFFICE, "pdf", "html")


def dense(seed):
    """Pack non-overlapping tiles. Do not encode the coordinates in the labels."""
    rng = random.Random(928400 + seed)
    n, m = 15, 10
    for _ in range(100):
        free = {(r, c) for r in range(n) for c in range(m)}
        ids = rng.sample(range(10000, 99999), n * m)
        cells = []
        for r, c in sorted(free):
            if (r, c) not in free:
                continue
            shapes = [(1, 2), (1, 3), (2, 1), (3, 1), (2, 2), (3, 2), (2, 3), (1, 4), (4, 1)]
            rng.shuffle(shapes)
            for h, w in shapes + [(1, 1)]:
                tile = {(i, j) for i in range(r, r + h) for j in range(c, c + w)}
                if tile <= free:
                    free -= tile
                    cells.append((r, c, h, w, f"K{ids.pop()}"))
                    break
        # A PDF carries no evidence of a completely hidden boundary.
        if len({r for r, *_ in cells}) != n or len({c for _, c, *_ in cells}) != m:
            continue
        kinds = {(h > 1, w > 1) for _, _, h, w, _ in cells}
        if len(kinds) == 4 and sum(h * w > 1 for _, _, h, w, _ in cells) >= 35:
            return n, m, cells
    raise ValueError("Could not build dense grid")


def ledger(seed):
    """Two-level headings and row groups. Repeated values, blanks and percentages are intentional."""
    rng = random.Random(38500 + seed)
    cells = [(0, 0, 2, 2, "Branch")]
    for group in range(4):
        c = 2 + group * 2
        cells.extend([(0, c, 1, 2, f"Q{group + 1}"), (1, c, 1, 1, "Sales"), (1, c + 1, 1, 1, "Rate")])
    for i, region in enumerate(["North", "East", "South", "West"]):
        r = 2 + i * 3
        cells.append((r, 0, 3, 1, region))
        for j in range(3):
            cells.append((r + j, 1, 1, 1, f"Unit{j + 1}"))
        for k in range(4):
            c = 2 + k * 2
            if k == (i + seed) % 4:
                cells.append((r, c, 3, 2, "Closed"))
                continue
            for j in range(3):
                if rng.random() < 0.3:
                    cells.append((r + j, c, 1, 2, "Pending"))
                else:
                    cells.append((r + j, c, 1, 1, str(rng.randrange(1000, 99999))))
                    rate = "" if rng.random() < 0.12 else f"{rng.randrange(1, 99)}%"
                    cells.append((r + j, c + 1, 1, 1, rate))
    return 14, 10, sorted(cells)


def plain(seed):
    rng = random.Random(69510 + seed)
    return 9, 7, [(i // 7, i % 7, 1, 1, f"K{k}") for i, k in enumerate(rng.sample(range(10000, 99999), 63))]


def validate(data):
    n, m, cells = data
    covered = set()
    for r, c, h, w, _ in cells:
        tile = {(i, j) for i in range(r, r + h) for j in range(c, c + w)}
        if not tile or tile & covered:
            raise ValueError("Invalid or overlapping cells")
        covered.update(tile)
    if covered != {(i, j) for i in range(n) for j in range(m)}:
        raise ValueError("Grid not completely tiled")


def render(path, data, seed):
    if path.suffix == ".html":
        parts = ['<!doctype html><html><head><meta charset="utf-8"><title></title></head><body><table>']
        for i in range(data[0]):
            parts.append("<tr>")
            for r, _, h, w, label in data[2]:
                if r == i:
                    spans = (f' rowspan="{h}"' if h > 1 else "") + (f' colspan="{w}"' if w > 1 else "")
                    parts.append(f"<td{spans}>{escape(label)}</td>")
            parts.append("</tr>")
        parts.append("</table></body></html>")
        path.write_bytes("".join(parts).encode())
    else:
        write(path, data, seed)
    if path.suffix[1:] in OFFICE:
        # Ignore container timestamps and varying core creation times. Keep table XML unchanged.
        with ZipFile(BytesIO(path.read_bytes())) as src, ZipFile(path, "w") as dst:
            for name in sorted(src.namelist()):
                raw = src.read(name)
                if name == "docProps/core.xml":
                    raw = re.sub(rb"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", b"2020-01-01T00:00:00Z", raw)
                info = ZipInfo(name)
                info.create_system = 3
                dst.writestr(info, raw, compress_type=ZIP_DEFLATED)


def generate(root):
    files = root / "files"
    files.mkdir(parents=True, exist_ok=True)
    layouts, measured, warmups = {}, [], []
    for family, count, make in [
        ("warmup", 1, lambda seed: dense(1000)),
        ("plain", 2, plain),
        ("dense", 16, dense),
        ("ledger", 8, ledger),
        ("covered", 8, lambda seed: expand_axes(dense(300 + seed), seed)),
    ]:
        for seed in range(count):
            case = f"{family}-{seed:02d}"
            data = make(seed)
            validate(data)
            layouts[case] = data
            for ext in OFFICE if family == "covered" else ALL:
                tmp = files / f"{case}.{ext}"
                render(tmp, data, seed)
                digest = hashlib.sha256(tmp.read_bytes()).hexdigest()
                name = digest + "." + ext
                tmp.replace(files / name)
                target = warmups if family == "warmup" else measured
                target.append({"case": case, "file": name, "sha256": digest, "ext": ext})
    if len({x["file"] for x in measured + warmups}) != len(measured + warmups):
        raise ValueError("Duplicate input")
    for name, records in [("manifest", measured), ("warmup", warmups)]:
        (root / f"{name}.jsonl").write_text("".join(json.dumps(r, sort_keys=True) + "\n" for r in records))
    (root / "truth.json").write_text(json.dumps(layouts, sort_keys=True) + "\n")
    print(len(measured), "files and", len(warmups), "warmups")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    generate(p.parse_args().root)
