# Cross-engine protocol

[Research note](../STUDY.md) · [Interactive report](../report.html) · [Full results](results/full-summary.csv) · [Per-attempt ledger](results/full-files.csv) · [Paired differences](results/source-paired.csv)

Compare [Docling](https://github.com/docling-project/docling) 2.159.0, [MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, [PyMuPDF4LLM](https://github.com/pymupdf/pymupdf4llm) 2.2, [Xberg](https://github.com/xberg-io/xberg) 1.5.5, [Apache Tika](https://github.com/apache/tika) 3.3.1 and DocTwill 0.2.0.dev7. These are separate environments with distinct format support. PyMuPDF4LLM attempts PDFs only. Tika emits text. The others use their Markdown export. Docling uses CPU layout and table structure recognition for PDFs. PyMuPDF4LLM uses its installed layout component. OCR is off on the common text and grid routes. No doc2mark run participates in this study.

## Checks without the source files

~~~sh
python -I benchmarks/suite.py comparison
python -I benchmarks/suite.py --out target/current.csv
python benchmarks/report.py
~~~

These commands recalculate the recorded measurements. To execute the readers again, use the following protocol with your own local copy of the original inputs. None of these scripts provisions cloud machines. Keep untrusted data in an isolated, network-disabled environment.

## Readers and sources

Use separate CPython 3.12 environments at `$ENVS/<engine>/bin/python`. The [dependency snapshots](../engines/versions/) pin the four Python competitors. Install the development wheel here for DocTwill. Tika requires jdk4py 25.0.5.1 and jpype1 1.8.1 with [tika-app-3.3.1.jar](https://repo.maven.apache.org/maven2/org/apache/tika/tika-app/3.3.1/tika-app-3.3.1.jar) in the Tika environment root. The adapter verifies its SHA-256. Pre-cache the [Docling artifacts](../engines/README.md) under `$BENCH_HOME/.cache/docling/models`. On Linux use CPU Torch builds. The original sweep detected missing odfdo support in the pinned environment. A dedicated rerun added odfdo 3.28.0 on **all** 164 ODS, ODT and ODP inputs. Keep [the original](results/full-files.csv) and [the supplement](results/opendocument-rerun.csv) separate.

The [case manifest](results/manifest.jsonl) is authoritative for this run. [Provenance](results/provenance.csv) includes multiple memberships. Dedupe identical bytes under the same extension. Preserve alternative suffixes. Directory inputs for `inventory.py` are the complete [field expansion](../complete/README.md), archived earlier corpora, matched grid and borderless inputs, and the historical merged-grid directory. The earlier corpora directory has `gov` with the 1,000 files and the historical fresh, blind and validation cohorts, `domain`, `cad`, `books`, `pdf` and `additional` as in [replay.py](../complete/replay.py). See [the additional acquisition steps](../extraction/README.md). The exact earlier generated files and historical downloads are external artifacts. Source hashes, LibreOffice package timestamps and signed publisher URLs can prevent byte-exact rebuilding from the internet alone.

## Controlled timing

Set `CORPUS` to the public 1,000-file folder, `RUN` to a fresh scratch folder, `GRIDS` and `ALIGNED` to new fixture folders. The following uses Bash arrays. The network-deny switch uses the macOS sandbox. Use an equivalent isolated runner on other platforms. Install controller dependencies from [public requirements](../complete/public-requirements.txt) plus Pillow-HEIF 1.9.0.

~~~sh
set -eu
E=benchmarks/engines
C=benchmarks/comparison
readers=(tika docling doctwill markitdown xberg pymupdf4llm)
opt=(--envs "$ENVS" --home "$BENCH_HOME" --offline)
python "$E/compare.py" "$CORPUS/files" "$RUN/measured" "${opt[@]}" --engines "${readers[@]}"
python benchmarks/realworld/aligned.py "$ALIGNED"
python "$E/compare.py" "$CORPUS/files" "$RUN/aligned" "${opt[@]}" --engines "${readers[@]}" --aligned "$ALIGNED" --rounds 1
python "$E/evaluate.py" "$CORPUS/files" "$RUN" "$RUN/scored" --engines "${readers[@]}" --aligned "$ALIGNED"
python "$E/merged_inputs.py" "$GRIDS"
python "$E/compare.py" "$GRIDS/files" "$RUN/grid/md" "${opt[@]}" --suite --engines doctwill xberg markitdown pymupdf4llm tika docling --rounds 1
python "$E/compare.py" "$GRIDS/files" "$RUN/grid/native" "${opt[@]}" --suite --tables --engines docling xberg doctwill --rounds 1
python -I "$C/shared.py" "$CORPUS/files" "$RUN/measured" "$RUN/scored" "$RUN/inputs"
python -I "$C/analyze.py" "$GRIDS" "$RUN/grid" "$RUN/scored"
~~~

The [100-file comparison](results/by-format.csv) has three isolated, pre-warmed passes per engine. [Per-file latencies](results/timings.csv) exclude import, download and output compression. The [154 grid cases](results/grids.csv) have one measured pass per adapter. The [32 borderless financial inputs](results/tables.csv) are a separate accuracy check. No direct timing claim uses the concurrent cloud sweep.

## Full coverage

Prepare `DATA/files/<sha256>.<ext>` and `DATA/manifest.jsonl` from the exact archived sources or generate them as below. Install Poppler, xlrd and LibreOffice for independent witnesses. Prepare JATS via the [scientific replay](../domains/scientific/README.md). The raw input reader has no access to JATS.

~~~sh
python -I "$C/inventory.py" "$FIELD" "$HISTORY" "$GRIDS" "$ALIGNED" "$EARLIER_GRIDS" "$DATA"
cmp "$DATA/manifest.jsonl" "$C/results/manifest.jsonl"
python -I "$C/references.py" "$DATA" "$EXTRA" "$CORPUS" "$RUN/refs"
for engine in doctwill markitdown docling xberg tika pymupdf4llm; do
  python -I "$C/sweep.py" "$engine" --root "$DATA" --out "$RUN/output" --envs "$ENVS" --worker "$E/worker.py" --models "$BENCH_HOME/.cache/docling/models"
done
python -I "$C/full.py" "$DATA" "$RUN/output" "$RUN/refs" "$RUN/jats" "$RUN/scored"
~~~

Each file has one final status. The controller rejects missing, duplicate, wrong-version and mismatched-digest receipts. Deadlines are 300 seconds per conversion, 240 seconds for startup, 6,400 MiB of worker RSS and 32 MiB of text. Compression and IPC can also cost time under the watchdog. A fresh process follows a terminated worker. Unsupported domains contribute zero whenever a valid nonempty text witness exists. Out-of-scope pairs appear as `not_applicable`.

The recorded distributed run used Ubuntu 24.04 and up to three temporary c8i.48xlarge instances in Singapore. To control ONNX oversubscription the preliminary PyMuPDF4LLM pass was replaced in full, with one or two inference threads per worker. DocTwill, Tika and Xberg used four, three and five workers on the first machine. The [shard utility](shards.py) preserves completed attempts and round-robins outstanding documents by format and size. The first host retained 87 completed Docling, 462 MarkItDown and 296 PyMuPDF4LLM receipts before reassignment. New workers per host were 40, 12 and 14 respectively. Only the outstanding files were assigned. Merge worker receipts into the same per-engine folder with unique filename prefixes, preserving their internal file keys. Concurrency, architecture and caches differ. Compare timings only in the separate local protocol.

The raw ODF supplement uses the same manifest filtered to ODS, ODT and ODP and a separate output directory. Pass the resulting engine directory's parent, reference folder and score folder to `supplement.py`. The [statistical analysis](study.py) consumes these ledgers and the [separate vector replay](../chunking/multivector/README.md). File-level bootstrap intervals are descriptive. The corpus includes correlated template variants, and the drivers and thresholds were developed with access to earlier examples.

[QA bank](../qa/README.md) and [SCIE study](../domains/scientific/README.md) document separate labels, eligibility and limitations.
