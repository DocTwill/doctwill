# Benchmark and verification report

**30 December 2026** · [DocTwill 0.7.0 benchmark report (PDF)](https://github.com/DocTwill/doctwill/raw/d959825464fa929d56c012ca0e013902bdce7075/benchmarks/doctwill-report.pdf) · [Graded questions](questions/graded-0.7.0/README.md) · [Protocol](claims/CONDITIONS-070.md)

[Research note](STUDY.md) · [Interactive report](report.html) · [All scores](scores.csv) · [Source QA](qa/README.md)

[questions/](questions/README.md) holds the questions, answers and file lists of the six question sets, with scripts to fetch the files, ask and score. The search behind it is in [hybrid/](hybrid/README.md), the graders are in [answers/](answers/README.md).

The numbers of the [results page](../docs/results.md) can be counted again from public rows: recall, precision and F1 of the text in [words/](words/README.md), accuracy in [questions/graded-0.5.0/](questions/graded-0.5.0/README.md), what stands in a file beside its pages in [metadata/](metadata/README.md), time and memory in [speed/](speed/README.md). The rules are in [claims/CONDITIONS-040.md](claims/CONDITIONS-040.md), and for DocTwill 0.5.0 in [claims/CONDITIONS-050.md](claims/CONDITIONS-050.md).

Start with the [reproducible offline suite](rules/README.md). Run `python -I benchmarks/run.py` from the checkout after installing the development build. Pass `--public FOLDER` for 14 checksum-pinned workbooks. The separate `--ocr-report` command summarizes previously recorded optical transcription scores.

To reproduce the recorded offline and complete scores, build the 0.1.1 source at commit `dc077fe`. The current reader can render and divide passages differently, so the replay reports changes from those ledgers. [0.1.1 source](https://github.com/DocTwill/doctwill/commit/dc077fe)

The [dev6 extraction and default ingestion replay](extraction/README.md) covers all 32 canonical formats. It separates decoding, content retention, position, CAD paths, single-packet coverage and actual retrieval at fixed total reading budgets. [Open the current offline report](complete/report.html).

## Dev8 benchmark structure

[Full vector retrieval and answer study](chunking/rag/README.md) · [Offline interactive report](chunking/rag/report.html) · [Replication instructions](chunking/rag/REPRODUCE.md)

Version 0.1.1 includes 256 measurements. Each case below has a README, a case definition and a CSV scorecard.

~~~text
benchmarks/
├── extraction/      dirty_data, format_compatibility, numeric_fidelity, text_fidelity
├── structure/       complex_tables, hierarchy, layout, multipage_tables
├── relationships/   contamination, cross_reference, cross_table, field_association
├── chunking/        evidence_completeness, graph_aided, layout_aware, multivector, rag
├── domains/         cad, erp, finance, legal, manufacturing, patents, scientific, utilities
├── performance/
├── comparison/
└── ocr/
~~~

The 0.1.1 release and dev8 share the same reader source. Use this directory for the 0.1.1 replay. The tag’s original table chunk ledger identifies the reader as dev8. All 288 rows matched the 0.1.1 rerun apart from the version field.

The dev8 reader and the six dev7 study exports share the same 6,605 inputs. The table below includes frozen historical experiments. Each case identifies its own input, version and scoring unit.

Eight areas group 28 independently addressable cases. The source readers and older runners stay in place for compatibility. These commands verify recorded scores and do not download inputs, provision compute or call a model.

~~~sh
python -I benchmarks/suite.py --list
python -I benchmarks/suite.py structure/complex_tables
python -I benchmarks/suite.py domains
python -I benchmarks/suite.py --out target/verified-scores.csv
python benchmarks/report.py
~~~

While changing a reader, use the [regression loop](loop/README.md). It compares each file with the recorded baseline and the recorded competitors in under a minute. [local_data.py](local_data.py) lists, checks and rebuilds the local inputs behind these studies.

To run the engine again, follow the [controlled protocol](complete/README.md), the [five-engine comparison](comparison/README.md), the [QA rebuild](qa/README.md) and optional [dense-vector evaluation](chunking/multivector/README.md). Updating a scorecard with `--record` requires verifying the upstream observations first. The [per-case source definitions](scores.csv) carry the ledger path and matching record count. A missing or duplicated row can change the denominator and must be investigated.

| Case | Sources | Results |
|---|---|---|
| [`chunking/evidence_completeness`](chunking/evidence_completeness/README.md) | [Definitions](chunking/evidence_completeness/case.json) | [Measurements](chunking/evidence_completeness/scores.csv) |
| [`chunking/graph_aided`](chunking/graph_aided/README.md) | [Definitions](chunking/graph_aided/case.json) | [Measurements](chunking/graph_aided/scores.csv) |
| [`chunking/layout_aware`](chunking/layout_aware/README.md) | [Definitions](chunking/layout_aware/case.json) | [Measurements](chunking/layout_aware/scores.csv) |
| [`chunking/rag`](chunking/rag/README.md) | [Definitions](chunking/rag/case.json) | [Measurements](chunking/rag/scores.csv) |
| [`chunking/multivector`](chunking/multivector/README.md) | [Definitions](chunking/multivector/case.json) | [Measurements](chunking/multivector/scores.csv) |
| [`comparison`](comparison/README.md) | [Definitions](comparison/case.json) | [Measurements](comparison/scores.csv) |
| [`domains/cad`](domains/cad/README.md) | [Definitions](domains/cad/case.json) | [Measurements](domains/cad/scores.csv) |
| [`domains/erp`](domains/erp/README.md) | [Definitions](domains/erp/case.json) | [Measurements](domains/erp/scores.csv) |
| [`domains/finance`](domains/finance/README.md) | [Definitions](domains/finance/case.json) | [Measurements](domains/finance/scores.csv) |
| [`domains/legal`](domains/legal/README.md) | [Definitions](domains/legal/case.json) | [Measurements](domains/legal/scores.csv) |
| [`domains/manufacturing`](domains/manufacturing/README.md) | [Definitions](domains/manufacturing/case.json) | [Measurements](domains/manufacturing/scores.csv) |
| [`domains/patents`](domains/patents/README.md) | [Definitions](domains/patents/case.json) | [Measurements](domains/patents/scores.csv) |
| [`domains/scientific`](domains/scientific/README.md) | [Definitions](domains/scientific/case.json) | [Measurements](domains/scientific/scores.csv) |
| [`domains/utilities`](domains/utilities/README.md) | [Definitions](domains/utilities/case.json) | [Measurements](domains/utilities/scores.csv) |
| [`extraction/dirty_data`](extraction/dirty_data/README.md) | [Definitions](extraction/dirty_data/case.json) | [Measurements](extraction/dirty_data/scores.csv) |
| [`extraction/format_compatibility`](extraction/format_compatibility/README.md) | [Definitions](extraction/format_compatibility/case.json) | [Measurements](extraction/format_compatibility/scores.csv) |
| [`extraction/numeric_fidelity`](extraction/numeric_fidelity/README.md) | [Definitions](extraction/numeric_fidelity/case.json) | [Measurements](extraction/numeric_fidelity/scores.csv) |
| [`extraction/text_fidelity`](extraction/text_fidelity/README.md) | [Definitions](extraction/text_fidelity/case.json) | [Measurements](extraction/text_fidelity/scores.csv) |
| [`ocr`](ocr/README.md) | [Definitions](ocr/case.json) | [Measurements](ocr/scores.csv) |
| [`performance`](performance/README.md) | [Definitions](performance/case.json) | [Measurements](performance/scores.csv) |
| [`relationships/contamination`](relationships/contamination/README.md) | [Definitions](relationships/contamination/case.json) | [Measurements](relationships/contamination/scores.csv) |
| [`relationships/cross_reference`](relationships/cross_reference/README.md) | [Definitions](relationships/cross_reference/case.json) | [Measurements](relationships/cross_reference/scores.csv) |
| [`relationships/cross_table`](relationships/cross_table/README.md) | [Definitions](relationships/cross_table/case.json) | [Measurements](relationships/cross_table/scores.csv) |
| [`relationships/field_association`](relationships/field_association/README.md) | [Definitions](relationships/field_association/case.json) | [Measurements](relationships/field_association/scores.csv) |
| [`structure/complex_tables`](structure/complex_tables/README.md) | [Definitions](structure/complex_tables/case.json) | [Measurements](structure/complex_tables/scores.csv) |
| [`structure/hierarchy`](structure/hierarchy/README.md) | [Definitions](structure/hierarchy/case.json) | [Measurements](structure/hierarchy/scores.csv) |
| [`structure/layout`](structure/layout/README.md) | [Definitions](structure/layout/case.json) | [Measurements](structure/layout/scores.csv) |
| [`structure/multipage_tables`](structure/multipage_tables/README.md) | [Definitions](structure/multipage_tables/case.json) | [Measurements](structure/multipage_tables/scores.csv) |

## Earlier benchmark map

For the full generated run, install [the additional writers](complete/requirements.txt) and run `python -I benchmarks/run.py --complete`. Add `--public DIRECTORY` for the original 14 workbooks or `--field-data DIRECTORY` for the 2,736 new inputs. See [source manifests, definitions and limitations](complete/README.md), [offline report](complete/report.html) and [per-format CSV](complete/summary.csv). The known misses are part of the regression reference. A successful replay does not mean every probe passed.

| Category | Question | Current evidence |
|---|---|---|
| Input coverage | Which formats, aliases and archive members open? | [Native matrix](rules/results/formats.csv), [routes](cross_format/results/routes.csv) |
| Content fidelity | Are original words, signs and digits retained? | [Public token recall](complete/results/retention.csv), [typed and rendered values](complete/results/metrics.csv) |
| Complex table geometry | Are labels still at the correct origin with the full span? | [Generated grids](complete/results/tables.csv), [Office declarations](complete/results/office.csv) |
| Layout and reading order | Are columns read in order and amounts kept with the correct row? | [Column permutations](complete/results/order.csv), [borderless finance](complete/results/borderless.csv) |
| Multi-page tables | Which page pairs are explicitly joined, and which rows inherit a header? | [Independent labels](complete/results/pairs.csv), [continuation cases](complete/results/probes.csv) |
| Hierarchical context | Does a hit retain the correct parent and child? | [Ancestor and branch checks](complete/results/metrics.csv) |
| Dirty inputs | Can a damaged source recover or be explicitly rejected? | [Recoveries and negative cases](complete/results/probes.csv) |
| Numeric and semantic types | Do dates, percentages, padded codes, units and booleans survive? | [Type and rendering checks](complete/results/metrics.csv) |
| Multilingual layout | Do mixed scripts and vertical text survive on the right page? | [Language probes](complete/results/probes.csv) |
| Field association | Does the original group, label and value stay together? | [Matched domains](rules/results/formats.csv) |
| Cross-table relations | Are exact formula and composite-key links present? | [Public workbook oracle](rules/results/public.csv), [key ambiguity](rules/results/links.csv) |
| Cross-references | Is an internal reference linked to the indicated target? | [Explicit links and unresolved controls](complete/results/probes.csv) |
| Information contamination | Does a chunk include the wrong customer's values, a hidden field or stale data? | [Isolation checks](complete/results/metrics.csv) |
| Layout-aware chunks | Does splitting preserve geometry, citations and budgets? | [Range survival](complete/results/table_chunks.csv) |
| Single-hit evidence | Does one bounded packet carry both the identity and cited target? | [Three packet sizes](complete/results/metrics.csv) |
| Graph-aided retrieval | Do headings help under identical ranking and reading budgets? | [Public PDF results](outline/README.md), [125 lookups](rules/results/lookups.csv) |
| Industry formats | Do sheet figures, controls, CAD layers, transforms and annotations agree with independent references? | [New Office and CAD sources](complete/results/rich.csv), [city blocks](complete/results/civil.csv) |
| Performance and scale | How much time and memory does conversion require? | [Public three-engine comparison](complete/results/engines.csv), [streaming and archive checks](complete/results/scale.csv) |

OCR is excluded from the 18 categories above. [Separate OCR receipts](rules/results/ocr.csv) can be scored without sending any documents.

## Additional suites

See the [32-format loader and retrieval audit](cross_format/README.md) for paired input failures, re-encoded scans, archive checks, source evidence and per-format retrieval results.

See the [public PDF retrieval comparison](outline/README.md) for graph-aided chunks, [variable token budgets](outline/sizes.md).

See the [development retrieval tests](domain/README.md) for workbook, CAD and markup coverage. See the [cross-engine benchmarks](engines/README.md) and the [merged-cell results for 0.1.0](engines/merged/README.md) for current comparisons.

For the current release candidate see the [real-world comparison, acceptance checks and reproduction commands](realworld/README.md). The older controlled fixture timings below are retained for comparison. They time seven fixture files and are no speed claim: [speed](speed/README.md) times every file of the 6,605-file corpus.

Local validation on 2026-12-15 compared DocTwill 0.1.0.dev2 with doc2mark 0.10.0 at `498a95c5d951967a447f06be63ba9ef989d588ab`. The binaries were built with Rust 1.95.0 for macOS arm64.

## Warm conversion

Each engine runs in a fresh Python process per file. The timer includes the file read, conversion and access to the Markdown string. It excludes imports, initialization, garbage collection and verification. Each process warms up once. Peak RSS includes the interpreter, imports and verification work, so it can vary independently of conversion memory. Input data consisted of three synthetic 50,000-record files and four small North Pier fixtures. OCR, service calls and document caching were off.

Python 3.12.12 on Darwin arm64, median of 5 runs after warmup. RSS includes imports.

| File | doc2mark ms | DocTwill ms | Speedup | doc2mark MiB | DocTwill MiB | Same Markdown |
|---|---:|---:|---:|---:|---:|---|
| rows.csv | 48.928 | 9.854 | 4.97x | 258.2 | 59.9 | no |
| rows.jsonl | 64.563 | 11.132 | 5.80x | 176.7 | 109.9 | no |
| rows.txt | 8.963 | 5.508 | 1.63x | 131.2 | 55.0 | yes |
| field-guide.pdf | 70.779 | 2.515 | 28.14x | 107.3 | 36.1 | no |
| procurement.docx | 9.984 | 1.502 | 6.65x | 103.5 | 32.8 | no |
| review.pptx | 7.623 | 0.647 | 11.78x | 99.2 | 31.2 | no |
| sales.xlsx | 13.944 | 1.38 | 10.10x | 101.2 | 29.6 | no |

These are single-machine observations. Only the TXT output matched byte for byte. The other formats differ in padding, escaping, syntax, or layout processing. The large ratios on the four small documents do not predict performance on arbitrary PDF or Office files.

## Fidelity and scale

- The generated two-column PDF kept left-before-right ordering, three original page locations and one copy of the running header. A ruled PDF retained its merged header. Separate Word and PowerPoint tables preserved row and column spans. All four upstream complex-table files produced a grid with ten merged regions.
- Tesseract 5.5.5 returned the expected invoice number and total for the scan-only PDF, eight still-image formats and the image embedded in DOCX, PPTX and XLSX. Other tests exercised provider refusal, token accounting, cache invalidation and neighbor-page selection. The OCR quality check covers a clean synthetic English invoice.
- The CLI and Python bindings agreed on all structured fields for 18 sample documents, four layout documents, 12 external workbooks and two associated JSON files. The typed workbook comparison covered all 12 external workbooks plus the generated ledger and North Pier sales sheet.
- All 29 single-file and 16 cross-file answer literals were present in their original documents. With the reference BM25 benchmark's 256-token layout chunks, exact identifier priority and bounded context expansion, top-one retrieval matched the reference at 29/29 single-file and 14/16 cross-file. Both engines missed the same two cross-language queries.
- The reference spreadsheet scale check verified 100,000 rows, 9,992 chunks and a maximum of 249 tokens under a 256-token cap. Separate checks covered merged years, a 101-column sheet and reconstruction of an oversized note.

## Test boundaries

13 Rust tests and 34 Python tests passed, including the CLI, real file conversions and four loopback protocol tests. A clean wheel passed 30 non-provider tests on both CPython 3.10 and 3.14. The full suite ran on 3.12. A second 3.12 environment ran the provider tests with the first consumer's SDK pins. Both environments used SDK serialization and local responses. There were no live account calls.

129 selected tests from doc2mark passed with the package import changed. The suites cover base and text behavior, output planning, directory and list processing, image saves, MIME, typed workbooks, layout and context. The complete upstream test suite was not run. An additional isolated consumer harness exercised table import and layout preparation with external dependencies replaced by test doubles.

## Reproduction

Use a checkout of the reference project alongside this repository. Run the following inside an activated CPython 3.12 environment. The full integration checks require Tesseract with English language data, LibreOffice, and the optional test dependencies below.

~~~sh
uv pip install maturin pytest ruff xlsxwriter xlwt openpyxl chardet python-pptx python-docx reportlab pillow pillow-heif
uv pip install langchain-openai langchain-google-genai langchain-anthropic
cargo build --release --locked -p doctwill-cli
maturin develop --release --locked
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
ruff check bindings/python benchmarks examples
DOCTWILL_CLI="$PWD/target/release/doctwill" python -m pytest -q
python benchmarks/make_corpus.py target/corpus
python benchmarks/verify_reference.py ../doc2mark
python benchmarks/check_layout.py ../doc2mark/eval/layout
uv pip install ../doc2mark pyyaml
python benchmarks/compare.py ../doc2mark/eval/layout/files/*
python benchmarks/compare_workbooks.py ../doc2mark/tests/fixtures/workbook/*.xls* target/corpus/ledger.xlsx
~~~

To check the public import surface of a local consumer at a specific commit, use `python benchmarks/audit_imports.py /path/to/consumer COMMIT`. The audit checks explicit Python imports and direct attributes. It does not exercise arbitrary dynamically resolved calls. Keep private fixtures and consumer sources outside the distributable package.
