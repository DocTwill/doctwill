#!/bin/bash
# The witnesses of another set of files (the unseen set; first a made-up set of development copies, trial.py), made
# by comparison/references.py exactly as for the frozen corpus (decided on 17 December 2026): the same files,
# unchanged, with the same tools (Poppler's pdftotext for PDF, the XML of the package for DOCX, PPTX, XLSX and XLSM).
# No build of DocTwill and none of the compared readers takes part. REFS/witnesses.json keeps the SHA-256 of every
# file of the repository that references.py runs, the tools' versions, the times, the manifest and the counts by
# format and status: no witness and no text of a file is printed.
#
#   bash benchmarks/final/references.sh CORPUS REFS     CORPUS: rivals.py corpus's folder (files/, manifest.jsonl)
#
# references.py reads, before any file, the study's EXTRA folder: the eleven PPT and RTF sources of the cross-format
# set, which the frozen corpus holds under their SHA-256; they are linked from there (references.py checks every
# hash). The study's slides and its text alternatives of PPT and RTF are not here, so a set with a file of a format
# whose witness needs them, or of any format but the five of the unseen set, is refused: no format gets another rule.
set -eu
T=${T:-${TOOLS_PYTHON:?give TOOLS_PYTHON, a Python with lxml}}
CORPUS=$("$T" -I -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$1")
REFS=$("$T" -I -c 'import os, sys; print(os.path.abspath(sys.argv[1]))' "$2")
HERE=$(cd "$(dirname "$0")/.." && pwd)
FROZEN=${FROZEN_CORPUS:-$HOME/code/doctwill/dist/benchmark-0.2.0.dev7/corpus}
EXTRA=$REFS.extra
[ -e "$REFS" ] && { echo "$REFS exists: use a new folder" >&2; exit 2; }
"$T" -I - "$CORPUS/manifest.jsonl" "$HERE/cross_format/sources.jsonl" "$FROZEN/manifest.jsonl" "$FROZEN/files" \
  "$EXTRA" << 'EOF'
import collections, json, sys
from pathlib import Path

manifest, sources, frozen, files, extra = (Path(a) for a in sys.argv[1:])
rows = [json.loads(s) for s in manifest.read_text().split("\n") if s.strip()]
other = collections.Counter(r["format"] for r in rows if r["format"] not in ("pdf", "docx", "pptx", "xlsx", "xlsm"))
if other:
    raise SystemExit(f"{sum(other.values())} files of formats that are not tried here: {dict(other)}")
by_hash = {json.loads(s)["sha256"]: json.loads(s)["file"] for s in frozen.read_text().split("\n") if s.strip()}
for r in (json.loads(s) for s in sources.read_text().split("\n") if s.strip()):
    if r["file"].endswith((".ppt", ".rtf")):
        link = extra / "public" / r["set"] / r["file"]
        link.parent.mkdir(parents=True, exist_ok=True)
        link.symlink_to((files / by_hash[r["sha256"]]).resolve())
EOF
now() { "$T" -I -c 'import datetime; print(datetime.datetime.now().astimezone().isoformat(timespec="seconds"))'; }
started=$(now)
"$T" -I "$HERE/final/no_reader.py" "$HERE/comparison/references.py" "$CORPUS" "$EXTRA" "$FROZEN" "$REFS" \
  --jobs "${JOBS:-6}"
ended=$(now)
"$T" -I - "$HERE" "$CORPUS" "$REFS" "$started" "$ended" << 'EOF'
import collections, csv, hashlib, importlib, json, os, platform, shutil, subprocess, sys
from pathlib import Path

here, corpus, refs, started, ended = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4], sys.argv[5]
sys.path[:0] = [f"{here}/cross_format", f"{here}/realworld"]
os.environ.setdefault("CORPUS", here)  # as references.py sets it before its imports
sys.path.insert(0, f"{here}/final")
import no_reader

no_reader.install()
for name in ("real", "score", "sources"):  # what references.py imports, and what they import
    importlib.import_module(name)
ran = sorted({Path(m.__file__).resolve() for m in list(sys.modules.values()) if getattr(m, "__file__", None)} | {
    Path(here, "comparison/references.py").resolve()})
mine = {str(p.relative_to(Path(here).resolve().parent)): hashlib.sha256(p.read_bytes()).hexdigest() for p in ran
        if str(p).startswith(str(Path(here).resolve()))}


def package(path):
    """The Debian package of a command and its version and build, or where it comes from instead (on macOS, the
    Homebrew cellar of the version)."""
    if not path:
        return ""
    try:
        owner = subprocess.run(["dpkg", "-S", os.path.realpath(path)], capture_output=True, text=True, check=False)
    except FileNotFoundError:
        return os.path.realpath(path)
    if owner.returncode != 0:
        return f"{path}: not a package of this system"
    name = owner.stdout.split(":")[0]
    return name + " " + first_line("dpkg-query", "-W", "-f", "${Version} ${Architecture}", name)


def system():
    try:
        return platform.freedesktop_os_release().get("PRETTY_NAME", platform.platform())
    except OSError:
        return f"macOS {platform.mac_ver()[0]}" if platform.mac_ver()[0] else platform.platform()


def first_line(*command):
    done = subprocess.run(command, capture_output=True, text=True, check=False)
    return (done.stdout or done.stderr).strip().split("\n")[0]


import lxml

kinds = {r["file"]: r["format"] for r in map(json.loads, filter(None, (corpus / "manifest.jsonl").read_text().split("\n")))}
rows = list(csv.DictReader((refs / "references.csv").open(newline="")))
counts = collections.defaultdict(collections.Counter)
for r in rows:
    counts[kinds[r["file"]]][r["reference"]] += 1
record = {
    "made_by": "comparison/references.py, unchanged, under final/no_reader.py: no build of DocTwill can be called",
    "started": started,
    "ended": ended,
    "files_sha256": mine,
    "tools": {
        "python": platform.python_version(),
        "lxml": lxml.__version__,
        "pdftotext": first_line("pdftotext", "-v"),
        "pdftotext_path": shutil.which("pdftotext") or "",
        "poppler_package": package(shutil.which("pdftotext")),
        "soffice": first_line("soffice", "--version"),
        "machine": platform.machine(),
        "system": system(),
    },
    "manifest_sha256": hashlib.sha256((corpus / "manifest.jsonl").read_bytes()).hexdigest(),
    "references_sha256": hashlib.sha256((refs / "references.csv").read_bytes()).hexdigest(),
    "files": len(rows),
    "counts": {f: dict(sorted(c.items())) for f, c in sorted(counts.items())},
}
if len(rows) != len(kinds) or {r["file"] for r in rows} != set(kinds):
    raise SystemExit("references.csv does not hold one row for each file of the manifest")
(refs / "witnesses.json").write_text(json.dumps(record, indent=1) + "\n")
print(json.dumps({k: record[k] for k in ("started", "ended", "files", "counts")}, indent=1))
EOF
