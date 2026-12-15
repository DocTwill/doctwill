# Offline rule benchmark

From a checkout of DocTwill 0.2.0.dev5, use CPython 3.12 and the Rust build prerequisites in the [main README](../../README.md). This example creates an isolated environment. Dependency installation may need a network. The core run uses the committed [fixture archive](matched.zip) and has no network step, API key, model weights, Tesseract, office converter or private data dependency.

~~~sh
python3.12 -m venv .venv
source .venv/bin/activate
python -m pip install maturin==1.16.0 -r benchmarks/rules/requirements.txt
maturin develop --release --locked
python -I benchmarks/run.py
~~~

The command writes candidate CSVs and timing JSON to `target/benchmarks/rules`. It checks the archive digest and membership against the native format enum, and exits unsuccessfully if any deterministic output differs from the committed CSVs. A clean clone should match the reference on the documented environment. Repeat on a new output path using `--out FOLDER`. Only use `--record` to refresh a reviewed reference after examining the diff. Timing is deliberately excluded from byte comparisons.

## What is measured

| Check | Expected outcome on this checkout |
|---|---|
| Format coverage | 24 non-image formats across six domains, plus a second DXF encoding. 150 files. |
| Original evidence | Every aided chunk keeps its original text, block IDs and locations. Index labels must fit with the full passage. |
| Retrieval at 192 characters | 2,153 / 2,160 Top 1 and 2,155 / 2,160 Top 5 in the canonical formats. |
| Retrieval at 384 and 768 characters | 2,160 / 2,160 Top 1 and Top 5 in each mode. |
| Formula edges | 876 / 876 expected links across 12 seeded workbooks, zero extra links in the evaluated graphs. |
| Composite keys | All 288 requests found the correct destination cell, field and value. Dropping the site from the composite key made all 288 ambiguous. No single-key match was accepted. |
| Cross-sheet evidence | 288 / 288 order rows carried the correct cached amount with its source. On a separate supplier cost task, the original order row alone answered 0 / 288. The linked row answered 288 / 288 in the first five. |
| Cost | The run records median layout load, key matching, plain chunking and graph-aided chunking separately over 12 workbooks. |

[Full format matrix](results/formats.csv) · [Per-workbook relation checks](results/links.csv) · [Example timing](results/timing.json)

The fixed excerpts are generated from three repeated field groups per file, with finance, manufacturing, science, patent, legal and utility vocabulary. A scoped hit requires the right file, field, adjacent value and group. Binary DXF is recorded separately from the 24-format totals. The XLSM container retains formulas but has no macro payload. [freeze.py](freeze.py) strips VBA when packing the non-image subset of the [fixture writer](../cross_format/fixtures.py). The checked archive fixes binary writer metadata and document IDs across runs.

The ranker is [local BM25](../lexical.py) with source-order ties. Plain and graph modes rank identical text. Graph mode attaches separately cited context after the hit. The third mode optionally includes short titles in the index. The fixed reading limit counts passage text plus inherited titles. This compact offline test uses characters. The larger [cross-format](../cross_format/README.md) and [PDF](../outline/README.md) suites measure tokenizer budgets separately.

The relation fixture independently records expected coordinates before parsing. It permutes rows and columns, repeats item IDs across sites, includes structured references, a column aggregate, quoted sheet names and cached results. Hidden, dynamic, missing and external references are negative cases. The graph gets only a declared mapping of key and output column names. It never sees the expected prices. Supplying the correct value intentionally requires another table. The gain measures evidence availability in the same ranked order rows. It cannot establish a general improvement in search relevance.

## Optional public replication

~~~sh
python benchmarks/rules/public.py target/benchmark-workbooks
python -I benchmarks/run.py --public target/benchmark-workbooks
~~~

The first command explicitly downloads and verifies [14 pinned XLSX and XLSM sources](public.jsonl). The second reads them locally without enabling macros. It compares formula locations to an independent openpyxl scan and accepts only visible, single-cell, direct A1 references with a populated target. Formulas with arithmetic, indirect addressing, external files or ranges are outside this denominator. The sheet reader uses physical coordinates here. A bound value means a visible value was attached at the expected address. This scan does not recalculate formulas or certify cached values.

| Reference scope | Before shared formula recovery | Current links | With value | Wrong destinations |
|---|---:|---:|---:|---:|
| Same worksheet | 223 / 256 | 256 / 256 | 256 | 0 |
| Across worksheets | 228 / 228 | 228 / 228 | 228 | 0 |

Only four of the 14 workbooks supplied eligible references. Two supplied cross-sheet cases, including 227 from the same workbook. [Before](results/before-shared.csv) and [after](results/public.csv) keep zero-count files. The before snapshot uses the same coordinate oracle against the 0.2.0.dev4 wheel. That version resolves the grid rather than attaching a visible scalar value to the graph node. The current runner checks the after snapshot. Publisher replacements cause a hash failure. openpyxl may warn about unsupported workbook extensions on read. Source files are never saved or modified.

The [public lookup comparison](results/lookups.csv) uses 125 independent sheet, label and amount probes. Search stays in the named workbook. Each view uses BM25 and a 256-character primary text limit. The data packet also has a 4,096-character serialized budget.

| Indexed view | Top 1 | Top 5 | Complete evidence somewhere |
|---|---:|---:|---:|
| Physical rows, formulas and workflows together | 52 | 84 | 125 |
| Physical rows only | 67 | 114 | 125 |
| Data packet reader text | 75 | 116 | 125 |
| Data packet index text with cited reader text | 84 | 118 | 125 |

A hit requires the expected sheet, row label and whole integer in one reader passage. A wide row can repeat its leading identifier for the reader. Separate index text avoids weighting that repeated identifier on every split. These views change both representation and candidate set. Do not attribute the entire difference to graph construction. Two previously missing lookups now have complete evidence after preserving the split identity. Seven probes still miss Top 5.

## Separate OCR scorecard

~~~sh
python -I benchmarks/run.py --ocr-report
~~~

This command recomputes the [provider table](results/ocr.csv) from the [recorded OCR receipts](../realworld/receipts/ocr.csv). It does not run the core benchmark or call an endpoint. Each route has two generated pages and ten expected fields. Compare exact characters, Unicode compatibility normalization, whitespace-tolerant numbers and label/value pairing separately. The small test cannot rank model quality on real business scans. See [provider tests](../realworld/providers.md) for the independent, opt-in live procedure. OCR results never enter the graph or retrieval grade.
