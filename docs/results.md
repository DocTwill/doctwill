# Results against five other readers

DocTwill 0.2.0 and five other readers read the same files: Apache Tika 3.3.1, Xberg 1.5.5, MarkItDown 0.1.10, Docling 2.159.0
and PyMuPDF4LLM 2.2. † marks the two that read the page layout with a model; DocTwill, Tika, Xberg and MarkItDown read by rules.
The rules for every number and claim of this page were fixed before the first held-out score:
[CONDITIONS.md](../benchmarks/claims/CONDITIONS.md).

## Answers to questions

One open model, Qwen3.8 Flash Next run in four bits, answered questions from the first three hits that a search finds in one
reader's text, at most 1,600 characters each, and a fixed program graded the answers. The questions were written and checked
by Claude agents, not by people. *File known*: the search runs in the one file that holds the answer. *Whole index*: in all
files at once. A hit of `ingest()` is one of its search units with the excerpt that it gives for it; the text of `load()` and
of the other readers is cut into windows.

Two sets of files stand side by side:

- **Benchmark files, held out**: files of the benchmark corpus that were not used while DocTwill was developed, chosen by their
  SHA-256, with 591 questions on the five main formats.
- **Newly collected documents**: 200 documents, 40 in each of the five main formats, from makers, languages and programs that
  the corpus does not have, read once after the design was frozen, with 600 questions. Their numbers are computed by the
  same rule as the page of the benchmark files, with 2,000 resamplings for the intervals.

The main number is the mean of the five main formats (PDF, DOCX, PPTX, XLSX, and XLSM by its values, text, tables and
charts), each format counting once. A format counts by the mean over its makers where one maker made more than a fifth of
its files, else by its questions. Beside each value stands its 95 % interval.

| Reader | Benchmark files, file known | Whole index | New documents, file known | Whole index |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 49.7 % (41.6 % to 56.5 %) | 29.5 % (23.7 % to 35.1 %) | 49.9 % (45.6 % to 54.1 %) | 37.0 % (32.9 % to 41.1 %) |
| DocTwill `load()` | 53.7 % (44.6 % to 62.0 %) | 28.6 % (21.3 % to 35.9 %) | 49.2 % (44.9 % to 54.0 %) | 30.6 % (26.8 % to 34.4 %) |
| Apache Tika 3.3.1 | 53.3 % (45.0 % to 60.2 %) | 32.1 % (25.2 % to 38.7 %) | 50.5 % (46.2 % to 55.1 %) | 34.3 % (30.4 % to 38.3 %) |
| Xberg 1.5.5 | 49.8 % (40.3 % to 58.1 %) | 28.0 % (20.5 % to 36.3 %) | 44.2 % (40.0 % to 48.6 %) | 26.4 % (22.8 % to 29.8 %) |
| MarkItDown 0.1.10 | 49.6 % (39.6 % to 58.2 %) | 26.6 % (20.2 % to 33.5 %) | 43.7 % (39.5 % to 48.0 %) | 27.4 % (23.6 % to 30.9 %) |
| Docling 2.159.0 † | 41.3 % (32.1 % to 49.7 %) | 22.3 % (16.2 % to 28.9 %) | 40.4 % (36.2 % to 44.7 %) | 27.5 % (23.8 % to 31.2 %) |
| PyMuPDF4LLM 2.2 †, its PDF share ‡ | 54.4 % (45.2 % to 64.2 %) | 32.5 % (23.7 % to 41.8 %) | 43.3 % | 35.8 % |

‡ PyMuPDF4LLM reads PDF only, so its row gives its share on PDF, not a mean of five formats that it mostly does not read.
On PDF with the file known it answers 54.4 % on the benchmark files, second after Tika's 55.9 %, and 43.3 % on the new
documents, the most of all seven (DocTwill `ingest()` 38.3 %, `load()` 37.5 %).

