"""report.py ROOT RUN... --out FOLDER [--fuzz FILE]... : the five properties of every engine, per suite and format.

RUN is SUITE:TAG or SUITE:TAG:ENGINE,ENGINE, such as foreign/open:f1 damaged:d1 wrap:w1. A later run of an engine
replaces an earlier one in the same suite, so that our reader can come from a newer head than the others.
Writes FOLDER/report.md and FOLDER/numbers.json. Neither holds text of a document.

The five properties, each counted apart:
ends     the reader gave an answer: no crash, abort, panic, memory over 2 GiB, or more than 60 s of processor time.
says so  a reading that lost words says so, with an error or a notice that reader.told() accepts. A silent loss is
         the worst case. Only words that are still in the file count: the unchanged lines of a damaged text file, or
         all words when no byte of the content is gone (renamed, rewrapped, joined files). What the damage took away
         no reader can know of; losses without such a witness are counted apart.
invents  words that the intact reading does not have, that are not in the file, not short, not pieces of old words
         (cut in two, or two joined) and not of the second of two joined files.
keeps    the share of the words still in the file that the reading of the damaged copy has.
again    six readings (three processes, one and two threads) give the same status and the same text.
On the published files of other projects no reading is right by definition. There a word counts as lost when two
other families of readers give it and this one does not (agree.py).
"""

from __future__ import annotations

import argparse
import json
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, reader, run

ENGINES = list(run.VERSIONS)
HOW = ("silent", "log", "counted", "told", "refused", "ended")
# Formats where the agreement of readers says little: some print the raw file (group codes of a drawing), others
# its content. Their rows are shown, and left out of "all".
RAW = {"dxf"}
# Test files of the projects that a rival stands on were made for that rival: a second "all" row leaves them out for it.
OWN = {
    "tika": {"apache/tika", "apache/poi", "apache/pdfbox"},
    "xberg": {"kreuzberg-dev/kreuzberg"},
    "docling": {"docling-project/docling"},
    "markitdown": {"microsoft/markitdown"},
}
NOT_OWN = "all but own"


def how(row):
    """What the caller learns of a loss. "log": told only in the log, which a caller does not get with the text."""
    if row["status"] in run.FATAL:
        return "ended"
    if row["status"] in ("error", "unsupported"):
        return "refused"  # A damaged copy of a file that the reader read intact: a refusal like any other.
    if row["status"] == "partial" or any(reader.told(n) for n in row.get("notices") or []):
        return "told"
    if row.get("left_out"):
        return "counted"
    if row.get("log") and reader.told(row["log"]):
        return "log"
    return "silent"


def unsupported(rows):
    """Mark the refusals of one engine for formats that it does not take.

    It says so itself, or it has read none of three or more intact files of the format. Such a refusal is no failure.
    """
    good = defaultdict(list)
    for r in rows:
        if r["kind"] == "good":
            good[r["format"]].append(r["status"])
    never = {f for f, status in good.items() if len(status) > 2 and set(status) <= {"error", "unsupported"}}
    for r in rows:
        if r["status"] == "error" and (
            r["format"] in never or reader.UNSUPPORTED.search(r.get("message") or "")
        ):
            r["status"] = "unsupported"


def load(root, specs, known=frozenset()):
    """{(suite, engine): rows} and {(suite, engine): (tag, revision or version)}. Files in known are left out."""
    rows, origin = {}, {}
    for spec in specs:
        suite, tag, *only = spec.split(":")
        found = defaultdict(list)
        for path in sorted((root / suite / f"reads-{tag}").glob("*.jsonl")):
            for row in cases.load(path):
                if row["doc"] not in known:
                    found[row["engine"]].append(row)
        if not found:
            raise ValueError(f"no readings in {suite}:{tag}")
        for engine, got in found.items():
            if not only or engine in only[0].split(","):
                unsupported(got)
                rows[suite, engine] = got
                origin[suite, engine] = tag, got[0].get("revision") or got[0]["version"]
    return rows, origin


def first(rows):
    return [r for r in rows if r.get("threads", 1) == 1 and r.get("repeat", 0) == 0]


def share(part, whole):
    return round(part / whole, 6) if whole else None


