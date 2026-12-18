#!/bin/bash
# 03:30 of the final run, timing part 1, when the machine is quiet and nothing else runs on it (12 to 13 hours):
# DocTwill's load() and ingest(), Tika and Xberg three passes each, MarkItDown and PyMuPDF4LLM one (run.py gives one
# pass to a reader whose first pass takes an hour), then the folder calls of all readers but Docling. The environments
# take the frozen wheel (setup.sh with DOCTWILL_WHEEL), whose SHA-256 the plan records. In `dev`, two files of each
# development format, one pass, on a machine that need not be quiet. Readers whose times reuse.sh adopted from an
# earlier run (run.py adopt, named in the plan) are not timed again, nor their folder calls. A reader whose folder call
# fails makes the step fail (run.py folder ends with 4, after every reader's call).
#
#   bash benchmarks/final/timing1.sh dev|final
source "$(dirname "$0")/common.sh"
TRY=()
PASSES=3
if [ "$MODE" = dev ]; then
  TRY=(--sample 2 --busy 99 --probe 3)
  PASSES=1
fi
adopted() { # adopted KEY: the readers (engines) or the folder calls (folder_calls) that the plan took from another run
  [ -e "$OUT/speed/plan.json" ] || return 0
  "$PY" -I -c 'import json, sys; print(" ".join(json.load(open(sys.argv[1])).get("adopted", {}).get(sys.argv[2], [])))' \
    "$OUT/speed/plan.json" "$1"
}
not_in() { # not_in "LIST" WORD...: the words that the list does not hold
  local w
  for w in "${@:2}"; do [[ " $1 " == *" $w "* ]] || echo "$w"; done
}
mapfile -t TIMED < <(not_in "$(adopted engines)" doctwill doctwill-ingest tika xberg markitdown pymupdf4llm)
mapfile -t FOLDER < <(not_in "$(adopted folder_calls)" doctwill tika xberg)
step "setup.sh controller doctwill, with the frozen wheel (the other readers' environments stay as they are)"
DOCTWILL_WHEEL=$WHEEL bash benchmarks/speed/setup.sh controller doctwill > "$OUT/logs/setup.log" 2>&1
step "run.py files, $PASSES passes: ${TIMED[*]}"
"$CONTROLLER" -I benchmarks/speed/run.py files "$OUT/speed" --corpus "$CORPUS" --split "$SPLIT" "${ENVS[@]}" \
  --passes "$PASSES" --engines "${TIMED[@]}" "${TRY[@]}" > "$OUT/logs/timing1-files.log" 2>&1
step "run.py folder: ${FOLDER[*]}"
"$CONTROLLER" -I benchmarks/speed/run.py folder "$OUT/speed" --corpus "$CORPUS" --split "$SPLIT" "${ENVS[@]}" \
  --engines "${FOLDER[@]}" "${TRY[@]}" > "$OUT/logs/timing1-folder.log" 2>&1
step "report"
"$CONTROLLER" -I benchmarks/speed/report.py "$OUT/speed" > "$OUT/logs/timing1-report.log" 2>&1
tail -3 "$OUT/logs/timing1-folder.log"
