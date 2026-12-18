"""Summarise a timing run: every engine, every format, and each pair of engines over the files both read.

  python -I benchmarks/speed/report.py OUT [--recorded OUTPUTS] [--estimate LEDGER --manifest MANIFEST]

Writes OUT/report/: engines.csv, formats.csv, pairs.csv, summary.md, report.json, files.csv (one row per reader and
file, from which the page makes its own rows over its split) and identity.json (benchmarks/identity.py).

A run is whole when every reader of its plan has every pass of its plan, each over every file it was given: one pass
only for a reader whose first pass took an hour, as run.py decides. A plan that does not name its passes (an older
run.py) needs --passes.

Per file, the time of an engine is the median over its passes of the attempt that counts in each pass (the last
attempt not timed beside other work). A file is read when every pass returned non-empty text. A timeout, a crash or
too much memory counts as the deadline. A call that was killed has no peak of memory and is left out of memory. A call's peak adds the peak of the
reader's own process and the peak of the processes that the call started (sampled by run.py from outside): two peaks
that need not fall at the same moment, so an upper limit. Pairs compare two engines over the files both read; beside them, each engine's time over every file it
was given, failures included.
"""

from __future__ import annotations

import argparse
import collections
import csv
import hashlib
import json
import statistics
import zlib
from pathlib import Path

ORDER = ("doctwill", "doctwill-ingest", "tika", "xberg", "markitdown", "pymupdf4llm", "docling")
FAILED = ("error", "timeout", "crash", "memory")


def read_jsonl(path):
    rows = []
    for line in Path(path).read_text(encoding="utf-8").split("\n"):
        if line.strip():
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                pass
    return rows


def counted(records):
    """The attempt that counts in one pass: the last one not timed beside other work, else the last one."""
    best = {}
    for r in records:
        old = best.get(r["file"])
        if old is None or (
            (not r.get("disturbed") or old.get("disturbed")) and r["attempt"] >= old["attempt"]
        ):
            best[r["file"]] = r
    return best


def seconds(record, deadline):
    if record["status"] in ("timeout", "memory", "crash"):
        return deadline
    return (record.get("ms") or 0) / 1000


PRIVATE_PAGES = (  # run.py's MEMORY_VERSION from which the processes that a call starts count their private pages,
    3  # and a child that shares the worker's map (vfork) counts nothing
)


def memory_void(plan):
    """Why a timing run's peaks of memory are void, or "". On Linux run.py starts the worker under bubblewrap, which
    stays above it. Before 17 December 2026 it counted the worker again among the processes that a call starts; then,
    for a while, a program that a call started counted every page that it still shared with the worker, and then a
    child started by vfork counted the worker's private pages, which it shares. A Linux run
    whose plan does not name the rule of today (`memory_version`, run.py's MEMORY_VERSION) has no peak that counts."""
    if not str((plan.get("machine") or {}).get("os", "")).startswith("Linux"):
        return ""
    if not plan.get("memory"):
        return (
            "on Linux, before 17 December 2026, the worker under bubblewrap was counted again among the processes "
            "that its call starts, so its memory counted twice"
        )
    if plan.get("memory_version", 1) < PRIVATE_PAGES:
        return (
            "on Linux a program that a call started counted every page that it still shared with the worker, until it "
            "ran its own program, so the worker's memory could count twice (a child started by vfork, until 17 "
            "December 2026)"
        )
    return ""


def load_run(out, deadline):
    """{engine: {file: {"s": median seconds, "status": ..., "passes": n, "peak_mib": max, "sha": ...}}}; no peak of
    memory where the run's are void (memory_void)."""
    plan_path = out / "plan.json"
    void = memory_void(json.loads(plan_path.read_text())) if plan_path.exists() else ""
    engines = {}
    summaries = {}
    for folder in sorted((out / "files").iterdir()):
        engine = folder.name
        passes = sorted(folder.glob("pass*.jsonl"), key=lambda p: p.name)
        passes = [p for p in passes if not p.name.endswith(".load.jsonl")]
        per_pass = [counted(read_jsonl(p)) for p in passes]
        if not per_pass:
            continue
        files = {}
        for name in set().union(*per_pass):
            got = [pp[name] for pp in per_pass if name in pp]
            statuses = [g["status"] for g in got]
            status = statuses[0] if len(set(statuses)) == 1 else "unstable"
            files[name] = {
                "format": got[0]["format"],
                "bytes": got[0]["bytes"],
                "s": statistics.median(seconds(g, deadline) for g in got),
                "per_pass_s": [seconds(g, deadline) for g in got],
                "cpu_s": statistics.median((g.get("cpu_ms") or 0) / 1000 for g in got),
                "instructions": statistics.median((g.get("instructions") or 0) for g in got),
                "status": status,
                "passes": len(got),
                "peak_mib": max((g["peak_mib"] for g in got if g.get("peak_mib")), default=None),
                # what the call added to the warm process: its peak less the memory held before it
                "gpu_peak_mib": max((g["gpu_peak_mib"] for g in got if g.get("gpu_peak_mib")), default=None),
                "rise_mib": max(
                    (
                        g["peak_mib"] - g["before_mib"]
                        for g in got
                        if g.get("peak_mib") and g.get("before_mib")
                    ),
                    default=None,
                ),
                "sha": got[0].get("sha"),
                **({"peak_mib": None, "rise_mib": None} if void else {}),
                "same_output": len({g.get("sha") for g in got}) == 1,
                "disturbed": any(g.get("disturbed") for g in got),
            }
        engines[engine] = files
        summaries[engine] = [
            json.loads(p.with_suffix(".json").read_text()) for p in passes if p.with_suffix(".json").exists()
        ]
    return engines, summaries


