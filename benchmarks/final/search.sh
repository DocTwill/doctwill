#!/bin/bash
# After extract.sh, score the frozen build's units and the five panel readers' windows.
# Use the question bank and the natural questions of each split with its own distractors.
# RIVALS points to the corpus text runs used by panels.sh. CACHE shares encoded strings across runs.
#
#   bash benchmarks/final/search.sh dev|final
source "$(dirname "$0")/common.sh"
corpus_rivals
CACHE=${CACHE:-$RUNS/cache}
SPLITS=(dev)
[ "$MODE" = final ] && SPLITS+=(held)
for s in "${SPLITS[@]}"; do
  NATURAL=()
  for set in cad docs office sheets xlsm; do
    if [ "$s" = dev ]; then NATURAL+=("$QA/$set/dev.jsonl"); else NATURAL+=("$QA/$set/held.questions.jsonl"); fi
  done
  step "rag.py score $s"
  # Recheck the inputs on a rerun. A summary alone cannot tell us which readers' texts were searched.
  "$TOOLS" -I -u benchmarks/loop/rag.py score "$OUT/ingest-$s" --layers units --natural "${NATURAL[@]}" \
    --cache "$CACHE" --rivals "$OUT/search-rivals" --rival-text "${RIVAL_TEXT[@]}" > "$OUT/logs/search-$s.log" 2>&1
done
step "search done"
