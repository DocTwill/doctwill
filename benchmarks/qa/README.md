# Raw-source question bank

[Coverage by input](results/coverage.csv) · [Coverage by format](results/formats.csv) · [Question types](results/kinds.csv) · [Literal retrieval](results/literal.csv)

The bank stores the original input hash and extension, question, expected answer, type, locator, authoring route and stable question ID. It contains **215,500 questions** on 6,605 input cases. Of these, 1,380 were written by AI agents who inspected the corresponding source evidence. The remaining 214,120 came from deterministic builders or transfers from an inspected original. **Zero questions have a documented human sign-off.** The number of files with 30–50 items is 4,564. A further 2,041 have fewer than 30. The shortfall is 38,077 questions before any further quality review. There are 25 cases with at least 30 agent-authored items. Excluding explicit masked and cloze items, 3,707 inputs reach 30.

A negative control tests for absent evidence, such as a truly empty slide. Twelve Office files have only negative controls. A corrupted workbook supplies a structural FILEPASS marker and no usable cells. One CAD signature or an optional tag is not evidence of a comprehended design. Do not count variants or repeated masks as independent semantic annotations.

## Derivation

- [PDF](PDF.md) uses original physical pages, independent Poppler views and separately inspected visual examples. Synthetic grids, bibliography lookups, literal span completion and visual evidence have different meanings.
- [Spreadsheets](SHEETS.md) use stored cells, sheet relationships and forms. [Office](office.md) uses the original document or a separate sandboxed legacy reader. No macro is executed.
- [CAD](cad.py) reads DXF via ezdxf. LibreDWG 0.15 supplies a separate representation for DWG before the same checks. Source ordinal, coordinates, layer state and placement or definition are distinct. Seven unsuccessful independent decodes have raw-tag or version-signature questions only. The two [drawing reviews](drawing_review.py) are drawn from original DXF and DWG controls.
- [Records](records.py) uses JSON, XML, HTML, plain text and MIME. Malformed XML receives literal source-line probes only. The [reviewed table](review.py) includes arithmetic that requires more than a substring check.
- [Visual controls](visual.py) start from 22 inspected JPEG originals. The 242 original questions are agent authored. Their 1,694 transfers to other encodings check byte identity and compare decoded luminance with the source. They remain rule-derived. The other 96 synthetic raster files supply candidates from [Tesseract](raster.py). Never evaluate the same recognizer against its own candidate labels. No image receives a text-layer score in the main comparison.

## Reproduce from input bytes

Use the [comparison inventory](../comparison/README.md) as `DATA` and the [supplemental public fixtures](../extraction/README.md) as `EXTRA`. Use fresh directories. CPython 3.12, dependencies from the complete benchmark, Pillow-HEIF, Poppler, LibreOffice, Tesseract, LibreDWG and the OS-specific Office sandbox are required for full regeneration. Use a local isolated environment appropriate for untrusted documents. QA source bytes and full question text are kept outside Git. No reader outputs are supplied to any of the six question builders.

~~~sh
set -eu
B=benchmarks/qa
P="$RUN/parts"
mkdir -p "$P"
python -I "$B/pdf.py" "$DATA" "$P/pdf.jsonl.gz" --coverage "$P/pdf_coverage.csv" --jobs 3
python -I "$B/office.py" "$DATA" --output "$P/office.jsonl.gz" --ledger "$P/office-audit.jsonl"
python -I "$B/sheets.py" "$DATA/manifest.jsonl" "$P/sheets.jsonl.gz" --audit "$P/sheets-audit.jsonl" --jobs 4
python -I "$B/cad.py" "$DATA" "$P" --dwg2dxf "$(command -v dwg2dxf)"
python -I "$B/records.py" "$DATA" "$P"
python -I "$B/raster.py" "$DATA" "$EXTRA" "$P"
python -I "$B/visual.py" "$DATA" "$EXTRA" "$P"
python -I "$B/assemble.py" "$DATA" "$P" "$RUN/bank" "$RUN/coverage"
python -I "$B/export.py" "$RUN/bank/qa.sqlite" "$RUN/reader"
python -I "$B/recover.py" "$RUN/bank/qa.sqlite" "$RUN/output" "$RUN/refs" "$RUN/coverage"
~~~

The local reader expects the raw corpus under `corpus/files` next to the `reader` directory. Assembly verifies all input digests and drops repeated or conflicting questions. No conflicts, duplicates or over-cap questions were removed in this run. Keep the source data and rendered pages local unless redistribution rights have been checked.

## What the answer test establishes

[The literal diagnostic](recover.py) runs **after** authoring. Require a normalized answer of at least four alphanumeric characters, absent from its question and present exactly once in the independent text witness. Keep one question per distinct normalized answer per file. A question may fail this test even when its semantic answer is correct. Reject unscorable sources before inspecting engine outputs. Each eligible engine receives the same in-document BM25 search over 256 normalized terms with 32 terms of overlap and stable ties. A no-overlap query gets no hit. Check for the exact normalized answer in a retrieved window. This is a weak answer-span proxy. It can reward the right number in the wrong context. It does not grade generated answers, OCR, calculations or geometric alignment.

The 98,705 selected probes span 5,184 cases. PyMuPDF4LLM uses the 34,192-probe PDF subset only. Missing extractions still cost a miss. The archived [per-file results](results/literal-by-file.csv) separate agent, explicit mask and other rule items. Native packet and dense-vector measurements use [different labels and a distinct protocol](../chunking/multivector/README.md).
