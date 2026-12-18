"""What a folder of results was made from (second review of the benchmark, 17 December 2026: its common cause).

Every scorer writes one record, identity.json, beside its rows, with write(): the other readers' texts that it read
(one hash of their answers, texts()), the build of DocTwill whose run it read (commit, native module and whether its
tree was changed, build()), the hash of each reference, the manifest its files come from, its split, the files it
scored (their names are their hashes: a count and one hash of the sorted list) and the file of its rows, one row per
file and reader. The page takes a folder only with such a record (Page.take). It stops where a folder names other
texts, another build, a changed or unknown tree, another reference, another version of a reader or a split that does
not hold its own, and where a reader lacks a row for a file of the split that it can take (Page.rows). The page splits
the rows itself: rows over another set of files (the fresh files, olmOCR-bench) are not split, and say so.
"""

from __future__ import annotations

import hashlib
import json
import time
from pathlib import Path

FILE = "identity.json"
PDF_ONLY = ("pymupdf4llm",)  # given PDF files only


def sha256(path):
    """The SHA-256 of a file, or of a folder: of the name and hash of every file in it, sorted."""
    path = Path(path)
    h = hashlib.sha256()
    if path.is_dir():
        for p in sorted(x for x in path.rglob("*") if x.is_file()):
            h.update(f"{p.relative_to(path)}\t{sha256(p)}\n".encode())
        return h.hexdigest()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def digest(names):
    """A set of files as a count and one hash of their sorted names (a file's name is its own hash)."""
    names = sorted(set(names))
    return {"count": len(names), "sha256": hashlib.sha256("\n".join(names).encode()).hexdigest()}


def texts(outputs):
    """The other readers' texts in an outputs folder (rivals.py export or the recorded outputs) as one hash: every
    answer of every reader that is not DocTwill, as (reader, file, status, hash of its text)."""
    lines = []
    for folder in sorted(
        p for p in Path(outputs).iterdir() if p.is_dir() and not p.name.startswith("doctwill")
    ):
        for path in sorted(folder.glob("worker-*.jsonl")):
            for line in path.read_text(encoding="utf-8").splitlines():
                if line.strip():
                    r = json.loads(line)
                    lines.append(f"{folder.name}\t{r['file']}\t{r.get('status')}\t{r.get('sha') or ''}")
    return hashlib.sha256("\n".join(sorted(lines)).encode()).hexdigest()


def build(run):
    """The build of DocTwill whose run a scorer read, from the run's run.json (read.py, ingest.py): its commit, the
    SHA-256 of its native module and whether its tree was changed; None for what the run does not name, so that an
    unknown tree never passes for an unchanged one."""
    about = json.loads((Path(run) / "run.json").read_text())
    modified = about.get("modified")
    modified = {"True": True, "False": False, "true": True, "false": False}.get(modified, modified)
    return {
        "commit": about.get("commit") or "",
        "native": about.get("native_sha256") or "",
        "modified": modified if isinstance(modified, bool) else None,
    }


def write(
    folder,
    scorer,
    split,
    files,
    *,
    corpus=None,
    texts=None,
    doctwill=None,
    versions=None,
    references=None,
    rows=None,
    checks=None,
):
    """Write a scorer's record into `folder`: `corpus` is the hash of the manifest its files come from, `texts` the
    hash of the other readers' texts it read (texts()), `doctwill` the build of DocTwill's run it read (build()),
    `references` {name: path, or a hash already made} of what it scored against, `rows` its file of rows, `checks`
    counts that a page may say (such as rescore.py's differences from the recorded ledger)."""
    record = {
        "scorer": scorer,
        "made": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "split": split,
        "corpus": corpus,
        "files": digest(files),
        "texts": texts,
        "doctwill": doctwill,
        "versions": dict(versions or {}),
        "references": {
            name: sha256(value) if isinstance(value, Path) else str(value)
            for name, value in (references or {}).items()
        },
        "rows": rows,
        "checks": dict(checks or {}),
    }
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    (folder / FILE).write_text(json.dumps(record, indent=1, sort_keys=True) + "\n")
    return record


def read(folder, scorer=None):
    """A folder's record; a folder without one is refused."""
    path = Path(folder) / FILE
    if not path.exists():
        raise SystemExit(
            f"{folder} has no {FILE}: the page takes no result that does not say what it was made from"
        )
    record = json.loads(path.read_text())
    if scorer and record.get("scorer") != scorer:
        raise SystemExit(f"{folder} holds results of {record.get('scorer')}, not of {scorer}")
    return record