**DocTwill's `ingest()` and Apache Tika are level in every comparison. `load()`, searched over the whole index, trails Tika on
the newly collected documents** (30.6 % to 34.3 %; paired -3.7 points, interval -6.6 to -1.2). `ingest()` is the call
made for search: use it for retrieval. It is weakest with the file known on PDF, where it answers the fewest of all seven
on the benchmark files (45.7 % against Tika's 55.9 % and `load()`'s 53.1 %), and on DOCX, where it answers fewer than `load()`
(54.6 % against 75.7 % on the benchmark files, too few makers for a claim; 48.3 % against 53.3 % on the new documents). Paired on the same questions, against Tika:

- Benchmark files, file known: `ingest()` -3.5 points (-8.5 to +1.1), `load()` +0.4 points (-3.3 to +4.3).
- Benchmark files, whole index: `ingest()` -2.6 points (-7.2 to +2.0), `load()` -3.5 points (-7.5 to +0.4).
- New documents, file known: `ingest()` -0.6 points (-4.1 to +2.8), `load()` -1.3 points (-4.3 to +1.8).
- New documents, whole index: `ingest()` +2.7 points (-0.5 to +5.7), `load()` -3.7 points (-6.6 to -1.2).

No answer row makes a claim against any reader: by the rules, a claim needs a second grader, and none graded these answers.

### The five formats one by one, benchmark files

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 15 makers | 45.7 | 53.1 | 55.9 | 54.0 | 54.1 | 50.1 | 54.4 |
| DOCX | 7 makers (too few for a claim: 34 questions from 7 makers) | 54.6 | 75.7 | 73.9 | 66.8 | 65.0 | 47.1 | 5.0 |
| PPTX | 4 makers (too few for a claim: 34 questions from 4 makers) | 48.7 | 53.1 | 50.4 | 50.0 | 51.3 | 53.1 | 6.7 |
| XLSX | by question | 65.7 | 55.2 | 55.2 | 55.2 | 55.2 | 35.8 | 4.5 |
| XLSM values | 42 makers | 34.0 | 31.3 | 30.9 | 23.1 | 22.2 | 20.1 | 14.6 |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 15 makers | 36.3 | 36.7 | 38.0 | 35.9 | 36.0 | 33.0 | 32.5 |
| DOCX | 7 makers (too few for a claim: 34 questions from 7 makers) | 39.6 | 53.2 | 60.4 | 53.2 | 49.6 | 31.8 | 5.0 |
| PPTX | 4 makers (too few for a claim: 34 questions from 4 makers) | 22.8 | 22.8 | 18.3 | 24.1 | 19.6 | 24.1 | 6.7 |
| XLSX | by question | 22.4 | 10.4 | 20.9 | 10.4 | 11.9 | 7.5 | 6.0 |
| XLSM values | 42 makers | 26.2 | 19.8 | 22.9 | 16.6 | 16.0 | 15.2 | 14.6 |

### The five formats one by one, new documents

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 120 questions | 38.3 | 37.5 | 40.8 | 36.7 | 37.5 | 36.7 | 43.3 |
| DOCX | 120 questions | 48.3 | 53.3 | 54.2 | 55.8 | 54.2 | 47.5 | 14.2 |
| PPTX | 120 questions | 64.2 | 61.7 | 67.5 | 56.7 | 58.3 | 57.5 | 8.3 |
| XLSX | 120 questions | 44.2 | 37.5 | 40.0 | 37.5 | 39.2 | 35.0 | 11.7 |
| XLSM values | 38 makers | 54.4 | 56.1 | 50.0 | 34.2 | 29.4 | 25.4 | 10.1 |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 120 questions | 35.8 | 30.8 | 35.8 | 32.5 | 33.3 | 32.5 | 35.8 |
| DOCX | 120 questions | 40.0 | 40.0 | 39.2 | 38.3 | 38.3 | 36.7 | 15.8 |
| PPTX | 120 questions | 50.8 | 39.2 | 46.7 | 30.8 | 36.7 | 38.3 | 8.3 |
| XLSX | 120 questions | 28.3 | 20.0 | 22.5 | 16.7 | 16.7 | 15.8 | 11.7 |
| XLSM values | 38 makers | 29.8 | 22.8 | 27.2 | 13.6 | 11.8 | 14.0 | 10.1 |

## Formulas and macros of XLSM workbooks

