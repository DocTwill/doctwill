#!/bin/bash
# 00:45 of the final run: DocTwill's load() and ingest() of every file of the frozen corpus, of the fresh set and of
# the unseen set, with the frozen wheel. read.py and rag.py ingest read the corpus (ingest by split: development and
# held-out files); run.py text gives the fresh and unseen files' texts of load() and ingest() for the page, and
# ingest.py their ingest runs for the panels. Every result folder gets wheel.json. In `dev`, the development files
# and the development part of the fresh set; the development copies stand in for the unseen set.
#
#   bash benchmarks/final/extract.sh dev|final
source "$(dirname "$0")/common.sh"
install_wheel
step "setup.sh controller doctwill, with the frozen wheel"
DOCTWILL_WHEEL=$WHEEL bash benchmarks/speed/setup.sh controller doctwill > "$OUT/logs/setup.log" 2>&1
INGEST_SPLITS=(dev)
[ "$MODE" = final ] && INGEST_SPLITS=(dev held)
step "read.py $SPLIT"
"$PY" -I benchmarks/loop/read.py "$OUT/read" --split "$SPLIT" --jobs 6 > "$OUT/logs/read.log" 2>&1
wheel_record "$OUT/read"
for s in "${INGEST_SPLITS[@]}"; do
  step "rag.py ingest $s"
  "$PY" -I benchmarks/loop/rag.py ingest "$OUT/ingest-$s" --split "$s" --jobs 6 > "$OUT/logs/ingest-$s.log" 2>&1
  wheel_record "$OUT/ingest-$s"
done
for set in fresh unseen; do
  folder=$FRESH
  [ "$set" = unseen ] && folder=$UNSEEN
  step "run.py text over $set"
  "$CONTROLLER" -I benchmarks/speed/run.py text "$OUT/$set-text" --corpus "$folder" --split "$SPLIT" "${ENVS[@]}" \
    --timeout 300 --engines doctwill doctwill-ingest > "$OUT/logs/$set-text.log" 2>&1
  wheel_record "$OUT/$set-text"
  step "ingest.py over $set"
  "$PY" -I benchmarks/answers/ingest.py "$OUT/$set-ingest" --corpus "$folder" --split "$SPLIT" \
    --rag benchmarks/loop/rag.py > "$OUT/logs/$set-ingest.log" 2>&1
  wheel_record "$OUT/$set-ingest"
done
step "done: counts by status only"
"$PY" -I - "$OUT" << 'EOF'
import collections, csv, json, sys
from pathlib import Path

out = Path(sys.argv[1])
for table in sorted(out.glob("*/text/*.csv")) + sorted(out.glob("*/ingest/documents.csv")) + sorted(
        out.glob("read/documents.csv")):
    if table.name in ("files.csv",):
        continue
    with table.open(newline="") as f:
        rows = list(csv.DictReader(f))
    print(table.relative_to(out), len(rows), dict(collections.Counter(r.get("status", "?") for r in rows)))
EOF
