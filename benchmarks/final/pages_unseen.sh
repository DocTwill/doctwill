#!/bin/bash
# 02:00 of the final run, the page of the unseen set, scored as the corpus is (rivals.py's docstring): the other
# readers' texts of the set (their own text runs, Docling's second readings last) as outputs, a data folder with the
# set's corpus and witnesses (final/references.sh) in the place of the frozen benchmark's, DocTwill's load() of the set
# with the frozen build, and the same scorers but three: the banks of facets, journals and drawings hold none of these
# files (facets/run.py refuses a bank of other files; the set has no paper and no drawing), so those blocks have no
# unseen rows. Then pages.sh builds the page of all files with this page beside it. In
# `dev`, the development copies (final/trial.py set) stand in, with the other readers' text runs over them (DEV_TEXTS),
# made as the unseen set's were, and their witnesses made the same way.
#
#   RIVALS, MAKERS as pages.sh; UNSEEN_CORPUS and UNSEEN_REFS: rivals.py corpus's folder and references.sh's;
#   in `dev`, DEV_TEXTS: run.py text runs of the other readers over UNSEEN_CORPUS, Docling's last
#
#   bash benchmarks/final/pages_unseen.sh dev|final
source "$(dirname "$0")/common.sh"
: "${RIVALS:?give RIVALS}" "${MAKERS:?give MAKERS}" "${UNSEEN_CORPUS:?give UNSEEN_CORPUS}" "${UNSEEN_REFS:?give UNSEEN_REFS}"
NEW=$OUT/new-unseen
DATA=$OUT/unseen-data
D=$DATA/benchmark-0.2.0.dev7
RUN=$OUT/unseen-read
mkdir -p "$NEW"
run() { # run NAME FOLDER COMMAND...: once, logged; FOLDER.done marks a finished step (a failed one is run again)
  local name=$1 folder=$2
  shift 2
  if [ -e "$folder.done" ]; then
    step "unseen $name: done before"
    return
  fi
  step "unseen $name"
  "$@" > "$OUT/logs/unseen-$name.log" 2>&1
  touch "$folder.done"
}
if [ "$MODE" = final ]; then
  existing TEXTS "$RIVALS/unseen-texts" "$RIVALS/unseen-docling" "$RIVALS/unseen-docling-again"
else
  : "${DEV_TEXTS:?give DEV_TEXTS, the run.py text runs of the other readers over UNSEEN_CORPUS}"
  read -r -a TEXTS <<< "$DEV_TEXTS"
fi
run export "$NEW/outputs" "$TOOLS" -I benchmarks/claims/rivals.py export "$NEW/outputs" "${TEXTS[@]}"
run data "$DATA" "$TOOLS" -I benchmarks/claims/rivals.py data "$DATA" --outputs "$NEW/outputs" --corpus "$UNSEEN_CORPUS" \
  --refs "$UNSEEN_REFS"
if [ "$MODE" = dev ] && [ ! -L "$D/jats" ]; then
  # The development copies keep their names, so loop/score.py finds their papers' JATS: the corpus's, linked. The
  # unseen files are in no list of papers, and their data folder's jats stays empty.
  rmdir "$D/jats"
  ln -s "$DOCTWILL_DATA/benchmark-0.2.0.dev7/jats" "$D/jats"
fi
FROZEN_DATA=$DOCTWILL_DATA
export DOCTWILL_DATA=$DATA # the set's corpus and witnesses, the other readers' texts of it
run read "$RUN" "$PY" -I benchmarks/loop/read.py "$RUN" --split all --jobs 6
[ -e "$RUN/wheel.json" ] || wheel_record "$RUN"
run score "$RUN/scores.jsonl" "$TOOLS" -I benchmarks/loop/score.py "$RUN" --jobs 6 # no --shown: the cells as shown
# are matched by facets/run.py, whose bank holds none of these files
run full "$NEW/full" "$TOOLS" -I benchmarks/comparison/full.py "$D/corpus" "$D/output" "$D/refs" "$D/jats" "$NEW/full" \
  --split all --engines docling markitdown tika xberg pymupdf4llm --jobs 6
run rescore "$NEW/rescore" "$TOOLS" -I benchmarks/claims/rescore.py "$NEW/rescore" --doctwill "$RUN" --ledger "$NEW/full" \
  --split all --jobs 6
run furniture "$NEW/furniture" "$TOOLS" -I benchmarks/final/furniture.py "$NEW/furniture" --doctwill "$RUN" --split all \
  --jobs 6 # DocTwill's PDF text with and without its running lines (furniture.py)
UNRECORDED=() # a development trial reads with a build of a changed tree, which a page refuses unless it is told why
[ "$MODE" = dev ] && [ "${DOCTWILL_MODIFIED:-false}" = true ] &&
  UNRECORDED=(--unrecorded-build "a development trial of the final scripts")
step "page unseen"
# The page itself reads the frozen benchmark's corpus (the shares of the splits, and its guard that the set's manifest
# is another) and the set's own outputs.
DOCTWILL_DATA=$FROZEN_DATA "$TOOLS" -I benchmarks/claims/build.py --split unseen --outputs "$D/output" "${UNRECORDED[@]}" --manifest "$UNSEEN_CORPUS/manifest.jsonl" --doctwill "$RUN" \
  --ledger "$NEW/full" --rescore "$NEW/rescore" \
  --makers "$MAKERS" --out "$OUT/page-unseen" > "$OUT/logs/page-unseen.log" 2>&1
step "unseen page done"
