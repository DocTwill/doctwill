"""The numbers of the run on all public files (rule 13 of ../claims/CONDITIONS-032.md and CONDITIONS-033.md), counted
from its rows.

python evaluate.py numbers FOLDER [--tika FOLDER_2] [--sample] [--before] [--out FILE]
    Prints how many times as long as DocTwill each other reader took, with its interval; FILE gets every table, ratio,
    interval and memory number as JSON. --sample takes only the 12 blocks that hold the 2,000 files timed before. Where
    DocTwill's release before was timed in the same blocks (readers doctwill-before and doctwill-ingest-before), it stands
    in no table, only beside the new release in the pairs `doctwill|doctwill-before` and
    `doctwill-ingest|doctwill-ingest-before`; --before gives every number with that release in DocTwill's place.
    FOLDER holds
      rows-FORMAT.csv.gz  one line for each file and reader: the block, the number of the file in its block, the half,
                          the reader, how it ended (ok: the file gave text), milliseconds, milliseconds of processor
                          time, the highest memory in MiB, characters, which attempt counts, and whether other work ran
                          beside it. The files have no names here, so that nobody can tell from the rows which files
                          belong to the closed half.
      blocks.csv          one line for each block: its format, its files, the machine, begin and end, order of readers
      processes.csv       one line for each process that was started: its warm-up and its first document
    --tika: Tika 4.3.0 in the place of 3.3.1 (rule 24 of ../claims/CONDITIONS-040.md). It was timed a day later, in the same
    blocks and on the same kind of machine, beside load() and ingest(). FOLDER_2 holds that second run; its files have
    the numbers that they have in FOLDER. Tika against DocTwill, and Tika's two outputs against each other, are counted
    within the second run. Where the seconds of all readers stand side by side, those of Tika are brought to the scale of
    the first run: times the seconds that load() took for the block in the first run, over those that it took in the
    second. `seconds_measured` keeps the sums as they were measured, and `second_run` says how far load() and ingest()
    repeated their times. Tika's plain text stands beside its Markdown as a reader of its own, `tika-text`. The files that
    FOLDER_2 does not hold (218 that our lists leave out, for private data above all) count for no reader.
python evaluate.py merge RUN FOLDER [--numbers-of RUN_1]
    How FOLDER is made from what the timing machines sent, RUN/results/BLOCK@MACHINE.jsonl.gz. RUN also holds
    blocks-plan.json (from cut.py), facts.jsonl (for each file the readers that did not finish it before), opened.txt
    (files of the open half whatever their last digit) and withdrawn.txt (files that were left out of the set after
    the fetch; that list is not published). Of a block that was read twice, the try that began first counts.
    RUN/rows keeps the same lines with the names of the files. --numbers-of: the files keep the numbers of an earlier run.

Needs numpy."""

import argparse
import collections
import concurrent.futures as cf
import csv
import gzip
import hashlib
import io
import json
import multiprocessing
import statistics as st
import sys
import time
from pathlib import Path

import numpy as np

