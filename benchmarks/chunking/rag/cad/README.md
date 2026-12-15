# CAD evidence and local vector retrieval

The dev7 bank contains 22,413 questions across 439 DWGs, 396 DXFs and six binary DXF controls recorded as DXFB. Each view gets the same questions within the same drawing. Handles have drawing-local meaning. The [frozen protocol](PROTOCOL.md) defines eight direct-handle dimensions. Those dimensions cover 13,139 rule-derived questions on 784 files. The [inventory](results/inventory.csv) accounts for all other questions and the [per-file ledger](results/files.csv) retains all 841 files in each of seven views.

**DocTwill's native projection preserves linked evidence for 12,441 of 13,139 questions (94.69%).** The top five vector results return that evidence on 8,615 questions (65.57%). Retrieval misses 3,826 questions for which the right record exists. Another 698 questions have no matching record. Across the 784 eligible drawings, 657 contain linked evidence for every direct question and 30 contain none. The top five return evidence for every eligible question in 398 drawings. Giving each eligible file equal weight yields 94.43% linked coverage.

## What the direct-handle test requires

A passage must identify the same layout, entity type, handle and requested field, and give the right value on that object. For an attached attribute it must also preserve the tag and child handle. In this benchmark, a matching field name and value on another object cannot answer a handle-specific question. The [citation samples](results/examples.csv) identify the source file, QA ID, locator and hash of the exact passage. A second check looks for a separately labelled layer on the same record.

The six reader exports are evaluated as frozen. A separate DocTwill view projects native top-level objects into compact JSON without reading any questions. It changes both the available fields and the passage boundaries, so the difference measures a representation change. It cannot isolate a chunking effect. The ordinary text and Markdown views contain no complete handle-linked answers under this rubric. Their text can still be useful for other tasks.

| Reader and view | Nonempty files | Passages | Literal hits | Matching typed fields | Linked answers | Linked top 1 | Linked top 5 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill native | 821 | 142,206 | 5,878 | 12,811 | 12,441 | 5,286 | 8,615 |
| DocTwill text | 825 | 31,340 | 3,647 | 5,748 | 0 | 0 | 0 |
| MarkItDown | 377 | 48,324 | 2,123 | 0 | 0 | 0 | 0 |
| Xberg | 382 | 57,561 | 2,169 | 0 | 0 | 0 | 0 |
| Apache Tika | 365 | 442 | 66 | 0 | 0 | 0 | 0 |
| Docling | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| PyMuPDF4LLM | Unattempted | — | — | — | — | — | — |

Each count uses the full eligible denominator, even when a reader returned nothing. The [attempt table](results/timing.csv) distinguishes errors, empty results and the PDF-only adapter's unattempted CAD inputs. Docling recorded 841 conversion errors. PyMuPDF4LLM was outside the CAD adapter scope, so zero machine counts for that adapter should be displayed as unavailable.

Literal matching requires a boundary-delimited string. Formatting differences can lower that count for vectors or numbers, and short common values can inflate it. Typed matching recognizes explicit named fields and conventional geometry lines, allowing the same value on any object of the requested type. The diagnostics overlap and must never be summed. Standard DXF group-code sections were detected in 376 MarkItDown, 381 Xberg and 28 Tika outputs. Another 328 Tika DWG outputs contained only confirmed file-summary properties. No such output received semantic credit. The raw-section detector is conservative. For example, the legacy EXTENTS stream is categorized as plain text and supplies no linked answers.

## Native evidence by field

| Field | Eligible | Field present on the requested object | Value matched | Top 1 | Top 5 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Layer | 2,054 | 1,971 | 1,968 | 900 | 1,396 |
| Label or name | 1,623 | 1,478 | 1,448 | 849 | 1,214 |
| Stored geometry | 4,565 | 4,331 | 4,311 | 2,129 | 3,522 |
| Line length | 1,913 | 1,856 | 1,837 | 506 | 978 |
| Indexed vertex | 1,517 | 1,454 | 1,454 | 431 | 823 |
| Polyline closure | 940 | 938 | 938 | 90 | 237 |
| Spline | 297 | 297 | 281 | 196 | 241 |
| Attached attribute | 230 | 224 | 204 | 185 | 204 |

The requested handle, layout and type were present for 12,561 questions. Of the 12,549 with the requested field present, 12,441 agreed with the source answer (99.14% conditional agreement). The stricter supplementary check found both the correct answer and the expected layer on 3,794 of 3,893 eligible questions (97.46%). Both checks use the same bank. They do not constitute a second independent decoder.

