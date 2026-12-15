# Spreadsheet QA review

These questions test retrieval from the frozen input bytes. The generator never reads converted documents, engine outputs or search results. Keep the source files, answer archive and file-level audit local.

## Reproduce

Use the same 1,690 spreadsheet entries in the frozen manifest and store the original files under `CORPUS/files/`. Each filename is its SHA-256 followed by the extension. The generator checks every digest before reading a file.

```sh
uv venv --python 3.12 .venv
uv pip install -r benchmarks/complete/public-requirements.txt
.venv/bin/python -m unittest discover -s benchmarks/qa -p test_sheets.py
.venv/bin/python benchmarks/qa/sheets.py CORPUS/manifest.jsonl OUT/sheets.jsonl.gz --audit OUT/sheets-audit.jsonl --jobs 4
```

Records follow manifest order. Questions within a file are deterministic. The output gzip header has a fixed timestamp. The audit includes every input, including files with no usable facts. Its `status` describes the source decoder. An `ok` status can accompany a zero question count.

## Measured coverage

| Format | Inputs | 30–40 questions | 1–29 questions | Zero | Questions | Agent-authored |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV | 237 | 201 | 36 | 0 | 8,668 | 35 |
| TSV | 16 | 4 | 12 | 0 | 364 | 35 |
| XLS | 192 | 131 | 55 | 6 | 5,932 | 35 |
| XLSX | 992 | 734 | 238 | 20 | 29,138 | 35 |
| XLSM | 121 | 81 | 37 | 3 | 3,687 | 75 |
| ODS | 132 | 90 | 42 | 0 | 4,095 | 35 |
| **All** | **1,690** | **1,241** | **420** | **29** | **51,884** | **250** |

The 29 empty results include one malformed XLS, `ea2967f29b4dee0fc1b95668d2a0419067e2ac0dd2a062c1e547ae5ea3db8e66.xls`. Its OLE allocation table fails independent decoding. For the other 28, inspection found no eligible multi-character fact in the sampled visible cells and covered package structures. This does not establish that those files are empty. One malformed XLSX, `6ee5baa1fd94672ff59bf83a2c9d1ac76fe1eeb76f70d924fd0c0e985463d814.xlsx`, has text between the XML declaration and worksheet root. Only this preamble is skipped, with the recovery recorded in its locators.

## Direct agent review

The `agent` origin denotes 250 individually written prompts checked by an AI agent against these seven source files. [The review list](sheets_review.py) records the exact addresses, question wording, source names, and ordered answer digests. Formula addresses begin with `=`. A `#` index selects a package item whose emitted locator names the actual part, series and point, defined name or VBA stream and line. A changed answer, missing source or altered source kind fails replay. No human review is claimed.

| Input | Questions | Directly inspected evidence |
| --- | ---: | --- |
| `0068bf9d6295ea856eb5261887c2e7fdf33310d60b3150d2e4be5ed4b47f29c5.xls` | 35 | Hsinchu hotspot visits, users and duration on 工作表1, rows 2–19 |
| `0586ade778de5d2682016e8ae41183d8cdefacd9b90f2552e923a785616008e1.csv` | 35 | Quarterly stamp tax payments, percentages and cumulative figures in records 2–16 |
| `016d051eb10825a38d157544f01bb0ba816072bc9f79672f6dcc2d9cd7718d51.ods` | 35 | Taxable and exempt properties by material, usage and ownership on Sheet1, rows 3–31 |
| `82f0ce11cd3cd6d71f535d0333c41969e074a2bd7e5a4cb8eaff5ddc2e78ba40.tsv` | 35 | Product SKUs, stock, price, warranty and restock dates in the inventory example, records 2–14 |
| `00dc93b3aef318c8c22091ce948cc056843272b2e450d17cef0c35b01ee90082.xlsx` | 35 | Suppliers, GST-inclusive amounts and procurement methods on Q4 DAF Contracts (April - June), rows 2–23 |
| `005ade42851831711ec5c9bc675a571e0717135acf62eedae0bdf4525c16603b.xlsm` | 35 | Saved hospital profile filters, inpatient bed usage, discharges and births on Profile Summary Page, rows 2–43 |
| `edd8b440237af31294b799e850824b1295ffa54aad14c982ffd23c0057123f5c.xlsm` | 40 | Workbook names, VBA declarations, Summary references and values, chart sources and point caches on Graphs, and comparable-company figures on WACC |

## Rule-derived evidence

The remaining 51,634 questions carry `origin=rule`. They are reproducible extraction checks. A file can mix both origins. Keep the two strata and the source cohorts separate in reports. The earlier-grids cohort alone contributes 10,533 questions.

- CSV and TSV use the Python CSV reader on UTF-8 source records. An embedded newline does not start another logical record. Field and row indices are one-based.
- XLS uses xlrd 2.0.2 to decode BIFF cells and merged regions. Dates are normalized to ISO when xlrd identifies a date cell. This path reads saved values and does not reconstruct BIFF formula tokens.
- XLSX and XLSM use ZIP parts, relationship targets and lxml 6.2.1. Values are stored scalars, including raw dates and numeric caches. Explicit formula text is separated from its saved result. Chart points retain their source XML index. Embedded VBA is read statically using oletools 0.60.2. Only procedure and function declaration identifiers are eligible. No macro is run and no external relationship is retrieved.
- ODS uses the original content.xml. Repeated rows and columns advance coordinates and only the first repeated value is considered. Display paragraphs precede typed value fallbacks.
- These decoders are independent of the evaluated engine outputs. Shared low-level XML, ZIP or text libraries can still share errors. Raw numeric strings may differ from formatted display text. Saved formulas and caches can be stale.

The sampler examines the first 80 rows and a regular spread of later rows, and up to 24 columns per sampled row for value questions. Structural checks use explicit source ranges. Selection rotates across question kinds and worksheets. The earlier-grids, merged, matched, field-controls and offline cohorts are capped at 30. Other files are capped at 40. Short inputs receive only the distinct eligible items available. Within a file, questions, answer strings and locators must each be unique. The generator excludes one-character answers, common placeholders, and case-insensitive literal answers already present in the question. A cell address may be part of the prompt, so a lookup score measures address-based retrieval too. These counts do not measure engine accuracy or semantic reasoning.