READERS = ("doctwill", "doctwill-ingest", "tika", "xberg", "markitdown", "docling", "pymupdf4llm")
# the two ways of reading of DocTwill's release before (as in cut.py)
BEFORE = {"doctwill": "doctwill-before", "doctwill-ingest": "doctwill-ingest-before"}
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm", "doc", "xls", "ppt", "dwg", "dxf")
FIVE, OFFICE = FORMATS[:5], FORMATS[:8]
# the readers that take no file of a format (as in cut.py)
NOT = {
    **{f: {"pymupdf4llm"} for f in ("docx", "pptx", "xlsx", "xlsm", "xls")},
    **{f: {"pymupdf4llm", "markitdown"} for f in ("doc", "ppt")},
    "dxf": {"pymupdf4llm", "docling"},
    "dwg": {"pymupdf4llm", "docling", "markitdown", "xberg"},
}
WAYS = {f: tuple(e for e in READERS if e not in NOT.get(f, ())) for f in FORMATS}
TIMED = {f: (*WAYS[f], *BEFORE.values()) for f in FORMATS}
# the readers in the table of a format: those that take it, without Tika for drawings, because it gives no text on most
# of them and a table counts only the files from which every reader in it got text
TABLE = {f: tuple(e for e in WAYS[f] if not (e == "tika" and f in ("dwg", "dxf"))) for f in FORMATS}
# The second run (--tika): the plain text of Tika, and the columns that hold what this run measured itself; the columns
# `tika` and `tika-text` then hold Tika's times on the scale of the first run.
PLAIN = "tika-text"
SECOND = {e: f"{e}, second run" for e in ("doctwill", "doctwill-ingest", "tika", PLAIN)}
GROUPS = {**{f: (f,) for f in FORMATS}, "five": FIVE, "office": OFFICE, "all": FORMATS}
DRAWS, SEED = 10_000, 20261222
ROW = (
    "block",
    "number",
    "half",
    "reader",
    "end",
    "ms",
    "cpu_ms",
    "peak_mib",
    "characters",
    "attempt",
    "disturbed",
)
BLOCK = ("block", "format", "sample", "files_open", "files_closed", "machine", "began", "ended", "order")
PROCESS = (
    "block",
    "reader",
    "version",
    "process",
    "ready_ms",
    "first_document_ms",
    "warm_up_files",
    "warm_up_without_text",
    "warm_up_ms",
    "warm_up_dropped",
)
NAMED = (
    "file",
    "format",
    "bytes",
    "engine",
    "status",
    "ms",
    "cpu_ms",
    "peak_mib",
    "children_peak_mib",
    "attempt",
)


def lists(second):
    """The readers, those of each format, the columns and the readers in the tables; with a second run also Tika's plain
    text beside its Markdown, and the columns of that run"""

    def both(names):
        return tuple(x for e in names for x in ((e, PLAIN) if e == "tika" else (e,)))

    if not second:
        return {"readers": READERS, "ways": WAYS, "timed": TIMED, "table": TABLE, "second": False}
    ways = {f: both(v) for f, v in WAYS.items()}
    return {
        "readers": both(READERS),
        "ways": ways,
        "timed": {f: (*v, *BEFORE.values(), *SECOND.values()) for f, v in ways.items()},
        "table": {f: both(v) for f, v in TABLE.items()},
        "second": True,
    }


USED = lists(False)  # set by numbers()


def attempt_that_counts(rows):
    """As latest() of run.py: the last attempt not timed beside other work, else the last one."""
    best = None
    for r in rows:
        if (
            best is None
            or (not r.get("disturbed") or best.get("disturbed"))
            and r["attempt"] >= best["attempt"]
        ):
            best = r
    return best


def table_file(path, head, rows):
    """A CSV, packed when its name ends in .gz; the same rows always give the same bytes."""
    text = io.StringIO()
    out = csv.writer(text, lineterminator="\n")
    out.writerow(head)
    out.writerows(rows)
    data = text.getvalue().encode()
    path.write_bytes(gzip.compress(data, 9, mtime=0) if path.suffix == ".gz" else data)


def first_tries(run):
    """block -> the results of the try that began first"""
    tries = collections.defaultdict(list)
    for p in sorted((run / "results").glob("[sb]-*.jsonl.gz")):
        with gzip.open(p, "rt") as f:
            tries[p.name.split("@")[0]].append((json.loads(f.readline())["began"], p))
    return {b: min(found)[1] for b, found in sorted(tries.items())}, sum(len(v) > 1 for v in tries.values())


def numbers_of(run):
    """(block, file) -> the number of the file in the rows that merge() made of that run"""
    found, last = {}, collections.Counter()
    for f in FORMATS:
        with (run / f"rows/rows-{f}.jsonl").open() as rows:
            for r in map(json.loads, rows):
                key = r["block"], r["file"].split(".")[0]
                if key not in found:
                    last[r["block"]] += 1
                    found[key] = last[r["block"]]
    return found


