"""Project native CAD into bounded evidence records, without opening the question bank.

Writes OUTPUT and, beside it, capture.json: the version of DocTwill and the SHA-256 of the native module that read the
drawings, which rank.py compares with the DocTwill run whose text it ranks.
"""

import argparse
import gzip
import hashlib
import json
import math
import time
from pathlib import Path

LIMIT = 1024
FORMATS = ("dwg", "dxf", "dxfb")


def packed(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


def local_point(v):
    if isinstance(v, dict) and "x" in v and "y" in v:
        return [v[k] for k in ("x", "y", "z") if k in v]
    return None


def entities(native):
    by_handle = {}
    for wrapped in native["entities"]:
        kind, data = next(iter(wrapped.items()))
        if not isinstance(data, dict):
            continue
        if kind == "Dimension":
            data = next(iter(data.values()), {}).get("base", {})
        key = data.get("common", {}).get("handle")
        if key:
            by_handle[format(key, "X")] = data
    return by_handle


def fields(entity, local, blocks, content):
    kind = entity["kind"]
    for key in (
        "start",
        "end",
        "center",
        "location",
        "major_axis",
        "definition_point",
        "insert_point",
        "insertion_point",
    ):
        p = local_point(local.get(key))
        if p is not None:
            yield (
                {"definition_point": "defpoint", "insert_point": "insert", "insertion_point": "insert"}.get(
                    key, key
                ),
                p,
            )
    for key in (
        "height",
        "radius",
        "minor_axis_ratio",
        "degree",
        "tag",
        "text",
        "default_value",
        "block_name",
    ):
        val = local.get(key)
        if val is not None and val != "":
            label = {"minor_axis_ratio": "ratio", "default_value": "text", "block_name": "name"}.get(key, key)
            if kind == "MTEXT" and label == "height":
                label = "char_height"
            yield label, val
    for key in ("rotation", "start_angle", "end_angle"):
        if isinstance(local.get(key), (float, int)):
            yield key, math.degrees(local[key])
    if kind in ("TEXT", "MTEXT"):
        start, end = entity["blocks"]
        if end == start + 1:
            span = blocks[start]
            yield "text", content[span["start"] : span["end"]].decode("utf-8")
        elif local.get("value"):
            yield "text", local["value"]
    if kind == "LINE" and "length" in entity.get("world", {}):
        yield "length", entity["world"]["length"]
    if kind == "HATCH" and local.get("pattern", {}).get("name"):
        yield "pattern_name", local["pattern"]["name"]
    if "control_points" in local:
        yield "control_count", len(local["control_points"])
    if "is_closed" in local:
        yield "closed", local["is_closed"]
    if "vertices" in local:
        vertices = local["vertices"]
        yield "vertex_count", len(vertices)
        for i, v in enumerate(vertices, 1):
            if isinstance(v, dict):
                point = local_point(v.get("location", v))
                if point:
                    yield f"vertex_{i}", point
    for attr in entity.get("attributes", ()):
        # A visible instance value must stay attached to its tag and ATTRIB handle.
        yield f"attribute_{attr['handle']}", {"tag": attr["tag"], "value": attr["value"]}


def bounded(base, items):
    """Never truncate or split a scalar into an apparent complete fact."""
    line = packed(base)
    if len(line) > LIMIT:
        return
    for k, v in items:
        field = packed({k: v})[1:-1]
        if len(line) + len(field) + 1 > LIMIT:
            if len(line) > len(packed(base)):
                yield line
            line = packed(base)
        if len(line) + len(field) + 1 <= LIMIT:
            line = line[:-1] + "," + field + "}"
    yield line


def project(doc):
    cad = doc.cad
    if not cad:
        return {"records": [], "metadata": [], "partial": True}
    records = []
    native = cad["native"]
    raw = entities(native)
    blocks = doc.blocks
    content = doc.content.encode("utf-8")
    seen = set()
    units = doc.metadata.get("cad_units", "")
    for ent in cad["occurrences"]:
        if ent["parent"] is not None:
            continue
        key = (ent["layout"], ent["handle"])
        if key in seen:
            continue
        seen.add(key)
        base = {
            "layout": ent["layout"],
            "type": "INSERT" if ent["kind"] == "MINSERT" else ent["kind"],
            "handle": ent["handle"],
            "layer": ent["layer"],
            "occurrence": ent["id"],
            "unit": units,
        }
        records.extend(bounded(base, fields(ent, raw.get(ent["handle"], {}), blocks, content)))
    # This summary is never ranked. It checks whether a reader emitted only
    # file properties. Retain strings locally to support multiple-line titles.
    metadata = [v for v in (native.get("summary_info") or {}).values() if isinstance(v, str) and v.strip()]
    return {"records": records, "metadata": metadata, "partial": cad["partial"]}


def capture(folder, output):
    import doctwill
    import doctwill._native as native

    module = Path(native.__file__)
    build = {
        "version": doctwill.__version__,
        "native": module.name,
        "native_sha256": hashlib.sha256(module.read_bytes()).hexdigest(),
    }
    rows = [
        r
        for r in map(json.loads, (folder / "corpus/manifest.jsonl").read_text().splitlines())
        if r["format"] in FORMATS
    ]
    output.parent.mkdir(parents=True, exist_ok=True)
    with gzip.open(output, "wt", encoding="utf-8", compresslevel=2) as stream:
        for i, source in enumerate(rows, 1):
            path = folder / "corpus/files" / source["file"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != source["sha256"]:
                raise ValueError(f"Source digest mismatch {path.name}")
            t = time.perf_counter()
            try:
                doc = doctwill.load(path)
            except (
                doctwill.DocumentError,
                doctwill.UnsupportedFormatError,
                doctwill.LimitError,
                OSError,
            ) as exc:
                result = {"records": [], "metadata": [], "error": type(exc).__name__, "partial": False}
                elapsed = time.perf_counter() - t
                projection = 0.0
            else:
                elapsed = time.perf_counter() - t
                t = time.perf_counter()
                result = project(doc)
                projection = time.perf_counter() - t
                del doc
            stream.write(packed(dict(result, file=path.name, load_s=elapsed, project_s=projection)) + "\n")
            if i % 100 == 0:
                print(i, flush=True)
    (output.parent / "capture.json").write_text(json.dumps(build, indent=1) + "\n")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("bundle", type=Path)
    cli.add_argument("output", type=Path)
    a = cli.parse_args()
    capture(a.bundle, a.output)
