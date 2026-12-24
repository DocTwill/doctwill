"""What stands in a file beside its pages, taken from the file itself, by none of the readers that are compared.

  python -I benchmarks/metadata/items.py FILES OUT.jsonl.gz [--jobs 16]

FILES holds a folder for each format (pdf, docx, pptx, xlsx, xlsm) with the files, named by their SHA-256. PyMuPDF opens
the PDFs. The files are other people's: run this without network and without rights. The kinds:

  addresses    of links (Office: relationships of the type hyperlink and HYPERLINK fields; PDF: links to an address)
  file names   of pictures, sounds, films and other files in an Office package; of files attached to a PDF
  sheet names  of the sheets that a person sees
  bookmarks    of a PDF, their titles
  form fields  of a PDF, their names
  pinned notes on a page of a PDF, their words

One line a file: {"sha256", "format", "kinds": {kind: [item, ...]}}. Every item stands there once, and at most 3,000 of a
kind do, those with the smallest SHA-256.
"""

from __future__ import annotations

import argparse
import collections
import gzip
import hashlib
import html
import json
import multiprocessing
import re
import signal
import zipfile
from pathlib import Path

MOST, SECONDS = 3000, 60
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")


def text(raw):
    return html.unescape(raw.decode("utf-8", "replace"))


def attribute(tag, name):
    found = re.search(rb"""\b%s=(?:"([^"]*)"|'([^']*)')""" % name, tag)
    return text(found[1] if found[1] is not None else found[2]) if found else None


def office(path):
    """The items of a DOCX, PPTX, XLSX or XLSM file."""
    out = collections.defaultdict(set)
    with zipfile.ZipFile(path) as z:
        for name in z.namelist():
            low = name.lower()
            if not name.endswith("/") and ("/media/" in f"/{low}" or "/embeddings/" in f"/{low}"):
                out["file names"].add(name.rsplit("/", 1)[-1])
            try:
                if low.endswith(".rels"):
                    raw = z.read(name)
                    for tag in (
                        re.findall(rb"<(?:\w+:)?Relationship\b[^>]*>", raw) if b"External" in raw else ()
                    ):
                        target = attribute(tag, b"Target")
                        if (
                            b"External" in tag
                            and target
                            and (attribute(tag, b"Type") or "").endswith("/hyperlink")
                        ):
                            out["addresses"].add(target)
                elif low.startswith("word/") and low.endswith(".xml") and "/theme/" not in low:
                    for field in re.findall(rb"<w:instrText[^>]*>([^<]*)<", z.read(name)):
                        if b"HYPERLINK" in field.upper() and b"\\l" not in field:
                            code = text(field).replace("\u201c", '"').replace("\u201d", '"')
                            out["addresses"].update(re.findall(r'HYPERLINK\s+"([^"]+)"', code, re.IGNORECASE))
                elif low == "xl/workbook.xml":
                    for tag in re.findall(rb"<(?:\w+:)?sheet\b[^>]*>", z.read(name)):
                        if (attribute(tag, b"state") or "visible") == "visible":
                            out["sheet names"].add(attribute(tag, b"name"))
            except Exception:  # noqa: BLE001, S112 - a broken part of a file: the others still count
                continue
    return out


def pdf(path):
    """The items of a PDF file."""
    import pymupdf

    pymupdf.TOOLS.mupdf_display_errors(False)
    pymupdf.TOOLS.mupdf_display_warnings(False)
    out = collections.defaultdict(set)
    with pymupdf.open(path, filetype="pdf") as doc:
        if doc.needs_pass and not doc.authenticate(""):
            return out
        try:
            out["bookmarks"].update(str(entry[1]).strip() for entry in doc.get_toc(simple=True))
            out["file names"].update(doc.embfile_names())
        except Exception:  # noqa: BLE001, S110 - broken bookmarks: the pages still count
            pass
        for page in doc:
            try:
                out["addresses"].update(link["uri"] for link in page.get_links() if link.get("uri"))
                for note in page.annots() or ():
                    words = (note.info.get("content") or "").strip()
                    if note.type[1] != "FreeText" and words:  # a free text is painted on the page
                        out["pinned notes"].add(words[:2000])
                out["form fields"].update(
                    field.field_name for field in page.widgets() or () if field.field_name
                )
            except Exception:  # noqa: BLE001, S112 - a broken page: the others still count
                continue
    return out


def late(*_):
    raise TimeoutError


def one(job):
    fmt, path = job
    signal.signal(signal.SIGALRM, late)
    signal.alarm(SECONDS)
    sha = Path(path).name.split(".")[0]
    try:
        kinds = {}
        for kind, items in (pdf(path) if fmt == "pdf" else office(path)).items():
            some = [x for x in items if x and x.strip()]
            some.sort(key=lambda x: hashlib.sha256(x.encode("utf-8", "replace")).digest())
            if some:
                kinds[kind] = some[:MOST]
        return fmt, sha, kinds, ""
    except BaseException as exc:  # noqa: BLE001 - counted and printed
        return fmt, sha, {}, type(exc).__name__
    finally:
        signal.alarm(0)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("files", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--jobs", type=int, default=16)
    a = p.parse_args(argv)
    work = [(f, str(x)) for f in FORMATS if (a.files / f).is_dir() for x in (a.files / f).iterdir()]
    work.sort(key=lambda x: -Path(x[1]).stat().st_size)
    seen, bad = collections.Counter(), collections.Counter()
    with (
        multiprocessing.get_context("spawn").Pool(a.jobs) as pool,
        gzip.open(a.out, "wt", encoding="utf-8", errors="replace") as f,
    ):
        for fmt, sha, kinds, error in pool.imap_unordered(one, work, chunksize=4):
            seen.update([f"{fmt} files", *(f"{fmt} {kind}" for kind in kinds)])
            bad.update([f"{fmt} {error}"] if error else [])
            if kinds:
                f.write(json.dumps({"sha256": sha, "format": fmt, "kinds": kinds}, ensure_ascii=False) + "\n")
    print(dict(sorted(seen.items())), "| not read:", dict(bad))


if __name__ == "__main__":
    main()