def merge(run, folder, earlier=None):
    has = numbers_of(earlier) if earlier else None
    gone = set((run / "withdrawn.txt").read_text().split())
    opened = {x for x in (run / "opened.txt").read_text().split("\n") if x and not x.startswith("#")}
    facts = {r["sha256"]: r for r in map(json.loads, (run / "facts.jsonl").open())}
    plan = json.loads((run / "blocks-plan.json").read_text())
    chosen, twice = first_tries(run)
    count, seen = (
        collections.Counter({"blocks read twice": twice}),
        {e: set() for e in (*READERS, PLAIN, *BEFORE.values())},
    )
    named = {f: [] for f in FORMATS}
    public = {f: [] for f in FORMATS}
    heads, starts, processes = {}, [], []

    def half(sha):
        return "open" if sha in opened or sha[-1] in "01234567" else "closed"

    for b, path in chosen.items():
        rows = collections.defaultdict(list)
        with gzip.open(path, "rt") as f:
            for r in map(json.loads, f):
                if r["kind"] == "block":
                    heads[b] = {**r, "instance": path.name.split("@")[1].split(".")[0]}
                elif r["kind"] == "reader":
                    starts.append(r)
                    for i, s in enumerate(r["starts"], 1):
                        warm = (len(s["warmup"]), s["warmup_not_ok"], s["warm_wall_ms"])
                        dropped = len(r.get("warm_dropped") or ()) if i == 1 else 0
                        line = (s["version"], i, s["ready_wall_ms"], s["first_doc_wall_ms"], *warm, dropped)
                        processes.append((b, r["engine"], *line))
                else:
                    rows[r["file"], r["engine"]].append(r)
        files = collections.defaultdict(dict)
        for (name, engine), found in rows.items():
            sha, r = name.split(".")[0], attempt_that_counts(found)
            assert facts[sha]["format"] == r["format"] and engine not in facts[sha]["skip"]
            assert sha not in seen[engine], "a file twice"
            seen[engine].add(sha)
            if sha in gone:
                count["rows of files left out of the set"] += 1
                continue
            files[sha][engine] = r
            count["rows"] += 1
            count["disturbed in the end"] += bool(r.get("disturbed"))
            count["timed again"] += r["attempt"] > 1
        fmt = plan[b]["format"]
        # the number of a file is its place by the time of load(), so that it says nothing about its name
        by_time = sorted(files, key=lambda s: (files[s].get("doctwill", {}).get("ms") or 0, s))
        numbered = sorted((has[b, s], s) for s in files) if has else enumerate(by_time, 1)
        for number, sha in numbered:
            for engine in (*TIMED[fmt], PLAIN):
                if not (r := files[sha].get(engine)):
                    continue
                more = {k: r.get(k) for k in (*NAMED, "disturbed", "chars")}
                named[fmt].append({"block": b, "half": half(sha), **more})
                times = [r["ms"], r.get("cpu_ms"), r.get("peak_mib"), r.get("chars")]
                tail = (*times, r["attempt"], int(bool(r.get("disturbed"))))
                public[fmt].append((b, number, half(sha), engine, r["status"], *tail))
    # what must have been read: every file of a block that is there, by every reader of the block that finished it before
    missing = 0
    for b in heads:
        for sha in (n.split(".")[0] for n in plan[b]["files"]):
            ways = [e for e in plan[b]["order"] if e not in facts[sha]["skip"]]
            missing += sum(sha not in seen[e] for e in ways)
    folder.mkdir(parents=True, exist_ok=True)
    (run / "rows").mkdir(exist_ok=True)
    for f in FORMATS:
        (run / f"rows/rows-{f}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in named[f]))
        table_file(folder / f"rows-{f}.csv.gz", ROW, public[f])
    first = {}  # machines are numbered in the order of their first block
    for b in sorted(heads, key=lambda b: heads[b]["began"]):
        first.setdefault(heads[b]["instance"], f"M{len(first) + 1:03d}")
    lines = []
    for b, v in sorted(plan.items()):
        halves = collections.Counter(half(n.split(".")[0]) for n in v["files"] if n.split(".")[0] not in gone)
        line = (b, v["format"], int(v["sample"]), halves["open"], halves["closed"])
        if h := heads.get(b):
            at = [time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(h[k])) for k in ("began", "ended")]
            lines.append((*line, first[h["instance"]], *at, " ".join(h["order"])))
        else:
            lines.append((*line, "", "", "", ""))
    table_file(folder / "blocks.csv", BLOCK, lines)
    table_file(folder / "processes.csv", PROCESS, processes)
    with gzip.open(run / "starts.json.gz", "wt") as f:
        json.dump(starts, f)
    kinds = {k: {json.dumps(h.get(k), sort_keys=True) for h in heads.values()} for k in ("machine", "builds")}
    settings = {k: {h.get(k) for h in heads.values()} for k in ("type", "timeout_s", "memory_version")}
    print("kinds of machine", len(kinds["machine"]), "builds", len(kinds["builds"]), settings)
    print(
        f"{len(heads)} of {len(plan)} blocks from {len(first)} machines; {dict(count)}; missing rows {missing}"
    )
    if missing:
        raise SystemExit("rows are missing")