def median(values):
    return statistics.median(values) if values else None


def r(value, digits=3):
    return None if value is None else round(value, digits)


def engine_rows(engines, summaries, plan):
    rows = []
    for engine in sorted(engines, key=lambda e: ORDER.index(e) if e in ORDER else 99):
        files = engines[engine]
        status = collections.Counter(f["status"] for f in files.values())
        starts = [s for summary in summaries[engine] for s in summary.get("starts", [])]
        first = starts[0] if starts else {}
        peaks = [f["peak_mib"] for f in files.values() if f["peak_mib"]]
        during = [s.get("load_during", {}) for s in summaries[engine]]
        before = [b for s in summaries[engine] for b in s.get("load_before", [])]
        passes = max((f["passes"] for f in files.values()), default=0)
        # each pass over the files that every pass read: the spread between passes
        steady = [f for f in files.values() if f["status"] == "ok" and f["passes"] == passes]
        totals = [sum(f["per_pass_s"][i] for f in steady) for i in range(passes)] if steady else []
        rows.append(
            {
                "engine": engine,
                "version": (summaries[engine][0].get("version") if summaries[engine] else None),
                "threads": (
                    (summaries[engine][0].get("settings") or {}).get("threads") if summaries[engine] else None
                ),
                "passes": passes,
                "passes_complete": sum(bool(s.get("complete")) for s in summaries[engine]),
                "pass_totals_s": " / ".join(f"{x:.1f}" for x in totals),
                "pass_spread_pct": r(100 * (max(totals) - min(totals)) / statistics.median(totals), 1)
                if totals and statistics.median(totals)
                else None,
                "files": len(files),
                "read": status.get("ok", 0),
                "empty": status.get("empty", 0),
                "error": status.get("error", 0),
                "timeout": status.get("timeout", 0),
                "crash": status.get("crash", 0) + status.get("memory", 0),
                "unstable": status.get("unstable", 0),
                "total_s_all_files": r(sum(f["s"] for f in files.values()), 2),
                "total_s_read_files": r(sum(f["s"] for f in files.values() if f["status"] == "ok"), 2),
                "cpu_s_all_files": r(sum(f["cpu_s"] for f in files.values()), 2),
                "instructions_e9_all_files": r(sum(f["instructions"] for f in files.values()) / 1e9, 2),
                "median_ms_read": r(
                    1000 * (median([f["s"] for f in files.values() if f["status"] == "ok"]) or 0), 2
                ),
                "import_ms": r(first.get("setup_ms"), 1),
                "ready_ms": r(first.get("ready_wall_ms"), 1),
                "ready_after_warmup_ms": r(first.get("warm_wall_ms"), 1),
                "restarts": max(0, len(starts) - len(summaries[engine])),
                "peak_footprint_mib": r(max(peaks) if peaks else None, 1),
                "median_peak_mib": r(median(peaks), 1),
                "median_rise_mib": r(
                    median([f["rise_mib"] for f in files.values() if f["rise_mib"] is not None]), 1
                ),
                "same_output_all_passes": sum(f["same_output"] for f in files.values()),
                "timed_beside_other_work": sum(f["disturbed"] for f in files.values()),
                "foreign_cores_before": r(max((b.get("foreign") or 0) for b in before), 2)
                if before
                else None,
                "foreign_cores_during_mean": r(max((d.get("foreign_mean") or 0) for d in during), 2)
                if during
                else None,
                "foreign_cores_during_p95": r(max((d.get("foreign_p95") or 0) for d in during), 2)
                if during
                else None,
                "pauses_s": r(sum(s.get("pauses_s", 0) for s in summaries[engine]), 1),
            }
        )
    return rows


