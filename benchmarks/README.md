# Local benchmark

DocTwill 0.1.0.dev1, Rust 1.95.0 release build, compared with doc2mark 0.10.0 at `498a95c` on 2026-12-15.

Each engine runs in a fresh Python process per file. The timer covers loading a path and reading the resulting Markdown string. It excludes imports, initialization, garbage collection and verification. Each process warms up once. Peak RSS is the process high-water mark including initialization and checks. Results include three synthetic 50,000-record inputs and four small fixtures from doc2mark’s North Pier corpus. OCR, model calls and document caching are off.

Python 3.12.12 on Darwin arm64, median of 5 runs after warmup. RSS includes imports.

| File | doc2mark ms | DocTwill ms | Speedup | doc2mark MiB | DocTwill MiB | Same Markdown |
|---|---:|---:|---:|---:|---:|---|
| rows.csv | 49.456 | 9.597 | 5.15x | 141.1 | 57.9 | no |
| rows.jsonl | 66.023 | 10.841 | 6.09x | 177.2 | 102.6 | no |
| rows.txt | 9.036 | 5.546 | 1.63x | 129.7 | 52.0 | yes |
| field-guide.pdf | 70.282 | 2.495 | 28.17x | 103.5 | 31.4 | no |
| procurement.docx | 10.141 | 1.452 | 6.98x | 103.7 | 28.8 | no |
| review.pptx | 7.687 | 0.637 | 12.07x | 99.2 | 27.0 | no |
| sales.xlsx | 14.087 | 1.038 | 13.57x | 101.2 | 24.9 | no |

These are single-machine measurements of different implementations. Only the TXT sample matched byte for byte. CSV padding and escaping, JSONL rendering and Office and PDF layout processing differ. The small-file ratios do not predict latency for a production workload.

## Quality checks

- All three generated outputs kept the first ID, both multilingual locations and the last record marker in both engines.
- DocTwill retained all 29 single-file and 16 cross-file expected answer literals in the corresponding fixture. The checks look for each value in its source document. They do not test ranking, correct association of values with labels, or faithful reconstruction of tables.
- The XLSX hidden test row and the PPTX draft notes were absent. Block byte ranges resolved to nonempty strings with source locations.
- The CLI and Python returned the same structured documents on the 18 local samples tested. The wheel passed a clean installation check on CPython 3.10 and 3.14 for Apple silicon.

## Reproduce

Use the release extension installed as in the [project guide](../README.md). Install the reference only into the benchmarking environment. The reference checkout supplies the example files and questions.

~~~sh
uv pip install ../doc2mark pyyaml
python benchmarks/compare.py ../doc2mark/eval/layout/files/*
python benchmarks/check_layout.py ../doc2mark/eval/layout
~~~
