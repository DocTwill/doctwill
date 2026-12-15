"""Fixed, reader-independent retrieval and numeric tests on all 100 public sources."""

import argparse
import csv
import json
import os
import sys
from collections import Counter
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BASE / "engines"))
os.environ.setdefault("CORPUS", str(BASE))
from compare import load_inputs
from evaluate import markdown_words, parse_records, read_body, reference, tokens

READERS = ("doctwill", "docling", "markitdown", "tika", "xberg", "pymupdf4llm")


def challenges(words):
    # Distinctive four-term source anchors, followed by two withheld terms.
    # Select before seeing any reader output. Keep all failures in scoring.
    counts = Counter(tuple(words[i : i + 4]) for i in range(len(words) - 3))
    valid = [
        i
        for i in range(len(words) - 5)
        if counts[tuple(words[i : i + 4])] == 1
        and any(w.isalpha() for w in words[i : i + 4])
        and len("".join(words[i : i + 4])) >= 7
    ]
    for j in sorted({len(valid) * i // 6 for i in (1, 3, 5)}):
        if valid:
            start = valid[j]
            yield " ".join(words[start : start + 4]), " ".join(words[start : start + 6])


def score(files, measured, out, inputs):
    sources = load_inputs(files, BASE / "engines/public.jsonl")
    refs = {p.name: tokens(reference(p)[0], False) for p in sources}
    queries = {f: list(challenges(w)) for f, w in refs.items()}
    out.mkdir(exist_ok=True, parents=True)
    inputs.mkdir(exist_ok=True, parents=True)
    metrics = []
    for engine in READERS:
        root = measured / engine
        records = parse_records(root)
        manifests = {r["file"]: r for r in records}
        wanted = {p.name for p in sources if engine != "pymupdf4llm" or p.suffix == ".pdf"}
        if len(records) != len(wanted) or manifests.keys() != wanted:
            raise ValueError(engine)
        for ext in ("pdf", "docx", "xlsx", "pptx"):
            subset = [p.name for p in sources if p.suffix == "." + ext and p.name in wanted]
            if not subset:
                continue
            chunks = []
            questions = []
            for name in subset:
                record = manifests[name]
                raw = read_body(root, record)
                words = markdown_words(raw) if engine != "tika" else tokens(raw, False)
                nums = lambda xs: Counter(t for t in xs if t.isascii() and t.isdigit() and len(t) > 1)
                gold, seen = nums(refs[name]), nums(words)
                begin = len(chunks)
                for i in range(0, len(words), 256):
                    text = " ".join(words[i : i + 256])
                    chunks.append({"id": str(i), "file": name, "pages": [], "layers": [["content", text]]})
                available = 0
                for query, answer in queries[name]:
                    targets = [
                        j
                        for j in range(begin, len(chunks))
                        if " " + answer + " " in " " + chunks[j]["layers"][0][1] + " "
                    ]
                    available += bool(targets)
                    questions.append({"query": query, "doc": name, "targets": targets})
                metrics.append(
                    {
                        "engine": engine,
                        "format": ext,
                        "file": name,
                        "status": record["status"],
                        "digits_expected": gold.total(),
                        "digits_reported": seen.total(),
                        "digits_matched": (gold & seen).total(),
                        "questions": len(queries[name]),
                        "available": available,
                    }
                )
            payload = {
                "group": "shared",
                "name": engine + "-" + ext,
                "chunks": chunks,
                "questions": questions,
            }
            (inputs / f"shared_{engine}-{ext}.json").write_text(json.dumps(payload, ensure_ascii=False))
    with (out / "numbers.csv").open("w") as f:
        w = csv.DictWriter(f, fieldnames=list(metrics[0]), lineterminator="\n")
        w.writeheader()
        w.writerows(metrics)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("files", "measured", "out", "inputs"):
        cli.add_argument(key, type=Path)
    a = cli.parse_args()
    score(a.files, a.measured, a.out, a.inputs)