def read_table(path):
    with (gzip.open if path.suffix == ".gz" else open)(path, "rt", newline="") as f:
        yield from csv.DictReader(f)


def in_place(rows, before):
    """The rows as they are; with `before`, those of DocTwill's release before under the names of the new release, whose
    own rows are left out"""
    names = {old: new for new, old in BEFORE.items()}
    for r in rows:
        if before and r["reader"] in BEFORE:
            continue
        yield {**r, "reader": names.get(r["reader"], r["reader"])} if before else r


def load(folder, fmt, sample, before=False, second=None):
    """One format as arrays, file x reader: milliseconds, processor time, memory, characters, ok, tried; block and half
    of each file; the ends. With the folder of a second run Tika comes from there, and only its files count."""
    index, block, half, rows = {}, [], [], []
    status = collections.defaultdict(collections.Counter)
    again = list(read_table(second / f"rows-{fmt}.csv.gz")) if second else []
    there = {(r["block"], r["number"]) for r in again}
    for r in in_place(read_table(folder / f"rows-{fmt}.csv.gz"), before):
        if sample and not r["block"].startswith("s-") or second and (r["block"], r["number"]) not in there:
            continue
        i = index.setdefault((r["block"], r["number"]), len(index))
        if i == len(block):
            block.append(r["block"])
            half.append(r["half"])
        if second and r["reader"] == "tika":
            continue
        rows.append((i, column(fmt, r["reader"]), r))
        status[r["reader"], r["half"]][r["end"]] += 1
    for r in again:
        if sample and not r["block"].startswith("s-"):
            continue
        i = index[r["block"], r["number"]]  # the numbers are those of the first run
        assert half[i] == r["half"], "the second run has other numbers for its files"
        rows.append((i, column(fmt, SECOND[r["reader"]]), r))
        if r["reader"] in ("tika", PLAIN):
            status[r["reader"], r["half"]][r["end"]] += 1
    shape = len(index), len(USED["timed"][fmt])
    a = {k: np.full(shape, np.nan) for k in ("ms", "cpu_ms", "peak_mib", "characters")}
    ok, tried = np.zeros(shape, bool), np.zeros(shape, bool)
    for i, j, r in rows:
        tried[i, j] = True
        ok[i, j] = r["end"] == "ok"
        for k, values in a.items():
            if r[k]:
                values[i, j] = float(r[k])
    names = sorted(set(block))
    at = {b: i for i, b in enumerate(names)}
    own = {"block": np.array([at[b] for b in block], int), "half": np.array(half)}
    data = {**a, **own, "ok": ok, "tried": tried, "blocks": names, "status": status}
    if second:
        data["scale"] = to_the_first_run(data, fmt)
    return data


def to_the_first_run(d, fmt):
    """Fills the columns of Tika's two outputs with the times of the second run on the scale of the first: each block's
    times the seconds of load() for the block in the first run over those in the second, on the files from which it got
    text both times. Memory and characters are as measured. Gives the factor of every block."""
    here, there = (column(fmt, e) for e in ("doctwill", SECOND["doctwill"]))
    both = d["ok"][:, here] & d["ok"][:, there]
    first, again = (by_block(d, d["ms"][:, c], both) for c in (here, there))
    factor = np.divide(first, again, out=np.full(len(first), np.nan), where=again > 0)
    of_file = factor[d["block"]]
    for e in ("tika", PLAIN):
        to, measured = column(fmt, e), column(fmt, SECOND[e])
        for kind in ("ms", "cpu_ms"):
            d[kind][:, to] = d[kind][:, measured] * of_file
        for kind in ("peak_mib", "characters", "tried"):
            d[kind][:, to] = d[kind][:, measured]
        d["ok"][:, to] = d["ok"][:, measured] & np.isfinite(of_file)
    return factor


