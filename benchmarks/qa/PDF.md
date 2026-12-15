# PDF question coverage

This measures how many independently sourced questions are available. It does not score an extractor or certify that every generated question has a correct interpretation.

## Reproduction

Use the raw corpus folder with a JSON Lines manifest and content-addressed files. Each PDF entry has a `format` of `pdf` and a `file` of `<sha256>.pdf`. The builder checks the bytes against the name before parsing. It ignores other formats. Both the raw corpus and the generated question archive stay outside version control.

The recorded run used Python 3.12.12, Poppler 26.08.0 with `pdftotext` and `pdftoppm` on PATH, and PyMuPDF 2.2. ReportLab and pytest are needed only for tests. Run from the repository root.

~~~sh
python -m pytest -q benchmarks/qa/test_pdf.py
python benchmarks/qa/pdf.py target/multi7/all target/multi7/qa/pdf.jsonl.gz \
  --coverage target/multi7/qa/pdf_coverage.csv --jobs 3
cmp benchmarks/qa/pdf_coverage.csv target/multi7/qa/pdf_coverage.csv
shasum -a 256 target/multi7/qa/pdf.jsonl.gz
~~~

The manifest SHA-256 was `fe4565ec7f480a3c1e056304d379b11a56c04b926440b9ec8876f393b0efd5d2`. The gzip SHA-256 was `14e8f758ca32ca1bc94da24d3b5abad2953e3a45e8436ff6400f3a24457e3c54` in repeated local builds. The archive uses stable file order and a zero timestamp. Changing rendering libraries or fonts can change line breaks, pixels and compressed bytes.

## What was checked

All 2,016 PDFs were read from their original bytes in two Poppler modes. They contain 47,906 physical pages in total. Each file has at least one question in the archive. The median is 37. [Per-file counts](pdf_coverage.csv) retain the entire denominator, including 115 files with a single question.

| Source | Questions | How to filter |
|---|---:|---|
| AI agent, inspected source text | 203 | origin agent and evidence_mode text |
| AI agent, inspected rendered page | 60 | origin agent and evidence_mode visual |
| Direct extraction rules | 35,289 | origin rule, excluding kinds prefixed masked_ |
| Masked source passages | 30,107 | kinds prefixed masked_ |
| All | 65,659 | |

The [text ledger](pdf_review.tsv) and [visual ledger](pdf_visual.tsv) identify every PDF and page behind an agent-authored question. One AI agent inspected evidence on 124 pages of 113 PDFs. These were targeted page inspections. No human review was performed. Publication of the questions does not imply independent validation of a candidate answer by a second reviewer.

| Per-PDF threshold | Files meeting it | Files below it |
|---|---:|---:|
| 30 agent-authored questions | 4 | 2,012 |
| 30 direct questions, including agent-authored | 511 | 1,505 |
| 30 questions including masked passages | 1,276 | 740 |

The four files with 30 or more agent questions cover an academic decision-aid study, Taiwanese local government budgets, an FOMC projections key and an upside-down scanned road table. Each row in the scanned table was read from the image. The numeric answers retain printed precision.

## Provenance and limitations

- Each record contains the raw digest, a one-based physical page, a locator and an evidence digest. Text is normalized using NFKC, soft hyphen removal and collapsed whitespace. Each text answer must occur on its cited page. Layout and reading-order line numbers are one-based. Character offsets in normalized reading order are zero-based and end-exclusive. Grid row and column numbers are one-based. Evidence hashes cover the normalized span, line or combination of row and column labels with the cell value.
- For reviewed images the locator identifies a region. The evidence digest is SHA-256 over Poppler's full-page PPM output at a 900-pixel long edge. A pixel digest anchors the page. It cannot verify a transcription by itself. All 22 PDFs without extractable text have an image question. Five further PDFs received visual checks for fragmented or damaged text. Exclude visual records for a text-only comparison.
- The rules obtain statements, labels, abbreviations and references from the original text layer. They also use physical cell boundaries and adjacent labels from the PDF drawings. No engine output, earlier benchmark predictions, external OCR, JATS, or LLM generation enters these rules. Long files have a bounded candidate pool. After 420 candidates the reader skips further candidate generation until the last two pages.
- The archive rejects repeated questions and literal answer leakage within a file after normalization. It favors direct prompts, divides selection among pages and question types, and caps each file at 50. Short controls with five or fifteen fields remain short.
- Report masked passages separately because substantial source wording makes lexical retrieval easier. Some generated prompts can inherit text-layer noise or an ambiguous header. Coordinate-encoded synthetic IDs also make some grid probes predictable. Keep synthetic, visual and reviewed subsets distinct when comparing retrieval quality. Presence of an answer span establishes source support only.
