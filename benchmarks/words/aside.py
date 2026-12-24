"""What stands in a file but not on its pages, taken from the file itself by none of the readers that we compare.

  python -I benchmarks/words/aside.py take FILES OUT.jsonl.gz [--jobs 4] [--formats pdf ...]
  python -I benchmarks/words/aside.py add REFS OUT --aside OUT.jsonl.gz [--inside FOLDER]

Such words count neither for nor against any reader (rule 24 of claims/CONDITIONS-040.md, 24 December 2026).

`take` writes one JSON line a file, {"sha256", "words"}. FILES is a folder with FORMAT/files/SHA256[.EXT].

Office files
  names of files      pictures, sounds, films and other files of the package, and its thumbnail
  addresses           of links and linked files, as often as the part uses them; names of places inside the document;
                      the address in a HYPERLINK field
  numbers of pages    of slides and pages of notes, as the field stores them; digits of the headers and feet of Word
                      files; numbers of footnotes, endnotes and comments
  names of sheets     that a person sees (the reference has the cells alone)
  labels              that a reader sets beside what is there: "Notes" for each page of notes; "chart" with its kind,
                      "category" and "series 1" for each chart; "error" for each cell with an error value; "footnote"
                      and "ref" for each note. No words for what is not there (NaN, None, Unnamed), and nothing that a
                      reader writes in sentences of its own
PDF files (with PyMuPDF)
  addresses of links, titles of the bookmarks, names and values of form fields, words of notes that are pinned to a
  page, names of attached files

`add` writes the references of claims/seen.py again with one more kind, "inside", which holds these words and those of
the files inside a document (the folder that inside.py wrote).
"""

from __future__ import annotations

import argparse
import collections
import gzip
import html
import importlib.util
import json
import multiprocessing
import os
import re
import shutil
import signal
import zipfile
import zlib
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]

FORMATS = ("docx", "pptx", "xlsx", "xlsm", "pdf")
KIND_OF_CHART = {
    b"barChart": "column bar clustered stacked",
    b"bar3DChart": "column bar clustered stacked 3 d",
    b"pieChart": "pie",
    b"pie3DChart": "pie 3 d",
    b"ofPieChart": "pie bar of",
    b"lineChart": "line stacked",
    b"line3DChart": "line 3 d",
    b"areaChart": "area stacked",
    b"area3DChart": "area stacked 3 d",
    b"scatterChart": "scatter xy",
    b"doughnutChart": "doughnut",
    b"radarChart": "radar",
    b"bubbleChart": "bubble",
    b"stockChart": "stock",
    b"surfaceChart": "surface",
    b"surface3DChart": "surface 3 d",
}
STATE = {}