def weights(fmt, n):
    """How often each of the n blocks of a format is drawn, in each of the 10,000 draws; the same draws for every
    number of the format"""
    rng = np.random.default_rng(int(hashlib.sha256(f"{SEED}:{fmt}:".encode()).hexdigest()[:12], 16))
    return rng.multinomial(n, np.full(n, 1 / n), size=DRAWS).astype(np.float64)


def by_block(d, values, mask):
    return np.bincount(d["block"][mask], weights=values[mask], minlength=len(d["blocks"]))


def spread(x):
    x = x[np.isfinite(x)]
    return [float(np.percentile(x, 2.5)), float(np.percentile(x, 97.5))] if len(x) else [None, None]


def median_spread(values, block, w):
    """The middle 95 % of the medians when the blocks are drawn again: sorted once, then the weights are added up."""
    order = np.argsort(values, kind="stable")
    v, b = values[order], block[order]
    got = []
    for lo in range(0, len(w), 250):
        c = np.cumsum(w[lo : lo + 250][:, b], axis=1)
        got.append(v[(c >= c[:, -1:] / 2).argmax(axis=1)])
    return spread(np.concatenate(got))


DATA = {None: {}, "open": {}, "closed": {}}
DRAWN = {}


def column(fmt, reader):
    return USED["timed"][fmt].index(reader)


def as_measured(a, b):
    """The columns in which two readers are compared: Tika with DocTwill, and Tika's two outputs with each other, in the
    second run, which timed both"""
    if USED["second"] and {a, b} <= SECOND.keys() and {a, b} & {"tika", PLAIN}:
        return SECOND[a], SECOND[b]
    return a, b


def same_files(data, formats, ways, mask):
    """The table of several readers: the files from which every one of them got text"""

    def of(kind, e):
        return [data[f][kind][mask[f], column(f, e)] for f in formats]

    def drawn(e):
        return sum(DRAWN[f] @ by_block(data[f], data[f]["ms"][:, column(f, e)], mask[f]) for f in formats)

    sec = {e: sum(x.sum() for x in of("ms", e)) / 1000 for e in ways}
    cpu = {e: sum(np.nansum(x) for x in of("cpu_ms", e)) / 1000 for e in ways}
    load_drawn = drawn("doctwill")
    measured = {e: SECOND[e] for e in ways if e in SECOND} if USED["second"] else {}
    more = {
        "seconds_measured": {e: sum(np.nansum(x) for x in of("ms", m)) / 1000 for e, m in measured.items()}
    }
    return {
        **(more if measured else {}),
        "files": int(sum(mask[f].sum() for f in formats)),
        "seconds": sec,
        "cpu_seconds": cpu,
        "median_ms": {e: float(np.median(np.concatenate(of("ms", e)))) for e in ways},
        "times_load": {e: sec[e] / sec["doctwill"] for e in ways},
        "times_load_interval": {e: spread(drawn(e) / load_drawn) for e in ways if e != "doctwill"},
        "cpu_times_load": {e: cpu[e] / cpu["doctwill"] for e in ways},
    }


def memory(data, formats, ways, mask, half):
    """The median and the highest over the files of the table, and the highest over every file from which this reader got
    text: a file that another reader did not finish is in no table, but it can need the most memory of all."""
    out = {}
    for e in ways:
        v = np.concatenate([data[f]["peak_mib"][mask[f], column(f, e)] for f in formats])
        have = np.isfinite(v)
        read = {f: data[f]["ok"][:, column(f, e)] for f in formats}
        own = np.concatenate([data[f]["peak_mib"][read[f], column(f, e)] for f in formats])
        at, blocks, w = 0, [], []
        for f in formats:
            blocks.append(data[f]["block"][mask[f]] + at)
            at += len(data[f]["blocks"])
            w.append(DRAWN[f])
        out[e] = {
            "median_mib": float(np.median(v[have])),
            "max_mib": float(v[have].max()),
            "without_value": int((~have).sum()),
            "own_max_mib": float(np.nanmax(own)),
            "own_files": int(np.isfinite(own).sum()),
        }
        if not half:
            w = np.concatenate(w, axis=1)[:2000]
            out[e]["interval"] = median_spread(v[have], np.concatenate(blocks)[have], w)
    return out


