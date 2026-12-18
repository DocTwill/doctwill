# Record: Markdown conversion on 100 public documents

> **A record, not a speed claim.** This page timed 100 of the benchmark's 6,605 files on one Mac on 15 December 2026.
> The timing of every file, with every failure counted, is in [benchmarks/speed](../speed/README.md). Quote speed only
> from there.

Measured 15 December 2026 on an Apple M4 Max, 64 GiB, macOS arm64, CPython 3.12.12. The benchmark compares local Markdown output with OCR disabled. Model initialization and file conversion have separate timings. Data and generated test inputs are listed below.

![Throughput, elapsed time, reference text recall and memory](results/comparison.svg)

## Mixed workload

| Engine | Nonempty | Batch time, median (range) | p50 / p95 per file | Peak RSS | Token recall | Three-token order |
|---|---:|---:|---:|---:|---:|---:|
| DocTwill 0.1.0.dev9 | **100** | **0.545 s** (0.535–0.580) | 4.31 / **17.08 ms** | **89 MiB** | **99.93%** | 94.04% |
| [Xberg 1.5.5](https://github.com/xberg-io/xberg) | **100** | 0.740 s (0.715–0.762) | **3.24** / 22.12 ms | 121 MiB | 99.50% | 94.45% |
| [MarkItDown 0.1.10](https://github.com/microsoft/markitdown) | 98 | 8.390 s (8.344–9.111) | 37.64 / 290.87 ms | 269 MiB | 97.88% | 90.97% |
| doc2mark 0.10.0 | **100** | 8.898 s (8.877–9.219) | 29.15 / 371.32 ms | 275 MiB | 99.74% | 94.45% |
| [Docling 2.159.0](https://github.com/docling-project/docling) | **100** | 51.155 s (50.624–52.359) | 231.70 / 2,027.81 ms | 3,736 MiB | 98.22% | 92.64% |

All five readers attempted the same files. A refusal counts as zero recall for that document. MarkItDown's default compression-ratio check rejected two DOCX files containing EMF images. Both records are in [the raw timings](results/timings.csv). We kept the limit in place.

On the [98 shared successes](results/shared.csv), DocTwill's throughput was **1.35× Xberg, 15.07× MarkItDown, 16.50× doc2mark and 93.57× Docling**. Token recall on the same subset was 99.93%, 99.49%, 99.88%, 99.73% and 98.19%, respectively, in the order DocTwill, Xberg, MarkItDown, doc2mark and Docling. This is one workload. Throughput, memory and the benefits of layout models vary with the input.

## Format breakdown

The columns are independent medians of the per-format totals in three mixed passes. They need not sum to the median of the entire batch. PyMuPDF4LLM is included for PDFs only.

| Engine | PDF · 40 | DOCX · 20 | PPTX · 20 | XLSX · 20 | PDF token F1 |
|---|---:|---:|---:|---:|---:|
| DocTwill | **0.373 s** | **0.037 s** | 0.111 s | **0.024 s** | 99.65% |
| Xberg | 0.440 s | 0.177 s | **0.062 s** | 0.059 s | 99.21% |
| MarkItDown | 5.509 s | 1.571 s* | 0.637 s | 0.592 s | **99.75%** |
| doc2mark | 7.788 s | 0.326 s | 0.554 s | 0.242 s | 99.66% |
| [PyMuPDF4LLM 2.2](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/api.html) | 10.648 s | — | — | — | 98.13% |
| Docling | 36.686 s | 6.058 s | 7.632 s | 0.410 s | 97.34% |

\* Includes time spent refusing two files. See [per-format detail](results/by-format.csv).

## Which amounts stayed on the right row?

The separate [fixture generator](../realworld/aligned.py) produces 32 borderless financial tables with known labels, amounts, percentage values and varying column counts, offsets and row spacing. It was created while developing DocTwill's alignment rules. It is a regression exercise and is not a blind estimate for arbitrary tables.

| Engine | Values present / 1,438 | With expected row label / 1,438 | Complete rows in order / 245 |
|---|---:|---:|---:|
| DocTwill | 1,438 | **1,438** | **245** |
| Xberg | 1,438 | **1,438** | **245** |
| doc2mark | 1,417 | 1,417 | 224 |
| PyMuPDF4LLM | 1,417 | 1,417 | 224 |
| Docling | 1,412 | 1,412 | 219 |
| MarkItDown | 1,438 | 761 | 140 |

A value scores in the middle column when it appears on a Markdown line or HTML row with exactly one recognized row label and that label is the expected one. The last column also requires every amount and percentage in its original order. Grouping commas and whitespace are normalized. Output that deliberately wraps a logical row can score lower. This evaluates Markdown readability for downstream use and does not compare proprietary structured representations or named table APIs. [Per-table results](results/tables.csv)

## Complex merged tables

The [merged-cell benchmark](merged/README.md) measures values, cell positions, explicit ranges and exact grids separately. It uses 144 generated inputs with 5,788 merged ranges and ten plain controls. It compares six Markdown exporters, three native grid APIs and two ways of splitting DocTwill tables. A separate audit checks the original XML in 98 public Office files.

On the 144 merged inputs the published DocTwill 0.1.0 wheel retained 120 exact grids in Markdown, versus 112 for doc2mark. The [Excel example](merged/example.svg) shows why counting values alone misses a change in table structure. These files are separate from the 100 public files timed above.

## What was measured

- **Inputs.** The [public manifest](public.jsonl) contains source URLs, byte counts and SHA-256 hashes for 100 distinct government files from seven collections in Australia, Canada, Taiwan, the UK and the US. They include 114 PDF pages, 268 slides and 11,336 populated spreadsheet cells. These files are a deterministic subset of the existing development corpus. The [selector](select_public.py) ranks by salted SHA-256 inside each stratum. It uses only format, source, size and reference coverage. Each file is at most 3 MiB with 50 or more reference tokens and at most 120,000 reference characters. Limits are eight pages per PDF, 30 slides per deck and 10,000 populated cells per workbook. This favors shorter, text-bearing inputs. Scans and very large files require a different comparison.
- **Execution.** Each engine and round starts in its own interpreter. One call runs at a time, with no network access during extraction. The order of engines changes across passes and each sees the same seeded shuffle within a pass. The OS file cache is warm. Common thread-pool settings are four threads. The runner does not pin CPU cores or claim equal internal parallelism. Each worker reads four [unscored warmup files](warmup.jsonl), one per format, or just the PDF for the PDF-only reader. Three measured passes include 1,620 timed attempts. The table check uses one additional pass of 192 attempts.
- **Timers.** A call begins immediately before the library reads the path and ends when a Markdown string is available. Loading the interpreter, warmup, output hashing, compression, scoring and IPC are outside the timer. Batch time is the median of three sums of call durations. Per-file percentiles use each file's median duration. Throughput is nonempty documents divided by batch time. Peak RSS is the largest process high-water mark across all three rounds, including startup. [Cold imports and full warmup times](results/initialization.csv)
- **Configurations.** [Docling](https://docling-project.github.io/docling/usage/advanced_options/) uses the standard PDF pipeline on CPU with Heron layout and accurate TableFormer enabled. MarkItDown uses local conversion without plug-ins. Xberg uses the Rust engine through its Python API with Markdown output, OCR disabled and caching off. PyMuPDF4LLM uses its installed layout integration and OCR disabled. DocTwill uses its public native Loader. doc2mark uses UnifiedDocumentLoader with OCR disabled. No paid models run in this comparison. See [the adapters](worker.py) and [installed package versions](versions/).
- **Reference text.** Poppler pdftotext 26.08.0 in layout mode supplies PDF text. The [OOXML reader](../realworld/sources.py) collects Word paragraphs, visible slide text and visible spreadsheet strings. The spreadsheet metric tests labels, excluding cells stored as numbers. It cannot establish numeric fidelity, formulas or exact coordinates. All extractors round-trip extra metadata differently.
- **Scores.** The [scorer](evaluate.py) strips common markup and simple link targets, applies case folding and Unicode compatibility normalization, and counts overlapping tokens with multiplicity capped by each reference. Recall is the fraction of reference tokens found. Order measures overlapping consecutive token triples. PDF F1 combines token recall with the fraction of output tokens corroborated by Poppler. Each document has equal weight. Extra text can be legitimate, the references are imperfect, and these scores do not establish semantic accuracy. Every engine repeated its first-pass success status and Markdown digest, or its refusal status, on all three passes. [File-level overlap](results/quality.csv)

## Reproduction

Use a POSIX machine with Python 3.12, uv and Poppler installed. The run used macOS 26.5.2. Install each engine in a separate virtual environment containing only its dependencies. The runner expects an environment per engine under the chosen directory. Pin the local DocTwill build using a release wheel made from this checkout. The package inventories are full snapshots, so replace the local DocTwill entry with the wheel path. The doc2mark comparison environment included the DocTwill package, but its worker imports only doc2mark.

~~~sh
export CORPUS="$PWD/target/public-bench"
export PYTHONPATH="$PWD/benchmarks/realworld"
export ENVS="$CORPUS/envs"
export BENCH_HOME="$CORPUS/home"
mkdir -p "$ENVS" "$BENCH_HOME"
uv venv --python 3.12 "$CORPUS/controller"
uv pip install --python "$CORPUS/controller/bin/python" requests beautifulsoup4 lxml==6.2.1 reportlab
"$CORPUS/controller/bin/python" benchmarks/engines/fetch.py "$CORPUS/files"
"$CORPUS/controller/bin/python" benchmarks/realworld/aligned.py "$CORPUS/aligned"
~~~

Build the wheel with maturin as described in the [root README](../../README.md). Set WHEEL to its absolute path, then install the dependencies and cache the two Docling models.

~~~sh
for engine in doctwill doc2mark markitdown docling xberg pymupdf4llm; do
  uv venv --python 3.12 "$ENVS/$engine"
  sed '/^doctwill==/d' "benchmarks/engines/versions/$engine.txt" > "$CORPUS/$engine.txt"
  uv pip install --python "$ENVS/$engine/bin/python" -r "$CORPUS/$engine.txt"
done
uv pip install --python "$ENVS/doctwill/bin/python" "$WHEEL"
HOME="$BENCH_HOME" "$ENVS/docling/bin/docling-tools" models download layout tableformer
~~~

The scored files must match the input hashes and independent token counts. Source websites may change or remove files. The fetcher stops on missing or changed inputs and makes no substitutions. The measured Heron weights had SHA-256 00333a43451945aaf89db8ca9c0a17e75d1537c17db60fdb91aa95f4c7929e0c and the accurate TableFormer weights had SHA-256 2a7d6c924b3cd12fb99a09280ca9c33a89c5d60b93253617d2e088c1a40374d9.

~~~sh
"$CORPUS/controller/bin/python" benchmarks/engines/compare.py "$CORPUS/files" "$CORPUS/run/measured" --envs "$ENVS" --home "$BENCH_HOME" --offline
"$CORPUS/controller/bin/python" benchmarks/engines/compare.py "$CORPUS/files" "$CORPUS/run/aligned" --envs "$ENVS" --home "$BENCH_HOME" --offline --aligned "$CORPUS/aligned" --rounds 1
"$CORPUS/controller/bin/python" benchmarks/engines/evaluate.py "$CORPUS/files" "$CORPUS/run" "$CORPUS/recomputed" --aligned "$CORPUS/aligned"
~~~

The offline switch uses macOS sandbox-exec. On Linux use a network-isolated environment and omit that switch. Use a fresh result directory per run. The chart is generated by [chart.py](chart.py) from the committed summary.
