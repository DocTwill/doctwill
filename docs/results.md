# Results against five other readers

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 3.3.1,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg),
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, [Docling](https://github.com/docling-project/docling)
2.159.0 and [PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2. † marks the two that read the page
layout with a model; DocTwill, Tika, Xberg and MarkItDown read by rules. Every number of DocTwill on this page was
measured with 0.3.1; `pip install doctwill` gives 0.3.2, which is being measured in the same way, and its numbers will
replace these. The rules were fixed before the first held-out score
([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md)) and, for the fourth question set and its block on macros, before
any score of that set ([CONDITIONS-030.md](../benchmarks/claims/CONDITIONS-030.md)); every later change is dated there
(two rules were not kept, see [Answers to questions](#answers-to-questions)).

## The README's numbers: PDF and Office files only

The README's tables, each number with the counts behind it. DocTwill `load()` is `doctwill` in the files of the
benchmark, `ingest()` is `doctwill-ingest`. A dash means not measured; PyMuPDF4LLM was run on PDF only.

**Time.** Seconds over the PDF and Office files that every reader read, by format (PDF 481, Word 381, PowerPoint 177,
Excel 284, Excel with macros 133, PDF and Office 1,456 files); PyMuPDF4LLM on the PDF files alone:

| Seconds | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **27.8 s** | 33.4 s | 28.0 s | 39.8 s | 550.5 s | 7,814 s | 1,218 s |
| Word | **2.8 s** | 5.0 s | 9.6 s | **2.8 s** | 113.5 s | 333.8 s | – |
| PowerPoint | 3.7 s | 7.5 s | 15.9 s | **1.2 s** | 13.8 s | 556.0 s | – |
| Excel | **10.6 s** | 23.5 s | 23.3 s | 17.9 s | 347.9 s | 299.7 s | – |
| Excel with macros | **6.8 s** | 30.0 s | 23.5 s | 16.0 s | 477.5 s | 557.8 s | – |
| PDF and Office | **51.6 s** | 99.4 s | 100.2 s | 77.6 s | 1,503 s | 9,561 s | – |

Docling and PyMuPDF4LLM ran on machines of their own: the README sets them against the time of `load()` on those
machines, so their multiples there are not these seconds divided by those of `load()` here.

Median time of a file:

| Median ms | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **18.4 ms** | 22.5 ms | 19.2 ms | 26.3 ms | 354.5 ms | 3,607.4 ms | 713.4 ms |
| Word | **3.7 ms** | 5.7 ms | 12.1 ms | 4.2 ms | 98.9 ms | 84.8 ms | – |
| PowerPoint | 8.7 ms | 23.0 ms | 46.3 ms | **4.4 ms** | 38.2 ms | 569.9 ms | – |
| Excel | **2.1 ms** | 4.3 ms | 7.5 ms | 5.9 ms | 57.0 ms | 43.0 ms | – |
| Excel with macros | **12.9 ms** | 35.5 ms | 47.5 ms | 34.8 ms | 534.5 ms | 423.8 ms | – |
| PDF and Office | **7.4 ms** | 12.3 ms | 16.9 ms | 8.5 ms | 137.3 ms | 647.8 ms | – |

**Memory.** Resident memory of a warm process while it reads a file, on the PDF and Office files that every reader read,
median and largest, in MiB:

| Memory MiB | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **295** | 421 | 951 | 1,053 | 626 | 3,321 | 777 |
| Word | **292** | 418 | 951 | 1,053 | 496 | 3,179 | – |
| PowerPoint | **302** | 443 | 953 | 1,053 | 660 | 3,154 | – |
| Excel | **283** | 417 | 945 | 1,053 | 627 | 3,114 | – |
| Excel with macros | **309** | 435 | 952 | 1,053 | 565 | 3,175 | – |
| PDF and Office | **294** | 423 | 951 | 1,053 | 565 | 3,201 | – |

| Largest MiB | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **1,180** | 1,234 | 3,375 | 1,239 | 8,763 | 5,858 | 1,659 |
| Word | **1,174** | 1,500 | 3,375 | 1,232 | 8,764 | 4,226 | – |
| PowerPoint | **730** | 1,270 | 3,364 | 1,231 | 8,550 | 4,126 | – |
| Excel | **755** | 1,657 | 3,364 | 1,231 | 8,567 | 7,604 | – |
| Excel with macros | **755** | 1,229 | 3,375 | 1,231 | 2,730 | 7,037 | – |
| PDF and Office | **1,180** | 1,657 | 3,375 | 1,239 | 8,764 | 7,604 | – |

**Files that failed** (an error, a time-out, a crash or a memory stop), of the 81,852 PDF and Office files of the
104,049 new public files (30,000 PDFs for PyMuPDF4LLM; 595 of its 645 are time-outs). A file that a reader finished
without finding text, such as a scan without OCR, is not counted here:

| Failed | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **30** | 31 | 43 | 41 | 240 | 130 | 645 |
| Word | **1** | **1** | 40 | 76 | 51 | 79 | – |
| PowerPoint | 8 | 10 | 9 | **5** | 34 | 35 | – |
| Excel | 4 | **3** | 5 | 29 | 349 | 295 | – |
| Excel with macros | **6** | 12 | 9 | 40 | 406 | 185 | – |
| PDF and Office | **49** | 57 | 106 | 191 | 1,080 | 724 | 645 |
| Per 10,000 PDF and Office files | **6** | 7 | 13 | 23 | 132 | 88 | 215 |

**Gave none of the visible words:** of the 73,056 PDF and Office files in which a person sees words, the files for which
a reader gave none of them, whether it failed or finished (26,351 PDFs for PyMuPDF4LLM). With OCR off, a scan gives no
text in any reader:

| Gave none | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 103 | 104 | **67** | 91 | 265 | 415 | 646 |
| Word | **0** | **0** | 4 | 21 | 29 | 26 | – |
| PowerPoint | **1** | 3 | 3 | 9 | 36 | 34 | – |
| Excel | **1** | **1** | 2 | 24 | 278 | 246 | – |
| Excel with macros | **2** | 3 | 9 | 38 | 231 | 149 | – |
| PDF and Office | 107 | 111 | **85** | 183 | 839 | 870 | 646 |
| Per 10,000 PDF and Office files | 15 | 15 | **12** | 25 | 115 | 119 | 245 |

**Words found** (recall) and **words that are really there** (precision), counted on the 73,056 PDF and Office files of
the new public files in which a person sees words (PDF 26,351, Word 19,818, PowerPoint 9,189, Excel 11,781, Excel with
macros 5,917). `ingest()` is scored on the text it reads from the file: each passage's own content once, without the
headings and column names that it repeats around a hit, the cell addresses it writes before table cells, the formulas,
macros and input rules it writes in words, or the overview of a workbook.

Words found, average over the files:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 96.6 % | 96.5 % | **98.0 %** | 96.2 % | 95.3 % | 91.1 % | 95.1 % |
| Word | **100.0 %** | 99.9 % | 99.9 % | 98.0 % | 98.2 % | 97.8 % | – |
| PowerPoint | **99.8 %** | 99.3 % | 99.6 % | 99.1 % | 97.2 % | 96.0 % | – |
| Excel | **99.5 %** | 99.2 % | 99.2 % | 92.6 % | 92.4 % | 94.1 % | – |
| Excel with macros | **98.5 %** | 97.6 % | 98.2 % | 90.4 % | 89.7 % | 93.1 % | – |

Words that are really there, average over the files for which the reader gave words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **96.8 %** | 96.1 % | 93.2 % | 96.4 % | 93.9 % | 96.4 % | 96.0 % |
| Word | **99.7 %** | 99.0 % | 97.4 % | 97.8 % | 97.5 % | 93.2 % | – |
| PowerPoint | 98.4 % | 97.8 % | 84.7 % | 87.1 % | 86.5 % | **98.6 %** | – |
| Excel | **93.8 %** | 88.7 % | 87.7 % | 87.2 % | 66.8 % | 75.1 % | – |
| Excel with macros | **89.5 %** | 80.9 % | 62.0 % | 62.9 % | 33.9 % | 53.9 % | – |

Counted over all words together, a few very large files decide the result; most of all where a reader cuts the largest
workbooks short or does not read them, and in PowerPoint, where Tika with its default settings also prints slide
masters. Words found, over all words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 95.8 % | 95.8 % | **97.9 %** | 95.8 % | 79.2 % | 84.0 % | 61.7 % |
| Word | **100.0 %** | 99.9 % | 99.9 % | 98.9 % | 97.8 % | 97.9 % | – |
| PowerPoint | **99.7 %** | 99.2 % | 99.6 % | 99.4 % | 97.5 % | 96.5 % | – |
| Excel | **99.8 %** | 99.7 % | 98.9 % | 21.7 % | 29.4 % | 50.9 % | – |
| Excel with macros | **97.0 %** | 96.1 % | 80.7 % | 28.9 % | 32.6 % | 55.0 % | – |

Words that are really there, over all words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 94.9 % | 94.3 % | 89.1 % | 94.2 % | 83.0 % | 93.8 % | **95.1 %** |
| Word | **99.5 %** | 98.9 % | 97.8 % | 96.5 % | 98.5 % | 82.2 % | – |
| PowerPoint | 97.0 % | 96.5 % | 28.6 % | 90.3 % | 90.5 % | **97.2 %** | – |
| Excel | **98.6 %** | 91.7 % | 89.7 % | 89.1 % | 73.1 % | 86.8 % | – |
| Excel with macros | **86.9 %** | 82.8 % | 49.6 % | 51.8 % | 26.7 % | 44.2 % | – |

**Right answers**, the questions of all question sets together whose answer is in their file, plain shares, each format
once in the average. Searching all files:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF, 575 questions | 32.0 % | 31.8 % | 34.3 % | 31.5 % | 32.0 % | 31.1 % | 33.9 % |
| Word, 395 questions | 49.6 % | 46.1 % | 50.9 % | 49.4 % | 46.8 % | 43.8 % | – |
| PowerPoint, 420 questions | 38.8 % | 47.6 % | 43.3 % | 31.7 % | 37.1 % | 38.3 % | – |
| Excel, 468 questions | 23.7 % | 29.5 % | 21.6 % | 23.1 % | 12.2 % | 15.6 % | – |
| Excel with macros, 597 questions | 18.9 % | 23.3 % | 17.6 % | 16.6 % | 2.7 % | 11.1 % | – |
| Average | 32.6 % | 35.7 % | 33.5 % | 30.4 % | 26.2 % | 28.0 % | – |

Given the right file:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF, 575 questions | 43.5 % | 41.4 % | 47.5 % | 44.2 % | 42.6 % | 40.9 % | 46.6 % |
| Word, 395 questions | 65.6 % | 61.3 % | 66.1 % | 65.8 % | 66.6 % | 57.7 % | – |
| PowerPoint, 420 questions | 62.9 % | 61.9 % | 67.4 % | 60.7 % | 62.6 % | 59.5 % | – |
| Excel, 468 questions | 53.6 % | 56.2 % | 54.9 % | 53.0 % | 47.6 % | 34.2 % | – |
| Excel with macros, 597 questions | 44.7 % | 42.5 % | 40.9 % | 36.5 % | 21.6 % | 21.9 % | – |
| Average | 54.1 % | 52.7 % | 55.3 % | 52.0 % | 48.2 % | 42.8 % | – |

**Layout of PDF pages** (olmOCR-bench; how it was run under [Layout of PDF pages](#layout-of-pdf-pages-olmocr-bench)).
olmOCR-bench scores the text of a PDF page, which is what `load()` gives; `ingest()`, which gives passages for search,
was not run on it:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| olmOCR-bench, overall | 39.7 | – | 31.1 | 36.2 | 28.7 | **47.4** | 37.5 |

### Each set on its own

The mean of the five formats, each format once, on the questions whose answer is in their file, and the difference to
Tika in points, paired by question, with its 95 % interval. Each set carries a label that says how development touched
it:

- **New public files, second draw**: blind: written by two AI sessions that have not worked on the reader; every repair
  was written before any answer was graded. Its answers have been graded twice with this version, the second time after
  the change of method.
- **New public files, first draw**: not blind: its scores were known while later work was done.
- **Benchmark files, held out**: not blind: held out from development by their hash, but its scores were known and chose
  part of the work.
- **Newly collected documents**: seen during development: files of it were opened, faults found in them were repaired,
  and its scores chose part of the work.

Searching all files:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| New public files, second draw (blind) | 705 | 39.3 % | 40.4 % | 38.9 % | +0.4 (−2.2 to +3.2) | +1.5 (−2.4 to +5.6) |
| New public files, first draw | 675 | 39.5 % | 44.7 % | 41.8 % | −2.3 (−5.2 to +0.7) | +2.9 (−1.4 to +7.3) |
| Benchmark files, held out | 535 | 25.2 % | 24.3 % | 26.2 % | −0.9 (−4.5 to +2.8) | −1.9 (−7.0 to +3.4) |
| Newly collected documents | 540 | 25.4 % | 30.0 % | 26.6 % | −1.2 (−3.6 to +1.4) | +3.4 (−0.04 to +6.8) |

Given the right file:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| New public files, second draw (blind) | 705 | 62.3 % | 58.8 % | 64.0 % | −1.6 (−4.6 to +1.4) | −5.2 (−9.0 to −1.4) |
| New public files, first draw | 675 | 63.8 % | 61.5 % | 65.7 % | −1.9 (−5.1 to +1.2) | −4.1 (−8.5 to −0.1) |
| Benchmark files, held out | 535 | 50.5 % | 46.2 % | 49.4 % | +1.1 (−2.7 to +5.2) | −3.1 (−8.4 to +2.0) |
| Newly collected documents | 540 | 43.8 % | 44.5 % | 45.0 % | −1.1 (−4.1 to +1.9) | −0.5 (−4.3 to +3.3) |

**Formulas and macros of workbooks**, the blind set's own block: 120 questions from 53 makers, with Tika as installed
and Tika with its extraction of macros switched on. `ingest()` minus Tika as installed: +11.2 (+5.2 to +17.9) given the
right file, +6.3 (+0.9 to +12.6) searching all files; minus Tika with macros on, given the right file: −7.2 (−18.3 to
+4.7). No second judge graded these answers, so we claim no advantage from the lead over Tika as installed.

| Scope | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on |
| --- | ---: | ---: | ---: | ---: |
| Given the right file | 5.2 % | 12.1 % | 0.9 % | 19.3 % |
| Searching all files | 0.5 % | 7.2 % | 0.9 % | – |

## Answers to questions

One open model, Qwen3.8 Flash Next run in four bits, answered questions from the first three hits that a search finds in
one reader's text, at most 1,600 characters each, and a fixed program graded the answers. The questions were written and
checked by Claude agents, not by people. *File known* (given the right file): the search runs in the one file that holds
the answer. *Whole index* (searching all files): in all files at once. A hit of `ingest()` is one of its search units
with the excerpt that it gives for it; the text of `load()` and of the other readers is cut into windows of 256 words.
The search sees each window without the marks that are not words (the rules of a table and the bars between its cells,
the asterisks of bold text, quotation marks, brackets, braces and backticks), the same for every reader that is cut into
windows; the answering model gets the window as the reader wrote it. `ingest()`'s search units are left as they are. We
broke two rules. The newly collected documents were to be graded once; files of them were opened after the first time,
and they have been graded 7 times. And on 21 December, after this version had been scored, we changed three things
together, for every reader alike: the search no longer sees marks that are not words, the grader recognises refusals in
more languages, and the main number counts only questions that the file answers. These changes turned two results:
searching all files, the text of `load()` moved from behind Tika beyond the measuring error to within it; given the
right file, Tika's lead over `ingest()` on the first draw of the new public files moved from within the error to beyond
it.

### How often each set was read

Four sets of files stand side by side, the blind one first. Each carries a label that says how development touched it
([CONDITIONS-030.md](../benchmarks/claims/CONDITIONS-030.md), rule 7):

- **New public files, second draw** (1,120 questions on 410 files, 120 of them in the block on formulas and macros of
  workbooks; 705 with an answer in their file in the mean of the five main formats, on 300 files): blind: written by two
  AI sessions that have not worked on the reader; every repair was written before any answer was graded. Its answers
  have been graded twice with this version, the second time after the change of method.
- **New public files, first draw** (994 questions on 395 files; 675 with an answer in their file in the mean of the five
  main formats, on 298 files): not blind: its scores were known while later work was done.
- **Benchmark files, held out** (files of the benchmark corpus held out by their SHA-256; 535 questions with an answer
  in their file in the mean of the five main formats, on 193 files): not blind: held out from development by their hash,
  but its scores were known and chose part of the work.
- **Newly collected documents** (200 documents, 40 in each of the five main formats, from makers, languages and programs
  that the corpus does not have; 540 questions with an answer in their file in the mean of the five formats): seen
  during development: files of it were opened, faults found in them were repaired, and its scores chose part of the
  work. After its first reading the files that lost words were opened, and three faults of their PDFs were repaired by
  general rules with made-up tests: Arabic written backwards, the accented letters of bitmap fonts left out, and the
  text of placed graphics left out.

How often the answers of each set have been graded in this test, earlier versions included: the second draw 3 times, the
first draw 5, the held-out benchmark files 7 and the newly collected documents 7.

Every set is computed by the same rule, with 2,000 resamplings of each format's files for the intervals. The main number
is the mean of the five main formats (PDF, DOCX, PPTX, XLSX, and XLSM by its values, text, tables and charts), each
format counting once. A format counts by the mean over its makers where one maker made more than a fifth of its files,
and the XLSM values always do; else by its questions. Beside each value stands its 95 % interval.

**File known**

| Reader | New public files, second draw (blind) | New public files, first draw | Benchmark files, held out | Newly collected documents |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 58.8 % (54.4 % to 63.0 %) | 61.5 % (57.2 % to 65.9 %) | 46.2 % (38.1 % to 53.1 %) | 44.5 % (39.9 % to 49.2 %) |
| DocTwill `load()` | 62.3 % (57.8 % to 66.7 %) | 63.8 % (59.4 % to 68.2 %) | 50.5 % (41.3 % to 58.9 %) | 43.8 % (39.2 % to 48.9 %) |
| Apache Tika 3.3.1 | 64.0 % (59.7 % to 68.2 %) | 65.7 % (61.3 % to 70.2 %) | 49.4 % (41.3 % to 56.2 %) | 45.0 % (40.3 % to 49.8 %) |
| Xberg 1.5.5 | 59.7 % (55.0 % to 64.0 %) | 61.8 % (57.4 % to 66.5 %) | 47.3 % (37.6 % to 55.9 %) | 42.1 % (37.3 % to 47.3 %) |
| MarkItDown 0.1.10 | 56.7 % (52.1 % to 61.4 %) | 54.7 % (50.4 % to 58.9 %) | 45.3 % (35.5 % to 54.1 %) | 37.9 % (33.5 % to 42.3 %) |
| Docling 2.159.0 † | 46.7 % (42.7 % to 51.0 %) | 50.6 % (46.5 % to 54.9 %) | 38.7 % (29.7 % to 47.0 %) | 36.8 % (32.3 % to 41.5 %) |
| PyMuPDF4LLM 2.2 †, its PDF share ‡ | 48.6 % | 63.0 % | 50.6 % | 43.9 % |

**Whole index**

| Reader | New public files, second draw (blind) | New public files, first draw | Benchmark files, held out | Newly collected documents |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 40.4 % (36.1 % to 44.5 %) | 44.7 % (40.1 % to 49.1 %) | 24.3 % (18.5 % to 30.0 %) | 30.0 % (25.7 % to 34.1 %) |
| DocTwill `load()` | 39.3 % (34.9 % to 43.5 %) | 39.5 % (35.4 % to 43.8 %) | 25.2 % (17.8 % to 33.1 %) | 25.4 % (21.3 % to 29.7 %) |
| Apache Tika 3.3.1 | 38.9 % (34.7 % to 43.0 %) | 41.8 % (37.3 % to 46.2 %) | 26.2 % (19.5 % to 32.4 %) | 26.6 % (22.7 % to 30.7 %) |
| Xberg 1.5.5 | 36.0 % (31.6 % to 40.4 %) | 38.1 % (33.6 % to 42.5 %) | 24.5 % (17.4 % to 32.2 %) | 23.3 % (19.4 % to 27.4 %) |
| MarkItDown 0.1.10 | 29.1 % (25.3 % to 33.0 %) | 30.7 % (27.0 % to 34.3 %) | 23.1 % (15.9 % to 30.7 %) | 22.3 % (18.7 % to 26.1 %) |
| Docling 2.159.0 † | 31.0 % (27.0 % to 34.9 %) | 34.9 % (30.9 % to 39.0 %) | 20.9 % (14.8 % to 27.6 %) | 23.5 % (19.8 % to 27.5 %) |
| PyMuPDF4LLM 2.2 †, its PDF share ‡ | 34.1 % | 51.1 % | 27.7 % | 33.3 % |

‡ We ran PyMuPDF4LLM on PDF, the format it is made for, so its row gives its share on PDF, not a mean of five formats.

### Questions without an answer in the file

These questions are not in the main number. For each reader: how often its answer rightly said that the file does not
hold the answer, and in brackets how often it gave an answer all the same. A reader whose search found no passage for
the question gets neither, so the two need not add up to 100 % ([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md), 21
December). PyMuPDF4LLM, which we ran on PDF only, is left out: most of these questions are about other formats.

**File known**

| Reader | New public files, second draw (blind), 52 questions | New public files, first draw, 69 questions | Benchmark files, held out, 56 questions | Newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 98.1 % (0.0 %) | 97.1 % (2.9 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| DocTwill `load()` | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| Apache Tika 3.3.1 | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (1.8 %) | 98.3 % (1.7 %) |
| Xberg 1.5.5 | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown 0.1.10 | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 98.2 % (0.0 %) | 96.6 % (3.4 %) |
| Docling 2.159.0 † | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 91.1 % (1.8 %) | 91.5 % (3.4 %) |

**Whole index**

| Reader | New public files, second draw (blind), 52 questions | New public files, first draw, 69 questions | Benchmark files, held out, 56 questions | Newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| DocTwill `load()` | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Apache Tika 3.3.1 | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Xberg 1.5.5 | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown 0.1.10 | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 98.3 % (1.7 %) |
| Docling 2.159.0 † | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 100.0 % (0.0 %) | 96.6 % (3.4 %) |

Given the right file, Tika answers more questions right than `ingest()`: on the blind set by 5.2 points and on the other
set from the new public files by 4.1, beyond the measuring error, and by less in the other two sets, within it;
searching all files, `ingest()` is level with Tika. The differences to Tika, paired by question, stand under [Each set
on its own](#each-set-on-its-own). No answer row makes a claim against any reader: by the rules, a claim needs a second
grader, and none graded these answers.

### The five formats one by one, new public files, second draw

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 138 questions | 45.7 | 49.3 | 55.8 | 50.7 | 49.3 | 42.0 | 48.6 |
| DOCX | 143 questions | 68.5 | 72.7 | 74.8 | 72.7 | 75.5 | 63.6 | – |
| PPTX | 147 questions | 59.9 | 65.3 | 68.7 | 66.0 | 66.0 | 59.9 | – |
| XLSX | 145 questions | 64.8 | 64.1 | 63.4 | 60.7 | 56.6 | 41.4 | – |
| XLSM values | 55 makers, 132 questions | 54.9 | 60.3 | 57.0 | 48.2 | 36.1 | 26.6 | – |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 138 questions | 34.1 | 38.4 | 39.9 | 35.5 | 34.1 | 31.2 | 34.1 |
| DOCX | 143 questions | 49.7 | 53.8 | 54.5 | 53.8 | 51.7 | 46.9 | – |
| PPTX | 147 questions | 49.0 | 46.3 | 45.6 | 34.7 | 38.8 | 39.5 | – |
| XLSX | 145 questions | 39.3 | 33.8 | 30.3 | 30.3 | 16.6 | 22.8 | – |
| XLSM values | 55 makers, 132 questions | 29.9 | 24.2 | 24.2 | 25.6 | 4.6 | 14.5 | – |

### The five formats one by one, new public files, first draw

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 135 questions | 54.8 | 60.7 | 63.7 | 60.0 | 57.8 | 57.8 | 63.0 |
| DOCX | 117 questions | 71.8 | 72.6 | 71.8 | 70.9 | 70.9 | 64.1 | – |
| PPTX | 132 questions | 66.7 | 65.2 | 71.2 | 62.1 | 66.7 | 63.6 | – |
| XLSX | 153 questions | 57.5 | 58.8 | 62.7 | 60.1 | 49.7 | 31.4 | – |
| XLSM values | 58 makers, 138 questions | 56.9 | 61.5 | 58.9 | 56.0 | 28.4 | 36.2 | – |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 135 questions | 43.7 | 43.0 | 48.1 | 43.0 | 47.4 | 44.4 | 51.1 |
| DOCX | 117 questions | 57.3 | 62.4 | 63.2 | 58.1 | 54.7 | 53.0 | – |
| PPTX | 132 questions | 53.0 | 37.1 | 48.5 | 35.6 | 43.9 | 43.2 | – |
| XLSX | 153 questions | 31.4 | 22.2 | 20.9 | 22.9 | 5.2 | 12.4 | – |
| XLSM values | 58 makers, 138 questions | 37.9 | 32.8 | 28.2 | 31.0 | 2.3 | 21.6 | – |

### The five formats one by one, benchmark files, held out

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 15 makers, 188 questions | 42.6 | 48.8 | 49.6 | 49.9 | 47.0 | 46.4 | 50.6 |
| DOCX | 7 makers, 32 questions | 53.0 | 75.4 | 73.6 | 66.5 | 64.7 | 45.6 | – |
| PPTX | 4 makers, 31 questions | 46.0 | 51.0 | 48.1 | 47.5 | 48.5 | 50.6 | – |
| XLSX | 64 questions | 65.6 | 56.2 | 54.7 | 57.8 | 56.2 | 39.1 | – |
| XLSM values | 42 makers, 220 questions | 24.0 | 20.9 | 20.9 | 14.9 | 9.9 | 11.7 | – |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 15 makers, 188 questions | 31.9 | 28.5 | 30.1 | 28.8 | 28.7 | 29.1 | 27.7 |
| DOCX | 7 makers, 32 questions | 36.3 | 50.2 | 58.5 | 50.2 | 51.4 | 35.9 | – |
| PPTX | 4 makers, 31 questions | 17.6 | 18.5 | 13.4 | 16.4 | 16.4 | 19.5 | – |
| XLSX | 64 questions | 20.3 | 20.3 | 18.8 | 21.9 | 17.2 | 17.2 | – |
| XLSM values | 42 makers, 220 questions | 15.4 | 8.7 | 10.1 | 5.4 | 2.0 | 2.6 | – |

### The five formats one by one, newly collected documents

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 114 questions | 35.1 | 33.3 | 37.7 | 34.2 | 34.2 | 35.1 | 43.9 |
| DOCX | 103 questions | 40.8 | 45.6 | 46.6 | 49.5 | 49.5 | 43.7 | – |
| PPTX | 110 questions | 61.8 | 59.1 | 64.5 | 54.5 | 56.4 | 55.5 | – |
| XLSX | 106 questions | 36.8 | 30.2 | 32.1 | 29.2 | 27.4 | 25.5 | – |
| XLSM values | 38 makers, 107 questions | 48.0 | 51.0 | 43.9 | 43.0 | 21.9 | 24.1 | – |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 114 questions | 31.6 | 28.1 | 31.6 | 28.1 | 31.6 | 28.9 | 33.3 |
| DOCX | 103 questions | 31.1 | 29.1 | 30.1 | 32.0 | 30.1 | 30.1 | – |
| PPTX | 110 questions | 47.3 | 36.4 | 41.8 | 27.3 | 32.7 | 36.4 | – |
| XLSX | 106 questions | 18.9 | 14.2 | 12.3 | 14.2 | 13.2 | 9.4 | – |
| XLSM values | 38 makers, 107 questions | 21.2 | 19.4 | 17.2 | 14.9 | 3.9 | 12.7 | – |

### DOC, XLS and PPT of the new public files

Each format on its own, not in the mean, counted by its questions:

| Format, set, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DOC, second draw, file known | 43 questions | 55.8 | 62.8 | 60.5 | 58.1 | 0.0 | 44.2 | – |
| DOC, second draw, whole index | 43 questions | 44.2 | 41.9 | 44.2 | 34.9 | 0.0 | 27.9 | – |
| DOC, first draw, file known | 46 questions | 69.6 | 73.9 | 76.1 | 71.7 | 0.0 | 60.9 | – |
| DOC, first draw, whole index | 46 questions | 45.7 | 52.2 | 54.3 | 50.0 | 0.0 | 43.5 | – |
| XLS, second draw, file known | 43 questions | 58.1 | 69.8 | 76.7 | 65.1 | 51.2 | 34.9 | – |
| XLS, second draw, whole index | 43 questions | 34.9 | 27.9 | 30.2 | 25.6 | 7.0 | 16.3 | – |
| XLS, first draw, file known | 43 questions | 53.5 | 69.8 | 72.1 | 69.8 | 62.8 | 32.6 | – |
| XLS, first draw, whole index | 43 questions | 25.6 | 11.6 | 9.3 | 16.3 | 4.7 | 7.0 | – |
| PPT, second draw, file known | 46 questions | 63.0 | 65.2 | 67.4 | 69.6 | 0.0 | 63.0 | – |
| PPT, second draw, whole index | 46 questions | 56.5 | 45.7 | 43.5 | 47.8 | 0.0 | 43.5 | – |
| PPT, first draw, file known | 48 questions | 79.2 | 79.2 | 83.3 | 83.3 | 0.0 | 85.4 | – |
| PPT, first draw, whole index | 48 questions | 62.5 | 41.7 | 50.0 | 43.8 | 0.0 | 45.8 | – |

0.0 also stands where a reader does not support the format: MarkItDown reads no DOC and no PPT.

### Questions without text, new public files

With the file known, how many questions a reader had no text for: it gave no text for the question's file, so there was
no passage to send.

| Reader | New public files, second draw | New public files, first draw |
| --- | ---: | ---: |
| DocTwill `ingest()` | 37 | 11 |
| DocTwill `load()` | 37 | 13 |
| Apache Tika 3.3.1 | 111 | 65 |
| Xberg 1.5.5 | 89 | 71 |
| MarkItDown 0.1.10 | 221 | 204 |
| Docling 2.159.0 † | 162 | 120 |
| PyMuPDF4LLM 2.2 †, PDF only | 1,006 | 856 |

## Formulas and macros of XLSM workbooks

A block of its own, as the rules say: the questions about formulas, macros, controls, named ranges and steps. The blind
set's block, with Tika's extraction of macros switched on beside it, stands under [Each set on its
own](#each-set-on-its-own). Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 41 makers, 118 questions | 9.9 | 10.9 | 10.9 | 5.4 | 2.3 | 6.4 | – |
| whole index | 41 makers, 118 questions | 6.4 | 3.3 | 5.1 | 2.4 | 0.8 | 3.7 | – |

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures of the held-out workbooks, and `ingest()` names 253.

## Drawings, DWG and DXF

A feature of DocTwill without a ranking: the other readers read drawings as raw text, where at all. Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 5 makers, 154 questions | 48.9 | 41.3 | 0.0 | 4.0 | 4.0 | 0.0 | – |
| whole index | 5 makers, 154 questions | 18.3 | 4.2 | 0.0 | 0.0 | 0.0 | 0.0 | – |

New public files, each format on its own and counted by its questions:

| Format, set, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DWG, second draw, file known | 41 questions | 68.3 | 58.5 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DWG, second draw, whole index | 41 questions | 29.3 | 9.8 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DWG, first draw, file known | 51 questions | 72.5 | 62.7 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DWG, first draw, whole index | 51 questions | 51.0 | 11.8 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DXF, second draw, file known | 38 questions | 47.4 | 50.0 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DXF, second draw, whole index | 38 questions | 21.1 | 5.3 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| DXF, first draw, file known | 27 questions | 66.7 | 51.9 | 0.0 | 7.4 | 7.4 | 0.0 | – |
| DXF, first draw, whole index | 27 questions | 37.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | – |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points.

| Format, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, file known | 6 makers, 26 questions | 66.7 | 75.0 | 83.3 | 83.3 | 75.0 | 75.0 | – |
| CSV, whole index | 6 makers, 26 questions | 44.4 | 26.4 | 29.2 | 30.6 | 31.9 | 30.6 | – |
| DOC, file known | 3 makers, 13 questions | 79.6 | 75.9 | 55.6 | 72.2 | 0.0 | 85.2 | – |
| DOC, whole index | 3 makers, 13 questions | 51.9 | 31.5 | 27.8 | 27.8 | 0.0 | 24.1 | – |
| EML, file known | 2 makers, 9 questions | 100.0 | 100.0 | 12.5 | 90.0 | 87.5 | 47.5 | – |
| EML, whole index | 2 makers, 9 questions | 90.0 | 70.0 | 12.5 | 47.5 | 25.0 | 25.0 | – |
| HTML, file known | 2 makers, 14 questions | 41.7 | 41.7 | 37.5 | 41.7 | 50.0 | 37.5 | – |
| HTML, whole index | 2 makers, 14 questions | 29.2 | 29.2 | 29.2 | 29.2 | 29.2 | 33.3 | – |
| JSON, file known | 7 makers, 21 questions | 59.0 | 56.7 | 49.5 | 56.7 | 49.5 | 0.0 | – |
| JSON, whole index | 7 makers, 21 questions | 16.7 | 23.8 | 7.1 | 23.8 | 7.1 | 0.0 | – |
| JSONL, file known | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | – |
| JSONL, whole index | 1 maker, 4 questions | 75.0 | 75.0 | 75.0 | 50.0 | 75.0 | 0.0 | – |
| MD, file known | 1 maker, 10 questions | 90.0 | 70.0 | 80.0 | 70.0 | 70.0 | 80.0 | – |
| MD, whole index | 1 maker, 10 questions | 60.0 | 60.0 | 60.0 | 50.0 | 60.0 | 70.0 | – |
| ODS, file known | 6 makers, 16 questions | 69.4 | 69.4 | 66.7 | 69.4 | 0.0 | 66.7 | – |
| ODS, whole index | 6 makers, 16 questions | 30.6 | 33.3 | 22.2 | 33.3 | 0.0 | 22.2 | – |
| ODT, file known | 1 maker, 5 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 40.0 | – |
| ODT, whole index | 1 maker, 5 questions | 60.0 | 100.0 | 100.0 | 100.0 | 0.0 | 40.0 | – |
| PPS, file known | 1 maker, 6 questions | 66.7 | 66.7 | 66.7 | 66.7 | 0.0 | 66.7 | – |
| PPS, whole index | 1 maker, 6 questions | 66.7 | 33.3 | 33.3 | 66.7 | 50.0 | 33.3 | – |
| PPT, file known | 1 maker, 3 questions | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 | – |
| PPT, whole index | 1 maker, 3 questions | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 | – |
| RTF, file known | 1 maker, 2 questions | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 | 0.0 | – |
| RTF, whole index | 1 maker, 2 questions | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | – |
| TXT, file known | 1 maker, 11 questions | 45.5 | 45.5 | 45.5 | 45.5 | 45.5 | 45.5 | – |
| TXT, whole index | 1 maker, 11 questions | 36.4 | 18.2 | 36.4 | 27.3 | 18.2 | 18.2 | – |
| XHTML, file known | 1 maker, 3 questions | 66.7 | 33.3 | 33.3 | 0.0 | 33.3 | 33.3 | – |
| XHTML, whole index | 1 maker, 3 questions | 0.0 | 33.3 | 33.3 | 0.0 | 33.3 | 33.3 | – |
| XLS, file known | 9 makers, 38 questions | 46.5 | 54.4 | 46.5 | 54.4 | 55.7 | 36.3 | – |
| XLS, whole index | 9 makers, 38 questions | 16.7 | 17.6 | 17.6 | 21.3 | 17.6 | 11.1 | – |
| XML, file known | 7 makers, 29 questions | 60.7 | 60.7 | 64.3 | 58.3 | 60.7 | 0.0 | – |
| XML, whole index | 7 makers, 29 questions | 10.7 | 16.7 | 23.8 | 4.8 | 14.3 | 0.0 | – |

## New public files

DocTwill, with `load()` and with `ingest()`, and the other readers read all 104,049 public files in ten formats,
PyMuPDF4LLM the 30,000 PDFs among them. One half (54,133 files) was also used to find and repair faults during
development. The other half (49,916 files) was not; a few of its files on which an earlier reading stopped hard were
opened to repair those stops. A file counts as read when the reader finished it, also when it found no text in it, as in
a scan without OCR; a time-out counts only when it came again on a second reading. By half, the share of files read and
the share of the PDF words that a person sees:

| Reader | Files read, first half | Files read, second half | PDF words seen, first half | PDF words seen, second half |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 99.93 % | 99.94 % | 95.5 % | 96.1 % |
| DocTwill `load()` | 99.93 % | 99.95 % | 95.6 % | 96.2 % |
| Apache Tika 3.3.1 | 99.46 % | 99.45 % | 97.6 % | 98.3 % |
| Xberg 1.5.5 | 95.72 % | 95.11 % | 95.6 % | 96.0 % |
| MarkItDown 0.1.10 | 86.78 % | 85.66 % | 77.3 % | 81.9 % |
| Docling 2.159.0 † | 90.61 % | 89.60 % | 82.8 % | 85.6 % |
| PyMuPDF4LLM 2.2 †, PDF only | 97.85 % | 97.85 % | 60.4 % | 63.4 % |

`load()` against each other reader, file by file: the PDF words that a person sees and that `load()` gives, minus those
that the other reader gives, in points (below zero: `load()` gives fewer), with the 95 % interval, and on how many PDFs
each gives more. PDF words are counted on 14,940 PDFs of the first half and 11,411 of the second.

| Reader | All PDFs | First half | Second half | Second minus first | PDFs where `load()` gives more | PDFs where the other gives more |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Apache Tika 3.3.1 | −1.44 (−1.54 to −1.34) | −1.38 (−1.52 to −1.24) | −1.51 (−1.66 to −1.35) | −0.13 (−0.33 to +0.09) | 2,730 | 14,505 |
| Xberg 1.5.5 | +0.38 (+0.27 to +0.48) | +0.36 (+0.20 to +0.50) | +0.40 (+0.24 to +0.56) | +0.04 (−0.16 to +0.25) | 10,008 | 6,030 |
| MarkItDown 0.1.10 | +1.32 (+1.07 to +1.59) | +1.36 (+1.03 to +1.74) | +1.28 (+0.95 to +1.64) | −0.08 (−0.59 to +0.41) | 4,648 | 12,992 |
| Docling 2.159.0 † | +5.46 (+5.24 to +5.67) | +5.47 (+5.18 to +5.77) | +5.44 (+5.11 to +5.79) | −0.04 (−0.50 to +0.42) | 17,640 | 3,105 |
| PyMuPDF4LLM 2.2 †, PDF only | +1.52 (+1.31 to +1.73) | +1.48 (+1.21 to +1.76) | +1.58 (+1.26 to +1.89) | +0.09 (−0.30 to +0.50) | 8,557 | 10,147 |

On the second half, which was not used for development, `load()` is not measurably worse against any other reader than
on the first: every change between the halves holds zero in its interval.

Over all files:

| Reader | Files read | Not read | Time-outs | Refused | Not supported | Crashes, memory stops |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 103,981 of 104,049 | 68 | 1 | 59 | 7 | 1 |
| DocTwill `load()` | 103,989 of 104,049 | 60 | 1 | 52 | 7 | 0 |
| Apache Tika 3.3.1 | 103,480 of 104,049 | 569 | 0 | 568 | 0 | 1 |
| Xberg 1.5.5 | 99,287 of 104,049 | 4,762 | 4 | 254 | 4,497 | 7 |
| MarkItDown 0.1.10 | 89,735 of 104,049 | 14,314 | 771 | 1,077 | 12,466 | 0 |
| Docling 2.159.0 † | 93,776 of 104,049 | 10,273 | 123 | 850 | 9,268 | 32 |
| PyMuPDF4LLM 2.2 †, PDF only | 29,355 of 30,000 | 645 | 595 | 50 | 0 | 0 |

Words of a file's own XML that a reader left out without a notice, per 1,000 words:

| Reader | DOCX | PPTX | XLSX | XLSM |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 0.17 | 0.22 | 0.00048 | 0.0050 |
| DocTwill `ingest()` | 0.49 | 3.1 | 0.56 | 0.42 |
| Apache Tika 3.3.1 | 0.29 | 0.83 | 0.099 | 0.45 |
| Xberg 1.5.5 | 4.2 | 3.2 | 1.3 | 8.5 |
| MarkItDown 0.1.10 | 4.8 | 14 | 16 | 46 |
| Docling 2.159.0 † | 12 | 20 | 17 | 270 |

One notice excuses every missing word of its file, and the readers give notices very differently: `load()` gives one on
67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling on 12 %. On the files for which no reader
gave a notice, `load()` still leaves out fewer words than every other reader, per 1,000 words: DOCX 0.21 against Tika's
0.34, PPTX 0.32 against Tika's 0.51, XLSX 0.0041 against Tika's 0.75, XLSM 0.030 against Tika's 0.26.

DocTwill leaves out running heads, running feet and page numbers that the file's tags or its pages prove, and lists them
in `metadata["page_furniture"]`; the reference counts such lines on every page. DOC, XLS and PPT come from one public
collection. The first and the second draw of [answers to questions](#answers-to-questions) are about 395 and 410 files
of the second half.

## Layout of PDF pages: olmOCR-bench

[olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) by Ai2 is a public benchmark that anyone can run:
data revision `54a96a6fb6a2`, scored with [allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`,
unchanged, on all its pages ([how it was run](../benchmarks/independent/README.md)). OCR was off in every reader, so
scanned pages and formulas drawn as pictures cannot be read by any of them. How well a scan is read depends on the OCR
model that you choose, so we did not measure it; two of the eight categories are scans, where every reader scores what
an empty page scores; they narrow the gaps between the totals and change no order. The scores are the share of passed
tests, with the scorer's interval for the overall score; they are shown, and no claim rests on them. The pages are not
new to DocTwill: the work on the layout of PDF pages was chosen partly by this benchmark's categories and measured the
total over all pages at each step; only the pages of the development split were looked at test by test.

| Reader | ArXiv (2,927 tests) | Old scans math (458 tests) | Tables (1,022 tests) | Old scans (526 tests) | Headers & footers (760 tests) | Multi column (884 tests) | Long tiny text (442 tests) | Base (1,394 tests) | Overall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill | 0.0 | 0.0 | 56.5 | 13.3 | 52.6 | 64.0 | 44.3 | 86.9 | 39.7 ± 1.0 |
| Docling † | 0.0 | 0.0 | 64.1 | 13.3 | 92.1 | 71.2 | 52.3 | 86.7 | 47.4 ± 1.0 |
| PyMuPDF4LLM † | 0.0 | 0.0 | 60.5 | 13.3 | 38.6 | 66.7 | 33.7 | 87.2 | 37.5 ± 1.0 |
| Xberg | 24.5 | 0.0 | 33.0 | 13.3 | 44.9 | 60.2 | 27.1 | 86.9 | 36.2 ± 1.0 |
| Apache Tika | 0.0 | 0.0 | 0.1 | 13.3 | 42.6 | 58.3 | 47.1 | 87.3 | 31.1 ± 0.9 |
| MarkItDown | 0.0 | 0.0 | 19.9 | 13.3 | 39.1 | 39.3 | 31.2 | 86.8 | 28.7 ± 1.0 |

Where another reader passes more tests than DocTwill: ArXiv, 0.0 against Xberg 24.5; Tables, 56.5 against Docling †
64.1, PyMuPDF4LLM † 60.5; Headers & footers, 52.6 against Docling † 92.1; Multi column, 64.0 against Docling † 71.2,
PyMuPDF4LLM † 66.7; Long tiny text, 44.3 against Docling † 52.3, Apache Tika 47.1; Base, 86.9 against PyMuPDF4LLM †
87.2, Apache Tika 87.3.

## Speed and memory

The times and the memory that the README shows are in [the first
section](#the-readmes-numbers-pdf-and-office-files-only). Every reader read the same 2,000 public files, drawn by their
hash from the half of the new public files that was also used to find faults, one at a time, on AWS m7i.2xlarge machines
(8 vCPU on 4 cores, 32 GiB, nothing else on them). Three machines read every file with DocTwill, Tika, Xberg and
MarkItDown, and a file's time is the median of the three; four more machines each read a quarter of the files with
Docling and DocTwill, and two each read half of the PDFs with PyMuPDF4LLM and DocTwill. So each reader is set against
DocTwill's times from the same machines, and the seconds of Docling and PyMuPDF4LLM add up what their own machines read.

Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
`load()` reads a PDF of four or more pages on up to four threads, Tika on the calling thread ([how each reader was
run](../benchmarks/speed/README.md)).

Seconds on the files that both read (the other reader's to DocTwill `load()`'s, and their ratio):

| Reader | PDF | DOCX | PPTX | XLSX | XLSM | PDF and Office |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Apache Tika 3.3.1 | 53.3 to 39.8 (1.34) | 9.6 to 2.8 (3.43) | 15.9 to 3.7 (4.31) | 37.2 to 18.0 (2.07) | 24.0 to 6.9 (3.48) | 140.0 to 71.2 (1.97) |
| Xberg 1.5.5 | 63.7 to 39.8 (1.60) | 2.8 to 2.8 (1.00) | 1.2 to 3.7 (0.32) | 22.5 to 18.0 (1.25) | 17.4 to 7.0 (2.48) | 107.7 to 71.4 (1.51) |
| MarkItDown 0.1.10 | 666.3 to 37.9 (17.59) | 114.3 to 2.8 (40.45) | 13.9 to 3.8 (3.67) | 639.1 to 17.9 (35.62) | 536.7 to 7.0 (77.07) | 1,970.3 to 69.4 (28.39) |
| Docling 2.159.0 † | 7,830.4 to 26.3 (297.24) | 335.6 to 2.5 (132.03) | 559.5 to 3.4 (163.22) | 302.7 to 9.9 (30.56) | 561.9 to 6.6 (85.10) | 9,590.1 to 48.8 (196.44) |
| PyMuPDF4LLM 2.2 †, PDF only | 1,704.2 to 37.1 (45.99) |  |  |  |  |  |

Each reader over all 2,000 files, also DOC, XLS, PPT and drawings, so the values differ from those of the README; the first document is counted from the start of the process to the end of its first file, a five-page PDF. Docling 2.159.0 and PyMuPDF4LLM 2.2 have no total here, since neither read all 2,000 files on one machine as the others did.

| Reader | Seconds, all 2,000 files | First document ms |
| --- | ---: | ---: |
| DocTwill `ingest()` | 162.0 | 207 |
| DocTwill `load()` | 84.0 | 70 |
| Apache Tika 3.3.1 | 155.5 | 1,599 |
| Xberg 1.5.5 | 117.7 | 254 |
| MarkItDown 0.1.10 | 2,714.8 | 2,057 |
| Docling 2.159.0 † | – | 11,600 |
| PyMuPDF4LLM 2.2 †, PDF only | – | 1,662 |

Where another reader takes less time than `load()` on the files that both read: PPTX against Xberg 1.5.5 (1.2 s to 3.7
s).
