"""Score the data projection without changing the earlier BM25 ranker or question set."""

import argparse
import json
import sys
from pathlib import Path

import doctwill

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "domain"))
from retrieval import score


def evaluate(root, view):
    questions = json.loads((root / "questions.json").read_text())
    results = []
    incomplete = 0
    for name in sorted({q["file"] for q in questions}):
        if Path(name).name != name:
            raise ValueError("Expected a file name")
        path = root / name
        if view == "packets":
            doc = doctwill.read_agent(path, include_workflows=True, sheet_mode="physical")
            for packet in doc.chunks(category="data", max_text_size=256, max_size=4096):
                incomplete += any(s.startswith("incomplete evidence") for s in packet["limitations"])
                results.append((name, packet["text"]))
        else:
            graph = doctwill.read_layout(path, include_workflows=view == "baseline", sheet_mode="physical")
            results.extend((name, c.text) for c in graph.chunks(256, pack_rows=False))
    assert all(len(value) <= 256 for _, value in results)
    (root / (view + ".json")).write_text(json.dumps({"version": doctwill.__version__, "chunks": results}))
    print(view, "incomplete", incomplete)
    score(root, questions, view)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("view", choices=["baseline", "no_flows", "packets"])
    args = parser.parse_args()
    evaluate(args.root, args.view)
