# Can the exported evidence answer a structured lookup?

This diagnostic compares the frozen DocTwill 0.2.0.dev7, Docling 2.159.0, MarkItDown 0.1.10, Xberg 1.5.5 and Tika 3.3.1 exports. PyMuPDF4LLM has a recorded non-applicable status for these formats and is retained as a sixth control. The experiment checks whether a reader of a text or Markdown export could recover an association from its structure. It makes no claim about the engine's private object model, retrieval ranking, generation or OCR.

## Public files

Each cell gives **end-to-end recall in percent / median successful parse latency in milliseconds** on that row's source files. End-to-end includes conversion failures and missing evidence. Timing excludes failed and empty outputs here, with attempted-run times and status counts in [the full table](results/facets.csv). A file contributes its original conversion time to every eligible row. Do not sum times across rows.

| Task | Files / facts | DocTwill | Docling | MarkItDown | Xberg | Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DOCX header, row and value | 92 / 2,240 | 95.3 / 7.1 | 90.6 / 422.3 | 72.6 / 500.6 | 87.1 / 10.9 | 51.2 / 38.6 |
| DOCX same association within 1,024 characters | 92 / 2,240 | 56.1 / 7.1 | 52.7 / 422.3 | 43.8 / 500.6 | 51.2 / 10.9 | 34.0 / 38.6 |
| DOCX same association within 4,096 characters | 92 / 2,240 | 83.8 / 7.1 | 79.1 / 422.3 | 65.5 / 500.6 | 76.9 / 10.9 | 49.1 / 38.6 |
| PPTX header, row and value | 34 / 744 | 96.1 / 9.0 | 94.6 / 341.9 | 94.2 / 110.7 | 88.2 / 8.2 | 72.2 / 79.1 |
| XLSX header, row and displayed value | 329 / 4,092 | 84.2 / 1.6 | 84.7 / 41.4 | 72.1 / 75.7 | 85.9 / 6.8 | 79.9 / 10.0 |
| XLSX chart data with display equivalents | 18 / 564 | 27.8 / 40.4 | 42.2 / 2,444.6 | 23.0 / 1,789.2 | 52.5 / 115.5 | 76.2 / 118.6 |
| XLSM displayed row pairs | 52 / 471 | 89.0 / 609.6 | 90.4 / 36,554.3 | 68.6 / 15,711.1 | 87.7 / 638.4 | 98.7 / 951.0 |
| XLSM sheet, row and displayed cross-sheet cache | 52 / 1,292 | 72.4 / 609.6 | 0.0¹ / 36,554.3 | 95.4 / 15,711.1 | 95.0 / 638.4 | 85.3 / 951.0 |
| XLSM chart data with display equivalents | 14 / 354 | 71.2 / 469.8 | 94.9 / 46,792.9 | 74.3 / 20,131.8 | 87.9 / 497.1 | 91.5 / 835.6 |

¹ None of the 52 corresponding Docling exports offered a recognizable sheet scope. Conditional recall is undefined.

- Long DOCX tables lose usable header context under short budgets. This is an upper bound from contiguous normalized cells. A chunker could repeat the relevant header or lose further context.
- XLSX displayed headers remain a gap. In [matched public files](results/paired-public.csv), DocTwill trails Xberg by 3.73 percentage points on the equally weighted file mean (95% paired bootstrap interval −6.51 to −1.01). Median matched-file parse speed favors DocTwill by 3.40×.
- Public XLSM caches show why both data and layout matter. For DocTwill, 15.1% of the original saved values are present with their sheet and row label under strict matching. Allowing source-backed display forms raises this to 72.4%. The remaining failures include rows split at spacer columns. In the development file beginning `005ade42`, the value at H24 survives in another table without its Coronary Care row label. Xberg keeps those two fields together. Comparisons are based on exported evidence and include these layout losses.
- No readable declaration channel appeared in the frozen text for 75 module and procedure associations across 53 official XLSM files. The workbook program can be present even when the text omits it. Report program evidence separately from saved values. No workbook was executed or recalculated.
- Do not generalize from the generated matrices. DocTwill and Docling both retain effectively all covered matrix positions on those fixtures. The former provides explicit spans, while repeated values can also recover the contents of covered positions. These are different questions.

## Seven-version candidate replay

The [seven-version results](results/candidate/facets.csv) include a local DocTwill 0.2.0.dev8 candidate over the same inventory. All 107,508 original per-file records were preserved in the 125,426-record replay. The [paired comparison](results/candidate/paired-public.csv) omits candidate speed ratios because the candidate and release measurements were collected on different machines.

