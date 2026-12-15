# Can a parser keep the right value in a merged cell?

DocTwill 0.1.0 preserved **120 of 144** generated grids in Markdown. doc2mark 0.10.0 preserved **112**. The eight additional successes were Excel sheets where entire rows or columns were covered by merges. Both readers preserved all 24 ruled PDFs. Both lost the grid on every HTML input.

In the first covered worksheet, both exports kept all 49 values. The value K62831 spans F1:H1 in the source. It moved to E1:G1 in doc2mark. The diagram reconstructs the cells from the actual Markdown, with color indicating whether the label, position and range all match the original.

![DocTwill preserved the 17 by 12 grid and 49 ranges. doc2mark exported a 15 by 10 grid with 5 labels still in the correct ranges.](example.svg)

[Per-file scores and timings](details.csv) · [Format and span counts](summary.csv) · [Chunk checks](chunks.csv) · [Public Office audit](office.csv)

## What survives in Markdown?

Each of the first five engines read the same **144 files**, containing **8,513 nonempty values** and **5,788 merged ranges**. The last engine read the **24 PDFs** only. All applicable conversions returned nonempty Markdown. The table counts only what a consumer of that Markdown can recover.

| Engine | Values found | Values at right row and column | Exact ranges | Exact grids | Batch time, median (range) |
|---|---:|---:|---:|---:|---:|
| DocTwill 0.1.0 | 8,513 | 7,033 | 4,853 | **120/144** | **95.4 ms** (86.9–121.5) |
| doc2mark 0.10.0 | 7,839 | 6,819 | 4,580 | 112/144 | 1,148.6 ms (1,071.1–1,206.6) |
| Xberg 1.5.5 | 8,511 | 6,454 | 0 | 0/144 | 163.2 ms (151.7–169.1) |
| MarkItDown 0.1.10 | 8,513 | 5,004 | 0 | 0/144 | 3,694.4 ms (3,645.1–3,858.4) |
| Docling 2.159.0 | 8,225 | 7,143 | 0 | 0/144 | 48,789.8 ms (47,345.0–53,414.6) |
| PyMuPDF4LLM 2.2 · PDF only | 1,183/1,480 | 469/1,480 | 0/935 | 0/24 | 1,379.5 ms (1,353.8–1,631.5) |

A pipe table can put every value in the right place while losing the span. Repetition or whitespace alone cannot distinguish a merged cell from adjacent identical or empty cells. Only the two HTML-in-Markdown exporters encoded explicit spans on these inputs. Compare the structured results below before choosing an engine.

| Source | Files | Ranges | DocTwill exact grids | doc2mark exact grids | DocTwill time | doc2mark time |
|---|---:|---:|---:|---:|---:|---:|
| XLSX | 32 | 1,306 | 32 | 24 | 9.7 ms | 405.3 ms |
| DOCX | 32 | 1,306 | 32 | 32 | 50.0 ms | 151.1 ms |
| PPTX | 32 | 1,306 | 32 | 32 | 20.1 ms | 135.8 ms |
| Ruled PDF | 24 | 935 | 24 | 24 | 12.2 ms | 428.8 ms |
| HTML | 24 | 935 | 0 | 0 | 3.5 ms | 26.0 ms |

DocTwill retained all 1,480 HTML values as text. It emitted no table for those inputs. Flattening HTML is fast and loses the layout. Timings include these incomplete results. The per-format medians come from independent sums and may not add up to the overall median.

## What survives in the native table APIs?

A separate pass collected cell records from three APIs. Each cell has a start row, start column, height, width and label. The first five columns count **whole matching grids**. The last two count matching merge rectangles, independent of their label.

| Engine | XLSX /32 | DOCX /32 | PPTX /32 | PDF /24 | HTML /24 | Matched / expected | Matched / emitted |
|---|---:|---:|---:|---:|---:|---:|---:|
| DocTwill | 32 | 32 | 32 | 24 | 0 | 4,853/5,788 | 4,853/4,853 |
| Docling | 32 | 32 | 32 | 0 | 24 | 4,938/5,788 | 4,938/4,971 |
| Xberg | 0 | 0 | 0 | 0 | 24 | 940/5,788 | 940/1,224 |

Docling and DocTwill tied at **120/144** complete grids. Docling recovered more individual ranges overall. Docling matched 85 of 935 PDF ranges, and Xberg matched 5. Xberg kept every Office value at the correct origin but emitted unit spans there. The [adapters](../worker.py) use DocTwill's `include_table_cells=True`, Docling's `TableData.table_cells` and Xberg's `include_document_structure=True` table nodes. Only these three adapters were evaluated for native geometry. An empty table list earns no grid credit even if the document contains prose.

## Public Office documents

We selected all 98 documents with merge declarations from the 440 XLSX, DOCX and PPTX files in the earlier [1,000-file corpus](../../realworld/README.md). An [independent XML reader](../../realworld/merges.py) checked the sheet or table identity, origin and size of every range against DocTwill 0.1.0. This audit covers geometry only. It does not assess the meaning of the cell text. These public documents were used during development and are separate from the generated comparison.