class Page:
    """One page's own identity, and every record that it takes: they must agree. `files` maps each file of the page's
    split to its format; `corpus` is the hash of the page's manifest; `texts` and `doctwill` are what the page itself
    reads (texts(), build())."""

    def __init__(self, split, files, corpus, texts, doctwill):
        self.split, self.files, self.corpus, self.texts, self.doctwill = split, files, corpus, texts, doctwill
        self.taken = {}  # folder -> record
        self.references = {}  # name -> (hash, folder)
        self.versions = {}  # reader -> (version, folder)

    def splits(self, record):
        """Whether the page splits a record's rows: only rows over the page's own manifest."""
        return record.get("corpus") == self.corpus

    def take(self, folder, scorer, own=True, split=None):
        """A scorer's record for this page, checked against the page and against every record taken before. A record
        over another corpus is refused unless `own` is False (results over files from elsewhere, such as olmOCR-bench
        or dist/fresh, which the page does not split). Its split is all files or the page's own, or with `split` that
        one: a study of a part of the corpus that every page shows as such (seen_bank.py, the development files)."""
        r = read(folder, scorer)
        where = f"{folder} ({scorer})"
        if own and not self.splits(r):
            raise SystemExit(
                f"{where} was made over another corpus ({str(r.get('corpus'))[:12]}) than this page "
                f"({str(self.corpus)[:12]})"
            )
        if split is not None and r["split"] != split:
            raise SystemExit(f"{where} holds the {r['split']} files: it studies the {split} files")
        if split is None and r["split"] not in ("all", self.split):
            raise SystemExit(
                f"{where} holds the {r['split']} files and this page the {self.split} files: make it over all "
                "files or over this split"
            )
        if self.splits(r) and r.get("texts") not in (None, self.texts):
            raise SystemExit(
                f"{where} scored other texts of the other readers ({str(r['texts'])[:12]}) than this page reads "
                f"({str(self.texts)[:12]})"
            )
        made = r.get("doctwill")
        if made is not None:
            if made.get("modified") is not False:
                raise SystemExit(f"{where} scored a DocTwill run from a changed or unknown tree")
            mine = self.doctwill or {}
            if not made.get("native") or not mine.get(
                "native"
            ):  # a commit alone names no build: it can be built again
                raise SystemExit(f"{where} or this page names no SHA-256 of DocTwill's native module")
            native = made["native"] != mine["native"]
            if made.get("commit") != mine.get("commit") or native:
                raise SystemExit(
                    f"{where} scored another build of DocTwill (commit {made.get('commit') or '?'}, native module "
                    f"{(made.get('native') or '?')[:12]}) than this page ({mine.get('commit') or '?'}, "
                    f"{(mine.get('native') or '?')[:12]})"
                )
        for name, value in sorted((r.get("references") or {}).items()):
            first = self.references.setdefault(name, (value, folder))
            if first[0] != value:
                raise SystemExit(f"{where} names another {name} than {first[1]}")
        for reader, value in sorted((r.get("versions") or {}).items()):
            first = self.versions.setdefault(reader, (value, folder))
            if value and first[0] and first[0] != value:
                raise SystemExit(
                    f"{where} ran another version of {reader} ({value}) than {first[1]} ({first[0]})"
                )
        self.taken[str(folder)] = r
        return r

    def named(self, where, record, readers):
        """A record whose rows hold DocTwill (any of its views) names the build that they come from, so that this page
        checks it; only a record without DocTwill, such as the panel that reads no text, names none. A page whose own
        build is not recorded checks nothing and claims nothing (build.py)."""
        unnamed = record.get("doctwill") is None and any(str(r).startswith("doctwill") for r in readers)
        if self.doctwill is not None and unnamed:
            raise SystemExit(f"{where} holds rows of DocTwill and names no build of it")

    def rows(self, folder, record, found, reader="engine", file="file", readers=(), whole=False):
        """The rows of a folder over this page's files. Its rows must be over the files its record names, and every
        reader, those of `readers` too, must have a row for each file of the split that it can take (PyMuPDF4LLM: the
        PDF files); with `whole`, for every file of the split, not only those the scorer was given. Rows over another
        set of files are all kept: the page does not split them (splits())."""
        self.named(folder, record, {x.get(reader) for x in found})
        universe = {x[file] for x in found}
        if digest(universe) != record["files"]:
            raise SystemExit(f"{folder}: its rows are not over the files that its record names")
        if not self.splits(record):
            return list(found)
        if whole and set(self.files) - universe:
            lacking = len(set(self.files) - universe)
            raise SystemExit(
                f"{folder} has no row for {lacking} of the {len(self.files):,} {self.split} files"
            )
        chosen = {f for f in universe if f in self.files}
        for e in sorted({x[reader] for x in found} | set(readers)):
            have = {x[file] for x in found if x[reader] == e and x[file] in chosen}
            pdf = {f for f in chosen if self.files[f] == "pdf"}
            if have != chosen and not (e in PDF_ONLY and have == pdf):
                lacking = len((pdf if e in PDF_ONLY else chosen) - have) or len(chosen - have)
                raise SystemExit(
                    f"{folder}: {e} has no row for {lacking} {'file' if lacking == 1 else 'files'} of the "
                    f"{self.split} files"
                )
        return [x for x in found if x[file] in chosen]