def incomplete(out, plan, passes=None):
    """The readers of the plan that lack a pass of the plan, or whose pass did not time every file it was given, as
    "reader: n of m passes complete"."""
    import importlib.util

    spec = importlib.util.spec_from_file_location("speed_run", Path(__file__).resolve().parent / "run.py")
    run = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(run)
    passes = passes or plan.get("passes")
    if not passes:
        raise SystemExit("The plan does not name its passes (an older run.py): give --passes")
    said = []
    for engine in plan["engines"]:
        folder = out / "files" / engine
        first = folder / "pass1.json"
        info = json.loads(first.read_text()) if first.exists() else None
        want = 1 if info and passes > 1 and run.takes_an_hour(info) else passes
        done = 0
        for k in range(1, want + 1):
            path = folder / f"pass{k}.json"
            done += path.exists() and bool(json.loads(path.read_text()).get("complete"))
        if done < want:
            said.append(f"{engine}: {done} of {want} passes complete")
    return said


def file_rows(engines):
    """One row per reader and file: what the page splits."""
    keys = ("format", "status", "s", "cpu_s", "peak_mib", "rise_mib", "gpu_peak_mib", "passes")
    return [
        {"engine": engine, "file": name, **{k: f[k] for k in keys}}
        for engine, files in sorted(engines.items())
        for name, f in sorted(files.items())
    ]


def record(out, plan, engines, e_rows):
    """report/identity.json: the files that the run timed, the manifest they come from, the plan's split and the
    builds of the readers (DocTwill's commit; whether its tree was changed, as setup.sh records it)."""
    import sys

    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    import identity

    corpus = Path(plan["corpus"])
    manifest = corpus / "manifest.jsonl"
    built = plan.get("builds", {}).get("doctwill")
    return identity.write(
        out / "report",
        "speed/report.py",
        plan["split"],
        {name for files in engines.values() for name in files},
        corpus=identity.sha256(manifest) if manifest.exists() else None,
        doctwill=None
        if built is None
        else {
            "commit": built.get("commit") or "",
            "native": built.get("native_sha256") or "",
            "modified": built.get("modified"),
        },
        versions={r["engine"]: r["version"] for r in e_rows if r.get("version")},
        rows="files.csv",
    )


def format_rows(engines):
    rows = []
    formats = sorted({f["format"] for files in engines.values() for f in files.values()})
    for fmt in formats:
        for engine in sorted(engines, key=lambda e: ORDER.index(e) if e in ORDER else 99):
            files = [f for f in engines[engine].values() if f["format"] == fmt]
            if not files:
                continue
            read = [f for f in files if f["status"] == "ok"]
            rows.append(
                {
                    "format": fmt,
                    "engine": engine,
                    "files": len(files),
                    "read": len(read),
                    "failed": sum(f["status"] in FAILED for f in files),
                    "total_s_all_files": r(sum(f["s"] for f in files), 3),
                    "total_s_read_files": r(sum(f["s"] for f in read), 3),
                    "median_ms_read": r(1000 * median([f["s"] for f in read]), 2) if read else None,
                    "peak_mib_max": r(max((f["peak_mib"] for f in files if f["peak_mib"]), default=None), 1),
                    "peak_mib_median": r(median([f["peak_mib"] for f in files if f["peak_mib"]]), 1),
                    "rise_mib_median": r(
                        median([f["rise_mib"] for f in files if f["rise_mib"] is not None]), 1
                    ),
                    "gpu_peak_mib_median": r(
                        median([f["gpu_peak_mib"] for f in files if f["gpu_peak_mib"]]), 1
                    ),
                }
            )
    return rows