| Native format | Eligible files | Eligible questions | Linked | Top 1 | Top 5 | Correct answer with separately labelled layer |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DWG | 416 | 7,446 | 7,148 | 2,714 | 4,496 | 2,848 / 2,855 |
| DXF | 362 | 5,477 | 5,077 | 2,429 | 3,908 | 802 / 894 |
| DXFB controls | 6 | 216 | 216 | 143 | 211 | 144 / 144 |

The [full matrix](results/summary.csv) breaks down each reader, representation, format and dimension. Filter `dimension=all` for the primary total. Availability and timing columns repeat the format total in every dimension. Nine native projections are flagged partial. Fourteen native outputs have no projected top-level records, and six DWG loads failed. Decoder handles can disagree, particularly in drawings without stable stored handles. Coverage omits unplaced definition geometry, the full assembly hierarchy and unrelated drawing-wide counts.

### How much does ranking add?

The post-score [random ranking reference](results/random.csv) uses the actual number of passages and linked target passages per query. For each file, drawing five passages uniformly without replacement gives an expected hit when at least one target is selected. Unavailable evidence contributes zero. This gives 38.17% expected top-five hits, compared with 65.57% observed. Among 10,299 native queries with more than five candidates, 5,945 returned linked evidence (57.72%). This diagnostic helps separate small-file effects from ranking quality.

## Timing

[Per-format latency](results/latency.csv) reports medians, nearest-rank p95 and total elapsed time for each stage and their sum. The primary pipeline includes source decoding, preparation, passage encoding and exact search. Each file's search timing covers its entire question batch. The following totals include failed attempts. Interpret each duration alongside its nonempty result count.

| View | Attempted files | Decode s | Prepare s | Passage encoding s | Search s | Sum s | Median ms/file | p95 ms/file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill native | 841 | 8.727 | 12.056 | 11.151 | 0.233 | 32.166 | 4.051 | 266.829 |
| DocTwill text | 841 | 40.744 | 0.809 | 5.474 | 0.052 | 47.078 | 7.323 | 307.315 |
| MarkItDown | 841 | 10.239 | 0.238 | 5.570 | 0.051 | 16.098 | 10.562 | 45.902 |
| Xberg | 841 | 7.076 | 0.254 | 5.740 | 0.071 | 13.141 | 1.965 | 45.069 |
| Apache Tika | 841 | 1.095 | 0.356 | 0.027 | 0.004 | 1.482 | 1.481 | 3.231 |
| Docling | 841 | 12.039 | 0.004 | 0 | 0 | 12.043 | 2.475 | 67.850 |
| PyMuPDF4LLM | 0 | — | — | — | — | — | — | — |

The export decode durations come from the [frozen reader ledger](../../../comparison/results/full-files.csv). Native decoding was timed during a fresh local load. Text preparation includes decompressing and checking the frozen output. Native preparation includes materializing CAD fields in Python and producing bounded records. The sum combines measurements from different runs and does not establish an end-to-end speedup. Native and text source timings are especially unsuitable for a speed comparison. Shared query encoding took 1.293 seconds for 22,413 prompts, and checkpoint verification plus loading took 1.802 seconds. The optional `pipeline_with_query` columns allocate query time by question count. Model startup and scoring are excluded.

## Local replay

Use Python 3.12 with the DocTwill 0.2.0.dev7 wheel for capture. Use a separate environment containing the [encoder requirements](requirements.txt) for ranking and scoring. Provide a local copy of the frozen dev7 bundle and the minishlab/potion-multilingual-128M folder. [rank.py](rank.py) verifies all three model-file digests before loading. The commands run from the repository root. Set `DT_PYTHON`, `RAG_PYTHON`, `BUNDLE` and `MODEL` to the corresponding local paths.

```sh
CAD=benchmarks/chunking/rag/cad
OUT=target/cad-replay
"$DT_PYTHON" -I "$CAD/capture.py" "$BUNDLE" "$OUT/native.jsonl.gz"
"$RAG_PYTHON" -I "$CAD/rank.py" "$BUNDLE" "$OUT/native.jsonl.gz" "$MODEL" "$OUT/index"
"$RAG_PYTHON" -I "$CAD/score.py" "$BUNDLE" "$OUT/index" "$OUT/results"
"$RAG_PYTHON" -I "$CAD/audit.py" "$OUT/index" "$OUT/results"
"$RAG_PYTHON" -m unittest discover -s "$CAD" -p 'test_cad*.py'
```

The bundle must include `bank/qa.sqlite`, `corpus/manifest.jsonl`, `corpus/files` and the per-engine `output` directories. The local rankings retain entity text and the local citation ledger retains per-query passage IDs, so keep both in scratch storage. Two complete replays produced identical per-file counts, inventories, citation samples and ranking diagnostics. The decompressed 91,973-row citation ledger had SHA-256 `0514f43a790de75efb78f3b0e15f43775695f562077b21dc5919ac6c974b2baa`. Timings vary by run.
