"""Compare DXF annotation handles and decoded text to ezdxf using two independent environments."""

import collections
import json
import sys
from pathlib import Path

if len(sys.argv) != 3 or sys.argv[1] not in {"references", "score"}:
    raise SystemExit("usage: cad.py {references,score} DIRECTORY")
data = Path(sys.argv[2])
if sys.argv[1] == "references":
    import ezdxf

    for path in sorted(data.glob("*.dxf")):
        drawing = ezdxf.readfile(path)
        for layout in drawing.layouts:
            for entity in layout:
                if entity.dxftype() not in ("TEXT", "MTEXT", "INSERT", "DIMENSION", "TOLERANCE"):
                    continue
                for obj in [entity, *getattr(entity, "attribs", [])]:
                    if (
                        obj.dxf.get("invisible", 0)
                        or entity.dxf.get("invisible", 0)
                        or (obj.dxftype() == "ATTRIB" and obj.dxf.get("flags", 0) & 1)
                    ):
                        continue
                    layer = obj.dxf.layer
                    if obj.dxftype() == "ATTRIB" and layer == "0":
                        layer = entity.dxf.layer
                    if layer in drawing.layers and (
                        drawing.layers.get(layer).is_off() or drawing.layers.get(layer).is_frozen()
                    ):
                        continue
                    v = obj.plain_text() if obj.dxftype() in ("TEXT", "MTEXT", "ATTRIB") else ""
                    print(json.dumps((path.name, obj.dxf.handle, obj.dxftype(), layout.name, layer, v)))

else:
    import doctwill

    actual = {}
    for path in sorted(data.glob("*.dxf")):
        doc = doctwill.load(path)
        raw = doc.content.encode()
        for block in doc.blocks:
            src = block["source"]
            actual[path.name, src["handle"]] = (
                src["entity"],
                src["layout"],
                src["layer"],
                raw[block["start"] : block["end"]].decode(),
            )
    refs = list(map(json.loads, (data / "refs.jsonl").read_text().splitlines()))
    print("files", len({r[0] for r in refs}), len(refs), len(actual))
    stats = collections.Counter()
    for name, handle, entity, layout, layer, value in refs:
        got = actual.get((name, handle))
        stats[entity, "rows"] += 1
        if got and (entity, layout, layer) == got[:3]:
            stats[entity, "location"] += 1
        if value.strip():
            stats[entity, "has text"] += 1
        if value.strip() and got and " ".join(value.split()) in " ".join(got[-1].split()):
            stats[entity, "value"] += 1
    print(stats)
