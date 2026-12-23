#!/bin/bash
# 02:00 of the final run: the full score and the pages. DocTwill's scores of the frozen build (score.py over read.py's
# run); the switch to the other readers' new texts (rivals.py export and data, see its docstring); every scorer over
# them into folders of their own (text fidelity, the forms of shown cells, Office and workbook facts, journal tables,
# drawings, the text measures with one tokenizer, the workbooks' programs, the independent benchmark, the text a person
# sees); then the pages of the held-out files and of all files. A finished step (FOLDER.done) is not run again, so the
# script goes on after a stop, and the pages are built again once the timing ($OUT/speed) and the graded panel
# ($OUT/answers, grade_frozen.py) exist. The unseen set and the fresh set: pages_unseen.sh.
#
#   RIVALS     the other readers' text runs (as panels.sh)     MAKERS  makers.py's folder (makers.json, makers.jsonl)
#   SEEN_REFS  seen.py refs folders of the split, made by one seen.py: the development files' and, in `final`, the
#              held-out files' (seen_held.sh, after its stop and cut)
#   SEEN_CUT   in `final`, cut.json of seen_held.sh: the page names how far the held-out references went
#
#   bash benchmarks/final/pages.sh dev|final
source "$(dirname "$0")/common.sh"
: "${RIVALS:?give RIVALS}" "${MAKERS:?give MAKERS}" "${SEEN_REFS:?give SEEN_REFS}"
read -r -a REFS <<< "$SEEN_REFS"
RUN=$OUT/read
NEW=$OUT/new
DATA=$OUT/data
D=$DATA/benchmark-0.2.0.dev7
BANK=$DOCTWILL_DATA/rag-0.2.0.dev8/facets-bank.jsonl.gz
MODEL=$DOCTWILL_DATA/rag-0.2.0.dev8/static
INGESTS=("$OUT/ingest-dev")
[ "$MODE" = final ] && INGESTS+=("$OUT/ingest-held")
mkdir -p "$NEW"
run() { # run NAME FOLDER COMMAND...: once, logged; FOLDER.done marks a finished step (a failed one is run again)
  local name=$1 folder=$2
  shift 2
  while [ -e "$folder.begun" ] && [ ! -e "$folder.done" ]; do sleep 5; done # another script makes it beside this one
  if [ -e "$folder.done" ]; then
    step "$name: done before"
    return
  fi
  step "$name"
  "$@" > "$OUT/logs/$name.log" 2>&1
  touch "$folder.done"
}

run shown "$NEW/shown" "$TOOLS" -I benchmarks/claims/shown.py "$NEW/shown" --jobs 6
run score "$RUN/scores.jsonl" "$TOOLS" -I benchmarks/loop/score.py "$RUN" --jobs 6 --shown "$NEW/shown/shown.jsonl.gz"
DOCLING=()
for d in docling-1-of-3 docling-2-of-3 docling-3-of-3 docling-model-1-of-3 docling-model-2-of-3 docling-model-3-of-3 \
  docling-again docling-model-again; do
  DOCLING+=("$RIVALS/$d")
done
run export "$NEW/outputs" "$TOOLS" -I benchmarks/claims/rivals.py export "$NEW/outputs" "$RIVALS/tika" "$RIVALS/xberg" \
  "$RIVALS/markitdown" "$RIVALS/pymupdf4llm" "${DOCLING[@]}"
run data "$DATA" "$TOOLS" -I benchmarks/claims/rivals.py data "$DATA" --outputs "$NEW/outputs"
run full "$NEW/full" "$TOOLS" -I benchmarks/comparison/full.py "$D/corpus" "$D/output" "$D/refs" "$D/jats" "$NEW/full" \
  --split "$SPLIT" --engines docling markitdown tika xberg pymupdf4llm --jobs 6
export DOCTWILL_DATA=$DATA # every scorer below reads the new texts
run facets "$NEW/facets" "$TOOLS" -I benchmarks/chunking/rag/facets/run.py "$D" "$BANK" \
  --measurements "$NEW/full/full-files.csv" --out "$NEW/facets" --split "$SPLIT" --shown "$NEW/shown/shown.jsonl.gz"
run journals "$NEW/journals" "$TOOLS" -I benchmarks/chunking/rag/journals.py "$D" "$NEW/journals" --ledger "$NEW/full" \
  --split "$SPLIT"
run cad-capture "$NEW/cad-capture" "$PY" -I benchmarks/chunking/rag/cad/capture.py "$D" \
  "$NEW/cad-capture/native.jsonl.gz"
run cad-rank "$NEW/cad-index" "$TOOLS" -I benchmarks/chunking/rag/cad/rank.py "$D" "$NEW/cad-capture/native.jsonl.gz" \
  "$MODEL" "$NEW/cad-index" --doctwill "$RUN" --ledger "$NEW/full" --split "$SPLIT"
run cad-score "$NEW/cad" "$TOOLS" -I benchmarks/chunking/rag/cad/score.py "$D" "$NEW/cad-index" "$NEW/cad"
run rescore "$NEW/rescore" "$TOOLS" -I benchmarks/claims/rescore.py "$NEW/rescore" --doctwill "$RUN" --ledger "$NEW/full" \
  --split "$SPLIT" --jobs 6
