"""The benchmarks archive of a GitHub release: python -I scripts/bench_zip.py REPO SHA OUT_DIR

The recipe that began with doctwill-0.1.1-benchmarks.zip and made the archives of 0.2.0 and 0.2.1 (the 0.2.1 one is rebuilt
byte for byte): benchmarks/ and docs/ of the release commit with LICENSE-MIT, LICENSE-APACHE and
THIRD-PARTY-NOTICES.txt, under doctwill-VERSION-benchmarks/. Rule for this archive: no document (18 December 2026), and no
question or answer but the published ones, the lists of benchmarks/questions/ (rule 12 of benchmarks/claims/CONDITIONS-032.md).
Unpublished questions and the corpus live outside the repository ($QA, $DOCTWILL_DATA); the files left out below are the
repository's own question and answer examples, public since 0.1.0. A gate refuses the archive when any other data file has
text in a question, query, prompt, answer or gold column or a text cell that ends in a question mark, or when a document
file lies outside the generated fixture archive of benchmarks/rules (matched.zip, generated from field groups per
benchmarks/rules/README.md). Only the lists that benchmarks/questions/SHA256SUMS names pass, with the hashes it gives.
The rows of a graded run name a question by its id alone. An id passes there: that of a question in one of these lists, or
of one that the row itself calls withheld. No text does, and no id of a set whose questions are not public.
Dated at the commit time, sorted."""

import csv
import gzip
import hashlib
import io
import json
import re
import subprocess
import sys
import time
import zipfile

import tomllib

repo, sha, out_dir = sys.argv[1:4]
EXCLUDE = {
    "benchmarks/qa/pdf_review.tsv": "reviewed PDF questions with their answers",
    "benchmarks/qa/pdf_visual.tsv": "visual PDF questions with their answers",
    "benchmarks/outline/taiwan.jsonl": "Taiwan MIG questions with the page of each answer",
    "benchmarks/outline/results/queries.csv": "gold answer pages per question",
    "benchmarks/outline/results/size-queries.csv": "gold answer pages per question",
    "benchmarks/extraction/results/queries-8192.csv": "gold answer pages per question",
    "benchmarks/extraction/results/queries-32768.csv": "gold answer pages per question",
}
DOCUMENTS = {
    "pdf",
    "doc",
    "docx",
    "docm",
    "xls",
    "xlsx",
    "xlsm",
    "xlsb",
    "ppt",
    "pptx",
    "pps",
    "ppsx",
    "odt",
    "ods",
    "odp",
    "rtf",
    "eml",
    "msg",
    "mht",
    "mhtml",
    "dwg",
    "dxf",
    "epub",
    "png",
    "jpg",
    "jpeg",
    "tif",
    "tiff",
    "heic",
    "avif",
    "jp2",
    "jxl",
    "wmf",
    "emf",
    "mp4",
    "mov",
    "wav",
    "mp3",
}
FIXTURES = {"benchmarks/rules/matched.zip"}
PUBLISHED = "benchmarks/questions/"  # its SHA256SUMS names the question lists that are public
ASK = re.compile(r"question|query|queries|prompt|answer|gold", re.IGNORECASE)
ID = re.compile(
    r"^[a-z]+[0-9]*-held-[0-9]{4}[a-z]?$"
)  # new4-held-0001, unseen-held-0012b: the shape of a question's id
NUMBERS = re.compile(
    r"^([-+0-9.,%:;/ eE]*|[0-9a-f]{16,})$"
)  # counts, rates, page lists, or a hash that names a question


def git(*args, text=False):
    return subprocess.check_output(["git", "-C", repo, *args], text=text)


version = tomllib.loads(git("show", f"{sha}:Cargo.toml", text=True))["workspace"]["package"]["version"]
epoch = int(git("log", "-1", "--format=%ct", sha, text=True))
paths = git("ls-tree", "-r", "--name-only", sha, "--", "benchmarks", "docs", text=True).split("\n")
paths = sorted(p for p in paths if p) + ["LICENSE-APACHE", "LICENSE-MIT", "THIRD-PARTY-NOTICES.txt"]
missing = sorted(set(EXCLUDE) - set(paths))
assert not missing, f"exclusions not found at {sha}: {missing}"
# The published report is distributed separately. Older releases predate it.
if "benchmarks/doctwill-report.pdf" in paths:
    EXCLUDE["benchmarks/doctwill-report.pdf"] = "public report available from the repository"
