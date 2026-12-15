"""Re-run the independent public corpus against a built wheel, without any client or model."""

import argparse
import collections
import csv
import hashlib
import json
import subprocess
import sys
from pathlib import Path


def audit(path):
    import doctwill

    book = path.suffix in (".xlsx", ".xlsm")
    doc = doctwill.read_agent(path, include_workflows=book)
    graph = doc.graph
    original = graph.chunks(512)
    enriched = graph.chunks(512, graph_aided=True)
    ids = {b.id for b in graph.blocks}
    assert len(original) == len(enriched) > 0
    for before, after in zip(original, enriched, strict=True):
        assert before.text == after.text == after.index_text
        assert before.sources == after.sources and before.block_ids == after.block_ids
        assert after.context_nodes and all(ref["id"] in ids for ref in after.context_nodes)
    packets = omitted = partial = 0
    for packet in doc.chunks(graph_aided=True, max_text_size=512):
        packets += 1
        if not packet.get("context_nodes"):
            omitted += 1
        elif packet.get("context_omitted"):
            partial += 1
        assert len(json.dumps(packet, ensure_ascii=False, separators=(",", ":"))) <= 4096
    return {
        "chunks": len(enriched),
        "nodes": len(graph.outline()),
        "linked": sum(any(n["signal"] != "source" for n in c.context_nodes) for c in enriched),
        "packets": packets,
        "missing_context": omitted,
        "partial_context": partial,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--one", action="store_true")
    args = parser.parse_args()
    if args.one:
        print(json.dumps(audit(args.root)))
        return
    files = Path(__file__).resolve().parents[1] / "domain/sources.jsonl"
    results = []
    for record in map(json.loads, files.read_text().splitlines()):
        path = args.root / record["set"] / record["file"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != path.stem:
            raise ValueError("Changed input")
        result = {"file": path.name, "status": "ok"}
        try:
            proc = subprocess.run(
                [sys.executable, "-I", __file__, str(path), "--one"],
                timeout=90,
                capture_output=True,
                check=True,
            )
            result.update(json.loads(proc.stdout))
        except (subprocess.SubprocessError, ValueError) as error:
            result.update(status=type(error).__name__)
        results.append(result)
    with args.output.open("w") as f:
        writer = csv.DictWriter(
            f, fieldnames=dict.fromkeys(k for r in results for k in r), lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows(results)
    print(collections.Counter(x["status"] for x in results))
    if any(r["status"] != "ok" for r in results):
        raise SystemExit("At least one document failed")


if __name__ == "__main__":
    main()
