"""Extract each document once. Keep empty files and errors in every retrieval denominator."""

import argparse
import hashlib
import json
import zlib
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
from pathlib import Path

import doctwill
from fixtures import IMAGES, cases, check

HERE = Path(__file__).resolve().parent
BUDGETS = (128, 256, 384, 512, 768, 1024)


@lru_cache(maxsize=1)
def tokenizer():
    import tiktoken

    return tiktoken.get_encoding("o200k_base")


def cost(s):
    return len(tokenizer().encode_ordinary(s))


def record(group, path, queries, *, limit=None):
    return {
        "group": group,
        "format": path.suffix[1:],
        "file": path.name,
        "path": str(path),
        "sha": hashlib.sha256(path.read_bytes()).hexdigest(),
        "queries": queries,
        "sizes": limit or BUDGETS,
    }


def samples(root, *, images=False):
    check(root, images=images)
    for name, groups in cases():
        questions = [
            {
                "q": f"What is the {field} value in {scope} {name}?",
                "field": field,
                "scope": scope,
                "answer": value,
            }
            for scope, pairs in groups
            for field, value in pairs
        ]
        for f in sorted((root / "matched").glob(name + ".*")):
            if images or f.suffix[1:] not in IMAGES:
                yield record("matched", f, questions)
    if not images:
        return
    for f in sorted((root / "scans").glob("*")):
        truth = json.loads((root / "public/receipt" / (f.stem + ".json")).read_text())
        yield record(
            "receipts",
            f,
            [
                {
                    "q": f"What total was paid to {truth['company']} on {truth['date']}?",
                    "answer": truth["total"],
                }
            ],
        )


def export(job, *, ocr=None):
    root, item = job
    path = Path(item["path"])
    if hashlib.sha256(path.read_bytes()).hexdigest() != item["sha"]:
        raise ValueError("Changed source")
    key = hashlib.sha256(json.dumps(item, sort_keys=True, default=str).encode()).hexdigest()
    target = root / "captured" / (key + ".z")
    rec = {k: v for k, v in item.items() if k != "path"}
    rec["chunks"] = {}
    rec["errors"] = {}
    try:
        graph = doctwill.read_layout(
            path,
            ocr=(ocr or "tesseract") if item["format"] in IMAGES else None,
            include_workflows=item["format"] == "xlsm",
        )
        if graph.digest != item["sha"]:
            raise AssertionError("Source mismatch")
        rec["warnings"] = len(graph.warnings)
        for budget in item["sizes"]:
            try:
                plain = graph.chunks(budget, measure=cost, pack_rows=False)
                enriched = graph.chunks(
                    budget, measure=cost, pack_rows=False, graph_aided=True, index_titles=True
                )
                if not enriched:
                    rec["errors"][budget] = "empty"
                chunks = []
                for before, c in zip(plain, enriched, strict=True):
                    if (before.text, before.sources, before.block_ids) != (c.text, c.sources, c.block_ids):
                        raise AssertionError("Primary evidence changed")
                    if cost(c.index_text) > budget or not c.index_text.endswith(c.text) or not c.sources:
                        raise AssertionError("Missing or truncated evidence")
                    # Use only actual inherited section labels in the reader text.
                    # Exclude filename fallbacks, injected answers and neighboring records.
                    scope = [
                        r["title"]
                        for r in c.context_nodes
                        if r["kind"] in ("heading", "sheet", "grid")
                        and r["signal"] != "source"
                        and r.get("title")
                    ]
                    chunks.append(
                        [c.text, c.index_text, scope, [s["handle"] for s in c.sources if s.get("handle")]]
                    )
                rec["chunks"][budget] = chunks
            except (ValueError, doctwill.DocumentError) as exc:
                rec["errors"][budget] = type(exc).__name__ + " " + str(exc)[:90]
    except (OSError, ValueError, doctwill.DocumentError, doctwill.UnsupportedFormatError) as exc:
        rec["errors"]["load"] = type(exc).__name__ + " " + str(exc)[:90]
    target.write_bytes(zlib.compress(json.dumps(rec, ensure_ascii=False).encode(), 1))
    return key, item["file"], rec["errors"]


def capture(root, items, label, jobs):
    (root / "captured").mkdir(exist_ok=True)
    keys = []
    with ProcessPoolExecutor(jobs) as pool:
        for key, name, errors in pool.map(export, [(root, d) for d in items]):
            if errors:
                print("problem", name, str(errors)[:130], flush=True)
            keys.append(key)
            if len(keys) % 50 == 0:
                print("processed", len(keys), flush=True)
    if len(set(keys)) != len(items):
        raise ValueError("duplicate task")
    (root / (label + ".json")).write_text(json.dumps(keys))
    print(len(keys), "files")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--images", action="store_true", help="Add local Tesseract controls")
    a = p.parse_args()
    capture(a.root, list(samples(a.root, images=a.images)), "controlled", a.jobs)