A block of its own, as the rules say: the questions about formulas, macros, controls, named ranges and steps. Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 41 makers | 11.9 | 8.3 | 12.7 | 5.0 | 4.4 | 7.2 | 2.1 |
| whole index | 41 makers | 8.5 | 4.1 | 7.1 | 4.1 | 2.9 | 3.3 | 2.1 |

## Drawings, DWG and DXF

A feature of DocTwill without a ranking: the other readers read drawings as raw text, where at all. Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 5 makers | 51.5 | 44.9 | 5.5 | 9.5 | 9.5 | 5.5 | 5.5 |
| whole index | 5 makers | 23.0 | 9.1 | 5.5 | 5.5 | 5.5 | 5.5 | 5.5 |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points.

| Format, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, file known | 6 makers (too few: 32 questions from 6 makers) | 71.1 | 74.4 | 87.8 | 78.9 | 74.4 | 74.4 | 17.8 |
| CSV, whole index | 6 makers (too few: 32 questions from 6 makers) | 54.4 | 36.7 | 42.2 | 36.7 | 42.2 | 35.6 | 17.8 |
| DOC, file known | 3 makers (too few: 14 questions from 3 makers) | 80.0 | 56.7 | 56.7 | 53.3 | 3.3 | 70.0 | 3.3 |
| DOC, whole index | 3 makers (too few: 14 questions from 3 makers) | 53.3 | 50.0 | 26.7 | 26.7 | 20.0 | 23.3 | 3.3 |
| EML, file known | 2 makers (too few: 10 questions from 2 makers) | 100.0 | 100.0 | 20.8 | 91.7 | 87.5 | 54.2 | 8.3 |
| EML, whole index | 2 makers (too few: 10 questions from 2 makers) | 91.7 | 91.7 | 20.8 | 54.2 | 33.3 | 33.3 | 8.3 |
| HTML, file known | 2 makers (too few: 16 questions from 2 makers) | 46.4 | 46.4 | 42.9 | 21.4 | 25.0 | 17.9 | 7.1 |
| HTML, whole index | 2 makers (too few: 16 questions from 2 makers) | 35.7 | 39.3 | 35.7 | 14.3 | 14.3 | 14.3 | 7.1 |
| JSON, file known | 7 makers (too few: 24 questions from 7 makers) | 63.8 | 61.4 | 54.3 | 61.4 | 54.3 | 15.5 | 15.5 |
| JSON, whole index | 7 makers (too few: 24 questions from 7 makers) | 31.0 | 27.4 | 20.2 | 36.9 | 22.6 | 15.5 | 15.5 |
| JSONL, file known | 1 maker (too few: 4 questions from 1 maker) | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 0.0 |
| JSONL, whole index | 1 maker (too few: 4 questions from 1 maker) | 75.0 | 50.0 | 50.0 | 50.0 | 50.0 | 0.0 | 0.0 |
| MD, file known | 1 maker (too few: 11 questions from 1 maker) | 90.9 | 72.7 | 81.8 | 72.7 | 72.7 | 72.7 | 9.1 |
| MD, whole index | 1 maker (too few: 11 questions from 1 maker) | 63.6 | 54.5 | 54.5 | 54.5 | 45.5 | 45.5 | 9.1 |
| ODS, file known | 6 makers (too few: 20 questions from 6 makers) | 72.2 | 72.2 | 68.9 | 72.2 | 17.8 | 63.3 | 17.8 |
| ODS, whole index | 6 makers (too few: 20 questions from 6 makers) | 41.1 | 23.3 | 34.4 | 23.3 | 17.8 | 23.3 | 17.8 |
| ODT, file known | 1 maker (too few: 6 questions from 1 maker) | 83.3 | 100.0 | 100.0 | 100.0 | 16.7 | 50.0 | 16.7 |
| ODT, whole index | 1 maker (too few: 6 questions from 1 maker) | 50.0 | 83.3 | 100.0 | 83.3 | 16.7 | 33.3 | 16.7 |
| PPS, file known | 1 maker (too few: 6 questions from 1 maker) | 66.7 | 66.7 | 66.7 | 66.7 | 0.0 | 66.7 | 0.0 |
| PPS, whole index | 1 maker (too few: 6 questions from 1 maker) | 66.7 | 33.3 | 33.3 | 66.7 | 50.0 | 33.3 | 0.0 |
| PPT, file known | 1 maker (too few: 3 questions from 1 maker) | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 | 0.0 |
| PPT, whole index | 1 maker (too few: 3 questions from 1 maker) | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 | 0.0 |
| RTF, file known | 1 maker (too few: 2 questions from 1 maker) | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 | 0.0 | 0.0 |
| RTF, whole index | 1 maker (too few: 2 questions from 1 maker) | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| TXT, file known | 1 maker (too few: 12 questions from 1 maker) | 50.0 | 50.0 | 50.0 | 50.0 | 50.0 | 50.0 | 8.3 |
| TXT, whole index | 1 maker (too few: 12 questions from 1 maker) | 41.7 | 25.0 | 41.7 | 33.3 | 25.0 | 25.0 | 8.3 |
| XHTML, file known | 1 maker (too few: 3 questions from 1 maker) | 66.7 | 33.3 | 33.3 | 0.0 | 33.3 | 33.3 | 0.0 |
| XHTML, whole index | 1 maker (too few: 3 questions from 1 maker) | 0.0 | 33.3 | 33.3 | 0.0 | 33.3 | 33.3 | 0.0 |
| XLS, file known | 9 makers (too few: 42 questions from 9 makers) | 48.1 | 56.2 | 50.0 | 57.4 | 56.2 | 40.1 | 8.6 |
| XLS, whole index | 9 makers (too few: 42 questions from 9 makers) | 22.8 | 24.1 | 25.9 | 16.7 | 15.4 | 8.6 | 8.6 |
| XML, file known | 7 makers (too few: 33 questions from 7 makers) | 64.9 | 64.9 | 66.7 | 62.8 | 64.7 | 11.3 | 11.3 |
| XML, whole index | 7 makers (too few: 33 questions from 7 makers) | 19.8 | 25.0 | 35.0 | 20.3 | 28.7 | 11.3 | 11.3 |