def pair(data, formats, a, b):
    """Two readers on the files from which both got text; ratio: the seconds of b over the seconds of a"""
    a, b = as_measured(a, b)
    both = {f: data[f]["ok"][:, column(f, a)] & data[f]["ok"][:, column(f, b)] for f in formats}
    files = int(sum(m.sum() for m in both.values()))
    if not files:
        return None

    def of(kind, e):
        return np.concatenate([data[f][kind][both[f], column(f, e)] for f in formats])

    def drawn(e):
        return sum(DRAWN[f] @ by_block(data[f], data[f]["ms"][:, column(f, e)], both[f]) for f in formats)

    x, y, mine, other = of("ms", a), of("ms", b), of("peak_mib", a), of("peak_mib", b)
    sums = [sum(data[f]["ms"][both[f], column(f, e)].sum() for f in formats) / 1000 for e in (a, b)]
    low, high = spread(drawn(b) / drawn(a))
    return {
        "files": files,
        "ours_s": sums[0],
        "other_s": sums[1],
        "ratio": sums[1] / sums[0],
        "low": low,
        "high": high,
        "quicker": float((x < y).mean()),
        "less": int((x < y).sum()),
        "more": int((x > y).sum()),
        "ours_median_ms": float(np.median(x)),
        "other_median_ms": float(np.median(y)),
        "ours_mib": float(np.nanmedian(mine)),
        "other_mib": float(np.nanmedian(other)),
        "ours_max_mib": float(np.nanmax(mine)),
        "other_max_mib": float(np.nanmax(other)),
    }


def group_numbers(job):
    """Every number of one group of formats, over all files or over one half"""
    half, g = job
    data = DATA[half]
    kinds = ("chars_median", "read", "tried", "timeouts", "ends", "same_files", "memory", "pairs")
    out = {k: {} for k in kinds}
    formats = [f for f in GROUPS[g] if f in data]
    if not formats:
        return out
    readers, in_format, in_table = USED["readers"], USED["ways"], USED["table"]
    every = [e for e in readers if any(e in in_format[f] for f in formats)]
    for kind, name in (("ok", "read"), ("tried", "tried")):
        out[name][g] = {
            e: int(sum(data[f][kind][:, column(f, e)].sum() for f in formats if e in in_format[f]))
            for e in every
        }
    if g in FORMATS:  # how much text a reader gave, over the files from which it got text
        d = data[g]
        got = {e: d["characters"][d["ok"][:, column(g, e)], column(g, e)] for e in every}
        out["chars_median"][g] = {e: float(np.nanmedian(x)) if len(x) else 0 for e, x in got.items()}
    ends = {e: collections.Counter() for e in every}
    for f in formats:
        for (e, h), c in data[f]["status"].items():
            if e in ends and (not half or h == half):
                ends[e].update(c)
    out["ends"][g] = {e: dict(c) for e, c in ends.items()}
    out["timeouts"][g] = {e: ends[e].get("timeout", 0) for e in every}
    ways = [e for e in readers if all(e in in_table[f] for f in formats)]
    # the files from which every reader of the format got text; for a group, those of its formats together
    mask = {f: data[f]["ok"][:, [column(f, e) for e in in_table[f]]].all(axis=1) for f in formats}
    if sum(m.sum() for m in mask.values()):
        out["same_files"][g] = same_files(data, formats, ways, mask)
        out["memory"][g] = memory(data, formats, ways, mask, half)
    for a in readers:
        for b in readers:
            ours = a.startswith("doctwill") or b.startswith("doctwill")
            if a == b or not ours and readers.index(a) > readers.index(b):
                continue
            here = [f for f in formats if a in in_format[f] and b in in_format[f]]
            if here and (g != "five" or len(here) == len(formats)) and (p := pair(data, here, a, b)):
                out["pairs"][f"{a}|{b}|{g}"] = p
    for new, old in BEFORE.items():
        if p := pair(data, formats, new, old):
            out["pairs"][f"{new}|{old}|{g}"] = p
    return out


