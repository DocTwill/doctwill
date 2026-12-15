"""Check the same Taiwan projections through the serialized packet API."""

import argparse
import csv
import json
import zlib
from pathlib import Path

import doctwill
from corpus import ROOT, rows, verified
from prepare import decisions, measure


def check(root):
    record = next(r for r in rows(ROOT / "manifest.jsonl") if r["split"] == "tw")
    doc = doctwill.read_agent(verified(root, record))
    graph = doc.graph
    review = decisions()[graph.digest]
    reviewed = [{"id": graph.blocks[i].id, "level": level} for i, level in review["positions"]]
    for mode, hints in [("selective", None), ("external", reviewed)]:
        prepared = json.loads(zlib.decompress((root / mode / "twmig.z").read_bytes()))["chunks"]
        layout = doc.to_dict(graph_aided=True, headings=hints)["layout"]
        ids = {n["id"] for n in layout["nodes"]}
        for budget in (1024, 2048):
            packets = list(
                doc.chunks(
                    graph_aided=True, headings=hints, measure=measure, max_text_size=256, max_size=budget
                )
            )
            missing = partial = 0
            for p in packets:
                assert measure(json.dumps(p, ensure_ascii=False, separators=(",", ":"))) <= budget
                assert p["evidence"] and not any("incomplete evidence" in s for s in p["limitations"])
                assert all(n["id"] in ids for n in [*p["evidence"], *p.get("context_nodes", ())])
                if not p.get("context_nodes"):
                    missing += 1
                elif p.get("context_omitted"):
                    partial += 1
            if budget == 2048:
                for p, c in zip(packets, prepared, strict=True):
                    assert c["text"] == p["text"] == p.get("index_text", p["text"])
                    assert {s["page"] for s in p["evidence"]} == set(c["pages"])
                    assert c["inherited"] == [
                        v["title"]
                        for v in p["context_nodes"]
                        if v.get("kind") == "heading" and v["signal"] != "source"
                    ]
                assert not missing and not partial
            yield (mode, budget, len(packets), missing, partial)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    result = list(check(args.root))
    with args.dest.open("w") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["heading_projection", "max_tokens", "packets", "missing_context", "partial_context"])
        writer.writerows(result)
