"""twoheads.py BEFORE AFTER SOURCES : each file read at two heads (first reading, one thread), compared: status, processor
time, peak memory and words. Lists every file with a worse status, a later end, much more memory, or fewer words."""

import glob
import json
import sys

RANK = {
    "ok": 0,
    "partial": 1,
    "unsupported": 2,
    "error": 3,
    "timeout": 4,
    "memory": 4,
    "crash": 4,
    "panic": 4,
}
ENDS = {"timeout", "memory", "crash", "panic"}


def load(folder):
    out = {}
    for f in glob.glob(folder + "/*.jsonl"):
        with open(f) as lines:
            for line in lines:
                r = json.loads(line)
                if r.get("engine") == "doctwill" and r.get("repeat", 0) == 0 and r.get("threads", 1) == 1:
                    out[r["sha"]] = r
    return out


if len(sys.argv) != 4:
    raise SystemExit(__doc__)
before, after = load(sys.argv[1]), load(sys.argv[2])
src = {}
with open(sys.argv[3]) as lines:
    for line in lines:
        s = json.loads(line)
        src[s["sha256"]] = f"{s['project']}/{s['path']}"
worse, later, memory, fewer, ends = [], [], [], [], []
for sha, a in after.items():
    b = before.get(sha)
    if b is None:
        continue
    name = src.get(sha, sha[:12])
    sb, sa = b["status"], a["status"]
    tb, ta = b.get("cpu") or 0.0, a.get("cpu") or 0.0
    mb, ma = (b.get("peak") or 0) / 2**20, (a.get("peak") or 0) / 2**20
    wb, wa = b.get("words") or 0, a.get("words") or 0
    row = f"{name} [{a['format']}] status {sb} -> {sa}, {tb:.2f} -> {ta:.2f} s, {mb:.0f} -> {ma:.0f} MiB, words {wb} -> {wa}"
    if sa in ENDS:
        ends.append(row)
    if RANK.get(sa, 0) > RANK.get(sb, 0):
        worse.append(row)
    if ta > 1.5 * tb and ta - tb > 0.5:
        later.append((ta - tb, row))
    if ma > 1.5 * mb and ma - mb > 50:
        memory.append((ma - mb, row))
    if wa < wb:
        fewer.append((wb - wa, row))
print(
    f"{len(after)} files ({len(set(after) & set(before))} at both heads): end the process {len(ends)}, worse status "
    f"{len(worse)}, later end {len(later)}, much more memory {len(memory)}, fewer words {len(fewer)}"
)
print("\nends (crash, abort, memory, time):")
[print("  " + r) for r in ends]
print("\nworse status:")
[print("  " + r) for r in worse]
print("\nlater end (over 1.5 times and 0.5 s more):")
[print(f"  +{d:.2f} s  {r}") for d, r in sorted(later, reverse=True)]
print("\nmuch more memory (over 1.5 times and 50 MiB more):")
[print(f"  +{d:.0f} MiB  {r}") for d, r in sorted(memory, reverse=True)]
print("\nfewer words:")
[print(f"  -{d}  {r}") for d, r in sorted(fewer, reverse=True)]
