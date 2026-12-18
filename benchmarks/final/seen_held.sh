#!/bin/bash
# The references of the text a person sees for the held-out files, made before the frozen head (decided on 17
# December 2026, before any score; CONDITIONS.md): seen.py refs --split held in the seeded order of seen.py
# interleaved(), under final/no_reader.py, at nice 10, 8 processes, from a copy of this worktree's benchmarks/ so that
# nothing changes under the run. Counts only: no reference is read before the frozen head.
#
#   bash benchmarks/final/seen_held.sh start|status|stop|cut|dev
#   start   the run, in a process group of its own ($RUNS/held-seen-refs, its log and pgid in $RUNS/logs)
#   dev     the development files' references by the same copy of the code ($RUNS/dev-seen-refs), once the held-out
#           run has ended, so that one seen.py makes the references of every file (6 processes, the general limit)
#   status  whether it runs, and the rows written by format and status
#   stop    ends the whole group (before timing part 1 at the latest); the rows written stay
#   cut     after the stop: checks that each format's rows are the beginning of its own order, and writes cut.json,
#           the number of finished files of each format and of how many, for the page
#
#   DOCTWILL_DATA, RUNS; TOOLS_PYTHON: a Python without DocTwill, with lxml (the one of the witnesses)
set -euo pipefail
: "${DOCTWILL_DATA:?give DOCTWILL_DATA}" "${RUNS:?give RUNS}" "${TOOLS_PYTHON:?give TOOLS_PYTHON}"
export DOCTWILL_DATA
WORD=seen-held-2026-12-17
FORMATS=(pdf docx pptx xlsx xlsm html)
OUT=$RUNS/held-seen-refs
CODE=$RUNS/held-seen-refs-code
LOG=$RUNS/logs/held-seen-refs.log
GROUP=$RUNS/logs/held-seen-refs.pgid
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$RUNS/logs"
case ${1:-} in
  start)
    [ -e "$OUT" ] && { echo "$OUT exists" >&2; exit 2; }
    rm -rf "$CODE"
    mkdir -p "$CODE"
    cp -a "$ROOT/benchmarks" "$CODE/"
    (
      cd "$CODE"
      setsid nice -n 10 "$TOOLS_PYTHON" -I benchmarks/final/no_reader.py benchmarks/claims/seen.py refs "$OUT" \
        --split held --formats "${FORMATS[@]}" --order "$WORD" --jobs 8 < /dev/null > "$LOG" 2>&1 &
      echo $! > "$GROUP"
    )
    sleep 5
    echo "started $(date -Is), group $(cat "$GROUP")"
    ;;
  status)
    for g in "$GROUP" "$RUNS/logs/dev-seen-refs.pgid"; do
      if [ -e "$g" ] && kill -0 "$(cat "$g")" 2> /dev/null; then echo "$(basename "$g"): running"; fi
    done
    for folder in "$OUT" "$RUNS/dev-seen-refs"; do
      [ -e "$folder/refs.json" ] || continue
      "$TOOLS_PYTHON" -I - "$folder" << 'EOF'
import collections, csv, json, sys
from pathlib import Path

out = Path(sys.argv[1])
planned = json.loads((out / "refs.json").read_text())
with (out / "references.csv").open(newline="") as f:
    rows = [r for r in csv.DictReader(f) if r.get("status")]
counts = collections.defaultdict(collections.Counter)
for r in rows:
    counts[r["format"]][r["status"]] += 1
for fmt, n in planned["per_format"].items():
    print(out.name, fmt, f"{sum(counts[fmt].values())} of {n}", dict(counts[fmt]))
EOF
    done
    ;;
  dev)
    [ -e "$RUNS/dev-seen-refs" ] && { echo "$RUNS/dev-seen-refs exists" >&2; exit 2; }
    nohup bash "$0" dev-wait < /dev/null > /dev/null 2>&1 &
    echo "the development run waits for the held-out run to end, then starts"
    ;;
  dev-wait)
    while kill -0 "$(cat "$GROUP")" 2> /dev/null; do sleep 30; done
    cd "$CODE"
    setsid nice -n 10 "$TOOLS_PYTHON" -I benchmarks/final/no_reader.py benchmarks/claims/seen.py refs \
      "$RUNS/dev-seen-refs" --split dev --formats "${FORMATS[@]}" --jobs 6 < /dev/null > "$RUNS/logs/dev-seen-refs.log" 2>&1 &
    echo $! > "$RUNS/logs/dev-seen-refs.pgid"
    ;;
  stop)
    kill -TERM -- "-$(cat "$GROUP")" 2> /dev/null || true
    sleep 5
    kill -KILL -- "-$(cat "$GROUP")" 2> /dev/null || true
    echo "stopped $(date -Is)"
    ;;
  cut)
    if kill -0 "$(cat "$GROUP")" 2> /dev/null; then
      echo "still running: stop it first" >&2
      exit 2
    fi
    "$TOOLS_PYTHON" -I - "$OUT" "$CODE/benchmarks/claims/seen.py" "$WORD" "${FORMATS[@]}" << 'EOF'
import csv, importlib.util, json, os, sys
from pathlib import Path

out, script, word, formats = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], sys.argv[4:]
spec = importlib.util.spec_from_file_location("seen_held", script)
seen = importlib.util.module_from_spec(spec)
spec.loader.exec_module(seen)
data = Path(os.environ["DOCTWILL_DATA"]) / "benchmark-0.2.0.dev7/corpus/manifest.jsonl"
manifest = [json.loads(s) for s in data.read_text().split("\n") if s.strip()]
held = [r for r in manifest if r["format"] in formats and r["sha256"][0] not in seen.DEV]
order = [r["file"] for r in seen.interleaved(held, word, formats)]
with (out / "references.csv").open(newline="") as f:
    written = [r for r in csv.DictReader(f) if r.get("status")]
if [r["file"] for r in written] != order[: len(written)]:
    raise SystemExit("references.csv is not the beginning of the order")
fmt = {r["file"]: r["format"] for r in held}
cut = {}
for f in formats:
    own = [name for name in order if fmt[name] == f]
    done = sum(1 for r in written if r["format"] == f)
    cut[f] = {"finished": done, "files": len(own)}
(out / "cut.json").write_text(json.dumps({"order": word, "formats": cut}, indent=1) + "\n")
print(json.dumps(cut))
EOF
    ;;
  *)
    echo "usage: $0 start|status|stop|cut" >&2
    exit 2
    ;;
esac
