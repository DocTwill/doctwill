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

The manifest SHA-256 was `fe4565ec7f480a3c1e056304d379b11a56c04b926440b9ec8876f393b0efd5d2`. The gzip SHA-256 was `30bc67c7abf6c4dc0ab1f7c3a944651ae62f7db5b6ad45233d07bb4787769d3a` in repeated local builds. The archive uses stable file order and a zero timestamp. Changing rendering libraries or fonts can change line breaks, pixels and compressed bytes.

## What was checked

All 2,016 PDFs were read from their original bytes in two Poppler modes. They contain 47,906 physical pages in total. Each file has at least one question in the archive. The median is 40. [Per-file counts](pdf_coverage.csv) retain the entire denominator, including 114 files with a single question.

| Source | Questions | How to filter |
|---|---:|---|
| AI agent, inspected source text | 365 | origin agent and evidence_mode text |
| AI agent, inspected rendered page | 60 | origin agent and evidence_mode visual |
| Direct extraction rules | 39,204 | origin rule, excluding kinds prefixed masked_ |
| Masked source passages | 28,917 | kinds prefixed masked_ |
| All | 68,546 | |

The [text ledger](pdf_review.tsv) and [visual ledger](pdf_visual.tsv) identify every PDF and page behind an agent-authored question. One AI agent inspected evidence on 152 pages of 131 PDFs. These were targeted page inspections. No human review was performed. Publication of the questions does not imply independent validation of a candidate answer by a second reviewer.

| Per-PDF threshold | Files meeting it | Files below it |
|---|---:|---:|
| 30 agent-authored questions | 5 | 2,011 |
| 30 direct questions, including agent-authored | 588 | 1,428 |
| 30 questions including masked passages | 1,425 | 591 |

Of 849 scholarly PDFs, 835 reached 30 questions when masked passages were included. Across all PDFs, the archive contains 2,394 first-author lookups and 1,037 reference DOI lookups. These are useful for evaluating how readers preserve citation numbering across columns. Files with little evidence can fall short, especially reviewer lists, image scans and short forms.

The five files with 30 or more agent questions cover an academic decision-aid study, Taiwanese local government budgets, an FOMC projections key, a faculty assessment study and an upside-down scanned road table. Each row in the scanned table was read from the image. The numeric answers retain printed precision.

## Provenance and limitations

- Each record contains the raw digest, a one-based physical page, a locator and an evidence digest. Text is normalized using NFKC, soft hyphen removal and collapsed whitespace. Each text answer must occur on its cited page. Layout and reading-order line numbers are one-based. Character offsets in normalized reading order are zero-based and end-exclusive. Grid row and column numbers are one-based. Evidence hashes cover the normalized span, line or combination of row and column labels with the cell value.
- For reviewed images the locator identifies a region. The evidence digest is SHA-256 over Poppler's full-page PPM output at a 900-pixel long edge. A pixel digest anchors the page. It cannot verify a transcription by itself. All 22 PDFs without extractable text have an image question. Five further PDFs received visual checks for fragmented or damaged text. Exclude visual records for a text-only comparison.
- The rules obtain statements, labels, abbreviations and references from the original text layer. They also use physical cell boundaries and adjacent labels from the PDF drawings. No engine output, earlier benchmark predictions, external OCR, JATS, or LLM generation enters these rules. Long files have a bounded candidate pool. After 420 candidates the reader skips further candidate generation until the last two pages.
- When an article yields fewer than 30 candidates, the supplemental reader checks its original numbered bibliography, captions and publication history. It records first-author surname and DOI lookups as separate kinds. These test printed reference recovery. They do not establish understanding of the cited work. Previously published numbers are preserved, even when two columns make the physical order nonconsecutive.
- The archive rejects repeated questions and literal answer leakage within a file after normalization. It favors direct prompts, divides selection among pages and question types, and caps each file at 50. Short controls with five or fifteen fields remain short.
- Report masked passages separately because substantial source wording makes lexical retrieval easier. Some generated prompts can inherit text-layer noise or an ambiguous header. Coordinate-encoded synthetic IDs also make some grid probes predictable. Keep synthetic, visual and reviewed subsets distinct when comparing retrieval quality. Presence of an answer span establishes source support only.
