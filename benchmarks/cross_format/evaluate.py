"""Within-format BM25 search with independent, source-bound labels."""

import argparse
import csv
import re
import sys
import unicodedata
from collections import defaultdict
from functools import lru_cache
from pathlib import Path

from capture import BUDGETS, cost
from texts import dataset

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from lexical import rank as lexical_rank


@lru_cache(maxsize=30000)
def normalized(text):
    return " ".join(re.findall(r"[^\W_]+", unicodedata.normalize("NFKC", text).casefold()))


def hit(doc, q, c, with_context):
    identity, body, _, titles, handles = c
    if identity != doc["sha"]:
        return False
    group = doc["group"]
    ans = q["answer"]
    text = normalized(body)
    inherited = normalized("\n".join(titles)) if with_context else ""
    if group == "matched":
        # A number, its field and the nearest recognized scope must agree.
        # A neighboring section or a number mentioned in a formula cannot earn credit alone.
        matches = re.finditer(r"\b" + q["field"].lower() + r" (?:value )?" + ans + r"\b", text)
        for match in matches:
            headers = re.findall(r"\b(?:alder|birch|cedar)\b", inherited + " " + text[: match.start()])
            if headers and headers[-1] == q["scope"].lower():
                return True
        return False
    if group in ("receipts", "retry"):
        return re.search(r"(?<![0-9.,])" + re.escape(ans) + r"(?![0-9])", body) is not None
    if group == "drawings":
        return ans in handles
    if group == "workbooks":
        return bool(
            re.search(r"(?<!\d)" + ans + r"(?!\d)", re.sub(r"(?<=\d),(?=\d{3}\b)", "", body))
            and normalized(q["scope"][0]) in (inherited + " " + text)
            and normalized(q["scope"][1]) in text
        )
    # The anchor and both withheld tokens must occur together in the primary source text.
    return " " + q["q"] + " " + " ".join(ans) + " " in " " + text + " "


def run(bucket, budget):
    questions = [(doc, i, q) for doc in bucket for i, q in enumerate(doc["queries"])]
    if not questions:
        return
    chunks = [(doc["sha"], *c) for doc in bucket for c in doc["chunks"].get(str(budget), [])]
    lengths = {}
    for mode, col in [("plain", 1), ("graph", 1), ("index_titles", 2)]:
        if mode != "graph" and chunks:
            order = list(lexical_rank([c[col] for c in chunks], [q["q"] for _, _, q in questions]))
        elif not chunks:
            order = [[] for _ in questions]
        for (doc, i, q), ranked in zip(questions, order, strict=True):
            used = 0
            found = []
            first = 0
            hits = 0
            limits = {2048: 0, 4096: 0}
            for rank, idx in enumerate(ranked, 1):
                c = chunks[idx]
                token = (mode != "plain", idx)
                if token not in lengths:
                    lengths[token] = cost("\n".join([*c[3], c[1]]) if mode != "plain" else c[1])
                used += lengths[token]
                if rank > 5 and used > 4096:
                    break
                good = hit(doc, q, c, mode != "plain")
                if rank <= 5:
                    found.append(good)
                if rank == 1:
                    first = int(good)
                if good:
                    for cap in limits:
                        if used <= cap:
                            limits[cap] = 1
                if used <= 2048:
                    hits += 1
            yield (
                doc["group"],
                doc["format"],
                budget,
                mode,
                doc["sha"],
                i,
                len(chunks),
                first,
                int(any(found)),
                limits[2048],
                limits[4096],
                hits,
            )


def save(path, fields, rows):
    with path.open("w") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(fields.split())
        w.writerows(rows)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("dest", type=Path)
    a = p.parse_args()
    a.dest.mkdir(exist_ok=True, parents=True)
    docs = list(dataset(a.root))
    rows = []
    buckets = defaultdict(list)
    files = []
    for doc in docs:
        g = doc["group"]
        buckets[g, doc["format"], doc["sha"] if g in ("drawings", "workbooks") else None].append(doc)
        for budget in BUDGETS:
            cs = doc["chunks"].get(str(budget), [])
            errors = doc["errors"]
            files.append(
                (
                    g,
                    doc["format"],
                    doc["sha"],
                    budget,
                    len(doc["queries"]),
                    len(cs),
                    sum(bool(c[2]) for c in cs),
                    sum(c[0] != c[1] for c in cs),
                    errors.get("load", errors.get(str(budget), "")),
                )
            )
    save(a.dest / "coverage.csv", "group format sha budget probes chunks titled prefixed error", files)
    for batch in buckets.values():
        for budget in BUDGETS:
            rows.extend(run(batch, budget))
    if len(rows) != sum(len(doc["queries"]) for doc in docs) * len(BUDGETS) * 3:
        raise ValueError("A probe was dropped")
    save(
        a.dest / "scores.csv",
        "group format budget mode sha qid pool top1 top5 cap2048 cap4096 chunks2048",
        rows,
    )
    by = defaultdict(list)
    for r in rows:
        by[r[:4]].append(r)
    totals = []
    for key, ls in sorted(by.items()):
        base = by[(*key[:3], "plain")]
        if [r[4:6] for r in ls] != [r[4:6] for r in base]:
            raise ValueError("Unpaired results")
        totals.append(
            (
                *key,
                len(ls),
                *(sum(r[i] for r in ls) for i in (7, 8, 9, 10)),
                sum(r[8] > b[8] for r, b in zip(ls, base, strict=True)),
                sum(r[8] < b[8] for r, b in zip(ls, base, strict=True)),
            )
        )
    save(
        a.dest / "summary.csv", "group format budget mode probes top1 top5 cap2048 cap4096 won5 lost5", totals
    )
    print(len(docs), "documents captured inputs", len(rows), "paired scores")


if __name__ == "__main__":
    main()
