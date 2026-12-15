"""Exercise the graph API against every generated field-association document."""

import argparse
import csv
import json
import sys
from pathlib import Path

import doctwill

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "accuracy"))
from formats import IMAGES, INDUSTRIES, verify_family


def check(path):
    img = path.suffix[1:] in IMAGES
    source = doctwill.read_agent(
        path, ocr="tesseract" if img else None, include_workflows=path.suffix == ".xlsm"
    )
    g = source.graph
    original = g.chunks(256, pack_rows=False)
    aided = g.chunks(256, pack_rows=False, graph_aided=True, index_titles=True)
    index = {b.id: b for b in g.blocks}
    assert len(original) == len(aided) > 0
    refs = 0
    titles = 0
    for c, base in zip(aided, original, strict=True):
        assert (c.text, c.block_ids, c.sources, c.index) == (
            base.text,
            base.block_ids,
            base.sources,
            base.index,
        )
        assert c.context_nodes and all(n["id"] in index for n in c.context_nodes)
        assert c.index_text.endswith(c.text) and len(c.index_text) <= 256
        titles += int(c.index_text != c.text)
        refs += int(any(n["signal"] != "source" for n in c.context_nodes))
    packets = list(source.chunks(category=None, graph_aided=True, max_text_size=256))
    assert all(
        p["evidence"]
        and p["context_nodes"]
        and len(json.dumps(p, ensure_ascii=False, separators=(",", ":"))) <= 4096
        for p in packets
    )
    assert g.outline()
    return (path.stem, path.suffix[1:], len(aided), refs, titles, len(packets))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    results = []
    for name in INDUSTRIES:
        files = sorted(args.folder.glob(name + ".*"))
        verify_family(files)
        for f in files:
            try:
                results.append(check(f))
            except Exception:
                print("failed", f.name, flush=True)
                raise
    with args.output.open("w") as out:
        w = csv.writer(out, lineterminator="\n")
        w.writerow(["domain", "format", "chunks", "linked_or_inherited", "title_prefixed", "packets"])
        w.writerows(results)
    print("files", len(results), "totals", [sum(r[i] for r in results) for i in range(2, 6)])
