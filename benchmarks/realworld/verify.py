"""Fail a comparison on missing inputs, material losses or API contract regressions."""

import argparse
import csv
import hashlib
import json
from collections import Counter
from statistics import mean, median

from run import ROOT, files, read_output
from score import lookup


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def index(run, names):
    records = lookup(run)
    count = sum(1 for f in (ROOT / "evidence" / run).glob("results-*.jsonl") for _ in f.open())
    require(set(records) == names and count == len(records), f"Incomplete or duplicate results in {run}")
    for k, row in records.items():
        require(row["status"] in ("ok", "empty", "error"), f"Worker failure in {run} on {k}")
        if row["status"] != "error":
            text = read_output(run, k)
            require(bool(text.strip()) == (row["status"] == "ok"), f"Wrong blank status in {run} on {k}")
            require(
                hashlib.sha256(text.encode()).hexdigest() == row["digest"], f"Wrong digest in {run} on {k}"
            )
    return records


def main():
    p = argparse.ArgumentParser()
    p.add_argument(
        "candidate", help="Prefix used for candidate, candidate-core, candidate-layout and candidate-typed"
    )
    args = p.parse_args()
    run = args.candidate
    manifest = files("all")
    names = {r["file"] for r in manifest}
    require(len(names) == 1000 and sum(r["split"] == "holdout" for r in manifest) == 200, "Invalid split")
    for r in manifest:
        require(
            r["file"] == r["sha256"] + "." + r["ext"]
            and hashlib.sha256((ROOT / "files" / r["file"]).read_bytes()).hexdigest() == r["sha256"],
            "Source file changed",
        )
    base = index("reference010", names)
    native = index(run + "-core", names)
    trial = index(run, names)
    witness = index("witness", names)
    with (ROOT / (run + "-all.csv")).open(encoding="utf-8-sig", newline="") as stream:
        rows = list(csv.DictReader(stream))
    require(len(rows) == len(names) and {r["file"] for r in rows} == names, "Incomplete scores")
    for r in rows:
        k = r["file"]
        require(r["trial_status"] == trial[k]["status"] == native[k]["status"], "Status mismatch on " + k)
        require(
            r["base_status"] == base[k]["status"] and r["ref_status"] == witness[k]["status"],
            "Stale baseline on " + k,
        )
        require(base[k]["status"] != "ok" or trial[k]["status"] == "ok", "Text lost on " + k)
        require(r["material"] == "False", "Material loss on " + k)
    out = {"manifest_sha256": hashlib.sha256((ROOT / "manifest.jsonl").read_bytes()).hexdigest()}
    for label, records in (("base", base), ("candidate", trial), ("witness", witness)):
        out[label] = Counter(r["status"] for r in records.values())
    paired = [r for r in rows if r["base_status"] == r["trial_status"] == "ok"]
    eligible = [r for r in paired if int(r["sample_tokens"]) >= 20]
    out.update(
        paired=len(paired),
        eligible=len(eligible),
        exact=sum(r["exact"] == "True" for r in paired),
        equal_token_counts=sum(float(r["word_agreement"] or 0) == 1.0 for r in paired),
        review=[r["file"] for r in rows if r["low"] == "True"],
    )
    for tag in ("base", "trial"):
        for key in ("coverage", "numeric", "order"):
            col = tag + "_" + key
            vals = [float(r[col]) for r in eligible if r[col]]
            out[col] = mean(vals)
            out[col + "_n"] = len(vals)
        out[tag + "_median_ms"] = median(float(r[tag + "_ms"]) for r in paired)
    for suffix, exts, ref in [
        ("layout", {"pdf", "pptx", "docx", "xlsx"}, "layout010"),
        ("typed", {"xlsx", "xls", "csv"}, "typed010"),
    ]:
        subset = {r["file"] for r in manifest if r["ext"] in exts}
        old = index(ref, subset)
        new = index(run + "-" + suffix, subset)
        out[suffix] = Counter(r["status"] for r in new.values())
        for k, r in new.items():
            require(old[k]["status"] != "ok" or r["status"] == "ok", "New " + suffix + " failure on " + k)
            if suffix == "typed":
                require(
                    (r.get("digest"), r.get("rows"), r.get("error"))
                    == (old[k].get("digest"), old[k].get("rows"), old[k].get("error")),
                    "Typed data changed on " + k,
                )
            else:
                require(
                    r["status"] != "error"
                    and r["max_chunk"] <= 256
                    and r["max_context"] <= 512
                    and not (r["over_budget"] or r["invalid"] or r["cross_boundary"]),
                    "Invalid layout on " + k,
                )
        for key in ["rows"] if suffix == "typed" else ["chunks", "input_estimate"]:
            out[key] = [sum(r.get(key, 0) for r in records.values()) for records in (old, new)]
    for mode in ("list", "zip", "tar.gz"):
        data = json.loads((ROOT / f"{run}-core-batch-{mode}.json").read_text())
        mutations = []
        for r, source in zip(data["records"], manifest, strict=True):
            k = r["file"]
            require(
                k == source["file"] and native[k]["status"] == r["status"],
                "Batch order/status mismatch on " + k,
            )
            if r["digest"] != native[k].get("digest"):
                mutations.append(k)
        require(not mutations, f"Batch digest mismatch for {mode} on {mutations[:5]}")
        out["batch_" + mode] = {"count": len(data["records"]), "changed": mutations}
    (ROOT / (run + "-verification.json")).write_text(json.dumps(out, indent=2))
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
