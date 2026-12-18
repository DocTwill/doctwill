# Sourced by the scripts of the final run: bash benchmarks/final/<step>.sh dev|final, from the root of a worktree
# at the frozen head. `dev` tries the step on development files only (a slice of them where the step is long) and
# writes to $RUNS/final-dev; `final` runs it on every file and writes to $RUNS/final. Nothing here opens a held-out,
# fresh or unseen file in `dev`: the unseen lane reads development copies instead (final/trial.py set).
# After extract.sh, search.sh scores retrieval on the corpus. panels.sh uses the same readers and shard order.
#
#   DOCTWILL_DATA  the folder that holds benchmark-0.2.0.dev7, rag-0.2.0.dev8 and fresh
#   RUNS           the folder for every result of the final run
#   UNSEEN_CORPUS  in `final`, the unseen set's corpus folder (rivals.py corpus: files/, manifest.jsonl), the files that
#                  the other readers read and that its page scores
#   QA             the folder of the question files (<set>/dev.jsonl, held.jsonl, ...)
#   WHEEL          the frozen wheel; its SHA-256 goes into wheel.json beside every result
#   DEV_UNSEEN     in dev, the stand-in of the unseen set: a folder of development copies (files/, sources.jsonl)
#   TOOLS_PYTHON   a Python with the scorers' and the panel's packages (model2vec, lxml, ...); DocTwill is read only
#                  by this worktree's environment, which holds the frozen wheel
set -euo pipefail
MODE=${1:-}
case $MODE in
  dev) SPLIT=dev ;;
  final) SPLIT=all ;;
  *)
    echo "usage: $0 dev|final" >&2
    exit 2
    ;;
esac
: "${DOCTWILL_DATA:?give DOCTWILL_DATA}" "${RUNS:?give RUNS}" "${QA:?give QA}" "${WHEEL:?give WHEEL}"
: "${TOOLS_PYTHON:?give TOOLS_PYTHON}"
TOOLS=$TOOLS_PYTHON
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$ROOT"
PY=$ROOT/.venv/bin/python
CONTROLLER=$ROOT/target/bench/envs/controller/bin/python
ENVS=(--envs "$ROOT/target/bench/envs" --home "$ROOT/target/bench/home")
CORPUS=$DOCTWILL_DATA/benchmark-0.2.0.dev7/corpus
FRESH=$DOCTWILL_DATA/fresh
if [ "$MODE" = final ]; then
  OUT=$RUNS/final
  # DocTwill's texts and ingest runs of the unseen set and its panel take the files of its page and of the other
  # readers' texts: its corpus folder
  UNSEEN=${UNSEEN_CORPUS:?give UNSEEN_CORPUS, the corpus folder of the unseen set (rivals.py corpus)}
else
  OUT=$RUNS/final-dev
  UNSEEN=${DEV_UNSEEN:?give DEV_UNSEEN, a folder of development copies (final/trial.py set)}
fi
mkdir -p "$OUT/logs"
# The commit of every record: git's, else as the caller states it (a copy without .git); the final run takes no
# changed tree.
if git -C "$ROOT" rev-parse HEAD > /dev/null 2>&1; then
  DOCTWILL_COMMIT=$(git -C "$ROOT" rev-parse HEAD)
  DOCTWILL_MODIFIED=false
  [ -z "$(git -C "$ROOT" status --porcelain -uno)" ] || DOCTWILL_MODIFIED=true
fi
: "${DOCTWILL_COMMIT:?give DOCTWILL_COMMIT}" "${DOCTWILL_MODIFIED:?give DOCTWILL_MODIFIED (true or false)}"
export DOCTWILL_COMMIT DOCTWILL_MODIFIED
if [ "$MODE" = final ] && [ "$DOCTWILL_MODIFIED" != false ]; then
  echo "The final run takes the frozen head unchanged: $DOCTWILL_COMMIT has changes" >&2
  exit 2
fi

# The frozen wheel in this worktree's environment, and its record beside a result: the wheel's SHA-256 and the
# SHA-256 of the native module that the environment loads, which must be the wheel's own.
wheel_record() {
  "$PY" -I - "$WHEEL" "$1" << 'EOF'
import hashlib, json, sys, zipfile
from pathlib import Path

import doctwill._native as native

wheel, folder = Path(sys.argv[1]), Path(sys.argv[2])
inside = [n for n in zipfile.ZipFile(wheel).namelist() if n.startswith("doctwill/_native") and not n.endswith(".pyi")]
if len(inside) != 1:
    raise SystemExit(f"The wheel holds {len(inside)} native modules of doctwill")
loaded = hashlib.sha256(Path(native.__file__).read_bytes()).hexdigest()
if loaded != hashlib.sha256(zipfile.ZipFile(wheel).read(inside[0])).hexdigest():
    raise SystemExit(f"The native module that loads ({native.__file__}) is not the wheel's")
folder.mkdir(parents=True, exist_ok=True)
(folder / "wheel.json").write_text(json.dumps({
    "wheel": wheel.name,
    "wheel_sha256": hashlib.sha256(wheel.read_bytes()).hexdigest(),
    "native": native.__file__,
    "native_sha256": loaded,
}, indent=1) + "\n")
EOF
}

install_wheel() {
  uv pip install -q --python "$PY" --no-deps --reinstall "$WHEEL"
}

existing() { # existing NAME FOLDER...: the array NAME of the text runs that exist. Every first reading must;
  # Docling's again-runs (FOLDER-again) exist only where a reading was cut short. A missing first reading stops the step.
  local -n into=$1
  local d
  shift
  into=()
  for d in "$@"; do
    if [ -e "$d" ]; then
      into+=("$d")
    elif [[ $d == *-again ]]; then
      step "no $d: none of Docling's readings there was cut short" >&2
    else
      echo "no $d: a first reading of the other readers is missing" >&2
      return 1
    fi
  done
}
step() {
  echo "$(date -Is) $*" | tee -a "$OUT/logs/steps.log"
}

# The corpus search and the answer panel must take the same text runs, including repeats in the same order.
corpus_rivals() {
  : "${RIVALS:?give RIVALS}"
  local e d
  local -a docling
  RIVAL_TEXT=()
  for e in tika xberg markitdown pymupdf4llm; do RIVAL_TEXT+=("$e=$RIVALS/$e"); done
  existing docling "$RIVALS"/docling-{1,2,3}-of-3 "$RIVALS/docling-again" \
    "$RIVALS"/docling-model-{1,2,3}-of-3 "$RIVALS/docling-model-again"
  for d in "${docling[@]}"; do RIVAL_TEXT+=("docling=$d"); done
}
