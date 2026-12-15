"""Export the current release's layout chunks or an isolated experimental projection."""

import argparse
import json
import zlib
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
from pathlib import Path

from corpus import ROOT, rows, sha

DEFAULT_BUDGET = 256


@lru_cache(maxsize=1)
def encoder():
    import tiktoken

    return tiktoken.get_encoding("o200k_base")


def measure(text):
    return len(encoder().encode_ordinary(text))


@lru_cache(maxsize=1)
def decisions():
    return {r["sha256"]: r for r in rows(ROOT / "results/decisions.jsonl")}


def export(job):
    from doctwill.layout import Block, DocumentGraph

    root, r, mode, budget = job
    name = Path(r["file"]).stem
    payload = json.loads(zlib.decompress((root / "graphs" / (name + ".z")).read_bytes()))
    data = payload["graph"]
    data["blocks"] = [Block(**item) for item in data["blocks"]]
    g = DocumentGraph(**data)
    assert g.digest == r["sha256"]
    info = {
        "pages": payload["pages"],
        "bookmarks": len(payload["toc"]),
        "headings": sum(b.kind == "heading" for b in g.blocks),
    }
    if mode == "rules":
        from projection import project

        g, outline = project(g, payload["toc"], mode)
        info["outline"] = outline
    if mode in ("guided", "hydrogen", "path", "selective", "external", "live", "context", "reviewed_context"):
        selected = None
        if mode in ("hydrogen", "external", "live", "reviewed_context"):
            if mode == "live":
                review = json.loads((root / "reviews" / (g.digest + ".json")).read_text())
            else:
                review = decisions()[g.digest]
            if review["sha256"] != g.digest:
                raise ValueError("wrong file")
            candidates = [[v["position"], v["page"], v["title"]] for v in g.outline_candidates()]
            if review["candidates_sha256"] != sha(
                json.dumps(candidates, ensure_ascii=False, separators=(",", ":")).encode()
            ):
                raise ValueError("Candidate title sequence changed. Cannot use this review.")
            if not all(type(i) is int and 0 <= i < len(g.blocks) for i, _ in review["positions"]):
                raise ValueError("Invalid source position")
            selected = [{"id": g.blocks[i].id, "level": n} for i, n in review["positions"]]
        chunks = g.chunks(
            budget,
            measure=measure,
            pack_rows=False,
            graph_aided=True,
            headings=selected,
            index_titles=mode not in {"context", "reviewed_context"},
        )
        info["outline"] = g.outline(headings=selected)
        if mode in {"selective", "external"}:
            plain = g.chunks(budget, measure=measure, pack_rows=False, graph_aided=True, headings=selected)
            for source, augmented in zip(plain, chunks, strict=True):
                if source.index_text != source.text or source.context_nodes != augmented.context_nodes:
                    raise ValueError("Evidence-only mode disagrees with the title projection")
    else:
        chunks = g.chunks(budget, measure=measure, pack_rows=False)
    saved = []
    for c in chunks:
        pages = sorted({s["page"] for s in c.sources})
        count = measure(c.text)
        if count > budget or not pages or not c.text.strip() or pages[0] < 1 or pages[-1] > payload["pages"]:
            raise ValueError((name, c.index, count, pages))
        structurals = [v for v in c.block_ids if not v.startswith(g.digest + ":b")]
        if structurals:
            raise ValueError("Invalid primary evidence")
        from projection import compact, early_prefix

        index = getattr(c, "index_text", c.text)
        if mode == "compact":
            cleaned = compact(c.text)
            index = cleaned if measure(cleaned) <= budget else c.text
        if mode in ("guided", "path", "hydrogen"):
            index = early_prefix(c, budget, measure, mode == "guided")
        if measure(index) > budget:
            raise ValueError("Index overflow")
        saved.append(
            {
                "text": c.text,
                "index_text": index,
                "pages": pages,
                "cost": count,
                "inherited": [
                    n["title"]
                    for n in getattr(c, "context_nodes", ())
                    if n["kind"] == "heading" and n["signal"] != "source"
                ],
                "blocks": [v.removeprefix(g.digest + ":") for v in c.block_ids],
            }
        )
    info["chunks"] = saved
    info["prefixed"] = sum(c["index_text"] != c["text"] for c in saved)
    info["max_context_tokens"] = max(measure("\n".join([*c["inherited"], c["text"]])) for c in saved)
    info["budget"] = budget
    (root / mode / (name + ".z")).write_bytes(zlib.compress(json.dumps(info, ensure_ascii=False).encode(), 1))
    return name, len(saved)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument(
        "mode",
        choices=[
            "baseline",
            "context",
            "reviewed_context",
            "rules",
            "compact",
            "guided",
            "path",
            "hydrogen",
            "selective",
            "external",
            "live",
        ],
    )
    p.add_argument("--split", choices=["all", "dev", "test", "tw"], default="all")
    p.add_argument("--budget", type=int, default=DEFAULT_BUDGET, help="Index tokens per primary chunk")
    p.add_argument("--jobs", type=int, default=4)
    args = p.parse_args()
    (args.root / args.mode).mkdir(parents=True, exist_ok=True)
    cases = [
        r for r in rows(ROOT / "manifest.jsonl") if r["split"] != "qa" and args.split in ("all", r["split"])
    ]
    with ProcessPoolExecutor(args.jobs) as pool:
        res = list(pool.map(export, [(args.root, r, args.mode, args.budget) for r in cases]))
    print(args.mode, len(res), "documents", sum(n for _, n in res), "chunks")


if __name__ == "__main__":
    main()