def again(data, g):
    """How long DocTwill's two ways of reading took in the second run over the first, on the same files: the ratio of the
    sums with its interval, the middle file, and the middle 95 % of the blocks"""
    out = {}
    formats = [f for f in GROUPS[g] if f in data]
    for e in BEFORE:
        if not (p := pair(data, formats, e, SECOND[e])):
            continue
        files, blocks = [], []
        for f in formats:
            d, i, j = data[f], column(f, e), column(f, SECOND[e])
            both = d["ok"][:, i] & d["ok"][:, j]
            files.append(d["ms"][both, j] / d["ms"][both, i])
            first, second = (by_block(d, d["ms"][:, c], both) for c in (i, j))
            blocks.append(second[first > 0] / first[first > 0])
        keep = ("files", "ratio", "low", "high")
        out[e] = {
            **{k: p[k] for k in keep},
            "first_s": p["ours_s"],
            "second_s": p["other_s"],
            "median_mib": [p["ours_mib"], p["other_mib"]],
            "middle_file": float(np.median(np.concatenate(files))),
            "blocks": int(sum(map(len, blocks))),
            "blocks_middle_95": spread(np.concatenate(blocks)),
        }
    return out


def of_two_runs(folder, second, before):
    """The rows of processes.csv, those of Tika from the second run"""
    for r in in_place(read_table(folder / "processes.csv"), before):
        if not (second and r["reader"] == "tika"):
            yield r
    for r in read_table(second / "processes.csv") if second else ():
        if r["reader"] in ("tika", PLAIN):
            yield r


def first_documents(folder, sample, before, second=None, scale=None):
    """From the start of a process to the end of its first file: the median over the processes that read PDF files.
    Only the process that began a block counts; a later one follows a stop. Tika's of a second run stand on the scale of
    the first."""
    first, by_format, warm, measured = (collections.defaultdict(list) for _ in range(4))
    restarts, dropped = collections.Counter(), collections.Counter()
    for r in of_two_runs(folder, second, before):
        if r["reader"] not in USED["readers"] or sample and not r["block"].startswith("s-"):
            continue
        fmt = r["block"].split("-")[1]
        if r["process"] != "1":
            restarts[r["reader"]] += 1
            continue
        dropped[r["reader"]] += int(r["warm_up_dropped"])
        warm[f"{r['reader']}|{fmt}"].append(int(r["warm_up_files"]))
        if r["first_document_ms"]:
            ms = float(r["first_document_ms"])
            if second and r["reader"] in ("tika", PLAIN):
                if fmt == "pdf":
                    measured[r["reader"]].append(ms)
                ms *= scale[r["block"]]
            by_format[f"{r['reader']}|{fmt}"].append(ms)
            if fmt == "pdf":
                first[r["reader"]].append(ms)
    return {
        "first": {e: st.median(v) for e, v in first.items()},
        **({"first_measured": {e: st.median(v) for e, v in measured.items()}} if second else {}),
        "first_by_format": {k: st.median(v) for k, v in by_format.items()},
        "processes": {e: len(v) for e, v in first.items()},
        "warmup_files": {k: st.median(v) for k, v in warm.items()},
        "restarts": dict(restarts),
        "warm_dropped": {e: n for e, n in dropped.items() if n},
    }


def every(function, jobs):
    """In several processes on Linux, which inherit the arrays; one after the other elsewhere"""
    if sys.platform != "linux":
        return [function(j) for j in jobs]
    with cf.ProcessPoolExecutor(8, mp_context=multiprocessing.get_context("fork")) as pool:
        return list(pool.map(function, jobs))


def load_job(job):
    return load(*job)


