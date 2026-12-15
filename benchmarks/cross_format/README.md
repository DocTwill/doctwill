# Extraction and retrieval across 32 input formats

Local 0.2.0.dev4 comparison on macOS arm64, 15 December 2026. Start with the extraction failures. See [per-format scores](results/summary.csv), [where misses occurred](results/diagnostics.csv) and the earlier [PDF-only comparison](../outline/README.md) for separate retrieval experiments.

## What the loader recovered

The [previous wheel](results/before.csv) and [development build](results/after.csv) processed the same 1,461 input entries, comprising 1,459 distinct SHA-256 digests. The mix is 1,000 government files, 290 CAD examples, 82 domain sources, eight additional workbooks and 81 supplementary files. The native first pass has OCR off. Image placeholders count as empty. Each OCR attempt is recorded separately. The after run enables a local LibreDWG converter for very old DWG files.

| Outcome | dev3 | dev4 |
|---|---:|---:|
| Readable text before OCR, including flagged partial reads | 1,419 | 1,432 |
| Raised an extraction error | 8 | 0 |
| No text before OCR | 34 | 29 |
| Additional reads with local Tesseract | 26 | 26 |
| Still empty after local Tesseract | 8 | 3 |
| Flagged incomplete across the run, overlaps other rows | 7 | 14 |

- The XML export used stray quotes in tag names. The loader retries a constrained repair, preserves text, labels every repair and rejects collisions and malformed nesting. [Independent checks](recoveries.py) verified all 212 nonempty field/value pairs in order.
- A legacy text DXF can now supply a subset of primitive and block data. Six pre-R10 DWGs required [LibreDWG](https://github.com/LibreDWG/libredwg/blob/master/programs/dwg2dxf.1) via an explicitly configured executable. The default path still rejects these six inputs. Each normalized legacy drawing is marked partial. Unsupported repeat instructions and shape definitions are outside the recovered subset. The original bytes remain the identity of the source.
- Three drawings contained geographic records and one held block definitions with no placements. The extracted records keep these distinct from placed entities. The empty base drawing still returns no text and a warning. One OpenDocument presentation contained only a master footer. The reader resolves active static header and footer text, skipping hidden slides, notes and placeholders.
- The remaining two low-confidence reads were retried outside the baseline audit. The public receipt was readable using an explicit [local Vision callback](local_retry.py). Only the two approved pages of the [Taiwan conservation handout](https://data.gov.tw/dataset/175792) went through the existing Vertex Hydrogen OCR adapter. Both returned text with separate page locations. The printed distance, hotline number and headings matched visual inspection. This is a spot check. See [the request receipt](results/ocr-receipt.json). No other public scans were sent to a cloud service.
- On [995 public documents with independent reference text](results/retention.csv), the mean native token recall was **99.81%**. Four image-only PDFs and one source rejected by the strict reference XML parser lack usable reference text. Token counts do not measure field association, reading order or answer accuracy.

## Rule-based retrieval in 0.2.0.dev5

Run the [offline suite](../rules/README.md) first. This larger replay adds public inputs and measures BM25 at 128, 256, 384, 512, 768 and 1,024 o200k tokens. The table below uses 384 tokens, local graph context and original passage text for ranking. No OCR or model call enters this retrieval score. The historical extraction audit above includes separate image controls.

| Group | Questions | Top 1 | Top 5 | Complete match below Top 5 |
|---|---:|---:|---:|---:|
| Government text anchors in 10 formats | 300 | 170 | 184 | 1 |
| Technical specifications in Markdown, TXT and HTML | 90 | 44 | 73 | 8 |
| Public format fixtures | 73 | 55 | 60 | 0 |
| Workbook sheet, label and integer | 125 | 56 | 81 | 9 |
| CAD line identified by layer and coordinates | 45 | 30 | 45 | 0 |
| Public slide decks converted to PPS | 30 | 23 | 26 | 0 |
| Matched fields in 24 generated formats and binary DXF | 2,250 | 2,250 | 2,250 | 0 |

The [diagnostic ledger](results/diagnostics.csv) distinguishes ranking misses from absent evidence. Among the 115 government locator failures, 113 contain all words somewhere but miss the exact sequence in one chunk. Two reference phrases concatenate words across slide line breaks. A literal sequence is a stringent test for JSON and XML since intervening field names count against it. A miss does not establish a lost value.

Use the [separate workbook experiment](../rules/README.md#optional-public-replication) for row and key lookup quality. Here the mixed graph includes workflow and formula candidates for XLSM, whereas that experiment compares physical rows and separate data packets. Restoring previously missing shared-formula records introduced competing hits. In the mixed table-mode test the 384-token workbook count fell from 84 to 81 during development.

A text probe supplies a short anchor, withholding the following two reference tokens. Source material comes from separate text witnesses, native public specifications and independent fixture readers. The correct document and contiguous sequence must appear in one primary passage. Ten of 196 original inputs could not supply a suitable probe. Re-encoded PPS files reuse their public PPTX probes. Workbook and CAD search is document scoped. The CAD task checks a Cadkit handle rather than full drawing fidelity. Other groups search within their format and task class. Each generated workbook or document competes against five other domains. A controlled hit requires the right field, adjacent number and group.

[Per-format results](results/summary.csv) · [Coverage and failures](results/coverage.csv) · [52,434 individual condition rows](results/scores.csv.gz)

## Reproduce the extended run

The [main benchmark](../rules/README.md) needs none of these additional datasets. For this extension use the historical [government corpus and text witnesses](../realworld/README.md), [domain files](../domain/README.md), [CAD oracle and workbook labels](../accuracy/README.md). Set CORPUS, DOMAIN and CAD to their respective roots. The supplementary [source list](sources.jsonl) and [Markdown list](markdown.jsonl) pin the other files. Install the writer dependencies of the accuracy suite and tiktoken 0.14.0 for token counting. LibreOffice and Poppler supply independent format references. Download and parse only within an environment appropriate for public files.

~~~sh
set -eu
B=benchmarks/cross_format
X="$PWD/target/cross-run"
mkdir -p "$X"
python "$B/fetch.py" "$X" --render
python "$B/fixtures.py" "$X" generated --font "$FONT_PATH" --project "$LOCAL_VBA_PROJECT"
python "$B/fixtures.py" "$X" cad
target/debug/make_dwg "$X"/matched/*.dxf
python "$B/capture.py" "$X"
python "$B/real.py" "$X" --cad "$CAD" --domain "$DOMAIN" --corpus "$CORPUS"
python "$B/public_slides.py" "$X"
python "$B/evaluate.py" "$X" "$X/results"
python "$B/diagnose.py" "$X" "$X/results"
~~~

Use a fresh folder to keep optional OCR controls isolated. The separate loader audit uses `loader.py ROOT --cad CAD --domain DOMAIN --corpus CORPUS --output FILE` and local Tesseract. The optional pre-R10 converter requires the absolute path in `DOCTWILL_DWG2DXF`. For format checks including the eight image codecs generate `fixtures.py ROOT receipts` and run `check_inputs.py ROOT OUTPUT.csv`. The [recorded OCR scorecard](../rules/results/ocr.csv) is independent of retrieval.