## New public files

Five readers read all 104,049 public files in ten formats, PyMuPDF4LLM the 30,000 PDFs among them. One half
(54,133 files) was also used to find and repair faults before the freeze. The other half (49,916 files) was first
opened for this reading. Files read gave text; a time-out counts only when it came again on a second reading. By half,
the share of files read and the share of the PDF words that a person sees:

| Reader | Files read, first half | Files read, second half | PDF words seen, first half | PDF words seen, second half |
| --- | ---: | ---: | ---: | ---: |
| DocTwill | 99.93 % of 54,133 | 99.94 % of 49,916 | 95.6 % | 95.0 % |
| Apache Tika | 99.46 % of 54,133 | 99.45 % of 49,916 | 97.6 % | 98.3 % |
| Xberg | 95.71 % of 54,133 | 95.10 % of 49,916 | 95.6 % | 96.0 % |
| MarkItDown | 86.79 % of 54,133 | 85.66 % of 49,916 | 76.3 % | 81.5 % |
| Docling † | 90.61 % of 54,133 | 89.60 % of 49,916 | 82.8 % | 85.7 % |
| PyMuPDF4LLM †, PDF only | 97.85 % of 17,001 | 97.85 % of 12,999 | 60.5 % | 63.7 % |

The first half was also used to find faults; the second was first opened for this reading. PDF words are counted on 14,940 and 11,411 PDFs. On the second half DocTwill is not measurably worse against the other readers: file by file the gaps on the two halves cannot be told apart (against Tika, the PDF words per file change by -0.12 points, -0.32 to +0.09), and the larger word-weighted PDF gap on the second half comes mostly from one large PDF on which DocTwill ran out of memory. This was measured before the one repair that came from the second half: a file that took 300 s reads in 0.6 s now, with the same text, and the outputs of the 6,605 benchmark files stayed the same.

Over all files:

