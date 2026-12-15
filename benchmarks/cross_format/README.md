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

## Coverage and matched retrieval

The old fixture writer requested a nonexistent LibreOffice slideshow export filter. It silently omitted PPS. The corrected check uses `MS PowerPoint 97 AutoPlay`, verifies each output and checks the canonical set against the [Rust enum](../../crates/core/src/lib.rs). [42 extension routes](results/routes.csv) were exercised. Each ZIP, TAR, TAR.GZ and TGZ test processed 33 ordered members including binary DXF. The [basic association check](results/simple-fields.csv) found 960 of 960 expected pairs using text or adjacent structured row cells. Those are distinct from the retrieval probes.

For the [matched retrieval suite](fixtures.py), six business contexts each have three scopes with the same five field names and distinct values. The six contexts cover finance, manufacturing, legal records, science, patents and utilities. Each file competes against five other files of the same format. Each of the 32 canonical formats has 90 probes. Scoring requires the correct source, field, exact value and nearest applicable scope within one hit. Binary DXF contributes another 90 probes separately.

| 384 index tokens | Top 1 | Top 5 |
|---|---:|---:|
| [Before the record and heading fixes](results/before-field-repair.csv), 32 formats | 2,753 / 2,880 | 2,789 / 2,880 |
| After the fixes, 32 formats | 2,866 / 2,880 | 2,880 / 2,880 |
| Additional binary DXF | 88 / 90 | 90 / 90 |

Numeric field runs were being classified as headings. Top-level JSON object arrays could also split between a key and its value. The fixes retain actual record boundaries and avoid promoting distinct adjacent numeric fields. These fixtures were examined during development. Local graph context alone did not improve the final matched Top 5 at 384. The improvement above is from the record and layout fixes. These results cannot predict accuracy on uncontrolled files.

## Public data and source fixtures

The retrieval inputs include 196 original files and project fixtures across 23 formats. Ten lacked a suitable independent anchor, leaving 186 with probes. The image comparison adds 24 original receipt scans in JPEG and seven alternative encodings of the same pixels. Ten public PPTX files were also exported as PPS. Re-encodings are paired tests of the loader, not additional independent documents.

| Evidence task at 384 tokens | Probes | Top 1 | Top 5 | Present below Top 5 |
|---|---:|---:|---:|---:|
| Public government text anchors in ten formats | 300 | 71 | 128 | 57 |
| Technical specifications in Markdown, TXT and HTML | 90 | 7 | 14 | 67 |
| Public format fixtures | 73 | 34 | 59 | 1 |
| Public workbooks, sheet, label and integer together | 125 | 39 | 68 | 22 |
| CAD source handle for a line identified by layer and location | 45 | 20 | 32 | 13 |
| Re-encoded public slide decks in PPS | 30 | 9 | 19 | 7 |
| Receipt totals in eight encodings, Tesseract | 192 | 93 | 95 | 22 |
| Same receipts with local Vision retry for empty results | 192 | 100 | 102 | 22 |

**Interpreting misses.** The text locator selects a distinctive short sequence in a separate reference and withholds the following two tokens. A hit must preserve the whole sequence in order in a single primary chunk of the right document. A field name inserted between adjacent values fails this strict test. In the government set 113 misses had all terms somewhere but no exact sequence in a single passage. Two had missing reference tokens. Inspection found the reference had joined separate PowerPoint words across line breaks. Similar limitations apply to styles, dynamic presentation dates and optional hyphens in the fixture group. A failed match warrants inspection before inferring lost content.

The workbook and CAD tests rank within each source. The CAD oracle uses Cadkit and checks a handle, without proving complete geometry. The receipt question gives merchant and date. The exact total must occur in the correct receipt. A repeated amount elsewhere on that receipt can also score. The same original receipt accounted for all seven blank image reads, one per affected encoding.

**Tradeoffs.** At 384 tokens the government locator test fell from 128 to 126 Top 5 hits when titles entered the index. The technical set rose from 14 to 15. After the record fix one public JSON Top 1 match was lost at each of 768 and 1,024. Top 5 stayed unchanged. No global budget or heading policy follows from these tests.

## Reproduction

Use the [existing public corpus and its independent witnesses](../realworld/README.md), [CAD drawings and oracle](../accuracy/README.md), [domain sources and workbook labels](../domain/README.md) and [pinned multilingual E5 model](../outline/README.md#reproduce-locally). The [supplementary manifests](sources.jsonl) pin [Apache Tika](https://github.com/apache/tika), [Xberg](https://github.com/xberg-io/test_documents), [SROIE](https://github.com/zzzDavid/ICDAR-2019-SROIE), RFC Editor and [Rust RFCs](markdown.jsonl). Downloaded source material and embeddings stay outside version control. Use an isolated environment for untrusted inputs.

The generator uses the writer dependencies in the accuracy suite. This run used LibreOffice, Poppler, Tesseract with eng, chi_tra and cym data, and LibreDWG 0.15. The Vision control requires macOS with Swift. The Python extraction environment needs the utilities extra, lxml and tiktoken. The embedding script also needs Transformers, PyTorch and NumPy. Choose a fresh root. The live OCR check is excluded from replay.

~~~sh
set -eu
B=benchmarks/cross_format
X="$PWD/target/cross-run"
mkdir -p "$X"
export CORPUS
python "$B/fetch.py" "$X" --render
python "$B/loader.py" "$X" --cad "$CAD" --domain "$DOMAIN" --corpus "$CORPUS" --output "$X/loader.csv"
python "$B/retention.py" "$X/retention.csv"
python "$B/fixtures.py" "$X" generated --font "$FONT_PATH" --project "$LOCAL_VBA_PROJECT"
python "$B/fixtures.py" "$X" cad
target/debug/make_dwg "$X"/matched/*.dxf
python "$B/fixtures.py" "$X" receipts
python "$B/fixtures.py" "$X" check
python "$B/check_inputs.py" "$X" "$X/routes.csv"
python "$B/capture.py" "$X"
python "$B/real.py" "$X" --cad "$CAD" --domain "$DOMAIN" --corpus "$CORPUS"
python "$B/public_slides.py" "$X"
# Optional local macOS control
swiftc "$B/vision.swift" -o "$X/vision"
python "$B/local_retry.py" "$X" "$X/vision"
ln -s "$MODEL_DIR" "$X/model"
python "$B/texts.py" "$X"
for role in queries passages; do
  python benchmarks/outline/embed.py "$X" "$role" --texts "$X/$role.json"
done
python "$B/evaluate.py" "$X" "$X/results"
python "$B/diagnose.py" "$X" "$X/results"
~~~

Set `DOCTWILL_DWG2DXF` to an absolute executable path before the loader replay to include legacy conversion. Run `recoveries.py ROOT --cad "$CAD/drawings" --corpus "$CORPUS"` for assertions on recovered records. That optional converter is not bundled. Limit the execution environment and temporary storage when accepting untrusted files.

All six passage limits use o200k tokens. `plain` indexes original text. `graph` adds inherited titles for reading and leaves rankings unchanged. `index_titles` indexes short labels when they fit. The fixed budgets count rendered text and inherited headings in rank order, stopping at the first overflow. The [per-input ledger](results/coverage.csv) includes errors. [Detailed scores](results/scores.csv.gz) contain 72,306 condition rows, including repeated questions across sizes and projections. Vector hashes and unit norms are checked. The local run reused prior vectors for unchanged strings. Fresh batch ordering, CPU precision, font rendering and dynamic slide fields can change results.