def pair_rows(engines, focus):
    """Each other engine against `focus`, per format and over all formats, on the files both read."""
    rows = []
    if focus not in engines:
        return rows
    mine = engines[focus]
    for other in sorted(engines, key=lambda e: ORDER.index(e) if e in ORDER else 99):
        if other == focus:
            continue
        theirs = engines[other]
        both = [n for n in mine if n in theirs and mine[n]["status"] == "ok" and theirs[n]["status"] == "ok"]
        groups = collections.defaultdict(list)
        for n in both:
            groups[mine[n]["format"]].append(n)
        groups["all"] = both
        for fmt in sorted(groups, key=lambda g: (g == "all", g)):
            names = groups[fmt]
            a = [mine[n]["s"] for n in names]
            b = [theirs[n]["s"] for n in names]
            faster = sum(x < y for x, y in zip(a, b))
            slower = sum(x > y for x, y in zip(a, b))
            given = [n for n in theirs if fmt == "all" or theirs[n]["format"] == fmt]
            rows.append(
                {
                    "engine": focus,
                    "other": other,
                    "format": fmt,
                    "both_read": len(names),
                    "engine_total_s": r(sum(a), 3),
                    "other_total_s": r(sum(b), 3),
                    "engine_median_ms": r(1000 * median(a), 2) if a else None,
                    "other_median_ms": r(1000 * median(b), 2) if b else None,
                    "engine_instructions_e9": r(sum(mine[n]["instructions"] for n in names) / 1e9, 3),
                    "other_instructions_e9": r(sum(theirs[n]["instructions"] for n in names) / 1e9, 3),
                    "engine_quicker_share": r(faster / len(names), 3) if names else None,
                    "other_quicker_share": r(slower / len(names), 3) if names else None,
                    "other_files_given": len(given),
                    "other_total_s_all_given": r(sum(theirs[n]["s"] for n in given), 3),
                    "engine_total_s_same_files": r(sum(mine[n]["s"] for n in given if n in mine), 3),
                }
            )
    return rows


def recorded_match(engines, recorded):
    """How many outputs equal the text recorded for the frozen corpus."""
    result = {}
    for engine, files in engines.items():
        folder = Path(recorded) / engine
        if not folder.is_dir():
            continue
        same = total = 0
        for name, f in files.items():
            stored = folder / (name + ".z")
            if f["status"] != "ok" or not stored.exists():
                continue
            total += 1
            text = zlib.decompress(stored.read_bytes())
            same += hashlib.sha256(text).hexdigest() == f["sha"]
        result[engine] = {"compared": total, "identical": same}
    return result


def estimate(engines, ledger, manifest, deadline):
    """Project a full pass of each engine from this run and the recorded per-file times of another machine.

    ratio = this run's seconds / recorded seconds over the files both timed and read, per engine. The projection
    is the ratio times the recorded seconds of every file, with the deadline for every recorded timeout.
    """
    recorded = collections.defaultdict(dict)
    with open(ledger) as fp:
        for row in csv.DictReader(fp):
            if row["status"] == "not_applicable":
                continue
            recorded[row["engine"]][row["file"]] = (row["status"], float(row["ms"] or 0) / 1000)
    with open(manifest) as fp:
        count = sum(1 for _ in fp)
    out = {}
    for engine, files in engines.items():
        base = "doctwill" if engine == "doctwill-ingest" else engine
        ledger_files = recorded.get(base, {})
        pairs = [
            (f["s"], ledger_files[n][1])
            for n, f in files.items()
            if f["status"] == "ok" and ledger_files.get(n, ("",))[0] == "ok"
        ]
        if not pairs:
            continue
        ratio = sum(a for a, _ in pairs) / max(1e-9, sum(b for _, b in pairs))
        projected = 0.0
        for status, s in ledger_files.values():
            projected += deadline if status == "timeout" else ratio * min(s, deadline)
        direct = collections.defaultdict(list)
        for f in files.values():
            direct[f["format"]].append(f["s"])
        out[engine] = {
            "files_in_full_pass": len(ledger_files) or count,
            "ratio_to_recorded": round(ratio, 3),
            "matched_files": len(pairs),
            "projected_pass_h": round(projected / 3600, 2),
        }
    return out


def write_csv(path, rows):
    if not rows:
        return
    with open(path, "w", newline="") as fp:
        w = csv.DictWriter(fp, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)


def folder_lines(out):
    """The section on each reader's own interface for a folder (run.py folder), and for a reader that read a share of
    the files, which share and how many files of each format."""
    runs = (
        [json.loads(f.read_text()) for f in sorted((out / "folder").glob("*.json"))]
        if (out / "folder").is_dir()
        else []
    )
    if not runs:
        return []
    md = ["", "## Each engine's own interface for a folder", ""]
    md.append(table(runs, ["engine", "files", "wall_s", "statuses", "exit_code", "settings"]))
    for run in runs:
        if run.get("share"):
            by = ", ".join(f"{fmt.upper()} {n:,}" for fmt, n in run.get("files_by_format", {}).items())
            md.append(
                f"\n{run['engine']}'s folder call reads a share of {run['share']:.0%} of each format's files, at "
                f"least one ({run['files']:,} files: {by}), the same ones on every run (the first names after a "
                "salted hash), as reading every file would take too long; its wall time is of those files only."
            )
    return md


