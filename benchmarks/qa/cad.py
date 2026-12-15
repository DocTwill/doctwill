"""Build deterministic drawing QA from the source format, without DocTwill or competitor output."""

import argparse
import gzip
import hashlib
import json
import math
import os
import subprocess
import sys
import tempfile
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import ezdxf

sys.path.insert(0, str(Path(__file__).resolve().parent))
from drawing_review import review

COORDS = {
    "LINE": ("start", "end"),
    "ARC": ("center", "radius", "start_angle", "end_angle"),
    "CIRCLE": ("center", "radius"),
    "POINT": ("location",),
    "ELLIPSE": ("center", "major_axis", "ratio"),
    "TEXT": ("text", "insert", "height"),
    "MTEXT": ("text", "insert", "char_height"),
    "INSERT": ("name", "insert", "rotation"),
    "DIMENSION": ("text", "defpoint"),
    "ATTDEF": ("tag", "text", "insert"),
    "HATCH": ("pattern_name",),
}


def render(v):
    if isinstance(v, float):
        return format(v, ".12g") if math.isfinite(v) else ""
    if isinstance(v, (str, int)):
        return str(v).strip()
    if hasattr(v, "x"):
        return ", ".join(render(x) for x in v)
    return ""


def generate(file, doc, decoder):
    groups = defaultdict(list)
    seen = set()

    def add(kind, locator, q, v):
        a = render(v)
        if not a or len(a) > 160 or a == "<>" or q in seen or len(groups[kind]) >= 180:
            return
        seen.add(q)
        groups[kind].append(
            {
                "file": file,
                "question": q,
                "answer": a,
                "kind": kind,
                "locator": locator,
                "origin": "rule",
                "decoder": decoder,
            }
        )

    counts = Counter()
    inserts = Counter()
    layer_types = Counter()
    for layout in doc.layouts:
        title = layout.name
        for i, e in enumerate(layout, 1):
            if getattr(e.dxf, "invisible", 0) or not hasattr(e.dxf, "layer"):
                continue
            layer = e.dxf.layer
            if layer in doc.layers:
                definition = doc.layers.get(layer)
                if definition.is_off() or definition.is_frozen():
                    continue
            kind = e.dxftype()
            counts[title, kind] += 1
            layer_types[title, layer, kind] += 1
            loc = f"{title}/{i}/{e.dxf.handle or '-'}"
            target = f"layout {title}, entity {i} ({kind}, decoded handle {e.dxf.handle or 'absent'})"
            if kind == "INSERT":
                inserts[title, e.dxf.name] += 1
                for attr in e.attribs:
                    if not (attr.dxf.flags & 1):
                        add(
                            "attribute",
                            loc + "/" + str(attr.dxf.handle),
                            f"For {target}, what value is attached to tag {attr.dxf.tag}?",
                            attr.dxf.text,
                        )
            if kind == "LWPOLYLINE":
                add("geometry", loc, f"How many vertices does {target} have?", len(e))
                add("topology", loc, f"Is the polyline in {target} closed?", "yes" if e.closed else "no")
            if layer != "0":
                add("layer", loc, f"Which layer contains {target}?", layer)
            for field in COORDS.get(kind, ()):
                if not e.dxf.hasattr(field):
                    continue
                value = e.plain_text() if field == "text" and kind in ("TEXT", "MTEXT") else e.dxf.get(field)
                label = {
                    "name": "block definition",
                    "text": "literal annotation",
                    "insert": "insertion point",
                }.get(field, field.replace("_", " "))
                category = "label" if isinstance(value, str) else "geometry"
                add(
                    category,
                    loc + "/" + field,
                    f"For {target}, what is its stored {label} in source coordinates?",
                    value,
                )
            if kind == "LINE" and e.dxf.hasattr("start") and e.dxf.hasattr("end"):
                add(
                    "length",
                    loc,
                    f"What is the segment length, in drawing units, for {target}?",
                    e.dxf.start.distance(e.dxf.end),
                )
            if kind in ("LWPOLYLINE", "POLYLINE"):
                points = list(e.vertices()) if kind == "LWPOLYLINE" else list(e.points())
                if len(points) > 1:
                    for at in sorted({0, len(points) // 2, len(points) - 1}):
                        add(
                            "vertex",
                            loc + f"/vertex/{at + 1}",
                            f"For {target}, what is vertex {at + 1} in the stored point sequence?",
                            ", ".join(render(c) for c in points[at]),
                        )
            if kind == "SPLINE":
                add("spline", loc, f"What is the degree of {target}?", e.dxf.degree)
                add("spline", loc, f"How many control points define {target}?", len(e.control_points))
            for field in ("linetype", "color", "lineweight"):
                if e.dxf.hasattr(field):
                    add(
                        "appearance",
                        loc + "/" + field,
                        f"Which explicit {field} code is stored on {target}?",
                        e.dxf.get(field),
                    )
    used = {name for _, name in inserts}
    for b in doc.blocks:
        if b.name not in used or b.is_any_layout:
            continue
        add(
            "definition",
            b.name,
            f"What is the local base point of block definition {b.name}?",
            b.block.dxf.base_point,
        )
        for kind, n in Counter(e.dxftype() for e in b).items():
            add(
                "definition",
                b.name,
                f"How many {kind} objects are stored directly in block definition {b.name}?",
                n,
            )
        for i, e in enumerate(b, 1):
            for field in COORDS.get(e.dxftype(), ()):
                if e.dxf.hasattr(field):
                    add(
                        "definition_geometry",
                        f"block/{b.name}/{i}/{field}",
                        f"In the untransformed definition of {b.name}, what is the {field} of object {i} ({e.dxftype()})?",
                        e.dxf.get(field),
                    )
    for (title, kind), n in counts.items():
        add("entity_count", title, f"How many visible top-level {kind} entities are in {title}?", n)
    for (title, name), n in inserts.items():
        add("block_count", title, f"In {title}, how many visible top-level inserts use the block {name}?", n)
    for (title, layer, kind), n in layer_types.items():
        if n < counts[title, kind]:
            add(
                "layer_count",
                title + "/" + layer,
                f"In {title}, how many visible top-level {kind} entities belong to layer {layer}?",
                n,
            )
    if not counts:
        # Report definition-only layouts without treating unplaced geometry as visible.
        for layout in doc.layouts:
            add(
                "layout_inventory",
                layout.name,
                f"How many top-level entities are stored in {layout.name}, including hidden entities?",
                len(layout),
            )
        for b in doc.blocks:
            if b.is_any_layout or not len(b):
                continue
            for key, n in Counter(e.dxftype() for e in b).items():
                add(
                    "stored_definition",
                    b.name,
                    f"How many {key} entries are in the stored definition of {b.name}?",
                    n,
                )
    # Mix question types; avoid a single long polyline or layer dominating.
    results = []
    for i in range(max(map(len, groups.values()), default=0)):
        for group in groups.values():
            if i < len(group):
                results.append(group[i])
                if len(results) >= 40:
                    return results
    return results


def raw_fallback(src):
    # Do not claim geometric interpretation when the regular reader refused the file.
    data = src.read_bytes()
    if src.suffix == ".dwg" and data[:2] == b"AC":
        return [
            {
                "file": src.name,
                "origin": "rule",
                "kind": "format_signature",
                "locator": "bytes 0..5",
                "question": "Which AutoCAD version signature prefixes the binary drawing?",
                "answer": data[:6].decode("ascii"),
            }
        ]
    lines = data.decode("ascii", "replace").splitlines()
    rows = []
    if lines[0] == "EXTENTS,1":
        for i in range(0, min(len(lines) - 1, 16), 2):
            key = lines[i].partition(",")[0]
            if key in ("EXTENTS", "LIMITS", "BASE", "DWGVIEW"):
                rows.append(
                    {
                        "file": src.name,
                        "origin": "rule",
                        "kind": "legacy_extent",
                        "locator": f"line {i + 2}",
                        "question": f"What numeric sequence follows the legacy {key} marker?",
                        "answer": lines[i + 1],
                    }
                )
    else:
        for i in range(0, len(lines) - 1, 2):
            code, value = lines[i].strip(), lines[i + 1].strip()
            if code == "9" and value == "$ACADVER" and i + 3 < len(lines):
                rows.append(
                    {
                        "file": src.name,
                        "origin": "rule",
                        "kind": "format_signature",
                        "locator": f"line {i + 4}",
                        "question": "Which version string is declared in the DXF header?",
                        "answer": lines[i + 3].strip(),
                    }
                )
            if code == "0" and value in {"LINE", "ARC", "TEXT", "CIRCLE"}:
                attrs = {}
                for j in range(i + 2, len(lines) - 1, 2):
                    k = lines[j].strip()
                    if k == "0":
                        break
                    attrs[k] = lines[j + 1].strip()
                for k, label in (("10", "first X coordinate"), ("20", "first Y coordinate"), ("8", "layer")):
                    if attrs.get(k):
                        rows.append(
                            {
                                "file": src.name,
                                "origin": "rule",
                                "kind": "literal_dxf_tag",
                                "locator": f"line {i + 2}, code {k}",
                                "question": f"In the {value} record at line {i + 2}, what is the raw {label}?",
                                "answer": attrs[k],
                            }
                        )
                if len(rows) >= 40:
                    break
    return rows[:40]


def one(job):
    root, exe, r = job
    src = root / "files" / r["file"]
    if hashlib.sha256(src.read_bytes()).hexdigest() != r["sha256"]:
        raise ValueError(r["file"])
    try:
        with tempfile.TemporaryDirectory() as tmp:
            decoder = "ezdxf"
            data = src
            if r["format"] == "dwg":
                data = Path(tmp) / "source.dxf"
                env = os.environ.copy()
                if exe.is_absolute():
                    env["DYLD_LIBRARY_PATH"] = str(exe.parent.parent / "lib")
                subprocess.run(
                    [str(exe), "-o", str(data), str(src.resolve())],
                    env=env,
                    cwd=tmp,
                    timeout=35,
                    capture_output=True,
                    check=True,
                )
                decoder = "LibreDWG 0.15 then ezdxf"
            doc = ezdxf.readfile(data)
            return review(src.name, doc) or generate(src.name, doc, decoder), "ok"
    except AssertionError:
        raise
    except Exception as e:  # noqa: BLE001 - flag incomplete source reads
        return raw_fallback(src), type(e).__name__


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--dwg2dxf", type=Path, default=Path("dwg2dxf"))
    a = parser.parse_args()
    cases = [
        r
        for r in map(json.loads, (a.root / "manifest.jsonl").read_text().splitlines())
        if r["format"] in ("dxf", "dwg", "dxfb")
    ]
    stats = Counter()
    with (
        gzip.open(a.out / "cad.jsonl.gz", "wt") as f,
        (a.out / "cad-audit.jsonl").open("w") as audit,
        ProcessPoolExecutor(4) as pool,
    ):
        for row, (labels, status) in zip(
            cases, pool.map(one, [(a.root, a.dwg2dxf, r) for r in cases]), strict=True
        ):
            for ex in labels:
                print(json.dumps(ex, ensure_ascii=False), file=f)
            stats[row["format"], status, len(labels) >= 30] += 1
            print(json.dumps({"file": row["file"], "status": status, "count": len(labels)}), file=audit)
    print(stats)