def summarize(rows, agreement=()):
    one = first(rows)
    able = [r for r in one if r["status"] != "unsupported"]
    ended = Counter(r["status"] for r in able if r["status"] in run.FATAL)
    out = dict(
        inputs=len(one),
        documents=len({r["doc"] for r in one}),
        projects=len({r["project"] for r in one}),
        kinds=len({r["kind"] for r in one}),
        unsupported=len(one) - len(able),
        refused=sum(r["status"] == "error" for r in able),
        ended=sum(ended.values()),
        **{status: ended[status] for status in sorted(run.FATAL)},
    )
    out["ended_bound"] = share(3, len(able)) if len(able) >= 30 and not out["ended"] else None
    out["told_in_log_only"] = sum(how(r) == "log" for r in able)

    # Says so and keeps: the words still in the file.
    compared = [r for r in one if "expected" in r]
    # Two files joined: PDF and ZIP are read from the end, so the second document is a right answer too.
    joined = [r for r in compared if r["kind"] == "concatenated"]
    first_kept = [r for r in joined if r.get("intact") and r["saved"] >= 0.9 * r["intact"]]
    second = [r for r in joined if r not in first_kept and r.get("new_words", {}).get("second")]
    out.update(
        joined=len(joined),
        joined_first=len(first_kept),
        joined_second=len(second),
        joined_neither_silent=sum(
            how(r) in ("silent", "log") for r in joined if r not in first_kept and r not in second
        ),
    )
    compared = [r for r in compared if r["kind"] != "concatenated"]
    rest = [r for r in compared if r.get("intact")]
    lossy = Counter(how(r) for r in rest if r["saved"] < r["intact"])
    out.update(
        rest_inputs=len(rest),
        rest_lost=sum(lossy.values()),
        **{f"rest_{k}": lossy[k] for k in HOW},
        rest_words=sum(r["intact"] for r in rest),
        rest_kept=sum(r["saved"] for r in rest),
    )
    out["rest_kept_share"] = share(out["rest_kept"], out["rest_words"])
    out["rest_silent_words"] = sum(r["intact"] - r["saved"] for r in rest if how(r) in ("silent", "log"))
    # Losses without a witness: the damage itself may have taken the words.
    blind = [r for r in compared if r["expected"] and not r.get("intact") and r["kept"] < r["expected"]]
    out.update(blind_lost=len(blind), **{f"blind_{k}": n for k, n in Counter(how(r) for r in blind).items()})

    # Invents. What the bytes of a copy say is no invention, and a concatenated copy holds a second file: such copies
    # are left out of the count.
    read = [r for r in able if r["status"] in run.READ and "new_words" in r and r["kind"] != "concatenated"]
    new = Counter()
    for r in read:
        new.update(r["new_words"])
    made = [r for r in read if r["new_words"].get("other")]
    out.update(
        compared=len(read),
        inventing=len(made),
        inventing_silent=sum(how(r) in ("silent", "log") for r in made),
        **{f"new_{k}": new[k] for k in ("other", "piece", "file", "second", "short", "unchecked")},
    )
    out["pieces_share"] = share(new["piece"], new.total() - new["short"])

    # Rewrapped files: the same text, or the same words for rules that change the writer's own markup.
    rules = [
        r for r in able if r.get("mode") in ("text", "words") and r["kind"] != "good" and "same_text" in r
    ]
    out.update(rules=len(rules), rules_differ=sum(not r["same_" + r["mode"]] for r in rules))

    # Again: six readings of one input.
    trials = defaultdict(list)
    for r in rows:
        trials[r["doc"], r["kind"]].append((r["status"], r.get("text_sha")))
    six = [t for t in trials.values() if len(t) == 6]
    out.update(repeated=len(six), repeated_differ=sum(len(set(t)) > 1 for t in six))

    # Files of other projects: words that two other families give.
    if agreement:
        lacking = Counter()
        for a, r in agreement:
            lacking[how(r) if r["status"] in run.READ else "refused"] += a["lacking"]
        out.update(
            agree_files=len(agreement),
            agree_words=sum(a["agreed"] for a, _ in agreement),
            **{f"lack_{k}": lacking[k] for k in HOW if k != "ended"},
            **{f"lack_{k}": sum(a[k] for a, _ in agreement) for k in ("cut", "backwards", "fewer", "gone")},
        )
        out["lack_silent_share"] = share(lacking["silent"] + lacking["log"], out["agree_words"])
        out["lack_share"] = share(lacking.total(), out["agree_words"])
    return out


