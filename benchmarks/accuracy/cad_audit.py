"""Reconcile visible drawings with a second Rust decoder using entity handles."""

import argparse
import csv
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path
from urllib.request import urlopen

HERE = Path(__file__).resolve().parent


def shapes(cad):
    for item in cad["occurrences"]:
        if item["parent"] is not None:
            continue
        kind = item["kind"]
        world = item.get("world", {})
        if kind == "LINE":
            coords = [world["start"], world["end"]]
        elif kind == "POINT":
            coords = [world["position"]]
        elif kind in ("CIRCLE", "ARC"):
            coords = [world["center"], [world["local_radius"]]]
        else:
            continue
        yield (item["handle"], kind), (item["layer"], coords)


def check(path, oracle):
    import doctwill

    out = doctwill.load(path)
    cad = out.cad
    if not cad:
        return {"state": "text_only"}
    stats = cad["diagnostics"]
    objects = cad["native"]["entities"]
    result = {
        "state": "partial" if cad["partial"] else "decoded",
        "entities": len(objects),
        "placements": len(cad["occurrences"]),
        "unresolved": stats["skipped_source_records"],
        "objects": len(cad["native"]["objects"]),
        "blocks": len(cad["native"]["block_records"]["entries"]),
        "tables": len(out.tables),
        "layouts": len(cad["layouts"]),
    }
    actual = dict(shapes(cad))
    result["observed"] = len(actual)
    try:
        refs = json.loads(subprocess.check_output([oracle, str(path)], timeout=30, stderr=subprocess.DEVNULL))
    except (ValueError, subprocess.SubprocessError):
        result["oracle"] = "no_read"
        return result
    matches = 0
    common = 0
    for h, kind, layer, coords in refs:
        other = actual.get((h, kind))
        if other is None:
            continue
        common += 1
        matches += int(
            other[0] == layer
            and all(
                math.isclose(v, w, abs_tol=1e-6, rel_tol=1e-9)
                for a, b in zip(coords, other[1], strict=True)
                for v, w in zip(a, b, strict=True)
            )
        )
    result.update(oracle="read", reference=len(refs), same_handle=common, matched=matches)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("action", choices=["audit", "fetch", "one"])
    p.add_argument("--oracle", type=Path, default=Path("target/debug/doctwill-cad-oracle"))
    a = p.parse_args()
    if a.action == "one":
        import doctwill

        try:
            print(json.dumps(check(a.root, a.oracle)))
        except doctwill.UnsupportedFormatError:
            print('{"state":"unsupported"}')
        except doctwill.DocumentError:
            print('{"state":"rejected"}')
        return
    rows = []
    for record in map(json.loads, (HERE / "cad-inputs.jsonl").read_text().splitlines()):
        source = a.root / record["group"] / record["file"]
        if source.name != record["file"] or record["group"] not in {"sector", "drawings", "field"}:
            raise ValueError("Invalid path")
        if a.action == "fetch" and not source.exists():
            source.parent.mkdir(parents=True, exist_ok=True)
            if not record["url"].startswith("https://"):
                raise ValueError("Expected HTTPS")
            with urlopen(record["url"], timeout=45) as r:
                buf = r.read(record["size"] + 1)
            if hashlib.sha256(buf).hexdigest() != record["sha256"]:
                raise ValueError("Changed download")
            source.write_bytes(buf)
        if hashlib.sha256(source.read_bytes()).hexdigest() != record["sha256"]:
            raise ValueError("Changed file")
        if a.action == "fetch":
            continue
        report = {k: record[k] for k in ("sha256", "sector", "encoding")}
        try:
            report.update(
                json.loads(
                    subprocess.check_output(
                        [
                            sys.executable,
                            "-I",
                            __file__,
                            str(source),
                            "one",
                            "--oracle",
                            str(a.oracle.resolve()),
                        ],
                        timeout=80,
                    )
                )
            )
        except (subprocess.SubprocessError, ValueError):
            report["state"] = "worker_failed"
        rows.append(report)
        if len(rows) % 25 == 0:
            print(len(rows), flush=True)
    if rows:
        with (a.root / "cad-scores.csv").open("w") as f:
            writer = csv.DictWriter(
                f, fieldnames=dict.fromkeys(k for r in rows for k in r), lineterminator="\n"
            )
            writer.writeheader()
            writer.writerows(rows)


if __name__ == "__main__":
    main()