def words(text):
    """The words of a text, cut as every text of the count is (claims/seen.py, words)."""
    if "words" not in STATE:
        spec = importlib.util.spec_from_file_location("words_seen", BASE / "claims/seen.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        STATE["words"] = module.words
    return STATE["words"](text)


def text(raw):
    return html.unescape(raw.decode("utf-8", "replace"))


def office(path, fmt):
    out = []
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        have = set(names)

        def part(name):
            try:
                return z.read(name) if name in have else b""
            except Exception:  # noqa: BLE001 - a part that is broken
                return b""

        for n in names:
            low = f"/{n.lower()}"
            if not n.endswith("/") and (
                "/media/" in low or "/embeddings/" in low or low.startswith("/docprops/thumbnail")
            ):
                out.append(n.rsplit("/", 1)[-1])
        for n in names:
            low = n.lower()
            if low.endswith(".rels"):
                raw = part(n)
                if b"External" not in raw:
                    continue
                body = part(
                    n.replace("_rels/", "", 1).removesuffix(".rels") if n.count("_rels/") == 1 else ""
                )
                used = collections.Counter(re.findall(rb"""\br:\w+=["']([^"']{1,80})["']""", body))
                for rel in re.findall(rb"<(?:\w+:)?Relationship\b[^>]*>", raw):
                    if b'TargetMode="External"' in rel or b"TargetMode='External'" in rel:
                        target, i = (
                            re.search(rb"""\bTarget=["']([^"']*)""", rel),
                            re.search(rb"""\bId=["']([^"']*)""", rel),
                        )
                        if target:
                            uses = used[i[1]] if i else 1
                            out += [text(target[1])] * min(max(1, uses), 5000)
            elif low.endswith(".xml") and low.startswith(("word/", "ppt/", "xl/")):
                if (
                    "/theme/" in low
                    or "/media/" in low
                    or low.startswith(("xl/sharedstrings", "xl/calcchain"))
                ):
                    continue
                raw = part(n)
                if low.startswith("word/"):
                    out += [text(a) for a in re.findall(rb"""\bw:anchor=["']([^"']+)""", raw)]
                    for field in re.findall(rb"<w:instrText[^>]*>([^<]*)<", raw) + re.findall(
                        rb"""<w:fldSimple[^>]*\bw:instr=["']([^>]*)>""", raw
                    ):
                        if b"HYPERLINK" in field.upper():
                            out += re.findall(r'"([^"]+)"', text(field).replace("“", '"').replace("”", '"'))
                    if re.match(r"word/(?:header|footer)\d*\.xml", low):
                        out += [
                            t
                            for t in re.findall(
                                r"\d+",
                                " ".join(text(t) for t in re.findall(rb"<w:t(?:\s[^>]*)?>([^<]*)<", raw)),
                            )
                        ]
                    for kind, label in (
                        ("footnotes", b"footnote"),
                        ("endnotes", b"endnote"),
                        ("comments", b"comment"),
                    ):
                        if low == f"word/{kind}.xml":
                            count = len(re.findall(rb"<w:" + label + rb"\b(?![^>]*w:type=)", raw))
                            for i in range(1, min(count, 5000) + 1):
                                out += [f"{i} {i} {label.decode()} {label.decode()} ref"]
                elif low.startswith("ppt/"):
                    for field in re.findall(
                        rb"""<a:fld\b[^>]*\btype=["']slidenum["'][^>]*>(.*?)</a:fld>""", raw, re.DOTALL
                    ):
                        out += [text(t) for t in re.findall(rb"<a:t>([^<]*)<", field)]
                    if re.match(r"ppt/notesslides/[^/]+\.xml", low):
                        out.append("notes")
                    out += [text(a) for a in re.findall(rb"""\baction=["'](ppaction:[^"']+)""", raw)]
                elif low == "xl/workbook.xml":
                    for sheet in re.findall(rb"<(?:\w+:)?sheet\b[^>]*>", raw):
                        name, state = (
                            re.search(rb'\bname="([^"]*)"', sheet),
                            re.search(rb'\bstate="([^"]*)"', sheet),
                        )
                        if name and (not state or state[1] == b"visible"):
                            out.append(text(name[1]))
                elif low.startswith(("xl/worksheets/", "xl/chartsheets/")):
                    out += ["error"] * len(re.findall(rb"""\bt=["']e["']""", raw))
                    out += [
                        text(a)
                        for a in re.findall(rb"""<(?:\w+:)?hyperlink\b[^>]*\blocation=["']([^"']+)""", raw)
                    ]
                if "/charts/chart" in low:
                    out.append(
                        "chart category value values unsupported "
                        + " ".join(v for k, v in KIND_OF_CHART.items() if b":" + k in raw or b"<" + k in raw)
                    )
                    series = len(re.findall(rb"<(?:\w+:)?ser>", raw)) or len(
                        re.findall(rb"<(?:\w+:)?series\b", raw)
                    )
                    out += [f"series {i}" for i in range(1, min(series, 500) + 1)]
    return out


def pdf(path):
    import pymupdf as fitz

    fitz.TOOLS.mupdf_display_errors(False)
    fitz.TOOLS.mupdf_display_warnings(False)
    out = []
    with fitz.open(path, filetype="pdf") as doc:
        if doc.needs_pass and not doc.authenticate(""):
            return out
        try:
            out += [str(x[1]) for x in doc.get_toc(simple=True)]
        except Exception:  # noqa: BLE001, S110 - broken bookmarks
            pass
        try:
            out += list(doc.embfile_names())
        except Exception:  # noqa: BLE001, S110
            pass
        for page in doc:
            try:
                out += [str(x.get("uri") or x.get("file") or "") for x in page.get_links()]
                for a in page.annots() or ():
                    out += [a.info.get("content", ""), a.info.get("title", ""), a.info.get("subject", "")]
                for w in page.widgets() or ():
                    out += [w.field_name or "", w.field_label or "", str(w.field_value or "")]
            except Exception:  # noqa: BLE001, S112 - a broken page
                continue
    return out


def late(*_):
    raise TimeoutError


def one(job):
    fmt, path = job
    signal.signal(signal.SIGALRM, late)
    signal.alarm(40)
    try:
        pieces = pdf(path) if fmt == "pdf" else office(path, fmt)
        found = words("\n".join(pieces))
        return fmt, Path(path).name.split(".")[0], " ".join(found), ""
    except BaseException as exc:  # noqa: BLE001 - counted
        return fmt, Path(path).name.split(".")[0], "", type(exc).__name__
    finally:
        signal.alarm(0)


def take(a):
    work = [
        (f, str(p))
        for f in a.formats
        if (a.files / f / "files").is_dir()
        for p in (a.files / f / "files").iterdir()
    ]
    work.sort(key=lambda x: -Path(x[1]).stat().st_size)
    n, some, bad = collections.Counter(), collections.Counter(), collections.Counter()
    with (
        multiprocessing.get_context("spawn").Pool(a.jobs) as pool,
        gzip.open(a.out, "wt", encoding="utf-8", compresslevel=4) as f,
    ):
        for fmt, sha, found, error in pool.imap_unordered(one, work, chunksize=4):
            n[fmt] += 1
            bad[fmt, error] += bool(error)
            if found:
                some[fmt] += 1
                f.write(json.dumps({"sha256": sha, "words": found}, ensure_ascii=False) + "\n")
    print(
        {k: f"{some[k]} of {v} files" for k, v in sorted(n.items())},
        "not read:",
        {" ".join(k): v for k, v in bad.items() if v},
    )


def labels(inner):
    """The label "error" for each error value in the sheets of inner files, as Tika writes it: ERROR:#REF!"""
    c = collections.Counter(inner)
    return ["error"] * (
        sum(c[x] for x in ("ref", "div", "value", "name", "num", "null")) + min(c["n"], c["a"])
    )


def add(a):
    extra = {}
    with gzip.open(a.aside, "rt", encoding="utf-8") as f:
        for r in map(json.loads, f):
            extra[r["sha256"]] = r["words"].split()
    for p in (a.inside / "words").glob("*.txt.z") if a.inside else ():
        inner = zlib.decompress(p.read_bytes()).decode().split()
        extra[p.name.split(".")[0]] = extra.get(p.name.split(".")[0], []) + inner + labels(inner)
    (a.out / "refs").mkdir(parents=True)
    n = 0
    for p in a.refs.iterdir():
        if p.is_file():
            shutil.copy(p, a.out / p.name)
    for p in (a.refs / "refs").iterdir():
        found = extra.get(p.name.split(".")[0])
        if found:
            reference = json.loads(zlib.decompress(p.read_bytes()))
            reference["kinds"]["inside"] = " ".join(found)
            (a.out / "refs" / p.name).write_bytes(zlib.compress(json.dumps(reference).encode(), 6))
            n += 1
        else:
            os.link(p, a.out / "refs" / p.name)
    print(n, "references with one kind more")


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = p.add_subparsers(dest="command", required=True)
    q = commands.add_parser("take")
    q.add_argument("files", type=Path)
    q.add_argument("out", type=Path)
    q.add_argument("--jobs", type=int, default=4)
    q.add_argument("--formats", nargs="+", choices=FORMATS, default=list(FORMATS))
    q = commands.add_parser("add")
    q.add_argument("refs", type=Path, help="a folder of claims/seen.py refs")
    q.add_argument("out", type=Path)
    q.add_argument("--aside", type=Path, required=True)
    q.add_argument("--inside", type=Path, help="the folder that inside.py wrote")
    a = p.parse_args(argv)
    {"take": take, "add": add}[a.command](a)


if __name__ == "__main__":
    main()