def agreements(root, rows, origin, runs=()):
    """Rows of agree-*.jsonl, each with the reading it judges: {(suite, engine): [(agreement, reading)]}, and the
    file that was used for each suite.

    A row judges a reading when it names its text digest, or, in older files without one, when it comes from the same
    run. The file that agree.py wrote for exactly the runs of this report counts: another one had other voters (the
    sample has Docling too), and more voters make more words agreed. Without such a file the newest one counts.
    """
    out, used = defaultdict(list), {}
    tags = defaultdict(list)
    for spec in runs:
        suite, rest = spec.split(":", 1)
        tags[suite].append(rest)
    for suite in dict.fromkeys(s for s, _ in rows):
        index = {(e, r["sha"]): r for (s, e), got in rows.items() if s == suite for r in first(got)}
        seen = set()
        paths = sorted((root / suite).glob("agree-*.jsonl"), key=lambda p: -p.stat().st_mtime)
        own = root / suite / f"agree-{'+'.join(tags[suite]).replace(':', '-').replace(',', '-')}.jsonl"
        if own in paths:
            paths = [own]
        if paths:
            used[suite] = own.name if paths == [own] else f"the newest of {len(paths)}: {paths[0].name}"
        for path in paths:
            tag = path.stem.removeprefix("agree-")
            for a in cases.load(path):
                key = a["engine"], a["sha"]
                reading = index.get(key)
                if reading is None or key in seen:
                    continue
                if (
                    (a["text_sha"] == reading.get("text_sha"))
                    if "text_sha" in a
                    else origin[suite, a["engine"]][0] == tag
                ):
                    seen.add(key)
                    out[suite, a["engine"]].append((a, reading))
    return out, used


def matrix(rows, agreed):
    """{(suite, format, engine): numbers}, with "all" as a format."""
    groups = defaultdict(list)
    agree = defaultdict(list)
    for (suite, engine), got in rows.items():
        for r in got:
            for fmt in (r["format"], "all"):
                groups[suite, fmt, engine].append(r)
        for a, r in agreed.get((suite, engine), ()):
            for fmt in (r["format"],) if r["format"] in RAW else (r["format"], "all"):
                agree[suite, fmt, engine].append((a, r))
            if r["format"] not in RAW and r["project"] not in OWN.get(engine, ()):
                agree[suite, NOT_OWN, engine].append((a, r))
                groups[suite, NOT_OWN, engine].append(r)
    return {key: summarize(got, agree.get(key, ())) for key, got in sorted(groups.items())}


def cell(n, of=None, percent=False):
    if n is None:
        return "–"
    if percent:
        return f"{100 * n:.2f} %"
    return f"{n:,}" + (f" / {of:,}" if of is not None else "")


def formats(numbers, suite, own=False):
    """The rows of a table: the totals, then every format of the suite."""
    return ["all"] + [NOT_OWN] * own + sorted({f for s, f, _ in numbers if s == suite} - {"all", NOT_OWN})


def table(numbers, suite, engines, names, value, note=""):
    lines = ["| format | " + " | ".join(engines) + " |", "|---|" + "---|" * len(engines)]
    for fmt in names:
        values = [numbers.get((suite, fmt, e)) for e in engines]
        if not any(values):
            continue
        lines.append(f"| {fmt} | " + " | ".join(value(v) if v else "–" for v in values) + " |")
    return "\n".join(lines) + (f"\n\n{note}" if note else "") + "\n"


