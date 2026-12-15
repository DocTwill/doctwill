# Reproducing the dev8 cross-engine study

## Verify the published ledgers without document downloads

Use the repository root, Python 3.12, NumPy and pytest. Report generation uses only the standard library. The standalone page contains the aggregate tables. The tests reconcile denominators, timing provenance, panel membership and exact-answer credits. They also check the source labels and the report snapshot. A reader replay requires the separate files below.

~~~sh
G=benchmarks/chunking/rag
python -I benchmarks/suite.py chunking/rag
python -m pytest -q "$G" benchmarks/test_study.py benchmarks/extraction/test_budgets.py
python -I "$G/report.py"
~~~

## Required inputs

1. Use the dev7 comparison at git revision `6f3ef24`. [Collect the corpus and frozen reader outputs](../../comparison/README.md), [prepare the publisher witnesses](../../domains/scientific/README.md) and [rebuild the QA bank](../../qa/README.md). This requires the original files, independent source programs and the pinned reader environments. Public URLs may expire. The repository publishes hashes, protocols and aggregate scores. It does not redistribute the full document collection or the model weights.
2. Set `B` to the directory containing `corpus/manifest.jsonl`, `corpus/files`, `refs/references.csv` and its compressed references, `jats/<PMC id>.xml`, `output/<engine>/<file>.z`, `bank/qa.sqlite`, `bank/literal-probes.csv` and `bank/questions.jsonl.gz`. Compressed text uses zlib over UTF-8. Keep the original [full attempt ledger](../../comparison/results/full-files.csv). The code checks the source, export and witness hashes and the ordered ID digest. A refreshed reader with changed output needs a new labelled ledger. Leave these frozen files intact.
3. Install the checked-out release build and [additional dependencies](requirements.txt) in an isolated CPython 3.12.12 environment. The recorded host used macOS arm64 and MLX. Install the dev7 wheel separately for the paired timing test. Supply its native library in `OLD`. Install the [complete benchmark dependencies](../../complete/requirements.txt) separately for the source readers and independent image pass. None of these evaluation dependencies is required by the Rust reader.
4. Fetch [potion-multilingual-128M](https://huggingface.co/minishlab/potion-multilingual-128M/tree/73908c3438cf03b6a01bcb9611d62b23d0726f08) at commit `73908c3438cf03b6a01bcb9611d62b23d0726f08`. The loader verifies [the three SHA-256 values](model.sha256). The recorded sorted ID list hashes to `81a0aa05fd506a85b9f8c554d565649b85ee2380fcaa5a71aa26aca6cfcc96a7`. The original query NumPy file hashes to `a0fa7c16108d5f78bb826c65e61d15717bcb4495792069fa7024fd5ef9a23a81`. The candidate and original runs produced identical query files. A different numerical backend can affect ties.

## Rebuild the indexes and scores

Run the following in Bash. Use a fresh, private working directory. Several intermediate files contain document excerpts. Timing measurements include scheduling noise. The original jobs ran in separate passes for the baseline and the new reader. These commands use a common index directory to avoid a manual concatenation step. Paths for the old extension and the downloaded model depend on your installation.

~~~sh
set -eu
umask 077
G=benchmarks/chunking/rag
B=dist/benchmark-0.2.0.dev7
W=target/rag-replay
M=target/models/potion-multilingual-128M
OLD=target/dev7/lib/python3.12/site-packages/doctwill/_native.abi3.so
R="$W/results"
I="$W/index"
mkdir -p "$R"
python -m pip install -r "$G/requirements.txt" ".[utilities]"
export HF_HUB_OFFLINE=1 RAYON_NUM_THREADS=8 VECLIB_MAXIMUM_THREADS=1 OPENBLAS_NUM_THREADS=1
readers=(doctwill tika xberg docling markitdown pymupdf4llm doctwill8)
python -I "$G/overlay.py" "$B" "$W/final/overlay" --jobs 8
python -I "$G/measure.py" "$B" "$R" --overlay "$W/final/overlay"
python -I "$G/paired_speed.py" "$B/corpus" "$OLD" "$R" --jobs 6
python -I "$G/journals.py" "$B" "$W/final/overlay" "$R"
python -I "$G/prepare.py" "$B" "$M" "$I"
cp "$I/queries.npy" "$W/queries-before.npy"
python -I "$G/prepare.py" "$B" "$M" "$I" --overlay "$W/final/overlay" --engines doctwill8
cmp "$I/queries.npy" "$W/queries-before.npy"
python -I "$G/search.py" "$B" "$I" --engines "${readers[@]}"
python -I "$G/retrieve_score.py" "$B" "$I" "$R" --engines "${readers[@]}"
python -I "$G/measure.py" "$B" "$R" --index "$I" --model "$M" --engines "${readers[@]}"
python -I "$G/paired_retrieval.py" "$I" "$R"
python -I "$G/ambiguity/diagnose.py" "$B/bank/qa.sqlite" "$I" "$W/ambiguity" --candidate
python -I "$G/native.py" "$B" "$M" "$I" "$R" --jobs 5
for e in "${readers[@]}"; do
    python -I "$G/projection.py" "$B" "$M" "$I" "$W/projections" --engine "$e"
done
python -I "$G/projection.py" "$B" "$M" "$I" "$W/projections" --combine "$R"
~~~

The model input ablation re-encodes all passages and reruns all three scopes. It changes no question, evidence string or label. Passages are streamed per file. Independent projection jobs can run in parallel. The recorded dev8 job ran alone and the six other jobs shared the host. Avoid drawing speed conclusions from that table.

Use the [Office protocol](facets/README.md) with `OVERLAY=$W/final/overlay` and a new result directory. Run the [CAD protocol](cad/README.md) with the original dev7 reader. For the matched PDF test use the [paired replay](pdf/README.md) and [font probe](pdf/related-work.md). The separate [field test](../../complete/README.md) verifies the 1,818 continuation pairs. The direct image test requires Tesseract with the default English data and Pillow with HEIF support. Use an environment with the same source-image tooling as [raster.py](../../qa/raster.py) for its first pass.

~~~sh
python -I "$G/image_control.py" "$B" "$W/images"
python -I "$G/image_control.py" "$B" "$W/images" --model "$M"
cp "$W/images/images.csv" "$R/"
~~~

## Separate local answer experiment

The inputs contain public or generated material. Keep the controls and answer key on the grading machine. The generator only needs the four primary request files. To score the recorded responses without inference, set `W` to the private results archive containing the saved panels and responses, skip to the grading command and write to a fresh `R`. For a new run, continue with the scratch paths above.

~~~sh
python -I "$G/blind.py" "$B" "$I" "$W/blind"
python -I "$G/blind.py" "$B" "$I" "$W/extra" --supplement
python -I "$G/blind.py" "$B" "$I" "$W/final/blind" --engines doctwill8
python -I "$G/blind.py" "$B" "$I" "$W/final/extra" --engines doctwill8 --supplement
cat "$W/final/blind/primary.jsonl" "$W/final/extra/primary.jsonl" > "$W/final/incoming.jsonl"
python -I "$G/blind.py" "$B" "$I" "$W/oracle" --engines doctwill8 --scope oracle
~~~

The measured server used Strata commit `82f46a8c8f475f001ad76d92f58f4a4f8ffb0253` on two NVIDIA L40S cards, an 8,192-token context and 8,192 resident KV tokens. The installed model identifier was `qwen3.8-flash-next-unsloth-ud-iq4_xs`. Its original GGUF is a local dependency, with no public byte-level pin provided here. A compatible server can replay the evaluation protocol. Bitwise identity of regenerated answers is not guaranteed. Use separate response files per panel because the same question identifier can appear under different scopes. The worker connects to a loopback chat-completions endpoint only. It requests temperature zero, 96 output tokens and thinking off. An inference failure stays in the denominator. The following assumes a running compatible local server and its port in `PORT`.

~~~sh
run_panel() {
    python -I "$G/generate.py" "$1" "$2" --model qwen3.8-flash-next-unsloth-ud-iq4_xs --port "$PORT" --parallel 2
}
run_panel "$W/blind/primary.jsonl" "$W/blind/primary-receipts.jsonl"
run_panel "$W/extra/primary.jsonl" "$W/extra/extra-receipts.jsonl"
run_panel "$W/final/incoming.jsonl" "$W/final/candidate-receipts.jsonl"
run_panel "$W/oracle/primary.jsonl" "$W/oracle/known-receipts.jsonl"
~~~

Grade the receipts and then join extraction, indexing, retrieval and answer results. The matrix builder reads the original six-reader ledger and the new measurements in `R`. Without a server, omit the generation files and use the archived [generation table](results/generation.csv) only when matching the recorded retrieval run. Reconcile against the [published matrix](results/matrix.csv). Keep a new candidate’s timing separate.

~~~sh
python -I "$G/grade.py" "$B" "$W" "$R" --candidate
python -I "$G/dimensions.py" "$B" "$I" "$R"
~~~

The experimental scripts stay outside the package. No command above provisions cloud infrastructure, submits a document to a hosted model or changes the engine’s defaults.
