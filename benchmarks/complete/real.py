"""Isolate public file reads, retain failures and score only against source-side references."""

import argparse
import collections
import csv
import hashlib
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "accuracy"), str(HERE.parent / "realworld")]


def cad(path, out, oracle):
    from cad_audit import check

    try:
        out.update(check(path, oracle))
        out["load"] = "ok"
        out["visible"] = int(out.get("placements", 0) > 0)
    except Exception as e:  # noqa: BLE001 - count reader failures
        out["load"] = type(e).__name__
    if path.suffix != ".dxf":
        return
    import math

    import doctwill
    import ezdxf
    from office import clean

    try:
        drawing = ezdxf.readfile(path)
        want = {}
        matrices = {}
        basis = ((0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))
        for layout in drawing.layouts:
            for e in layout:
                layer = e.dxf.layer
                if e.dxftype() not in ("INSERT", "TEXT", "MTEXT", "DIMENSION") or e.dxf.get("invisible", 0):
                    continue
                if layer in drawing.layers and (
                    drawing.layers.get(layer).is_off() or drawing.layers.get(layer).is_frozen()
                ):
                    continue
                name = e.dxf.name if e.dxftype() == "INSERT" else ""
                text = clean(e.plain_text()) if e.dxftype() in ("TEXT", "MTEXT") else ""
                if name and e.dxf.handle and e.block() is not None:
                    transform = e.matrix44()
                    matrices[e.dxf.handle] = [tuple(transform.transform(v)) for v in basis]
                if e.dxf.handle:
                    want[e.dxf.handle] = (e.dxftype(), layout.name, layer, name, text)
        out["annotation_ref"] = "ok"
    except Exception as exc:  # noqa: BLE001
        out["annotation_ref"] = type(exc).__name__
        return
    seen = {}
    transforms = {}
    if out["load"] == "ok" and want:
        doc = doctwill.load(path)
        raw = doc.content.encode()
        drawing_data = doc.cad
        for block in doc.blocks:
            src = block["source"]
            if src["type"] != "cad":
                continue
            occurrence = drawing_data["occurrences"][src["element"] - 1] if drawing_data else None
            if not occurrence or occurrence.get("parent") is not None:
                continue
            if "transform" in occurrence:
                transforms.setdefault(src.get("handle"), occurrence["transform"])
            seen[src.get("handle")] = (
                src["entity"],
                src["layout"],
                src["layer"],
                src.get("block") or "",
                clean(raw[block["start"] : block["end"]].decode()),
            )
    out["transform_expected"] = len(matrices)
    out["transform_matched"] = sum(
        k in transforms
        and all(
            math.isclose(
                sum(v * w for v, w in zip(row, (*point, 1.0), strict=True)), goal, abs_tol=1e-6, rel_tol=1e-9
            )
            for point, xyz in zip(basis, coords, strict=True)
            for row, goal in zip(transforms[k][:3], xyz, strict=True)
        )
        for k, coords in matrices.items()
    )
    out["annotation_expected"] = len(want)
    out["annotation_matched"] = sum(k in seen and v[:3] == seen[k][:3] for k, v in want.items())
    out["string_expected"] = sum(bool(v[4]) for v in want.values())
    out["string_matched"] = sum(
        k in seen and v[:3] == seen[k][:3] and v[4] in seen[k][4] for k, v in want.items() if v[4]
    )
    out["insert_expected"] = sum(v[0] == "INSERT" for v in want.values())
    out["insert_matched"] = sum(
        k in seen and v[:4] == seen[k][:4] for k, v in want.items() if v[0] == "INSERT"
    )