def write(out, root, rows, origin, numbers, grow, fuzz, used=None):
    suites = list(dict.fromkeys(s for s, _ in rows))
    engines = [e for e in ENGINES if any((s, e) in rows for s in suites)]
    md = [
        "# Robustness of DocTwill against other readers",
        "",
        __doc__.split("\n\n", 1)[1].strip(),
        "",
        "## What was read",
        "",
    ]
    for suite in suites:
        limits = root / suite / "limits.json"
        md.append(
            f"* **{suite}**: "
            + ", ".join(
                f"{e} {origin[suite, e][1]} ({origin[suite, e][0]})" for e in engines if (suite, e) in origin
            )
        )
        mine = numbers.get((suite, "all", "doctwill"), {})
        if mine:
            md.append(
                f"  {mine['inputs']:,} inputs from {mine['documents']:,} documents of {mine['projects']} projects, "
                f"{mine['kinds']} kinds, {len([1 for s, f, e in numbers if s == suite and e == 'doctwill']) - 1} formats."
            )
        if limits.exists():
            md.append(f"  limits: `{json.dumps(json.loads(limits.read_text()), ensure_ascii=False)}`")
        if used and suite in used:
            md.append(f"  agreement of the readers: {used[suite]}")
    md += [
        "",
        (
            "Same limits for every engine: one process per pass in a systemd scope with 2 GiB of memory and no swap, "
            "no network (bubblewrap), 60 s of processor time per file and 900 s of wall time. An answer that a format is "
            "not supported is counted as such, not as a failure."
        ),
        "",
    ]

    md += [
        "## Silent loss first",
        "",
        (
            "Readings that lost words still in the file and said nothing (a notice only in the log counts here too: a "
            "caller does not get it with the text). Inputs with such a loss / inputs with words still in the file."
        ),
        "",
    ]
    for suite in suites:
        md.append(f"### {suite}\n")
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite, own=True),
                lambda v: (
                    cell(v["rest_silent"] + v["rest_log"], v["rest_inputs"])
                    if v["rest_inputs"]
                    else (cell(v["lack_silent_share"], percent=True) if "lack_silent_share" in v else "–")
                ),
                "On the files of other projects the cell gives the share of the words that two other families "
                "of readers give and this reading lacks without a notice. It is blind where all lose the same "
                f'words. "{NOT_OWN}" leaves out for each engine the test files of the projects it stands on: '
                + "; ".join(f"{e}: {', '.join(sorted(p))}" for e, p in OWN.items())
                + "."
                if any("lack_silent_share" in v for (s, _, _), v in numbers.items() if s == suite)
                else "",
            )
        )

    md += [
        "## Ends",
        "",
        (
            "Inputs that ended the process (crash, panic, memory, time) / inputs of a supported format. "
            "With none in n inputs, the 95 % upper bound of the rate is about 3/n, given in brackets from 30 inputs on; "
            'fewer inputs say too little for a bound. It is never "never".'
        ),
        "",
    ]
    for suite in suites:
        md.append(f"### {suite}\n")
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite),
                lambda v: (
                    cell(v["ended"], v["inputs"] - v["unsupported"])
                    + (f" (< {100 * v['ended_bound']:.2g} %)" if v["ended_bound"] else "")
                ),
            )
        )

    md += [
        "## Says so",
        "",
        (
            "Inputs that lost words still in the file: silent, told only in the log, counted as left out "
            "on purpose, told, refused with an error, ended. Then the losses without a witness, where the damage may "
            "have taken the words."
        ),
        "",
    ]
    for suite in suites:
        if not any(numbers.get((suite, "all", e), {}).get("rest_inputs") for e in engines):
            continue
        md.append(f"### {suite}\n")
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite),
                lambda v: " · ".join(str(v[f"rest_{k}"]) for k in HOW) if v["rest_inputs"] else "–",
                "Order in each cell: " + " · ".join(HOW) + ".",
            )
        )
        md.append(
            table(
                numbers,
                suite,
                engines,
                ["all"],
                lambda v: (
                    f"{v['blind_lost']} lost, {v.get('blind_silent', 0) + v.get('blind_log', 0)} silent"
                ),
            )
        )
        md.append(
            table(
                numbers,
                suite,
                engines,
                ["all"],
                lambda v: (
                    (
                        f"{v['joined_first']} first, {v['joined_second']} second, {v['joined_neither_silent']} neither and silent"
                        f" / {v['joined']}"
                    )
                    if v["joined"]
                    else "–"
                ),
                "Two files joined into one: which document the reading gives.",
            )
        )

    md += [
        "## Keeps the rest",
        "",
        "Share of the words still in the file that the reading of the damaged copy has.",
        "",
    ]
    for suite in suites:
        if not any(numbers.get((suite, "all", e), {}).get("rest_words") for e in engines):
            continue
        md.append(f"### {suite}\n")
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite),
                lambda v: cell(v["rest_kept_share"], percent=True),
            )
        )

    md += [
        "## Invents nothing",
        "",
        (
            "Readings with words that come from nowhere (silent ones in brackets) / readings "
            "compared; then the share of all new words, short ones left out, that are pieces of old words."
        ),
        "",
    ]
    for suite in suites:
        if not any(numbers.get((suite, "all", e), {}).get("compared") for e in engines):
            continue
        md.append(f"### {suite}\n")
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite),
                lambda v: f"{v['inventing']} ({v['inventing_silent']}) / {v['compared']}",
            )
        )
        md.append(table(numbers, suite, engines, ["all"], lambda v: cell(v["pieces_share"], percent=True)))

    for suite in suites:
        if any(numbers.get((suite, "all", e), {}).get("rules") for e in engines):
            md += [
                f"## Rewrapped: {suite}",
                "",
                (
                    "Rules after which the text (or the words, for a round trip through a "
                    "writer) differs / rules."
                ),
                "",
            ]
            md.append(
                table(
                    numbers,
                    suite,
                    engines,
                    formats(numbers, suite),
                    lambda v: cell(v["rules_differ"], v["rules"]) if v["rules"] else "–",
                )
            )

    if any(v["repeated"] for v in numbers.values()):
        md += [
            "## Says the same again",
            "",
            "Inputs with a different status or text in six readings / inputs read six times.",
            "",
        ]
        for suite in suites:
            md.append(f"### {suite}\n")
            md.append(
                table(
                    numbers,
                    suite,
                    engines,
                    ["all"],
                    lambda v: cell(v["repeated_differ"], v["repeated"]) if v["repeated"] else "–",
                )
            )

    agreed = [s for s in suites if any("agree_files" in numbers.get((s, "all", e), {}) for e in engines)]
    for suite in agreed:
        md += [
            f"## Files of other projects: {suite}",
            "",
            (
                "Share of the words that two other families of readers give "
                "and this one lacks, and how: silent, counted, told, refused. Then the kinds of loss: torn or joined "
                "(cut), the letters in the opposite order (backwards), fewer times (fewer), not at all (gone). "
                f'{", ".join(sorted(RAW))} is shown but not in "all": some readers print the raw drawing there.'
            ),
            "",
        ]
        md.append(
            table(
                numbers,
                suite,
                engines,
                formats(numbers, suite, own=True),
                lambda v: (
                    f"{cell(v['lack_share'], percent=True)}: "
                    + " · ".join(
                        cell(share(v[f"lack_{k}"], v["agree_words"]), percent=True)
                        for k in ("silent", "counted", "told", "refused")
                    )
                    if v.get("agree_words")
                    else "–"
                ),
            )
        )
        md.append(
            table(
                numbers,
                suite,
                engines,
                ["all"],
                lambda v: (
                    " · ".join(
                        f"{k} {cell(share(v[f'lack_{k}'], v['agree_words']), percent=True)}"
                        for k in ("cut", "backwards", "fewer", "gone")
                    )
                    if v.get("agree_words")
                    else "–"
                ),
            )
        )

    md += [
        "## Notices",
        "",
        (
            "One rule for every engine (reader.told): a notice tells of a loss when it says that content "
            "was, or may be, left out, cut or misread. The most frequent notices of each engine and the decision:"
        ),
        "",
    ]
    for engine in engines:
        seen = Counter()
        for (suite, e), got in rows.items():
            if e == engine:
                for r in first(got):
                    for n in r.get("notices") or []:
                        seen[n[:120]] += 1
        if seen:
            md.append(f"**{engine}**\n")
            md += [
                f"* {n} × {'told' if reader.told(text) else 'not told'}: `{text}`"
                for text, n in seen.most_common(8)
            ]
            md.append("")
    for title, paths in (("Time for longer documents", grow), ("Fuzzing, DocTwill only", fuzz)):
        if paths:
            md += [f"## {title}", ""]
        for path in paths:
            md += [f"From `{path.name}`:", "", "```", path.read_text().strip(), "```", ""]
    (out / "report.md").write_text("\n".join(md) + "\n")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("runs", nargs="+", help="SUITE:TAG or SUITE:TAG:ENGINE,ENGINE")
    p.add_argument("--out", type=Path, required=True)
    p.add_argument(
        "--fuzz", type=Path, action="append", default=[], help="output of fuzz.sh stats, with a heading"
    )
    p.add_argument("--grow", type=Path, action="append", default=[], help="output of grow.py ROOT --tag TAG")
    p.add_argument(
        "--known", type=Path, help="known.json of outside.py: files we worked with before, left out"
    )
    args = p.parse_args()
    known = set(json.loads(args.known.read_text())) if args.known else set()
    rows, origin = load(args.root, args.runs, known)
    agreed, used = agreements(args.root, rows, origin, args.runs)
    numbers = matrix(rows, agreed)
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "numbers.json").write_text(
        json.dumps(
            [dict(suite=s, format=f, engine=e, origin=origin[s, e], **v) for (s, f, e), v in numbers.items()],
            indent=1,
        )
        + "\n"
    )
    write(args.out, args.root, rows, origin, numbers, args.grow, args.fuzz, used)
    print(f"{len(numbers)} groups; {args.out / 'report.md'}")


if __name__ == "__main__":
    main()
