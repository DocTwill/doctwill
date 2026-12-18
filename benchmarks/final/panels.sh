#!/bin/bash
# 02:30 of the final run: the panels of questions for the model, from the frozen build's texts and ingest runs and
# the other readers' texts, both scopes (the question's own file, and the whole index). One panel holds the frozen
# corpus (development and held-out questions) with the fresh set; the unseen set has a panel of its own, never pooled.
# Every request identical to one of an earlier panel ($REUSE) reuses its answer. The panels go to the model server;
# nothing here asks it. In `dev`, the development questions and files (the unseen panel takes the fresh panel's path
# and has no development stand-in: its files must be outside the frozen corpus).
#
#   RIVALS  the other readers' text runs: tika, xberg, markitdown, pymupdf4llm, docling-{1,2,3}-of-3, docling-again,
#           docling-model-{1,2,3}-of-3, docling-model-again; fresh-texts, fresh-docling, fresh-docling-again;
#           unseen-texts, unseen-docling, unseen-docling-again
#   REUSE   earlier panels whose identical requests are reused (optional); CACHE the encoded windows (optional)
#
#   bash benchmarks/final/panels.sh dev|final
source "$(dirname "$0")/common.sh"
: "${RIVALS:?give RIVALS}"
CACHE=${CACHE:-$RUNS/cache}
read -r -a REUSED <<< "${REUSE:-}"
[ ${#REUSED[@]} -gt 0 ] && REUSED=(--reuse "${REUSED[@]}")
NATURAL=()
for set in cad docs office sheets xlsm fresh; do
  NATURAL+=("$QA/$set/dev.jsonl")
  [ "$MODE" = final ] && NATURAL+=("$QA/$set/held.questions.jsonl")
done
INGESTS=("$OUT/ingest-dev")
[ "$MODE" = final ] && INGESTS+=("$OUT/ingest-held")
corpus_rivals
COMMON=(--rag benchmarks/loop/rag.py --cache "$CACHE" --split "$SPLIT" --text "$OUT/read/text" --ingest "${INGESTS[@]}"
  --rival-text "${RIVAL_TEXT[@]}")
existing FRESH_RIVALS "$RIVALS/fresh-texts" "$RIVALS/fresh-docling" "$RIVALS/fresh-docling-again"
step "panel of the corpus and the fresh set"
"$TOOLS" -I benchmarks/answers/panel.py "$OUT/answers" --natural "${NATURAL[@]}" "${COMMON[@]}" --fresh "$FRESH" \
  --fresh-text "$OUT/fresh-text" "${FRESH_RIVALS[@]}" \
  --fresh-ingest "$OUT/fresh-ingest" "${REUSED[@]}" > "$OUT/logs/panel.log" 2>&1
tail -3 "$OUT/logs/panel.log"
if [ "$MODE" = final ]; then
  existing UNSEEN_RIVALS "$RIVALS/unseen-texts" "$RIVALS/unseen-docling" "$RIVALS/unseen-docling-again"
  step "panel of the unseen set"
  "$TOOLS" -I benchmarks/answers/panel.py "$OUT/answers-unseen" --natural "$QA/unseen/held.questions.jsonl" "${COMMON[@]}" \
    --fresh "$UNSEEN" --fresh-text "$OUT/unseen-text" "${UNSEEN_RIVALS[@]}" --fresh-ingest "$OUT/unseen-ingest" "${REUSED[@]}" > "$OUT/logs/panel-unseen.log" 2>&1
  tail -3 "$OUT/logs/panel-unseen.log"
fi