def numbers(folder, sample, before=False, second=None):
    USED.update(lists(second))
    for part in (*DATA.values(), DRAWN):
        part.clear()
    blocks = [b for b in read_table(folder / "blocks.csv") if not sample or b["block"].startswith("s-")]
    read = [b for b in blocks if b["machine"]]
    jobs = [(folder, f, sample, before, second) for f in FORMATS]
    for f, d in zip(FORMATS, every(load_job, jobs), strict=True):
        if not len(d["block"]):
            continue
        DATA[None][f], DRAWN[f] = d, weights(f, len(d["blocks"]))
        for h in ("open", "closed"):
            keep = d["half"] == h
            of_files = {k: v for k, v in d.items() if isinstance(v, np.ndarray) and k != "scale"}
            DATA[h][f] = {**d, **{k: v[keep] for k, v in of_files.items()}}
    parts = {None: {}, "open": {}, "closed": {}}
    jobs = [(h, g) for h in parts for g in GROUPS]
    for (h, _), got in zip(jobs, every(group_numbers, jobs), strict=True):
        for kind, v in got.items():
            parts[h].setdefault(kind, {}).update(v)
    there = [b for b in read_table((second or folder) / "blocks.csv") if b["machine"]]
    there = [b for b in there if not sample or b["block"].startswith("s-")]
    in_blocks = {
        f: sum(int(b["files_open"]) + int(b["files_closed"]) for b in there if b["format"] == f)
        for f in FORMATS
    }
    # a file that no reader had finished before was given to none: it stands in a block, but it has no row
    halves = {
        f: {h: len(DATA[h][f]["block"]) if f in DATA[h] else 0 for h in ("open", "closed")} for f in FORMATS
    }
    given = {f: sum(v.values()) for f, v in halves.items()}

    def with_groups(count):
        return {**count, **{g: sum(count[f] for f in GROUPS[g]) for g in ("five", "office", "all")}}

    scale = {
        b: float(x)
        for d in DATA[None].values()
        if second
        for b, x in zip(d["blocks"], d["scale"], strict=True)
    }
    whole = {
        "machines": len({b["machine"] for b in read}),
        "blocks": len(read),
        "blocks_planned": len(blocks),
        "draws": DRAWS,
        "seed": SEED,
        "files_in_blocks": with_groups(in_blocks),
        "given": with_groups(given),
        "given_halves": halves,
        **first_documents(folder, sample, before, second, scale),
        **parts[None],
        "half": {h: parts[h] for h in ("open", "closed")},
    }
    if second:
        whole["second_run"] = {
            "machines": len({b["machine"] for b in there}),
            "blocks": len(there),
            "files": sum(in_blocks.values()),
            "again": {g: again(DATA[None], g) for g in GROUPS},
            "scale": {b: x for b, x in scale.items() if np.isfinite(x)},
        }
    return whole


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    todo = p.add_subparsers(dest="todo", required=True)
    m = todo.add_parser("merge")
    m.add_argument("run", type=Path)
    m.add_argument("folder", type=Path)
    m.add_argument("--numbers-of", type=Path)
    n = todo.add_parser("numbers")
    n.add_argument("folder", type=Path)
    n.add_argument("--sample", action="store_true")
    n.add_argument("--before", action="store_true")
    n.add_argument("--tika", type=Path)
    n.add_argument("--out", type=Path)
    args = p.parse_args()
    if args.todo == "merge":
        return merge(args.run, args.folder, args.numbers_of)
    if args.before and args.tika:
        p.error("the release before was timed beside Tika 3.3.1 only")
    began = time.time()
    whole = numbers(args.folder, args.sample, args.before, args.tika)
    if args.out:
        folders = [d for d in (args.folder, args.tika) if d]
        files = sorted(f for d in folders for f in d.iterdir() if f.name.endswith((".csv", ".csv.gz")))
        made = {
            "made": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
            "by": "evaluate.py" + " --before" * args.before + " --tika" * bool(args.tika),
            "sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
            "rows_sha256": {
                ("second run/" if f.parent == args.tika else "") + f.name: hashlib.sha256(
                    f.read_bytes()
                ).hexdigest()
                for f in files
            },
        }
        args.out.write_text(json.dumps({**made, **whole}, indent=1) + "\n")
    pairs = whole["pairs"]
    print(f"{whole['blocks']} blocks, {whole['machines']} machines, {time.time() - began:.0f} s")
    print("seconds of the other reader over DocTwill's, on the files from which both got text [middle 95 %]")
    for g in ("five", *FORMATS):
        for a in ("doctwill", "doctwill-ingest"):
            found = [(b, pairs[k]) for b in (*USED["readers"], BEFORE[a]) if (k := f"{a}|{b}|{g}") in pairs]
            line = "; ".join(f"{b} {p['ratio']:.2f} [{p['low']:.2f}, {p['high']:.2f}]" for b, p in found)
            if line:
                print(f"{g:5} {a:15}", line)

    for g in ("five", *FORMATS) if args.tika else ():
        found = whole["second_run"]["again"][g].items()
        line = "; ".join(f"{e} {p['ratio']:.3f} [{p['low']:.3f}, {p['high']:.3f}]" for e, p in found)
        if line:
            print(f"{g:5} the second run over the first", line)


if __name__ == "__main__":
    main()
