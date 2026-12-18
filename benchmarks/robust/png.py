"""png.py ENV ROOT [--dpi 72] [--jobs 24] : to_png of the reader of ENV over the damaged copies of PDF files and
pictures in ROOT/damaged, each against its intact copy. A page that cannot be drawn whole must be an error, never a
PNG without a word.

Each copy runs in a child process of its own (120 s of processor time, 4 GiB of address space, no core file) that
calls doctwill.to_png on it and keeps only the digests of the PNG files. Files of known.json and concatenated copies
(which hold a second file) are left out. Each intact copy is drawn twice, to see that the same bytes give the same
pictures. A damaged copy then gives an error (it says so), PANIC, an end (signal or time), the same pictures as its
intact copy, fewer or more pages, or another picture of a page, each with a Python warning during the call (warned)
or without a word: then the caller gets PNG files and nothing that says they are not the file's pages drawn whole. Changed,
noisy or zeroed bytes may draw another picture that is whole; a cut copy cannot. Prints the counts per kind of damage
and the copies without a word, by digest. Holds no picture.
"""

import argparse
import json
import re
import resource
import subprocess
import sys
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PICTURES = {"pdf", "png", "jpg", "jpeg", "gif", "tif", "tiff", "bmp", "webp"}
CHILD = r"""
import hashlib, json, os, sys, tempfile, warnings
import doctwill
path, ext, dpi = sys.argv[1], sys.argv[2], int(sys.argv[3])
work = tempfile.TemporaryDirectory(prefix="png.")
target = os.path.join(work.name, "input." + ext)
with open(target, "wb") as f, open(path, "rb") as g:
    f.write(g.read())
with warnings.catch_warnings(record=True) as caught:
    warnings.simplefilter("always")
    try:
        got = doctwill.to_png(target, dpi=dpi)
        out = {"pages": [hashlib.sha256(p).hexdigest()[:16] for p in got],
               "png": all(p[:8] == b"\x89PNG\r\n\x1a\n" for p in got)}
    except Exception as e:
        out = {"error": type(e).__name__, "message": str(e).replace("\n", " ")[:120]}
    except BaseException as e:
        out = {"panic": type(e).__name__ + ": " + str(e).replace("\n", " ")[:120]}
out["warnings"] = [w.category.__name__ + ": " + str(w.message).replace("\n", " ")[:100] for w in caught][:5]
print(json.dumps(out), flush=True)
work.cleanup()
"""


def limits():
    resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))
    resource.setrlimit(resource.RLIMIT_CPU, (120, 125))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def draw(python, path, ext, dpi):
    try:
        r = subprocess.run(
            [python, "-I", "-c", CHILD, str(path), ext, str(dpi)],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=400,
            preexec_fn=limits,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return {"end": "over 400 s"}
    line = next((x for x in r.stdout.splitlines() if x.startswith("{")), None)
    if line:
        return json.loads(line)
    said = next((x for x in r.stderr.splitlines() if x.strip() and not x.startswith(" ")), "")
    return {
        "end": (f"signal {-r.returncode}" if r.returncode < 0 else f"exit {r.returncode}") + f" {said[:80]}"
    }


def verdict(copy, intact):
    if "panic" in copy:
        return "PANIC"
    if "end" in copy:
        return "ended"
    if "error" in copy:
        return "error"
    if not copy["png"]:
        return "not PNG"
    a, b = copy["pages"], intact["pages"]
    if a == b:
        return "same"
    v = "fewer pages" if len(a) < len(b) else "more pages" if len(a) > len(b) else "another picture"
    return v + (", warned" if copy.get("warnings") else "")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("env", type=Path)
    p.add_argument("root", type=Path)
    p.add_argument("--dpi", type=int, default=72)
    p.add_argument("--jobs", type=int, default=24)
    args = p.parse_args()
    python = str(args.env / "bin/python")
    known = set(json.loads((args.root / "foreign/known.json").read_text()))
    cases = [json.loads(x) for x in (args.root / "damaged/cases.jsonl").read_text().splitlines()]
    cases = [
        c for c in cases if c["format"] in PICTURES and c["doc"] not in known and c["kind"] != "concatenated"
    ]
    good = {c["doc"]: c for c in cases if c["kind"] == "good"}
    jobs = [(c, 0) for c in cases] + [(c, 1) for c in good.values()]
    files = args.root / "damaged/cache"
    with ThreadPoolExecutor(args.jobs) as pool:
        drawn = list(pool.map(lambda j: draw(python, files / j[0]["sha"], j[0]["ext"], args.dpi), jobs))
    got, again = {}, {}
    for (c, second), d in zip(jobs, drawn):
        (again if second else got)[c["doc"], c["kind"]] = d
    steady = sum(got[doc, "good"] == again[doc, "good"] for doc in good if "pages" in got[doc, "good"])
    usable = [doc for doc in good if "pages" in got[doc, "good"]]
    print(
        f"{len(cases) - len(good)} damaged copies of {len(good)} files ({', '.join(sorted({c['format'] for c in cases}))}),"
        f" at {args.dpi} dpi; intact copies drawn: {len(usable)}, the same pictures twice: {steady}"
    )
    states = (
        "error",
        "same",
        "another picture",
        "another picture, warned",
        "fewer pages",
        "fewer pages, warned",
        "more pages",
        "more pages, warned",
        "not PNG",
        "ended",
        "PANIC",
    )
    table, quiet, warned = defaultdict(Counter), [], Counter()
    for c in cases:
        if c["kind"] == "good" or c["doc"] not in usable:
            continue
        intact, copy = got[c["doc"], "good"], got[c["doc"], c["kind"]]
        v = verdict(copy, intact)
        table[c["kind"]][v] += 1
        if v in ("another picture", "fewer pages", "more pages", "not PNG"):
            pages = copy.get("pages", [])
            differ = sum(x != y for x, y in zip(pages, intact["pages"]))
            quiet.append((c["kind"], c["doc"][:8], len(intact["pages"]), len(pages), differ))
        for w in copy.get("warnings", []) if v.endswith("warned") else []:
            warned[w.split(":")[0] + ":" + re.sub(r"\d+", "N", w.split(":", 1)[1])[:70]] += 1
        if v in ("PANIC", "ended"):
            print(f"  {c['doc'][:8]} {c['kind']:14} {v}: {copy.get('panic') or copy.get('end')}")
    print("\nstates: " + "; ".join(f"{i + 1} {s}" for i, s in enumerate(states)))
    print(f"{'damage':16} copies " + " ".join(f"{i + 1:>5}" for i in range(len(states))))
    for kind in sorted(table):
        print(f"{kind:16} {table[kind].total():6} " + " ".join(f"{table[kind][s]:5}" for s in states))
    all_ = sum(table.values(), Counter())
    print(f"{'all':16} {all_.total():6} " + " ".join(f"{all_[s]:5}" for s in states))
    print("\nwarnings of the copies that are warned:", *[f"\n  {n:4} {w}" for w, n in warned.most_common(6)])
    print("\nwithout a word (damage, file, pages intact -> now, pages that differ):")
    for row in sorted(quiet):
        print(f"  {row[0]:16} {row[1]} {row[2]:4} -> {row[3]:4} {row[4]:4}")
    errors = Counter(
        f"{d.get('error')}: {d.get('message', '')[:70]}"
        for (doc, kind), d in got.items()
        if kind != "good" and "error" in d and doc in usable
    )
    print("\nerrors:", *[f"\n  {n:4} {m}" for m, n in errors.most_common(8)])
    return 0


if __name__ == "__main__":
    sys.exit(main())
