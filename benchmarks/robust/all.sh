#!/bin/bash
# all.sh ROOT SUITE TAG "OPTIONS OF run.py" ENGINE:PROCESSES...
# Every engine reads the same manifest, each in several processes at a time, and no two processes share a processor.
# The readings go to ROOT/SUITE/reads-TAG/ENGINE.PART.jsonl, the exit codes to exits.txt in the same folder.
# FIRST (default 0) is the first processor of this run, so that two runs at the same time keep to their own processors.
set -u
export ROOT=$1 SUITE=$2 TAG=$3 OPTIONS=$4; shift 4
export CPUS=2; case " $OPTIONS " in *" --once "*) CPUS=1 ;; esac
export CODE="$ROOT/cache/harness/$SUITE-$TAG" OUT="$ROOT/$SUITE/reads-$TAG"
from=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$CODE" "$OUT"
# A later edit must not change a run that is going on.
cp -a "$from/robust" "$CODE/"
REVISION=$(cat "$ROOT/cache/built.txt"); export REVISION

one() {
    engine=$1 part=$2 parts=$3 first=$(((${FIRST:-0} + SLOT * CPUS) % $(nproc))) out="$OUT/$1.$2.jsonl"
    reader=() engine_home="$ROOT/cache/envs/home"  # the HOME that setup.sh gives the engines; Docling keeps its models there
    if [ "$engine" = doctwill ]; then reader=(--revision "$REVISION" --env "$ROOT/cache/envs/doctwill-$REVISION"); fi
    rm -f "$out"
    # shellcheck disable=SC2086
    taskset -c "$first-$((first + CPUS - 1))" python3 -I "$CODE/robust/run.py" "$ROOT/$SUITE" "$engine" "$out" \
        --envs "$ROOT/cache/envs" --artifacts "$engine_home/.cache/docling/models" \
        --shard "$part/$parts" "${reader[@]}" $OPTIONS
    echo "$engine $part/$parts exit $? $(wc -l < "$out") lines $(date +%T)" | tee -a "$OUT/exits.txt"
}
export -f one

for job in "$@"; do
    for ((i = 0; i < ${job#*:}; i++)); do echo "${job%:*} $i ${job#*:}"; done
done | xargs -P $(($(nproc) / CPUS)) -L 1 --process-slot-var=SLOT bash -c 'one "$@"' _
