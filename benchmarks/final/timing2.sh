#!/bin/bash
# 16:30 of the final run, timing part 2, when the machine is quiet again (about 14.5 hours): Docling on every file,
# one pass on the GPU, into the folder of part 1 (a plan takes readers later, with the same files and settings), then
# its folder call on a tenth of each format's files (run.py --share 0.1: at least one file of a format, the same ones
# on every run), which the timing report names. The device check of Docling was done (20 PDFs) and is not repeated.
# In `dev`, one development file of each format.
#
#   bash benchmarks/final/timing2.sh dev|final
source "$(dirname "$0")/common.sh"
TRY=()
FILES=()
PART=(--share 0.1)
if [ "$MODE" = dev ]; then
  TRY=(--busy 99 --probe 3)
  FILES=(--sample 2)
  PART=(--sample 1)
fi
step "run.py files: docling, one pass, cuda"
"$CONTROLLER" -I benchmarks/speed/run.py files "$OUT/speed" --corpus "$CORPUS" --split "$SPLIT" "${ENVS[@]}" \
  --passes 1 --engines docling --docling-device cuda "${FILES[@]}" "${TRY[@]}" > "$OUT/logs/timing2-files.log" 2>&1
step "run.py folder: docling ${PART[*]}"
"$CONTROLLER" -I benchmarks/speed/run.py folder "$OUT/speed" --corpus "$CORPUS" --split "$SPLIT" "${ENVS[@]}" \
  --engines docling --docling-device cuda "${PART[@]}" "${TRY[@]}" > "$OUT/logs/timing2-folder.log" 2>&1
step "report"
"$CONTROLLER" -I benchmarks/speed/report.py "$OUT/speed" > "$OUT/logs/timing2-report.log" 2>&1
tail -3 "$OUT/logs/timing2-folder.log"
