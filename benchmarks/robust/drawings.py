"""Damaged drawings, and whether the reader says so.

    drawings.py make ROOT OUT [--per 6]   the drawings and their damaged copies, for net.py and for check
    drawings.py check ENV OUT [--jobs 24] to_png and a reading with a recognizer, each copy against its intact one

make takes up to PER distinct SVG, EMF and WMF parts of each kind from the published DOCX and PPTX files of the open
half, spread over their sizes. Each gives the drawing and its gzip form (SVGZ, EMZ, WMZ), damaged copies of both (cut at
10, 50 and 90 %, without the last 100 bytes, 10 bytes changed, 512 bytes of noise), and the package that held it with
the part replaced by each damaged copy. Names make net.py read them with a recognizer: end0-FMT+ocr-SHA12.EXT;
manifest.jsonl ties each copy to its intact drawing.

check draws every drawing with to_png and reads it with a recognizer of the caller's own, each in a child of its own
with 4 GiB and 60 s. A cut copy cannot give the intact picture: it must end in an error, or its reading must say that
the drawing is damaged (decided 17 December for pictures and pages, finding 61). A changed byte can rightly give another
picture."""

import argparse
import gzip
import hashlib
import io
import json
import resource
import subprocess
import sys
import zipfile
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

KINDS = ("cut-10", "cut-50", "cut-90", "tail-100", "change-10", "noise-512")
DRAW = {".svg": "svg", ".svgz": "svgz", ".emf": "emf", ".emz": "emz", ".wmf": "wmf", ".wmz": "wmz"}
GZ = {"svg": "svgz", "emf": "emz", "wmf": "wmz"}
CHILD = r"""
import hashlib, json, sys, warnings
import doctwill
path, ext = sys.argv[1], sys.argv[2]
raw, out = open(path, "rb").read(), {}
class Caller:
    def recognize(self, picture, pages):
        return "A picture of %d bytes." % len(picture)
try:
    out["pages"] = [hashlib.sha256(p).hexdigest()[:16] for p in doctwill.to_png(raw)]
except Exception as e:
    out["png_error"] = type(e).__name__ + ": " + str(e)[:100]
try:
    d = doctwill.Loader(ocr=Caller()).load_bytes("input." + ext, raw)
    out["told"] = [str(w)[:120] for w in d.warnings]
    out["chars"] = len(d.content)
except Exception as e:
    out["read_error"] = type(e).__name__ + ": " + str(e)[:100]
print(json.dumps(out))
"""