| Public XLSM association | dev7 | dev8 | Files improved / tied / lower |
| --- | ---: | ---: | ---: |
| Sheet, row and displayed cached result | 935 / 1,292 | 1,011 / 1,292 | 13 / 39 / 0 |
| Same association with original column offset | 935 / 1,292 | 1,011 / 1,292 | 13 / 39 / 0 |
| Row and displayed value | 419 / 471 | 425 / 471 | 5 / 47 / 0 |

Six files improved on exact cross-sheet cache values and one on each of row pairs and sheet-qualified row pairs. Other public facets had no file-level change. The [prefix analysis](results/candidate/paired-prefix.csv) separates input SHA-256 prefixes 0–3 used for development examples from 4–f. The latter group rose from 622/872 to 663/872 on the first measure, with 7 files improved and 28 unchanged. The descriptive 95% paired interval for the equal-file mean gain is 1.25 to 6.61 percentage points on that group. It is not an independently sampled confirmation set.

Manual inspection of development examples identified an important limitation. Workbook cache questions use the first eligible alphabetic cell to the left. The same physical row can contain several independent panels. Requiring their text together can penalize a meaningful table split. On file prefix 263c1f66, row 60 has separate labels at A, E and I. The result at J belongs to the nearby label at I. Of 68 separated non-filter associations inspected in the development XLSM subset, 36 had multiple alphabetic candidates to the left. In contrast, on prefix 09748431, rows 39–44 have a single label in A and multiple measures separated by blank columns. Formula-cache associations are diagnostic probes of physical layout. A clinical or financial semantic score would require verified per-panel labels. Other observed limitations include scientific notation mistaken for a label and treatment of literal trailing asterisks as Markdown emphasis.

## Population and evidence

[Inventory](results/inventory.csv) records all 3,106 Office and delimited inputs across 14 formats. Eligible linked facts occur in 2,906 files. The 200 others remain in inventory with zero eligible facts. The 337,407 facet instances overlap, especially when scoring the same association at several budgets. There are 24 facets, 1,152 engine/format/cohort/facet summaries and 107,508 [per-file measurements](results/files.csv.gz). None is an overall answer accuracy score.

The public cohort contains the original and government inventories, public workbooks and holdout files, and the official subset of the [rich manifest](../../../complete/manifests/rich.jsonl). Of 1,278 public inputs, 1,242 have probes. The separate control cohort contains 1,335 earlier grids, merged tables, matched documents, field controls and offline fixtures. Mixed examples and domain collections contain 493 inputs, 329 with probes. Each grouping remains visible in the output. No source was assigned by engine behavior.

The source pass verifies SHA-256 filenames, reads the frozen independent QA bank and original packages, and never opens engine outputs. It uses the [Office](../../../qa/office.md) and [spreadsheet](../../../qa/SHEETS.md) source readers. Legacy and delimited associations can come directly from the source-derived QA records. Raw workbook scans also inspect sampled formula cells in OOXML files with a cross-sheet QA record. Document and presentation graphs use local package relationships. Identical normalized associations within one file are collapsed. Each facet samples up to 32 distinct associations at equally spaced positions in sorted order. Selection is independent of engine scores. The source row detector uses a compact textual band as a candidate header, or explicit earlier and left-hand cells in the QA. A physical association can span unrelated visual sections, so these are structural probes.

### Matching rules