| Reader | Files read | Without text | Time-outs | Refused | Not supported | Crashes, memory stops |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill | 103,983 of 104,049 | 66 | 3 | 55 | 7 | 1 |
| Apache Tika | 103,480 of 104,049 | 569 | 0 | 568 | 0 | 1 |
| Xberg | 99,284 of 104,049 | 4,765 | 7 | 254 | 4,497 | 7 |
| MarkItDown | 89,740 of 104,049 | 14,309 | 767 | 1,076 | 12,466 | 0 |
| Docling † | 93,772 of 104,049 | 10,277 | 127 | 850 | 9,268 | 32 |
| PyMuPDF4LLM †, PDF only | 29,356 of 30,000 | 644 | 594 | 50 | 0 | 0 |

Words of a file's own XML that a reader left out without a notice, per 1,000 words:

| Reader | DOCX | PPTX | XLSX | XLSM |
| --- | ---: | ---: | ---: | ---: |
| DocTwill | 0.19 | 0.32 | 0.00072 | 0.0056 |
| Apache Tika | 0.29 | 0.83 | 0.099 | 0.45 |
| Xberg | 4.2 | 3.2 | 1.3 | 8.5 |
| MarkItDown | 4.8 | 14 | 16 | 45 |
| Docling † | 12 | 20 | 17 | 270 |

Of the words that a person sees in a PDF: the share that a reader gives (recall), and the share of its words that a person
sees (precision):

| Reader | Recall | Precision |
| --- | ---: | ---: |
| DocTwill | 95.4 % | 94.8 % |
| Apache Tika | 97.9 % | 89.1 % |
| Xberg | 95.8 % | 94.2 % |
| MarkItDown | 78.5 % | 83.0 % |
| Docling † | 84.0 % | 93.8 % |
| PyMuPDF4LLM †, PDF only | 61.8 % | 95.2 % |

DocTwill leaves out running heads, running feet and page numbers that the file's tags or its pages prove, and lists them in
`metadata["page_furniture"]`; the reference counts such lines on every page. DOC, XLS and PPT come from one public collection.

## Layout of PDF pages: olmOCR-bench

[olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) by Ai2 is a public benchmark that anyone can run: data
revision `54a96a6fb6a2`, scored with [allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`, unchanged,
on all 1,403 pages ([how it was run](../benchmarks/independent/README.md)). No reader used OCR, so scanned pages and
formulas drawn as pictures cannot be read by any of them. The scores are the share of passed tests, with the
scorer's interval for the overall score; they are shown, and no claim rests on them.

| Reader | ArXiv (2,927 tests) | Old scans math (458 tests) | Tables (1,022 tests) | Old scans (526 tests) | Headers & footers (760 tests) | Multi column (884 tests) | Long tiny text (442 tests) | Base (1,394 tests) | Overall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill | 0.0 | 0.0 | 56.0 | 13.3 | 51.7 | 64.0 | 44.3 | 86.9 | 39.5 ± 1.0 |
| Docling † | 0.0 | 0.0 | 64.1 | 13.3 | 92.1 | 71.2 | 52.3 | 86.7 | 47.4 ± 0.9 |
| PyMuPDF4LLM †, PDF only | 0.0 | 0.0 | 60.5 | 13.3 | 38.6 | 66.7 | 33.7 | 87.2 | 37.5 ± 0.9 |
| Xberg | 24.5 | 0.0 | 33.0 | 13.3 | 44.9 | 60.2 | 27.1 | 86.9 | 36.2 ± 1.0 |
| Apache Tika | 0.0 | 0.0 | 0.1 | 13.3 | 42.6 | 58.3 | 47.1 | 87.3 | 31.1 ± 0.9 |
| MarkItDown | 0.0 | 0.0 | 19.9 | 13.3 | 39.1 | 39.3 | 31.2 | 86.8 | 28.7 ± 0.9 |

Where another reader passes more tests than DocTwill: ArXiv, 0.0 against Xberg 24.5; Tables, 56.0 against Docling † 64.1, PyMuPDF4LLM † 60.5; Headers & footers, 51.7 against Docling † 92.1; Multi column, 64.0 against Docling † 71.2, PyMuPDF4LLM † 66.7; Long tiny text, 44.3 against Docling † 52.3, Apache Tika 47.1; Base, 86.9 against PyMuPDF4LLM † 87.2, Apache Tika 87.3. DocTwill gives no formula as LaTeX.

## Speed and memory

Every reader read the same 2,000 public files, drawn by their hash from the half of the new public files that was also
used to find faults (no speed work was done on them), one at a time, on AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB,
nothing else on them): three for the fast readers, four for Docling on every fourth file, two for PyMuPDF4LLM on every
second PDF. For the fast readers a file's time is the median of their three machines; Docling and PyMuPDF4LLM read each file
once, and DocTwill `load()` read the same files beside them on the same machine. Docling and PyMuPDF4LLM
ran on the CPU with their layout models; Docling is made for a GPU and would be quicker with one.

Seconds on the files that both read (the other reader's ÷ DocTwill `load()`'s):

| Reader | PDF | DOCX | PPTX | XLSX | XLSM | All files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 43.9 to 36.0 (1.22) | 4.9 to 2.7 (1.83) | 7.2 to 3.4 (2.10) | 38.0 to 18.7 (2.03) | 30.8 to 7.3 (4.23) | 154.8 to 79.1 (1.96) |
| Apache Tika | 48.5 to 36.0 (1.35) | 8.7 to 2.6 (3.32) | 14.8 to 3.4 (4.42) | 35.8 to 18.7 (1.92) | 23.2 to 7.1 (3.25) | 139.6 to 71.9 (1.94) |
| Xberg | 60.3 to 36.0 (1.68) | 2.7 to 2.7 (1.01) | 1.1 to 3.4 (0.33) | 21.2 to 18.7 (1.14) | 16.5 to 7.3 (2.27) | 110.2 to 72.9 (1.51) |
| MarkItDown | 634.1 to 34.2 (18.54) | 111.5 to 2.7 (42.04) | 13.0 to 3.4 (3.80) | 609.0 to 18.6 (32.72) | 514.0 to 7.2 (71.17) | 1,935.7 to 69.9 (27.68) |
| Docling † | 7,236.8 to 24.2 (299.37) | 343.4 to 2.7 (125.68) | 545.6 to 3.4 (160.66) | 306.1 to 10.8 (28.34) | 563.7 to 7.1 (79.81) | 9,606.6 to 49.9 (192.38) |
| PyMuPDF4LLM †, PDF only | 1,740.2 to 36.4 (47.87) | | | | | 1,740.2 to 36.4 (47.87) |

Each reader over all 2,000 files. Memory is the resident memory of a warm process while it reads a file, including what
it still holds from the files before (median and largest); the first document is counted from the start of the process
to the end of its first file, a five-page PDF:

| Reader | Read | Seconds | Median ms | Peak MiB, median | Peak MiB, max | First document ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill load() | 1,911 | 79.7 | 6.6 | 308 | 1,296 | 63 |
| DocTwill ingest() | 1,910 | 155.4 | 12 | 445 | 2,643 | 152 |
| Tika | 1,779 | 145.6 | 14 | 1,103 | 5,427 | 1,096 |
| Xberg | 1,820 | 111.2 | 7.7 | 1,102 | 1,599 | 224 |
| MarkItDown | 1,651 | 2,620.3 | 116 | 586 | 8,940 | 1,876 |
| Docling †, four machines with a quarter each | 1,709 of 2,000 | 12,669.0 | 876 | 2,872 | 7,937 | 11,540 |

A whole folder of 2,000 files in one call, with the same number of workers (wall seconds, median of the machines):

| Reader | 1 worker | 4 workers | 8 workers |
| --- | ---: | ---: | ---: |
| DocTwill `Loader().batch()` | 80.6 | 31.2 | 30.6 |
| Xberg `extract_batch` | 113.5 | 36.9 | 30.1 |
| Apache Tika batch | 150.7 | 59.7 | 55.7 |

Where DocTwill is slower: PPTX against Xberg (1.1 s to 3.4 s; DocTwill quicker on 12 % of the files); DOCX against Xberg, level (2.7 s to 2.7 s); the folder with 8 workers against Xberg, level. On an ARM machine with the 6,605 benchmark
files, Tika read the PDFs in 144.7 s and `load()` in 165.4 s (1,994 files both read), so the lead on PDF depends on the files and the processor.

