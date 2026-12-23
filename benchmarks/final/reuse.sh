#!/bin/bash
# Before extract.sh, when only DocTwill has a new build (decided on 18 December 2026): the other readers' parts of an
# earlier final run on the same machine, files and settings (REUSE_FROM, that run's OUT folder) are taken over
# unchanged, so that they are not computed again: their exported texts and their ledger (pages.sh export and full),
# Tika's texts with macros (facts-convert), their olmOCR-bench pages (each reader's folder and status file but
# DocTwill's), the search of their windows (search.sh's search-rivals), the unseen set's export and ledger
# (pages_unseen.sh), and their times (run.py adopt: Tika, Xberg, MarkItDown and PyMuPDF4LLM, and the folder calls of
# Tika and Xberg that ended well). Each step that uses them finds its .done mark or its cached rows and works for
# DocTwill alone; timing1.sh times only the readers that were not adopted. Nothing in REUSE_FROM changes: its parts are
# copied. OUT/reused.json lists what came from where.
#
# COUNT_AGAIN=1 leaves out what rests on the list of marks that are no words (rule 16 of claims/CONDITIONS-033.md): the
# ledgers of the other readers' words (new/full, new-unseen/full) and the search of their windows. They are then
# counted again from the same texts. The search is also counted again where OLD_OUT has none.
#
#   REUSE_FROM=OLD_OUT [COUNT_AGAIN=1] bash benchmarks/final/reuse.sh dev|final
source "$(dirname "$0")/common.sh"
: "${REUSE_FROM:?give REUSE_FROM, the OUT folder of the earlier final run}"
OLD=$(cd "$REUSE_FROM" && pwd -P)
[ "$OLD" != "$(cd "$OUT" && pwd -P)" ] || { echo "REUSE_FROM is this run's own folder" >&2; exit 2; }
[ ! -e "$OUT/read" ] || { echo "$OUT holds a reading already: take the parts over before extract.sh" >&2; exit 2; }
TAKEN=()
take() { # take PATH...: copied from OLD to OUT as it is (links kept), unless it is there already. A part that OLD
  # lacks stops a final run; in dev it is computed again.
  local p
  for p in "$@"; do
    if [ ! -e "$OLD/$p" ]; then
      [ "$MODE" = dev ] || { echo "no $OLD/$p" >&2; return 1; }
      echo "no $OLD/$p: computed again" >&2
      continue
    fi
    TAKEN+=("$p")
    [ -e "$OUT/$p" ] && continue
    mkdir -p "$(dirname "$OUT/$p")"
    cp -a "$OLD/$p" "$OUT/$p"
  done
}
step "take over the other readers' parts of $OLD"
take new/outputs new/outputs.done
take new/facts/text new/facts/text.done new/facts/tika-macros.log
take new-unseen/outputs new-unseen/outputs.done
if [ -n "${COUNT_AGAIN:-}" ]; then
  echo "the other readers' words and the search of their windows are counted again" >&2
else
  take new/full new/full.done new-unseen/full new-unseen/full.done
  [ ! -e "$OLD/search-rivals" ] || take search-rivals
fi
# olmOCR-bench: the pages and tests (prepare's folder and its mark) and every other reader's texts and status file;
# DocTwill's are read again by olmocr-convert, and the scorer scores every reader again.
if [ ! -e "$OUT/new/olmocr.done" ]; then
  mkdir -p "$OUT/new/olmocr" "$OUT/new/olmocr-logs"
  rsync -a --exclude /doctwill --exclude /scores.csv --exclude /scores.md --exclude /score.txt \
    --exclude /identity.json --exclude /converted.json.done --exclude /scores.json.done \
    "$OLD/new/olmocr/" "$OUT/new/olmocr/"
  rsync -a --exclude /doctwill.csv --exclude /doctwill.log "$OLD/new/olmocr-logs/" "$OUT/new/olmocr-logs/"
  cp -a "$OLD/new/olmocr.done" "$OUT/new/olmocr.done"
fi
TAKEN+=("new/olmocr (but doctwill/ and the scores)" "new/olmocr-logs (but doctwill.*)" new/olmocr.done)
step "run.py adopt: the other readers' times"
[ -e "$OUT/speed/plan.json" ] || "$CONTROLLER" -I benchmarks/speed/run.py adopt "$OUT/speed" --from "$OLD/speed" \
  --engines tika xberg markitdown pymupdf4llm "${ENVS[@]}" > "$OUT/logs/adopt.log" 2>&1
"$PY" -I - "$OLD" "$OUT" "${TAKEN[@]}" << 'EOF'
import datetime, json, sys
from pathlib import Path

old, out, taken = sys.argv[1], Path(sys.argv[2]), sys.argv[3:]
plan = json.loads((out / "speed/plan.json").read_text())
record = {
    "from": old,
    "taken": taken,
    "times": plan.get("adopted"),
    "when": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
}
(out / "reused.json").write_text(json.dumps(record, indent=1) + "\n")
print(json.dumps({"from": old, "parts": len(taken), "times": (plan.get("adopted") or {}).get("engines")}))
EOF
step "taken over"