# DocTwill's PDF text measures both ways: its text alone (the page's number) and with the running lines that it moves
# into metadata["page_furniture"], which the pdftotext references print (furniture.py).
run furniture "$NEW/furniture" "$TOOLS" -I benchmarks/final/furniture.py "$NEW/furniture" --doctwill "$RUN" \
  --split "$SPLIT" --jobs 6
run facts-convert "$NEW/facts/text" "$CONTROLLER" -I benchmarks/claims/facts.py convert "$NEW/facts" "${ENVS[@]}" \
  --engines tika-macros --split "$SPLIT"
run facts-score "$NEW/facts/presence.csv" "$TOOLS" -I benchmarks/claims/facts.py score "$NEW/facts" --run "$RUN" \
  --ingest "${INGESTS[@]}" --split "$SPLIT"
OLMOCR=$DOCTWILL_DATA/independent/olmOCR-bench/bench_data
run olmocr-prepare "$NEW/olmocr" "$CONTROLLER" -I benchmarks/independent/olmocr_bench.py prepare "$OLMOCR" \
  "$NEW/olmocr" --split "$SPLIT"
run olmocr-convert "$NEW/olmocr/converted.json" "$CONTROLLER" -I benchmarks/independent/olmocr_bench.py convert \
  "$NEW/olmocr" "${ENVS[@]}" --docling-device cuda
run olmocr-score "$NEW/olmocr/scores.json" env PLAYWRIGHT_BROWSERS_PATH="$ROOT/target/bench/playwright" \
  "$CONTROLLER" -I benchmarks/independent/olmocr_bench.py score "$NEW/olmocr" \
  --scorer "$ROOT/target/bench/envs/olmocr/bin/python"
# The text a person sees: DocTwill's and the other readers' text against the references of SEEN_REFS, by the
# repaired rule and by the first one.
run seen "$NEW/seen" "$TOOLS" -I benchmarks/claims/seen.py score "$NEW/seen" --refs "${REFS[@]}" --doctwill "$RUN" --jobs 4
run seen-first "$NEW/seen-first" "$TOOLS" -I benchmarks/claims/seen.py score "$NEW/seen-first" --refs "${REFS[@]}" \
  --doctwill "$RUN" --jobs 4 --first
run seen-bank "$NEW/seen-bank" "$TOOLS" -I benchmarks/claims/seen_bank.py "$NEW/seen-bank" --refs "${REFS[@]}" \
  --panel "$QA" --doctwill "$RUN" --facets "$NEW/facets"
# The pages: held-out first, then all files, which claims where all files, the held-out files and the unseen set agree
# (the unseen page from pages_unseen.sh, when it exists). Speed and answers join when their folders exist.
existing FRESH_RIVALS "$RIVALS/fresh-texts" "$RIVALS/fresh-docling" "$RIVALS/fresh-docling-again"
LATER=()
if [ -e "$OUT/speed/report/report.json" ]; then # a timing that still runs has a plan and no report yet
  if [ "$MODE" = dev ] && [ "${DOCTWILL_MODIFIED:-false}" = true ]; then
    step "speed left out: the trial timed a build of a changed tree, which the page refuses"
  else
    LATER+=(--speed "$OUT/speed")
  fi
fi
[ -e "$OUT/answers/graded.csv" ] && LATER+=(--answers "$OUT/answers")
[ -n "${SEEN_CUT:-}" ] && LATER+=(--seen-cut "$SEEN_CUT")
PAGE=(--doctwill "$RUN" --ledger "$NEW/full" --facets "$NEW/facets" --journals "$NEW/journals" --drawings "$NEW/cad"
  --independent "$NEW/olmocr" --facts "$NEW/facts" --rescore "$NEW/rescore" --seen "$NEW/seen" --seen-first "$NEW/seen-first"
  --seen-bank "$NEW/seen-bank" --makers "$MAKERS" --fresh "$FRESH" --fresh-text "$OUT/fresh-text"
  "${FRESH_RIVALS[@]}" "${LATER[@]}")
if [ "$MODE" = dev ]; then
  # A development trial reads with a build of a changed tree, which a page refuses unless it is told why.
  [ "${DOCTWILL_MODIFIED:-false}" = true ] && PAGE+=(--unrecorded-build "a development trial of the final scripts")
  step "page dev"
  "$TOOLS" -I benchmarks/claims/build.py --split dev "${PAGE[@]}" --out "$OUT/page-dev" > "$OUT/logs/page-dev.log" 2>&1
else
  step "page held"
  "$TOOLS" -I benchmarks/claims/build.py --split held "${PAGE[@]}" --out "$OUT/page-held" > "$OUT/logs/page-held.log" 2>&1
  UNSEEN_PAGE=()
  [ -e "$OUT/page-unseen/claims.json" ] && UNSEEN_PAGE=(--unseen "$OUT/page-unseen/claims.json")
  step "page all"
  "$TOOLS" -I benchmarks/claims/build.py --split all "${PAGE[@]}" --held "$OUT/page-held/claims.json" "${UNSEEN_PAGE[@]}" \
    --out "$OUT/page-all" > "$OUT/logs/page-all.log" 2>&1
fi
step "pages done"
