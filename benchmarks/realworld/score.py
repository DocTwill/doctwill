"""Compare input-derived evidence with both renderers. Byte equality is separate from text recall."""

import argparse
import csv
import html
import json
import re
import statistics
import unicodedata
from collections import Counter

from run import ROOT, files, read_output

# Parse Markdown syntax, without deleting literal text inside HTML tables.
TAGS = re.compile(
    r"</?(?:table|thead|tbody|th|tr|td|br|div|span|p|img|a|sup|sub|u|mark|b|strong|i|em|h[1-6])\b[^>]{0,800}>"
    r"|<!--.{0,20000}?-->",
    re.IGNORECASE | re.DOTALL,
)
TAGS_032 = re.compile(  # as 0.3.2 and the versions before it were counted (rule 16 of claims/CONDITIONS-040.md)
    r"</?(?:table|thead|tbody|th|tr|td|br|div|span|p|img|a|sup|b|strong|i|em|h[1-6])\b[^>]{0,800}>|<!--.{0,500}?-->",
    re.IGNORECASE,
)
TOKENS = re.compile(
    r"[0-9]+|[\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]|[^\W\d_\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]+",
    re.UNICODE,
)


def tokens(text, markup, tags=TAGS):
    if markup:
        text = html.unescape(tags.sub(" ", text))
    text = unicodedata.normalize("NFKC", text).casefold()
    text = re.sub(r"(?<=\d),(?=\d{3}\b)", "", text)
    return TOKENS.findall(text)


def lookup(run):
    if not run:
        return {}
    return {
        r["file"]: r
        for p in (ROOT / "evidence" / run).glob("results-*.jsonl")
        for r in map(json.loads, p.open())
    }


def content(d, run):
    if d.get("status") == "ok":
        return read_output(run, d["file"])
    return ""


def ratio(a, b):
    return round(a / b, 6) if b else None


def overlap(counter, values):
    return sum(min(v, values[k]) for k, v in counter.items())


def features(words):
    # Sample contiguous in-order triples from the source. Duplicates are retained.
    step = max(1, len(words) // 12000)
    return Counter((words[i], words[i + 1], words[i + 2]) for i in range(0, len(words) - 2, step))


def score(row, ref, base, native, runs):
    raw = tokens(content(ref, runs[0]), False)
    a = Counter(raw)
    count = len(raw)
    grams = features(raw)
    nums = Counter({k: v for k, v in a.items() if k.isascii() and k.isdigit() and len(k) > 1})
    info = {
        k: row[k]
        for k in ("file", "split", "ext", "collection", "bytes", "publisher", "title", "source", "url")
    }
    info.update(ref_status=ref.get("status", "pending"), sample_tokens=count, numbers=sum(nums.values()))
    before = None
    for tag, d, run in (("base", base, runs[1]), ("trial", native, runs[2])):
        words = tokens(content(d, run), True)
        c = Counter(words)
        keep = overlap(a, c)
        trigrams = Counter(g for g in zip(words, words[1:], words[2:]) if g in grams)
        info.update(
            {
                tag + "_" + k: v
                for k, v in {
                    "status": d.get("status", "pending"),
                    "error": d.get("error", ""),
                    "ms": d.get("ms"),
                    "chars": d.get("chars", 0),
                    "tables": d.get("tables"),
                    "warnings": d.get("warnings", 0),
                    "coverage": ratio(keep, count),
                    "order": ratio(overlap(grams, trigrams), sum(grams.values())),
                    "numeric": ratio(overlap(nums, c), sum(nums.values())),
                    "missing": count - keep,
                    "pages": d.get("pages"),
                }.items()
            }
        )
        if tag == "base":
            before = c
        else:
            info["novel_losses"] = sum(((a & before) - c).values())
            info["extra_vs_base"] = sum(((a & c) - before).values())
            info["word_agreement"] = ratio(overlap(before, c), max(sum(before.values()), len(words)))
    info["exact"] = bool(
        base.get("digest") and base["digest"] == native.get("digest") and native["status"] == "ok"
    )
    if count:
        info["delta"] = round(info["trial_coverage"] - info["base_coverage"], 6)
        info["material"] = bool(info["delta"] <= -0.03 and info["novel_losses"] >= 3)
        info["low"] = bool(info["trial_coverage"] < 0.9 and count >= 20)
    else:
        info.update(delta=None, material=False, low=False)
    if base.get("status") == "ok" and native.get("status") != "ok":
        info["material"] = True
    return info


def summarize(rows):
    def pct(nums):
        values = [x for x in nums if x is not None]
        return round(statistics.mean(values) * 100, 2) if values else None

    print(
        "ext n ok(base/new) witnesses cov(base/new) order(base/new) numeric(base/new) losses low byte_eq p50_ms(base/new)"
    )
    for ext in ["ALL", *sorted({r["ext"] for r in rows})]:
        group = [r for r in rows if ext == "ALL" or r["ext"] == ext]
        evidence = [r for r in group if r["sample_tokens"] >= 20]
        timegroup = [
            r
            for r in group
            if r["base_status"] == r["trial_status"] == "ok" and r["base_ms"] and r["trial_ms"]
        ]
        print(
            ext,
            len(group),
            *[sum(r[tag + "_status"] == "ok" for r in group) for tag in ("base", "trial")],
            len(evidence),
            *[
                pct(r[t + "_" + f] for r in evidence)
                for f in ("coverage", "order", "numeric")
                for t in ("base", "trial")
            ],
            *[sum(r[f] for r in group) for f in ("material", "low", "exact")],
            *[
                round(statistics.median(r[t + "_ms"] for r in timegroup), 2) if timegroup else "-"
                for t in ("base", "trial")
            ],
        )


def safe_cell(value):
    # The manifest includes remote titles. Keep them literal in spreadsheet applications.
    if isinstance(value, str) and value.lstrip().startswith(("=", "+", "-", "@")):
        return "'" + value
    return value


def main():
    p = argparse.ArgumentParser()
    p.add_argument("candidate")
    p.add_argument("--base", default="reference010")
    p.add_argument("--reference", default="witness")
    p.add_argument("--split", choices=("development", "holdout", "all"), default="development")
    p.add_argument("--partial", action="store_true")
    args = p.parse_args()
    runs = [args.reference, args.base, args.candidate]
    indexes = list(map(lookup, runs))
    dest = ROOT / (args.candidate + "-" + args.split + ".csv")
    results = []
    for row in files(args.split):
        records = [index.get(row["file"], {}) for index in indexes]
        if not all(records):
            if not args.partial:
                raise ValueError("Missing run for " + row["file"])
            if not records[0] or not records[2]:
                continue
        results.append(score(row, *records, runs))
    with dest.open("w", newline="", encoding="utf-8-sig") as stream:
        writer = csv.DictWriter(stream, fieldnames=results[0].keys())
        writer.writeheader()
        for result in results:
            writer.writerow({k: safe_cell(v) for k, v in result.items()})
    summarize(results)


if __name__ == "__main__":
    main()