| Format | Files | Declared | Matched in structured data | In rendered tables | Largest file by merge count |
|---|---:|---:|---:|---:|---:|
| XLSX | 52 | 1,116 | 1,116 | 1,074 | 85 |
| DOCX | 40 | 1,367 | 1,367 | 1,367 | 428 |
| PPTX | 6 | 30 | 30 | 30 | 9 |
| **Total** | **98** | **2,513** | **2,513** | **2,471** | **428** |

There were no extra declared or rendered ranges. The remaining 42 Excel ranges cover empty cells recorded in `worksheet_merges` metadata. The [manifest](public.jsonl) contains source links and hashes. Public files are fetched separately.

## Cases and scoring

- **16 dense layouts** per format have 15 rows, 10 columns and 42–49 merges each. The seeded labels are independent of coordinates. **Eight financial layouts** per format have two header levels, three-row regions, repeated values, blanks, amounts and rates. We store amounts and rates as display strings. Every PDF grid boundary has at least one visible edge. These are digital tables with ruled cells. Scans, missing borders and multi-page tables need separate tests.
- **Eight additional Office layouts** per format have 40–51 merges. Each has an interior and a trailing row and column entirely inside other cells. A rendered PDF could not identify those invisible boundaries. Across all merged inputs there are 1,516 horizontal, 3,003 vertical and 1,269 two-axis merges. The 144 files represent **32** logical layouts encoded in different formats.
- **Ten plain controls** have no merges and are excluded from all totals above. DocTwill and doc2mark reproduced 8/10 in Markdown, with both HTML grids missing. The other three multi-format engines reproduced 10/10. PyMuPDF4LLM reproduced 2/2 PDFs. None of the measured adapters invented a merge on a plain control.
- The [generator](../merged_inputs.py) records a full tiling before extraction. Every Office input is checked against its raw XML. The [scorer](../merged_score.py) counts expected compact labels and numbers with multiplicity capped at the reference count. A value must match at the origin to earn position credit. A matching range requires the correct origin and both spans. The `labeled_merges` field additionally requires the correct value. An exact grid requires a single table, correct dimensions, every populated anchor and every span with its text, and no extras. Blank unit cells may be implicit. We remove a synthetic empty header on pipe tables. Only the first reported grid can earn matches. Additional grids count toward emitted spans.
- **Chunk checks** use 256 characters per chunk. The layout graph and the saved Markdown splitter each retained all 7,033 nonempty Office and PDF coordinates with their values exactly once. Neither path exceeded its budget. The HTML layout reader reported unsupported and the flattened HTML Markdown yielded no range labels. Both remain in the 144-file denominator. This check measures whether a range survives splitting. It does not predict retrieval quality.
- On 15 December 2026 we used CPython 3.12 on an Apple M4 Max with the [same CPU and offline settings](../README.md#what-was-measured) as the document comparison. We used the published DocTwill 0.1.0 wheel. OCR was off. Each Markdown engine ran three warm shuffled passes, with separate processes and common input order per pass. Conversion time excludes startup, five warmups (one for PDF-only), scoring and saving outputs. All 796 first-pass Markdown exports, including controls, matched their hashes on both repeats. The 462 native grid exports were collected once and timed separately.

## Reproduce

Run from the repository root. Prepare `ENVS` and `BENCH_HOME` following the [engine environment instructions](../README.md#reproduction). The synthetic run requires no public file downloads. Use a fresh run directory. The offline switch uses macOS sandbox-exec. On other systems isolate the workers from the network and omit that switch.

~~~sh
B="$PWD/target/merged"
E=benchmarks/engines
mkdir -p "$B"
uv venv --python 3.12 "$B/controller"
PY="$B/controller/bin/python"
uv pip install --python "$PY" doctwill==0.1.0 lxml==6.2.1 openpyxl==3.1.5 python-docx==1.2.0 python-pptx==1.0.2 XlsxWriter==3.3.6 reportlab==5.1.3 requests beautifulsoup4
uv pip install --python "$ENVS/doctwill/bin/python" doctwill==0.1.0
"$PY" -m unittest discover -s "$E" -p test_merged.py
"$PY" "$E/merged_inputs.py" "$B/inputs"
"$PY" "$E/compare.py" "$B/inputs/files" "$B/md" --suite --envs "$ENVS" --home "$BENCH_HOME" --offline
"$PY" "$E/compare.py" "$B/inputs/files" "$B/native" --suite --envs "$ENVS" --home "$BENCH_HOME" --offline --tables --engines docling xberg doctwill --rounds 1
"$PY" "$E/merged_eval.py" "$B/inputs" "$B" "$B/results" --check-chunks
"$PY" "$E/merged_example.py" "$B/inputs" "$B" "$B/results" --bundle "$B/examples.zip"
~~~

To include the public audit, run the following commands. The fetcher stops if a source has changed. The scorer verifies each input and the saved first-pass outputs against SHA-256 hashes.

~~~sh
"$PY" "$E/fetch.py" "$B/public/files" --merged
"$PY" "$E/merged_eval.py" "$B/inputs" "$B" "$B/results" --check-chunks --public-files "$B/public/files"
~~~
