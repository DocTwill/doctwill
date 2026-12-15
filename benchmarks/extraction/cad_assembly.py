"""Audit CAD placement paths without treating internal links as independent labels.

Download with python benchmarks/complete/download.py CORPUS --groups rich civil.
With the baseline (0.2.0.dev5) wheel installed, run this file as CORPUS OUT --capture.
With the candidate installed, run CORPUS OUT --baseline OUT/cad_baseline.jsonl.
For a standalone check omit --baseline. Requires complete/public-requirements.txt.
"""

import argparse
import hashlib
import io
import json
from collections import Counter
from pathlib import Path

import doctwill
import ezdxf
from ezdxf.lldxf.tagger import ascii_tags_loader, binary_tags_loader

MANIFESTS = Path(__file__).resolve().parents[1] / "complete" / "manifests"


def files(root):
    for cohort in ("rich", "civil"):
        for line in (MANIFESTS / f"{cohort}.jsonl").read_text().splitlines():
            item = json.loads(line)
            if item["ext"] not in ("dxf", "dwg"):
                continue
            path = root / cohort / "files" / item["file"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != item["sha256"]:
                raise ValueError(f"Unexpected digest for {path}")
            yield cohort, path


def fingerprint(doc, cad):
    data = json.dumps(cad["occurrences"], sort_keys=True, separators=(",", ":"))
    return {
        "markdown": hashlib.sha256(doc.content.encode()).hexdigest(),
        "occurrences": hashlib.sha256(data.encode()).hexdigest(),
        "partial": cad["partial"],
    }


def declared_units(file):
    # ezdxf creates a default HEADER for sectionless files. A defaulted unit
    # cannot establish ground truth. Count only a code 70 in the source HEADER.
    data = file.read_bytes()
    tags = (
        binary_tags_loader(data)
        if data.startswith(b"AutoCAD Binary DXF")
        else ascii_tags_loader(io.StringIO(data.decode("latin1"), newline=None))
    )
    header = False
    for code, value in tags:
        if code == 0 and value == "SECTION":
            header = next(tags, None) == (2, "HEADER")
        elif header and code == 0 and value == "ENDSEC":
            break
        elif header and code == 9 and value == "$INSUNITS":
            tag = next(tags, None)
            if tag and tag.code == 70:
                return int(tag.value)
    return None


def oracle(file):
    """Walk actual layouts and nested blocks, never the unplaced definition library."""
    doc = ezdxf.readfile(file)
    paths, attributes = Counter(), Counter()

    def record(layout, route, attr):
        attributes[
            layout,
            route,
            attr.dxftype(),
            attr.dxf.handle,
            attr.dxf.tag,
            attr.dxf.text,
            tuple(attr.dxf.insert),
        ] += 1

    def walk(items, layout, parents=(), inherited="0"):
        if len(parents) >= 64:
            raise ValueError("Excessive nesting")
        for ins in items.query("INSERT"):
            layer = inherited if ins.dxf.layer == "0" else ins.dxf.layer
            style = doc.layers.get(layer) if layer in doc.layers else None
            if ins.dxf.invisible or (style and (style.is_off() or style.is_frozen())):
                continue
            name = ins.dxf.name
            block = doc.blocks.get(name)
            for r in range(max(1, ins.dxf.row_count)):
                for c in range(max(1, ins.dxf.column_count)):
                    route = parents + ((name, r + 1, c + 1, ins.dxf.handle),)
                    paths[layout, route] += 1
                    for attr in ins.attribs:
                        record(layout, route, attr)
                    if block is not None:
                        for attr in block.query("ATTDEF"):
                            if attr.is_const:
                                record(layout, route, attr)
                        walk(block, layout, route, layer)

    for layout in doc.layouts:
        walk(layout, layout.name)
    return paths, attributes, declared_units(file)


def validate(cad):
    """Raise on incomplete indexing, broken edges, layout leakage or inconsistent counts."""
    assembly = cad["assembly"]
    occurrences = cad["occurrences"]
    instances = {i["id"]: i for i in assembly["instances"]}
    if (
        assembly["attributes_truncated"]
        or len(instances) != assembly["instance_count"]
        or len(instances) != len(assembly["instances"])
    ):
        raise ValueError("Truncated or duplicate instance")
    if set(instances) != {o["id"] for o in occurrences if "block" in o}:
        raise ValueError("Occurrence coverage")
    paths, attributes, indexed = Counter(), Counter(), []
    by_id, children = {}, {}
    for i in instances.values():
        placed = occurrences[i["id"] - 1]
        if any(
            i[k] != placed[k]
            for k in ("id", "layer", "layout", "handle", "parent", "array", "block", "definition")
        ):
            raise ValueError("Inconsistent source")
        parent, array = i["parent"], i["array"]
        if parent is not None:
            if instances[parent]["layout"] != i["layout"]:
                raise ValueError("Parent in different layout")
            children.setdefault(parent, []).append(i["id"])
        route = () if parent is None else by_id[parent]
        route += ((i["block"], array["row"], array["column"], i["handle"]),)
        by_id[i["id"]] = route
        paths[i["layout"], route] += 1
        for attr in i["attributes"]:
            attributes[
                i["layout"],
                route,
                attr["entity"],
                attr["handle"],
                attr["tag"],
                attr["value"],
                tuple(attr["position"]),
            ] += 1
        visible = [
            (t["tag"], t["value"], t["layer"])
            for t in i["attributes"]
            if t["entity"] == "ATTRIB" and t["visible"] and t["value"].strip()
        ]
        if visible != [(t["tag"], t["value"], t["layer"]) for t in placed["attributes"]]:
            raise ValueError("Visible attribute mismatch")
    if any(i["children"] != children.get(i["id"], []) for i in instances.values()):
        raise ValueError("Child edge mismatch")
    for layout, original in zip(assembly["layouts"], cad["layouts"], strict=True):
        if any(layout[k] != original[k] for k in ("name", "definition", "model_space")):
            raise ValueError("Layout mismatch")
        ids = []
        for group in layout["blocks"]:
            refs = [instances[x] for x in group["instances"]]
            roots = sum(i["parent"] is None for i in refs)
            if (len(refs), roots, len(refs) - roots) != (
                group["count"],
                group["root_count"],
                group["nested_count"],
            ):
                raise ValueError("Group count mismatch")
            if any(
                i["layout"] != layout["name"] or i["block"].casefold() != group["block"].casefold()
                for i in refs
            ):
                raise ValueError("Wrong group")
            ids.extend(group["instances"])
        if len(ids) != layout["instance_count"] or sorted(layout["roots"]) != sorted(
            x for x in ids if instances[x]["parent"] is None
        ):
            raise ValueError("Layout count mismatch")
        indexed.extend(ids)
    if sorted(indexed) != sorted(instances):
        raise ValueError("Incomplete layout index")
    counts = {
        "instances": len(instances),
        "nested": sum(i["parent"] is not None for i in instances.values()),
        "array_cells": sum(i["array"]["rows"] > 1 or i["array"]["columns"] > 1 for i in instances.values()),
        "attributes": attributes.total(),
        "hidden_attributes": sum(not t["visible"] for i in instances.values() for t in i["attributes"]),
    }
    return paths, attributes, counts


def without_handles(paths):
    counts = Counter()
    for (layout, route), n in paths.items():
        counts[layout, tuple(step[:3] for step in route)] += n
    return counts


def audit(path, cad):
    paths, attrs, counts = validate(cad)
    row = {"consistency": counts}
    if path.suffix == ".dxf":
        try:
            expected, tags, units = oracle(path)
        except (ezdxf.DXFError, ValueError, TypeError, OSError) as exc:
            row["oracle_error"] = type(exc).__name__
            return row
        row["independent"] = {
            "declared_drawing_units": int(units is not None),
            "matched_drawing_units": int(units is not None and units == cad["assembly"]["units"]["code"]),
            "expected_paths": expected.total(),
            "reported_paths": paths.total(),
            "strict_paths": (paths & expected).total(),
            "paths_without_handles": (without_handles(paths) & without_handles(expected)).total(),
            "expected_attributes": tags.total(),
            "reported_attributes": attrs.total(),
            "strict_attributes": (tags & attrs).total(),
        }
    return row


def summarize(rows):
    summary = {"files": len(rows), "ezdxf": ezdxf.__version__}
    for ext in ("dxf", "dwg"):
        group = [r for r in rows if r["file"].endswith("." + ext)]
        totals = {"files": len(group), "partial": sum(bool(r.get("partial")) for r in group)}
        for key in ("consistency", "independent", "unchanged"):
            selected = [r[key] for r in group if key in r]
            if selected:
                counter = Counter()
                for values in selected:
                    counter.update(values)
                totals[key] = {"files": len(selected), **counter}
        totals["files_with_instances"] = sum(bool(r.get("consistency", {}).get("instances")) for r in group)
        totals["errors"] = sum("error" in r for r in group)
        totals["oracle_errors"] = sum("oracle_error" in r for r in group)
        summary[ext] = totals
    return summary


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("corpus", type=Path)
    cli.add_argument("dest", type=Path)
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--baseline", type=Path)
    mode.add_argument("--capture", action="store_true")
    args = cli.parse_args()
    args.dest.mkdir(parents=True, exist_ok=True)
    baseline = {}
    if args.baseline:
        baseline = {r["file"]: r for r in map(json.loads, args.baseline.read_text().splitlines())}
    rows = []
    for cohort, path in files(args.corpus):
        row = {"cohort": cohort, "file": path.name}
        try:
            doc = doctwill.load(path)
            cad = doc.cad
            hashes = fingerprint(doc, cad)
            if args.capture:
                row.update(hashes)
            else:
                row["partial"] = cad["partial"]
                if args.baseline:
                    row["unchanged"] = {k: baseline[path.name][k] == v for k, v in hashes.items()}
                row.update(audit(path, cad))
        except (doctwill.DocumentError, TypeError, ValueError, LookupError, OSError) as exc:
            row["error"] = type(exc).__name__
        rows.append(row)
    stem = "cad_baseline" if args.capture else "cad_assembly"
    (args.dest / (stem + ".jsonl")).write_text("".join(json.dumps(r, sort_keys=True) + "\n" for r in rows))
    if not args.capture:
        report = json.dumps(summarize(rows), indent=2, sort_keys=True)
        (args.dest / "cad_assembly.json").write_text(report + "\n")
        print(report)
    if any("error" in row for row in rows):
        raise SystemExit("See extraction and consistency failures in ledger")


if __name__ == "__main__":
    main()