kept = [p for p in paths if p not in EXCLUDE]

public = {}
if f"{PUBLISHED}SHA256SUMS" in kept:
    for line in git("show", f"{sha}:{PUBLISHED}SHA256SUMS", text=True).splitlines():
        digest, name = line.split(maxsplit=1)
        public[PUBLISHED + name] = digest
problems = [f"{PUBLISHED}SHA256SUMS names {p}, which is not there" for p in sorted(set(public) - set(kept))]


def rows_of(name, blob):
    if name.endswith(".gz"):
        blob, name = gzip.decompress(blob), name[:-3]
    if name.endswith((".csv", ".tsv")):
        csv.field_size_limit(1 << 30)
        return list(
            csv.DictReader(
                io.StringIO(blob.decode("utf-8", "replace")), delimiter="\t" if name.endswith(".tsv") else ","
            )
        )
    if name.endswith(".jsonl"):
        return [
            r
            for r in (json.loads(x) for x in blob.decode("utf-8", "replace").splitlines() if x.strip())
            if isinstance(r, dict)
        ]
    return None


blobs = {path: git("show", f"{sha}:{path}") for path in kept}
ids = {
    row.get("id")
    for path in sorted(set(public) & set(kept))
    if path.endswith("/questions.jsonl")
    for row in rows_of(path, blobs[path])
}


def only_an_id(row, value):
    """A question named without its text."""
    return value in ids or (row.get("withheld") == "1" and bool(ID.match(value)))


for path, blob in blobs.items():
    ext = path.rsplit(".", 1)[-1].lower()
    if ext in DOCUMENTS:
        problems.append(f"document file {path}")
    if ext == "zip" and path not in FIXTURES:
        with zipfile.ZipFile(io.BytesIO(blob)) as z:
            docs = [n for n in z.namelist() if n.rsplit(".", 1)[-1].lower() in DOCUMENTS]
        if docs:
            problems.append(f"documents inside {path}: {docs[:3]}")
    if path in public:
        if hashlib.sha256(blob).hexdigest() != public[path]:
            problems.append(f"{path} has another hash than {PUBLISHED}SHA256SUMS gives")
        continue
    rows = rows_of(path, blob)
    for row in rows or []:
        for col, value in row.items():
            value = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
            value = (value or "").strip()
            if ASK.search(str(col)) and value and not NUMBERS.match(value) and not only_an_id(row, value):
                problems.append(f"text in column {col!r} of {path}: {value[:40]!r}")
                break
            if len(value) >= 20 and value.endswith(("?", "？")):
                problems.append(f"a question in column {col!r} of {path}: {value[:40]!r}")
                break
        else:
            continue
        break

if problems:
    print("\n".join(problems))
    raise SystemExit(
        f"refused: {len(problems)} files would bring documents, or questions that are not published, into the archive"
    )

folder = f"doctwill-{version}-benchmarks"
out = f"{out_dir}/{folder}.zip"
stamp = time.gmtime(epoch)[:6]
with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    dirs = sorted(
        {f"{folder}/" + "/".join(p.split("/")[:i]) + "/" for p in kept for i in range(1, p.count("/") + 1)}
    )
    for name in [f"{folder}/"] + dirs:
        info = zipfile.ZipInfo(name, date_time=stamp)
        info.external_attr = (0o40755 << 16) | 0x10
        z.writestr(info, b"")
    for path in kept:
        info = zipfile.ZipInfo(f"{folder}/{path}", date_time=stamp)
        info.external_attr = 0o100644 << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, blobs[path])
size = sum(len(b) for b in blobs.values())
print(f"{out}: {len(kept)} files ({size:,} bytes before compression) from {sha[:12]}, version {version}")
print(f"  with {len(public)} lists of the published questions")
for path, why in sorted(EXCLUDE.items()):
    print(f"  left out {path}: {why}")