def make(root, out, per):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from damage import mutate

    out.mkdir(parents=True, exist_ok=True)
    rows = []

    def write(fmt, data, **row):
        name = f"end0-{fmt}+ocr-{hashlib.sha256(data).hexdigest()[:12]}.{fmt}"
        (out / name).write_bytes(data)
        rows.append({"name": name, **row})

    def holder(pkg, member, data):
        buf = io.BytesIO()
        with zipfile.ZipFile(pkg) as z, zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as w:
            for info in z.infolist():
                w.writestr(info, data if info.filename == member else z.read(info))
        return buf.getvalue()

    found, seen = {}, set()
    for line in (root / "foreign/open/cases.jsonl").read_text().splitlines():
        c = json.loads(line)
        path = root / "foreign/cache" / c["sha"]
        if c["format"] not in ("docx", "pptx") or not path.exists():
            continue
        try:
            z = zipfile.ZipFile(path)
        except Exception:  # noqa: BLE001, S112
            # A damaged or foreign file can fail in any way: it is skipped.
            continue
        with z:
            for info in z.infolist():
                fmt = DRAW.get(Path(info.filename).suffix.lower())
                if fmt and 0 < info.file_size < 2 << 20:
                    try:
                        data = z.read(info)
                    except Exception:  # noqa: BLE001, S112
                        # A damaged member can fail in any way: it is skipped.
                        continue
                    h = hashlib.sha256(data).hexdigest()
                    if h not in seen:
                        seen.add(h)
                        found.setdefault(fmt, []).append((len(data), data, path, info.filename, c["format"]))
    for fmt, items in sorted(found.items()):
        items.sort(key=lambda x: x[0])
        pick = [items[i * (len(items) - 1) // max(per - 1, 1)] for i in range(min(per, len(items)))]
        for size, data, pkg, member, pkgfmt in {id(x): x for x in pick}.values():
            source = hashlib.sha256(data).hexdigest()[:12]
            for form, d in [(fmt, data)] + ([(GZ[fmt], gzip.compress(data, mtime=0))] if fmt in GZ else []):
                write(form, d, source=source, form=form, kind="good")
                for kind, _, bad in mutate.copies(d, form):
                    if kind in KINDS:
                        write(form, bad, source=source, form=form, kind=kind)
                        if form == fmt:
                            write(
                                pkgfmt,
                                holder(pkg, member, bad),
                                source=source,
                                form=pkgfmt,
                                kind=kind,
                                holder=True,
                            )
    (out / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    print("drawings found:", {k: len(v) for k, v in found.items()}, "files:", len(rows))


def limits():
    resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))
    resource.setrlimit(resource.RLIMIT_CPU, (60, 62))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def one(python, path, ext):
    try:
        r = subprocess.run(
            [python, "-I", "-c", CHILD, str(path), ext],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=300,
            preexec_fn=limits,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return {"end": "over 300 s"}
    line = next((x for x in r.stdout.splitlines() if x.startswith("{")), None)
    return (
        json.loads(line)
        if line
        else {"end": f"signal {-r.returncode}" if r.returncode < 0 else f"exit {r.returncode}"}
    )


def check(env, out, jobs):
    rows = [json.loads(x) for x in (out / "manifest.jsonl").read_text().splitlines()]
    rows = [r for r in rows if not r.get("holder")]
    with ThreadPoolExecutor(jobs) as pool:
        got = list(pool.map(lambda r: one(str(env / "bin/python"), out / r["name"], r["form"]), rows))
    intact = {(r["source"], r["form"]): g for r, g in zip(rows, got) if r["kind"] == "good"}
    table, told, quiet = defaultdict(Counter), Counter(), []
    for r, g in zip(rows, got):
        if r["kind"] == "good":
            continue
        base = intact.get((r["source"], r["form"]), {})
        if "end" in g:
            v = "ended"
        elif "png_error" in g:
            v = "error"
        elif "pages" not in base:
            v = "intact not drawn"
        elif g["pages"] == base["pages"]:
            v = "same"
        else:
            v = (
                "other, read says so"
                if g.get("told") and g.get("told") != base.get("told")
                else "other, without a word"
            )
        table[r["form"], "cut" if r["kind"].startswith(("cut", "tail")) else "changed"][v] += 1
        if v == "other, without a word":
            quiet.append((r["form"], r["kind"], r["source"]))
        for t in g.get("told", []) if v == "other, read says so" else []:
            told[t[:90]] += 1
    # The reading with a recognizer of each copy whose intact drawing is drawn: an error, a notice that the intact
    # reading lacks, or nothing more than the intact reading says.
    read = defaultdict(Counter)
    for r, g in zip(rows, got):
        base = intact.get((r["source"], r["form"]), {})
        if r["kind"] == "good" or "pages" not in base or "end" in g:
            continue
        v = (
            "error"
            if "read_error" in g
            else "a notice more"
            if set(g.get("told", [])) - set(base.get("told", []))
            else "no notice more"
        )
        read[r["form"], "cut" if r["kind"].startswith(("cut", "tail")) else "changed"][v] += 1
    states = ("error", "same", "other, read says so", "other, without a word", "intact not drawn", "ended")
    drawn = sum("pages" in g for g in intact.values())
    print(f"{len(rows)} drawings and damaged copies; intact ones drawn {drawn} of {len(intact)}\n")
    print("| form | damage | copies | " + " | ".join(states) + " |")
    print("|---|---|---|" + "---|" * len(states))
    for (form, kind), c in sorted(table.items()):
        print(f"| {form} | {kind} | {c.total()} | " + " | ".join(str(c[s]) for s in states) + " |")
    print("\nreading with a recognizer, copies of drawings whose intact copy is drawn:\n")
    print("| form | damage | copies | error | a notice more | no notice more |\n|---|---|---|---|---|---|")
    for (form, kind), c in sorted(read.items()):
        print(
            f"| {form} | {kind} | {c.total()} | {c['error']} | {c['a notice more']} | {c['no notice more']} |"
        )
    print(
        "\nwhat the readings say when the picture differs:",
        *[f"\n  {n:4} {t}" for t, n in told.most_common(6)],
    )
    print("\nother pictures without a word (form, damage, drawing):", *[f"\n  {q}" for q in sorted(quiet)])
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mode", choices=("make", "check"))
    p.add_argument("first", type=Path, help="ROOT for make, ENV for check")
    p.add_argument("out", type=Path)
    p.add_argument("--per", type=int, default=6)
    p.add_argument("--jobs", type=int, default=24)
    args = p.parse_args()
    if args.mode == "make":
        return make(args.first, args.out, args.per)
    return check(args.first, args.out, args.jobs)


if __name__ == "__main__":
    sys.exit(main())