- `row_pair` requires a complete left label and later value in the same row. `sheet_row_pair` adds a preceding sheet title. `field_binding` requires a label and adjacent answer in one text line. `field_binding_plain` holds the same facts and the same rule, after links (their text stays), emphasis and inline tags are taken out of every reader's lines alike, as table cells already lose them; both counts are reported, the first with the markup kept. `row_display` adds authorized numeric representations.
- `header_row_value` requires the earlier column label in the answer's column and the left label in the answer's row. `header_display` adds formatted values. `header_row_1024` and `header_row_4096` count the contiguous normalized cell stream from header through value, with one separator per cell and expanded merges. These are character limits. They do not represent an actual tokenized chunk.
- `stacked_header` requires the upper merged label and lower label in order above the value's column with a left-hand row key. `vertical_group` requires an inherited group, subordinate row label and value together.
- `grid_anchor` requires the exact grid row, column and text in a generated single-table fixture. `covered_rectangle` checks the entire expected rectangle, including its anchor, after propagating explicit HTML spans. A repeated-value export can pass. `explicit_span` requires an HTML cell with the exact value, height and width. Blank neighboring cells alone do not imply a merge.
- `chart_triplet` requires series name, category and numeric value aligned in a table or serialized vectors. `chart_display` applies the chart cache's number format. A backing table can supply these facts, including from a hidden sheet. This alone proves neither anchor placement nor figure extraction. `chart_range` requires a sheet, drawing anchor and series source. `drawing_bounds` requires the sheet, drawing name and full cell-marker range.
- `cross_sheet_cache` requires the owning sheet, a left label and the stored result for a formula referencing a different sheet. `cache_display` also allows format-aware equivalents. `cache_offset` additionally checks the original column distance. These tests cannot prove preservation of the dependency. `formula_binding` and `cross_sheet_formula` require owner sheet, cell address and saved expression in one record. External links, indirect links and shared-formula expansion are outside the direct-reference check.
- `defined_range` requires both name and range. `module_procedure` requires module, declaration type and procedure identifier. The explicit metadata, formula and program checks accept a single line up to 1,024 normalized characters. Static source declarations do not establish workflow behavior.

Text matching uses Unicode NFKC, case folding, whitespace normalization, exact cell matches and removal of insignificant decimal zeroes. Display comparisons retain the raw value and may also accept 15 significant digits, source precision rounding, grouping, percentages, currency and accounting parentheses. This covers a subset of Excel's formatting language. No fuzzy numeric tolerance is applied. The common export reader recognizes Markdown pipes, HTML spans, vertical tab-indented cells, TSV, simple CSV records and labeled or delimited chart vectors. Unrecognized serialization, nested tables, multiline CSV, ambiguous repeated labels, horizontal table splitting and missing worksheet boundaries can influence results. No deployed reader was modified.

### Denominators and timing

Each opportunity is counted as matched, observable miss, unsupported, unobservable, empty output or conversion error. Unsupported requires a frozen non-applicable status. Unobservable means that a nonempty export lacks a recognizable channel, such as explicit span markup, a sheet scope, formula syntax or a VBA declaration. This is an export-level diagnostic. End-to-end recall excludes only unsupported cases. Conditional recall uses observable cases. Macro recall equally weights files. Entirely unavailable denominators are blank.

Times are from the [frozen measurements](../../../comparison/results/full-files.csv). Attempted-file throughput and inclusive interpolated p95 use nonempty timing records. Successful latency uses returned nonempty exports. These figures exclude this verifier and do not isolate time spent in one feature. Paired estimates compare macro recovery over the same applicable public files, resampling files with replacement 2,000 times for 95% percentile intervals when there are at least ten. Ratios pair two successful conversions. Versions of the same public report may be correlated. The intervals are descriptive, without multiple-testing adjustments.

## Reproduce

Use Python 3.12 with the repository's public benchmark requirements plus NumPy. The recorded environment used lxml 6.2.1, Pillow 13.0.0, openpyxl 3.1.5, olefile 0.47, oletools 0.60.2, xlrd 2.0.2 and NumPy 2.5.5. Point `B` at a local copy of the frozen benchmark containing `corpus/manifest.jsonl`, `corpus/files`, `bank/qa.sqlite` and `output/<engine>/<file>.z`. Run from the repository root.

```sh
B=dist/benchmark-0.2.0.dev7
F=benchmarks/chunking/rag/facets
mkdir -p "$F/.scratch"
python -m pytest -q "$F/test_facets.py"
python "$F/probes.py" "$B" "$F/.scratch/probes.jsonl.gz" --jobs 6
python "$F/run.py" "$B" "$F/.scratch/probes.jsonl.gz" --jobs 6
python "$F/paired.py"
```

A candidate overlay accepts a complete inventory or a filtered subset and restricts the frozen controls to the same files. Provide a distinct engine name, a CSV with `engine,version,file,format,group,status,ms,output_sha256` and zlib-compressed UTF-8 exports at `OVERLAY/<engine>/<file>.z`. Hash the uncompressed bytes. Keep local candidate timings separate from distributed release measurements. Never commit the local source bank or raw exports.

```sh
OVERLAY=target/rag8/final/overlay
python "$F/run.py" "$B" "$F/.scratch/probes.jsonl.gz" \
  --overlay "$OVERLAY" --overlay-csv "$OVERLAY/documents.csv" \
  --out "$F/results/candidate" --jobs 5
python "$F/paired.py" "$F/results/candidate" --primary doctwill8
```