def inspect(path, oracle):
    import doctwill
    from office import compare_tables, compare_workbook, office_truth, workbook_truth

    ext = path.suffix[1:]
    out = {}
    if ext in ("dwg", "dxf"):
        cad(path, out, oracle)
        return out
    truth = None
    if ext in ("docx", "pptx", "xlsx", "xlsm"):
        try:
            truth = office_truth(path) if ext in ("docx", "pptx") else workbook_truth(path, out)
            out["ref"] = "ok"
        except Exception as exc:  # noqa: BLE001 - preserve independent reference failures
            out["ref"] = type(exc).__name__
    elif ext in ("doc", "xls", "ppt"):
        import olefile

        try:
            with olefile.OleFileIO(path) as ole:
                info = ole.get_metadata()
                if info.create_time and info.create_time.year >= 1985:
                    out["created_year"] = info.create_time.year
        except Exception as exc:  # noqa: BLE001
            out["date_ref"] = type(exc).__name__
    try:
        doc = doctwill.load(
            path,
            include_table_cells=ext in ("docx", "pptx"),
            include_workflows=ext == "xlsm",
            include_formulas=ext == "xlsm",
        )
        out["load"] = "ok"
        out["visible"] = int(bool(doc.content.strip()))
        out["partial"] = int(bool(doc.metadata.get("incomplete")))
        out["warnings"] = len(doc.warnings)
    except Exception as exc:  # noqa: BLE001
        out["load"] = type(exc).__name__
        doc = None
    if truth is not None:
        if ext in ("docx", "pptx"):
            compare_tables(truth, doc, out)
        else:
            compare_workbook(path, truth, doc, out)
    if ext in ("csv", "json", "xml", "pdf", "docx", "xlsx", "pptx", "xls", "ods"):
        from score import tokens
        from sources import reference

        try:
            reference_text, _ = reference(path)
            words = collections.Counter(tokens(reference_text, False))
            out["tokens"] = words.total()
            out["retained"] = (words & collections.Counter(tokens(doc.content, True))).total() if doc else 0
            out["text_ref"] = "ok" if words else "empty"
        except Exception as exc:  # noqa: BLE001
            out["text_ref"] = type(exc).__name__
    return out


def one(job):
    root, r, oracle = job
    file = root / "files" / r["file"]
    if (
        file.name != r["file"]
        or file.stem != r["sha256"]
        or hashlib.sha256(file.read_bytes()).hexdigest() != r["sha256"]
    ):
        raise ValueError("Missing or changed input " + file.name)
    row = {"file": file.name, "ext": r["ext"], "origin": r["origin"], "group": r["group"]}
    try:
        proc = subprocess.run(
            [sys.executable, "-I", __file__, str(file), "--single", "--oracle", str(oracle)],
            check=True,
            capture_output=True,
            timeout=120,
            env={**os.environ, "CORPUS": str(root)},
        )
        row.update(json.loads(proc.stdout.splitlines()[-1]))
    except (subprocess.SubprocessError, ValueError, IndexError) as exc:
        row["load"] = type(exc).__name__
    return row


def batch(root, manifest, output, jobs, oracle):
    entries = [json.loads(s) for s in manifest.read_text().splitlines()]
    if len(entries) != len({r["sha256"] for r in entries}):
        raise ValueError("Repeated source")
    if any(r["ext"] in ("dwg", "dxf") for r in entries) and not oracle.is_file():
        raise ValueError("Missing CAD oracle")
    if output.exists():
        raise FileExistsError(output)
    rows = []
    with output.with_suffix(".jsonl").open("w") as journal, ThreadPoolExecutor(jobs) as pool:
        for row in pool.map(one, [(root, r, oracle.resolve()) for r in entries]):
            rows.append(row)
            print(json.dumps(row), file=journal, flush=True)
            if len(rows) % 50 == 0:
                print(len(rows), collections.Counter(r["load"] for r in rows), flush=True)
    with output.open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(dict.fromkeys(k for r in rows for k in r)), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)
    print("files", len(rows), collections.Counter(r["load"] for r in rows))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("--manifest", type=Path)
    cli.add_argument("--output", type=Path)
    cli.add_argument("--single", action="store_true")
    cli.add_argument("--jobs", type=int, default=4)
    cli.add_argument("--oracle", type=Path, default=Path("target/debug/doctwill-cad-oracle"))
    a = cli.parse_args()
    if a.single:
        print(json.dumps(inspect(a.root, a.oracle)))
    else:
        batch(a.root, a.manifest, a.output, a.jobs, a.oracle)
