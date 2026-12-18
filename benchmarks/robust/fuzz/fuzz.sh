#!/bin/bash
# fuzz.sh build|run|stop|stats RUN [FORMAT:PROCESSES...] : change small documents and give them to our own reader.
# RUN is a private folder. RUN/seeds/FORMAT holds the first documents (seeds.py), RUN/corpus/FORMAT what was kept,
# RUN/found the inputs that made the reader panic, end or hang, RUN/logs one log for each process and start.
set -u
what=$1; RUN=$(mkdir -p "$2" && cd "$2" && pwd); export RUN; shift 2
here=$(cd "$(dirname "$0")" && pwd)

build() {
    cp "$here/../../../Cargo.lock" "$here/Cargo.lock"
    # What cargo-fuzz passes, without a sanitizer: all of it is there in a released compiler. Without --cfg fuzzing
    # too: under it some libraries skip their checksums (png, miniz_oxide, fdeflate), and jbig2-decoder 0.3.4 needs a
    # file that its release leaves out. So the checks stay as released; the mutator writes PNG chunks' CRC again.
    export RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4
        -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table
        -Cllvm-args=-sanitizer-coverage-trace-compares -Ccodegen-units=1 -Cforce-frame-pointers=yes"
    cargo build --release --manifest-path "$here/Cargo.toml" --target-dir "$RUN/target" --target "$(uname -m)-unknown-linux-gnu" &&
        install -D "$RUN/target/$(uname -m)-unknown-linux-gnu/release/read" "$RUN/read"
}

# One process starts again and again until the time is over: after an end, a hang, or every 20 minutes.
loop() {
    ext=$1 i=$2 until=$3
    # A format with +ocr is read with a recognizer (RECOGNIZER: tesseract, the default, or caller), which makes the
    # reader decode its pictures. LIMIT_KB, if set, is the address space of each process.
    export EXT=${ext%+ocr} FOUND=$RUN/found CURRENT=/dev/shm/robust-$ext-$i RAYON_NUM_THREADS=1
    if [ "$ext" != "$EXT" ]; then export OCR=${RECOGNIZER:-tesseract}; else unset OCR; fi
    if [ -n "${LIMIT_KB:-}" ]; then ulimit -v "$LIMIT_KB"; fi
    words=(); if [ -s "$RUN/seeds/$ext.dict" ]; then words=(-dict="$RUN/seeds/$ext.dict"); fi
    n=0
    while left=$((until - $(date +%s))); [ $left -gt 30 ] && [ ! -e "$RUN/stop" ]; do
        n=$((n + 1)); log="$RUN/logs/$ext.$i.$n.log"
        "$RUN/read" -max_total_time=$((left < 1200 ? left : 1200)) -timeout=60 -rss_limit_mb=4096 -max_len=400000 \
            -len_control=0 -print_final_stats=1 -artifact_prefix="$RUN/found/$ext-" "${words[@]}" \
            "$RUN/corpus/$ext" "$RUN/seeds/$ext" >"$log" 2>&1
        code=$?
        if [ $code != 0 ]; then
            cp "$CURRENT" "$RUN/found/end$code-$ext-$(sha256sum "$CURRENT" | cut -c1-12).$EXT"
            sleep 1
        fi
    done
    rm -f "$CURRENT"
}
export -f loop

case $what in
build) build ;;
run)
    until=${UNTIL:?Set UNTIL to the end, in seconds since 1970}
    rm -f "$RUN/stop"; mkdir -p "$RUN/found" "$RUN/logs"
    for job in "$@"; do
        mkdir -p "$RUN/corpus/${job%:*}"
        for ((i = 0; i < ${job#*:}; i++)); do
            setsid nohup nice -n 19 bash -c 'loop "$@"' _ "${job%:*}" "$i" "$until" >/dev/null 2>&1 &
        done
    done ;;
stop) touch "$RUN/stop"; pkill -INT -x read; sleep 3 ;;
stats)
    cd "$RUN/logs" || exit 1
    for ext in $(ls | cut -d. -f1 | sort -u); do
        # A process that was ended has no final line. Then its last progress line counts.
        for log in "$ext".*.log; do
            awk '/^#[0-9]+/ {n = substr($1, 2)} /number_of_executed_units/ {n = $2} / cov: / {c = $0; sub(/.* cov: /, "", c); sub(/ .*/, "", c)}
                 /slowest_unit_time_sec/ {s = $2} END {print n + 0, c + 0, s + 0}' "$log"
        done | awk -v e="$ext" -v kept="$(ls "$RUN/corpus/$ext" | wc -l)" \
            '{n += $1; if ($2 > c) c = $2; if ($3 > s) s = $3} END {printf "%s runs %d branches %d slowest %ds kept %d starts %d\n", e, n, c, s, kept, NR}'
    done ;;
*) echo "build, run, stop or stats" >&2; exit 2 ;;
esac