def adopted_lines(plan):
    """Where a run took some readers' times from an older run (run.py adopt): which readers, from where, timed when."""
    about = plan.get("adopted")
    if not about:
        return []
    calls = ", ".join(about.get("folder_calls") or []) or "none"
    line = (
        f"The times of {', '.join(about['engines'])} come from {about['from']} (its plan of {about['plan_created']}), "
        f"adopted on {about['adopted']} with the same machine, files, seed, deadline and warm-up files, each of those "
        f"readers' environment and build unchanged; their folder calls too ({calls}). The other readers were timed "
        "in this folder."
    )
    return ["", line]


def table(rows, columns):
    lines = ["| " + " | ".join(columns) + " |", "|" + "---|" * len(columns)]
    for row in rows:
        lines.append("| " + " | ".join("" if row.get(c) is None else str(row.get(c)) for c in columns) + " |")
    return "\n".join(lines)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--recorded", type=Path, help="Recorded texts, <engine>/<file>.z")
    p.add_argument("--estimate", type=Path, help="Per-file ledger of another run (full-files.csv)")
    p.add_argument("--manifest", type=Path)
    p.add_argument("--focus", default="doctwill")
    p.add_argument("--partial", action="store_true", help="Report a run whose passes are not all complete")
    p.add_argument(
        "--passes", type=int, help="The passes of a plan that does not name them (an older run.py)"
    )
    args = p.parse_args()
    plan = json.loads((args.out / "plan.json").read_text())
    deadline = plan["timeout_s"]
    engines, summaries = load_run(args.out, deadline)
    report = args.out / "report"
    report.mkdir(exist_ok=True)
    e_rows = engine_rows(engines, summaries, plan)
    missing = incomplete(args.out, plan, args.passes)
    if missing and not args.partial:
        raise SystemExit(f"Passes not complete ({'; '.join(missing)}): continue the run, or give --partial")
    f_rows = format_rows(engines)
    p_rows = pair_rows(engines, args.focus)
    write_csv(report / "engines.csv", e_rows)
    write_csv(report / "formats.csv", f_rows)
    write_csv(report / "pairs.csv", p_rows)
    write_csv(report / "files.csv", file_rows(engines))
    if not missing:
        record(args.out, plan, engines, e_rows)
    result = {
        "plan": {k: v for k, v in plan.items() if k != "environments"},
        "engines": e_rows,
        "partial": bool(missing),
        "memory_void": memory_void(plan),
    }
    if args.recorded:
        result["recorded_output"] = recorded_match(engines, args.recorded)
    if args.estimate and args.manifest:
        result["estimate"] = estimate(engines, args.estimate, args.manifest, deadline)
    (report / "report.json").write_text(json.dumps(result, indent=1))
    md = [
        f"# Timing run {args.out.name}",
        "",
        (
            f"{plan['files']} files ({plan['split']} split{', sample ' + str(plan['sample']) + ' per format' if plan['sample'] else ''}),"
            f" {plan['machine']['cpu']} ({plan['machine']['model']}), {plan['machine']['memory_gib']} GiB, {plan['machine']['os']}."
            f" Deadline {deadline} s per file."
        ),
        *adopted_lines(plan),
        "",
        "## Engines",
        "",
        table(
            e_rows,
            [
                "engine",
                "version",
                "passes",
                "files",
                "read",
                "empty",
                "error",
                "timeout",
                "crash",
                "unstable",
                "passes_complete",
                "pass_totals_s",
                "pass_spread_pct",
                "total_s_all_files",
                "median_ms_read",
                "ready_after_warmup_ms",
                "peak_footprint_mib",
                "foreign_cores_during_mean",
            ],
        ),
        "",
        f"## {args.focus} against each engine, files both read",
        "",
        table(
            [x for x in p_rows if x["format"] == "all"] + [x for x in p_rows if x["format"] != "all"],
            [
                "other",
                "format",
                "both_read",
                "engine_total_s",
                "other_total_s",
                "engine_median_ms",
                "other_median_ms",
                "engine_quicker_share",
                "other_quicker_share",
                "other_files_given",
                "other_total_s_all_given",
            ],
        ),
    ]
    md += folder_lines(args.out)
    if "recorded_output" in result:
        md += [
            "",
            "## Same text as recorded",
            "",
            "```",
            json.dumps(result["recorded_output"], indent=1),
            "```",
        ]
    if "estimate" in result:
        md += ["", "## Projected full pass", "", "```", json.dumps(result["estimate"], indent=1), "```"]
    (report / "summary.md").write_text("\n".join(md) + "\n")
    print("\n".join(md))


if __name__ == "__main__":
    main()
