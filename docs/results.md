# Results against five other readers

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 3.3.1,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg), [MarkItDown](https://github.com/microsoft/markitdown)
0.1.10, [Docling](https://github.com/docling-project/docling) 2.159.0 and [PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/)
2.2. † marks the two that read the page layout with a model; DocTwill, Tika, Xberg and MarkItDown read by rules.
The first section gives the README's numbers, measured with DocTwill 0.3.1 as it says there; every later section names
in its first sentence the version that it holds. The rules for the numbers of the frozen build of 0.2.0 were fixed
before the first held-out score ([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md)); those for 0.3.0 and 0.3.1, the
fourth question set and its block on macros among them, were fixed before any score of 0.3.0, and 0.3.1 was measured by
them ([CONDITIONS-030.md](../benchmarks/claims/CONDITIONS-030.md)).

## The README's numbers: PDF and Office files only

The README's tables, each number with the counts behind it, measured with 0.3.1; the failures and the words come from
the frozen build of 0.2.0, whose reading of the 104,049 new public files was not repeated; the time and the memory come
from 0.3.0. DocTwill `load()` is `doctwill` in the files of the benchmark, `ingest()` is `doctwill-ingest`. A dash means
not measured; PyMuPDF4LLM was run on PDF only.

**Time.** Measured with 0.3.0. Seconds over the PDF and Office files that every reader read, by format (PDF 480, Word
381, PowerPoint 177, Excel 284, Excel with macros 133, PDF and Office 1,456 files); PyMuPDF4LLM on the PDF files alone:

| Seconds | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 27.9 s | 34.2 s | **26.2 s** | 41.4 s | 577.2 s | 7,611 s | 1,160 s |
| Word | **2.7 s** | 5.1 s | 9.6 s | 2.9 s | 127.1 s | 333.1 s | – |
| PowerPoint | 3.5 s | 7.6 s | 16.2 s | **1.2 s** | 14.3 s | 534.3 s | – |
| Excel | **10.5 s** | 23.7 s | 24.6 s | 18.7 s | 371.3 s | 297.8 s | – |
| Excel with macros | **6.7 s** | 30.5 s | 24.9 s | 16.9 s | 514.8 s | 561.5 s | – |
| PDF and Office | **51.3 s** | 101.1 s | 101.5 s | 81.0 s | 1,605 s | 9,338 s | – |

Median time of a file:

| Median ms | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **18.1 ms** | 23.6 ms | 19.5 ms | 27.5 ms | 368.4 ms | 3,713.6 ms | 667.1 ms |
| Word | **3.6 ms** | 5.9 ms | 12.5 ms | 4.4 ms | 113.6 ms | 83.8 ms | – |
| PowerPoint | 8.5 ms | 23.9 ms | 47.0 ms | **4.5 ms** | 40.4 ms | 580.2 ms | – |
| Excel | **2.1 ms** | 4.4 ms | 7.7 ms | 5.9 ms | 59.4 ms | 42.0 ms | – |
| Excel with macros | **13.4 ms** | 35.6 ms | 48.7 ms | 36.2 ms | 582.9 ms | 448.8 ms | – |
| PDF and Office | **7.3 ms** | 12.5 ms | 17.1 ms | 8.9 ms | 146.0 ms | 679.0 ms | – |

**Memory.** Measured with 0.3.0. Resident memory of a warm process while it reads a file, on the PDF and Office files
that every reader read, median and largest, in MiB:

| Memory MiB | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **305** | 432 | 837 | 1,042 | 643 | 3,248 | 794 |
| Word | **297** | 429 | 853 | 1,042 | 567 | 3,076 | – |
| PowerPoint | **308** | 454 | 861 | 1,042 | 715 | 3,075 | – |
| Excel | **289** | 426 | 824 | 1,042 | 642 | 3,016 | – |
| Excel with macros | **311** | 443 | 864 | 1,042 | 625 | 3,092 | – |
| PDF and Office | **302** | 433 | 848 | 1,042 | 608 | 3,094 | – |

| Largest MiB | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **1,185** | 1,245 | 3,311 | 1,222 | 8,763 | 5,800 | 1,645 |
| Word | **1,186** | 1,461 | 3,310 | 1,214 | 8,764 | 4,618 | – |
| PowerPoint | **765** | 1,053 | 3,288 | 1,214 | 8,550 | 4,022 | – |
| Excel | **797** | 1,684 | 3,288 | 1,214 | 8,567 | 7,705 | – |
| Excel with macros | **792** | 1,244 | 3,311 | 1,214 | 2,730 | 7,103 | – |
| PDF and Office | **1,186** | 1,684 | 3,311 | 1,222 | 8,764 | 7,705 | – |

**Files that failed** (an error, a time-out, a crash or a memory stop), of the 81,852 PDF and Office files of the
104,049 new public files (30,000 PDFs for PyMuPDF4LLM; 594 of its 644 are time-outs). A file that a reader finished
without finding text, such as a scan without OCR, is not counted here. DocTwill read these files with `load()` only:
`ingest()` uses the same reader with other settings, among them the formulas and macros of workbooks, the cells of
tables and references to pictures in PDF, and then cuts the text into passages and adds words, so its failures cannot be
taken from those of `load()` and are not known:

| Failed | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **33** | – | 43 | 44 | 243 | 131 | 644 |
| Word | **1** | – | 40 | 76 | 51 | 79 | – |
| PowerPoint | 11 | – | 9 | **5** | 34 | 35 | – |
| Excel | **4** | – | 5 | 29 | 348 | 295 | – |
| Excel with macros | **6** | – | 9 | 40 | 397 | 185 | – |
| PDF and Office | **55** | – | 106 | 194 | 1,073 | 725 | 644 |
| Per 10,000 PDF and Office files | **7** | – | 13 | 24 | 131 | 89 | 215 |

**Gave none of the visible words:** of the 73,056 PDF and Office files in which a person sees words, the files for which
a reader gave none of them, whether it failed or finished (26,351 PDFs for PyMuPDF4LLM). With OCR off, a scan gives no
text in any reader:

| Gave none | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 107 | – | **67** | 93 | 270 | 416 | 646 |
| Word | **0** | – | 4 | 21 | 29 | 26 | – |
| PowerPoint | **2** | – | 3 | 9 | 36 | 34 | – |
| Excel | 57 | – | **2** | 24 | 277 | 246 | – |
| Excel with macros | **2** | – | 9 | 38 | 223 | 149 | – |
| PDF and Office | 168 | – | **85** | 185 | 835 | 871 | 646 |
| Per 10,000 PDF and Office files | 23 | – | **12** | 25 | 114 | 119 | 245 |

**Words found** (recall) and **words that are really there** (precision), counted on the 73,056 PDF and Office files of
the new public files in which a person sees words (PDF 26,351, Word 19,818, PowerPoint 9,189, Excel 11,781, Excel with
macros 5,917). `ingest()` was not run on these files either, and the count of words that are really there would take the
words that it adds on purpose, such as formulas and macros in words and the headings and column names around a hit, for
words that are not there: it counts each word only as often as a person sees it in the file.

Words found, average over the files:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 96.6 % | – | **98.0 %** | 96.2 % | 95.2 % | 91.1 % | 95.1 % |
| Word | **100.0 %** | – | 99.9 % | 98.0 % | 98.2 % | 97.8 % | – |
| PowerPoint | **99.8 %** | – | 99.6 % | 99.1 % | 97.2 % | 96.0 % | – |
| Excel | 99.0 % | – | **99.2 %** | 92.6 % | 92.5 % | 94.1 % | – |
| Excel with macros | **98.3 %** | – | 98.2 % | 90.4 % | 89.9 % | 93.1 % | – |

Words that are really there, average over the files for which the reader gave words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **96.8 %** | – | 93.2 % | 96.4 % | 93.9 % | 96.4 % | 96.0 % |
| Word | **99.7 %** | – | 97.4 % | 97.8 % | 97.5 % | 93.2 % | – |
| PowerPoint | **98.6 %** | – | 84.7 % | 87.1 % | 86.5 % | **98.6 %** | – |
| Excel | **93.4 %** | – | 87.7 % | 87.2 % | 66.8 % | 75.1 % | – |
| Excel with macros | **89.7 %** | – | 62.0 % | 62.9 % | 33.8 % | 53.9 % | – |

Counted over all words together, a few very large files decide the result; most of all where a reader cuts the largest
workbooks short or does not read them, and in PowerPoint, where Tika with its default settings also prints slide masters
and speaker notes. Words found, over all words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 95.4 % | – | **97.9 %** | 95.8 % | 78.5 % | 84.0 % | 61.8 % |
| Word | **100.0 %** | – | 99.9 % | 98.9 % | 97.8 % | 97.9 % | – |
| PowerPoint | **99.7 %** | – | 99.6 % | 99.4 % | 97.5 % | 96.5 % | – |
| Excel | **99.8 %** | – | 98.9 % | 21.7 % | 29.4 % | 50.9 % | – |
| Excel with macros | **97.0 %** | – | 80.7 % | 28.9 % | 33.6 % | 55.0 % | – |

Words that are really there, over all words:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 94.8 % | – | 89.1 % | 94.2 % | 83.0 % | 93.8 % | **95.2 %** |
| Word | **99.6 %** | – | 97.8 % | 96.5 % | 98.5 % | 82.2 % | – |
| PowerPoint | 97.1 % | – | 28.6 % | 90.3 % | 90.5 % | **97.2 %** | – |
| Excel | **98.6 %** | – | 89.7 % | 89.1 % | 72.9 % | 86.8 % | – |
| Excel with macros | **87.0 %** | – | 49.6 % | 51.8 % | 26.9 % | 44.2 % | – |

**Right answers**, the questions of all question sets together, plain shares, each format once in the average. Searching
all files:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF, 634 questions | 36.9 % | 37.9 % | 40.4 % | 37.5 % | 34.9 % | 36.3 % | 37.1 % |
| Word, 448 questions | 54.9 % | 52.2 % | 56.2 % | 52.2 % | 50.2 % | 47.8 % | – |
| PowerPoint, 451 questions | 40.4 % | 51.2 % | 47.2 % | 33.3 % | 38.1 % | 38.6 % | – |
| Excel, 503 questions | 22.5 % | 34.2 % | 26.8 % | 13.3 % | 11.9 % | 10.7 % | – |
| Excel with macros, 655 questions | 20.2 % | 30.1 % | 24.7 % | 11.3 % | 10.8 % | 12.1 % | – |
| Average | 35.0 % | 41.1 % | 39.1 % | 29.5 % | 29.2 % | 29.1 % | – |

Given the right file:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF, 634 questions | 48.4 % | 46.5 % | 52.2 % | 48.4 % | 45.6 % | 44.6 % | 49.7 % |
| Word, 448 questions | 70.1 % | 65.6 % | 70.1 % | 70.1 % | 69.6 % | 61.6 % | – |
| PowerPoint, 451 questions | 63.9 % | 64.5 % | 69.4 % | 61.6 % | 63.9 % | 60.5 % | – |
| Excel, 503 questions | 55.9 % (0.3.0: 56.1 %) | 59.0 % | 57.9 % | 50.9 % | 50.3 % | 33.4 % | – |
| Excel with macros, 655 questions | 46.6 % | 47.6 % | 45.8 % | 32.2 % | 27.5 % | 22.6 % | – |
| Average | 57.0 % | 56.7 % | 59.1 % | 52.7 % | 51.4 % | 44.6 % | – |

**Layout of PDF pages** (olmOCR-bench; how it was run under [Layout of PDF pages](#layout-of-pdf-pages-olmocr-bench)).
olmOCR-bench scores the text of a PDF page, which is what `load()` gives; `ingest()`, which gives passages for search,
was not run on it:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| olmOCR-bench, overall | 39.7 | – | 31.1 | 36.2 | 28.7 | **47.4** | 37.5 |

### Each set on its own

Measured with 0.3.1: the mean of the five formats, each format once, and the difference to Tika in points, paired by
question, with its 95 % interval. The questions of the blind set were written after 0.3.0 was frozen, every repair of
0.3.1 was written before any answer to them was graded, and 0.3.1 read them once. The sections below hold the three sets
of the frozen build of 0.2.0.

Searching all files:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| New public files, second draw (blind) | 757 | 39.0 % | 44.5 % | 43.0 % | −4.0 (−6.9 to −1.2) | +1.5 (−2.3 to +5.3) |
| Benchmark files, held out | 591 | 28.6 % | 30.1 % | 32.1 % | −3.5 (−7.5 to +0.4) | −2.0 (−6.8 to +2.8) |
| Newly collected documents | 599 | 30.4 % | 37.0 % | 34.3 % | −3.9 (−6.8 to −1.4) | +2.7 (−0.5 to +5.7) |
| New public files, first draw | 744 | 40.2 % | 49.4 % | 46.6 % | −6.4 (−9.7 to −3.4) | +2.8 (−1.0 to +6.8) |

Given the right file:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| New public files, second draw (blind) | 757 | 63.7 % | 61.6 % | 66.5 % | −2.8 (−5.9 to +0.2) | −4.9 (−8.4 to −1.4) |
| Benchmark files, held out | 591 | 53.7 % | 50.1 % | 53.3 % | +0.4 (−3.3 to +4.3) | −3.1 (−8.2 to +1.6) |
| Newly collected documents | 599 | 49.2 % | 50.0 % | 50.5 % | −1.3 (−4.3 to +1.8) | −0.5 (−4.0 to +3.0) |
| New public files, first draw | 744 | 65.6 % | 64.5 % | 68.2 % | −2.7 (−6.2 to +0.7) | −3.7 (−7.7 to +0.04) |

Against 0.2.0 two of these means fell: `ingest()` on the first draw with the file known, from 64.7 to 64.5 %, and
`load()` on the newly collected documents searching all files, from 30.6 to 30.4 %; the others stayed or rose, by 0.6
points at most. Against 0.3.0 none of these means fell; two numbers on this page did: the blind set's block on formulas
and macros, for `ingest()` from 12.7 to 12.1 %, and `load()`'s share on Excel given the right file, four sets together,
from 56.1 to 55.9 % (marked in the table above).

**Formulas and macros of workbooks**, the blind set's own block: 120 questions from 53 makers, with Tika as installed
and Tika with its extraction of macros switched on. `ingest()` minus Tika as installed: +11.2 (+5.2 to +17.9) given the
right file, +6.3 (+0.9 to +12.6) searching all files; minus Tika with macros on, given the right file: −6.3 (−17.1 to
+5.5). No second judge graded these answers, so we claim no advantage from the lead over Tika as installed.

| Scope | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on |
| --- | ---: | ---: | ---: | ---: |
| Given the right file | 3.3 % | 12.1 % (0.3.0: 12.7 %) | 0.9 % | 18.4 % |
| Searching all files | 0.5 % | 7.2 % | 0.9 % | – |

## Answers to questions

This section holds the frozen build of 0.2.0 and the three question sets of that time; 0.3.1 on four sets stands under
[Each set on its own](#each-set-on-its-own). One open model, Qwen3.8 Flash Next run in four bits, answered questions from the first three hits that a search finds in one
reader's text, at most 1,600 characters each, and a fixed program graded the answers. The questions were written and checked
by Claude agents, not by people. *File known*: the search runs in the one file that holds the answer. *Whole index*: in all
files at once. A hit of `ingest()` is one of its search units with the excerpt that it gives for it; the text of `load()` and
of the other readers is cut into windows.

Three sets of files stand side by side, the only blind one first:

- **New public files**: 395 files drawn by a fixed rule from the half of the 104,049 [new public files](#new-public-files)
  that was first opened for the final reading: 60, 60, 59, 60 and 59 of PDF, DOCX,
  PPTX, XLSX and XLSM, and 20, 20, 20, 20 and 17 of DOC, XLS, PPT, DWG and DXF. Two Claude agents wrote 994
  questions on them after the freeze, 749 on the five main formats and 744 of them in the mean, and each checked
  the other's questions blind.
- **Benchmark files, held out**: files of the benchmark corpus held out by their SHA-256, with 591 questions in the mean of the
  five main formats.
- **Newly collected documents**: 200 documents, 40 in each of the five main formats, from makers, languages and programs that
  the corpus does not have, with 600 questions, 599 of them in the mean of the five formats.

### All question sets together

With 0.2.0 the README counted the questions of all three sets together, 1,934 on the five main formats and 692 files, as plain shares, and its
average counts each format once. Decided on 20 December 2026, so that a reader of the README meets one number. The sets stand apart in
the tables below, and no claim rests on this one. Differences to Tika are paired by question; their 95 % intervals come from 2,000
resamplings of each format's files on its own (seed 29), as the other paired differences on this page.

| | Searching all files | Difference to Tika | Given the right file | Difference to Tika |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 39.7 % | +2.1 (-0.2 to +4.2) | 54.9 % | -1.5 (-3.7 to +0.6) |
| DocTwill `load()` | 33.4 % | -4.3 (-6.0 to -2.6) | 54.3 % | -2.1 (-4.0 to -0.3) |
| Apache Tika | 37.7 % | | 56.4 % | |
| Xberg | 28.9 % | | 50.0 % | |
| MarkItDown | 29.0 % | | 49.3 % | |
| Docling † | 28.4 % | | 43.4 % | |

*Searching all files* is called *whole index* below, and *given the right file* is called *file known*.

### How often each set was read

DocTwill's numbers in the sections that name 0.2.0 come from f017b3bd, the frozen build of 0.2.0. 0.2.0 and 0.2.1 add later repairs;
[New public files](#new-public-files) tells which two files they read that f017b3bd did not. Both give the same output as
f017b3bd for all 6,605 benchmark files, and neither read the two sets of new files. 0.2.1 takes 1.4 % to 2.4 % more
processor time on PDF (two runs on 470 PDFs of the benchmark files), because it first counts the memory that a second
reading of complex pages would take.

- **New public files**: drawn and asked after the freeze, read once with f017b3bd and graded once, by the same frozen program
  with a table of makers for these files. This is the only blind set of 0.2.0's numbers.
- **Benchmark files, held out**: no file of them was opened while DocTwill was developed. But their scores were known from
  two earlier readings, with the builds 556a7654 and eb55c9d0, and the scores of the second reading, together with those of
  the new documents, chose the last work on the reader, on PDF and PPTX. The first of those readings is not comparable:
  4,815 of its answers came back empty when the answer server failed. The numbers here are those of the third reading.
- **Newly collected documents**: read three times, with 556a7654, eb55c9d0 and f017b3bd. After the first reading, the files
  that lost words were opened (PDF, Word and workbooks). Three faults of their PDFs were repaired by general rules with
  made-up tests and checked on those files: Arabic written backwards, the accented letters of bitmap fonts left out, and
  the text of placed graphics left out. A workbook that the first reading refused for its size reads in the last one: the
  default limit of unpacked archives went from 256 MiB to 512 MiB, decided on files of the half of the new public files
  that was used to find faults, after this workbook had been seen refused. The scores of the second reading then chose,
  with those of the benchmark files, the last work on PDF and PPTX. The rules ask for the number from before such a
  repair, so the first reading stands beside the last.

The numbers of the two sets of new files are computed by the same rule as the page of the benchmark files, with 2,000
resamplings for the intervals. The main number is the mean of the five main formats (PDF, DOCX, PPTX, XLSX, and XLSM by its
values, text, tables and charts), each format counting once. A format counts by the mean over its makers where one maker
made more than a fifth of its files, else by its questions. Beside each value stands its 95 % interval.

**File known**

| Reader | New public files (blind) | Benchmark files | New documents | New documents, first reading |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 64.7 % (60.6 % to 68.6 %) | 49.7 % (41.6 % to 56.5 %) | 49.9 % (45.6 % to 54.1 %) | 48.9 % (44.5 % to 53.1 %) |
| DocTwill `load()` | 65.6 % (61.4 % to 69.7 %) | 53.7 % (44.6 % to 62.0 %) | 49.2 % (44.9 % to 54.0 %) | 49.5 % (45.3 % to 54.4 %) |
| Apache Tika 3.3.1 | 68.2 % (64.3 % to 72.4 %) | 53.3 % (45.0 % to 60.2 %) | 50.5 % (46.2 % to 55.1 %) | 50.5 % (46.2 % to 55.1 %) |
| Xberg 1.5.5 | 58.8 % (54.7 % to 63.3 %) | 49.8 % (40.3 % to 58.1 %) | 44.2 % (40.0 % to 48.6 %) | 44.2 % (40.0 % to 48.6 %) |
| MarkItDown 0.1.10 | 56.8 % (52.9 % to 60.8 %) | 49.6 % (39.6 % to 58.2 %) | 43.7 % (39.5 % to 48.0 %) | 43.7 % (39.5 % to 48.0 %) |
| Docling 2.159.0 † | 50.3 % (46.4 % to 54.2 %) | 41.3 % (32.1 % to 49.7 %) | 40.4 % (36.2 % to 44.7 %) | 40.4 % (36.2 % to 44.7 %) |
| PyMuPDF4LLM 2.2 †, its PDF share ‡ | 65.1 % | 54.4 % (45.2 % to 64.2 %) | 43.3 % | 43.3 % |

**Whole index**

| Reader | New public files (blind) | Benchmark files | New documents | New documents, first reading |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 49.3 % (45.1 % to 53.3 %) | 29.5 % (23.7 % to 35.1 %) | 37.0 % (32.9 % to 41.1 %) | 35.6 % (31.8 % to 39.6 %) |
| DocTwill `load()` | 40.1 % (36.2 % to 44.1 %) | 28.6 % (21.3 % to 35.9 %) | 30.6 % (26.8 % to 34.4 %) | 30.7 % (27.0 % to 34.5 %) |
| Apache Tika 3.3.1 | 46.6 % (42.3 % to 50.9 %) | 32.1 % (25.2 % to 38.7 %) | 34.3 % (30.4 % to 38.3 %) | 34.3 % (30.4 % to 38.3 %) |
| Xberg 1.5.5 | 32.5 % (29.2 % to 36.1 %) | 28.0 % (20.5 % to 36.3 %) | 26.4 % (22.8 % to 29.8 %) | 26.4 % (22.8 % to 29.8 %) |
| MarkItDown 0.1.10 | 33.2 % (29.7 % to 36.7 %) | 26.6 % (20.2 % to 33.5 %) | 27.4 % (23.6 % to 30.9 %) | 27.4 % (23.6 % to 30.9 %) |
| Docling 2.159.0 † | 32.8 % (29.4 % to 36.3 %) | 22.3 % (16.2 % to 28.9 %) | 27.5 % (23.8 % to 31.2 %) | 27.5 % (23.8 % to 31.2 %) |
| PyMuPDF4LLM 2.2 †, its PDF share ‡ | 51.3 % | 32.5 % (23.7 % to 41.8 %) | 35.8 % | 35.8 % |

‡ We ran PyMuPDF4LLM on PDF, the format it is made for, so its row gives its share on PDF, not a mean of five formats.
On PDF with the file known it answers 65.1 % on the new public files, third after Tika and `load()` with 67.1 % each (`ingest()`
59.2 %); 54.4 % on the benchmark files, second after Tika's 55.9 %; and 43.3 % on the new documents, the
most of all seven in both readings (DocTwill `ingest()` 38.3 % in both, `load()` 37.5 % in the last and 40.8 % in the first).

**Searching all files, DocTwill's `ingest()` and Apache Tika are level in every set; given the right file, `ingest()` answers a little less in every set, within the measuring error.** With the file known, `ingest()` lies below Tika in
all three sets and in both readings of the new documents, by 0.6 to 3.6 points, and none of these gaps is
larger than its uncertainty: every interval holds zero. **`load()`, searched over the whole index, trails Tika on the two
sets of new files**: 40.1 % to 46.6 % on the new public files (paired -6.5 points, interval -9.7 to -3.4) and
30.6 % to 34.3 % on the new documents (-3.7 points, -6.6 to -1.2; in their first reading 30.7 % to 34.3 %, -3.6 points,
-6.4 to -1.0). `ingest()` is the call made for search: use it for retrieval. It is weakest with the file known on PDF,
where it answers the fewest of all seven on the new public files (59.2 % against 67.1 % for Tika and `load()`) and on the benchmark
files (45.7 % against Tika's 55.9 % and `load()`'s 53.1 %), and on DOCX, where it answers fewer than `load()` in all
three sets (75.9 % against 76.6 % on the new public files; 54.6 % against 75.7 % on the benchmark files, too few
makers for a claim; 48.3 % against 53.3 % on the new documents, in both readings). Paired on the same
questions, against Tika:

- New public files, file known: `ingest()` -3.6 points (-7.5 to +0.2), `load()` -2.7 points (-6.2 to +0.7).
- New public files, whole index: `ingest()` +2.7 points (-1.2 to +6.7), `load()` -6.5 points (-9.7 to -3.4).
- Benchmark files, file known: `ingest()` -3.5 points (-8.5 to +1.1), `load()` +0.4 points (-3.3 to +4.3).
- Benchmark files, whole index: `ingest()` -2.6 points (-7.2 to +2.0), `load()` -3.5 points (-7.5 to +0.4).
- New documents, file known: `ingest()` -0.6 points (-4.1 to +2.8), `load()` -1.3 points (-4.3 to +1.8); first reading `ingest()` -1.6 points (-5.1 to +1.8), `load()` -1.0 points (-4.0 to +2.2).
- New documents, whole index: `ingest()` +2.7 points (-0.5 to +5.7), `load()` -3.7 points (-6.6 to -1.2); first reading `ingest()` +1.4 points (-1.8 to +4.3), `load()` -3.6 points (-6.4 to -1.0).

No answer row makes a claim against any reader: by the rules, a claim needs a second grader, and none graded these answers.

### The five formats one by one, new public files

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 152 questions | 59.2 | 67.1 | 67.1 | 62.5 | 59.9 | 61.2 | 65.1 |
| DOCX | 137 questions | 75.9 | 76.6 | 75.9 | 75.9 | 75.2 | 67.9 | 14.6 |
| PPTX | 146 questions | 69.9 | 65.1 | 73.3 | 63.7 | 67.8 | 63.7 | 9.6 |
| XLSX | 165 questions | 60.6 | 61.8 | 65.5 | 52.1 | 51.5 | 30.9 | 7.3 |
| XLSM values | 58 makers | 57.8 | 57.2 | 59.5 | 39.9 | 29.6 | 27.9 | 4.3 |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 152 questions | 48.0 | 49.3 | 53.3 | 48.0 | 50.0 | 48.7 | 51.3 |
| DOCX | 137 questions | 63.5 | 66.4 | 68.6 | 60.6 | 57.7 | 54.7 | 14.6 |
| PPTX | 146 questions | 56.8 | 40.4 | 53.4 | 37.7 | 42.5 | 41.8 | 9.6 |
| XLSX | 165 questions | 36.4 | 21.8 | 26.7 | 9.7 | 9.1 | 9.1 | 7.3 |
| XLSM values | 58 makers | 41.7 | 22.7 | 31.0 | 6.6 | 6.6 | 9.8 | 4.3 |

### DOC, XLS and PPT of the new public files

Each format on its own, not in the mean, counted by its questions:

| Format, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DOC, file known | 53 questions | 73.6 | 75.5 | 79.2 | 79.2 | 13.2 | 66.0 | 13.2 |
| DOC, whole index | 53 questions | 52.8 | 64.2 | 60.4 | 60.4 | 13.2 | 54.7 | 13.2 |
| XLS, file known | 49 questions | 59.2 | 65.3 | 75.5 | 69.4 | 59.2 | 26.5 | 12.2 |
| XLS, whole index | 49 questions | 34.7 | 18.4 | 22.4 | 14.3 | 12.2 | 12.2 | 12.2 |
| PPT, file known | 52 questions | 80.8 | 78.8 | 84.6 | 84.6 | 7.7 | 80.8 | 7.7 |
| PPT, whole index | 52 questions | 65.4 | 55.8 | 53.8 | 51.9 | 7.7 | 55.8 | 7.7 |

Paired on the same questions, against Tika:

- DOC, file known: `ingest()` -5.7 points (-21.2 to +9.3), `load()` -3.8 points (-12.5 to +5.6).
- DOC, whole index: `ingest()` -7.5 points (-20.8 to +5.8), `load()` +3.8 points (-3.8 to +14.0).
- XLS, file known: `ingest()` -16.3 points (-32.0 to 0.0), `load()` -10.2 points (-23.4 to +4.1).
- XLS, whole index: `ingest()` +12.2 points (0.0 to +27.7), `load()` -4.1 points (-10.2 to 0.0).
- PPT, file known: `ingest()` -3.8 points (-16.1 to +7.3), `load()` -5.8 points (-15.7 to +2.1).
- PPT, whole index: `ingest()` +11.5 points (-6.0 to +30.8), `load()` +1.9 points (-5.9 to +11.1).

### Questions without text, new public files

With the file known, how many of the 994 questions a reader had no text for: it gave no text for the question's file, so there was no passage to send.

| Reader | Questions | Of them in the five main formats | By format |
| --- | ---: | ---: | --- |
| DocTwill `ingest()` | 11 | 11 | PDF 11 |
| DocTwill `load()` | 13 | 13 | PDF 11, PPTX 2 |
| Apache Tika 3.3.1 | 65 | 13 | DWG 16, DXF 36, PDF 11, XLSM 2 |
| Xberg 1.5.5 | 71 | 16 | DWG 55, PDF 11, XLSM 5 |
| MarkItDown 0.1.10 | 204 | 39 | DOC 53, DWG 55, DXF 5, PDF 11, PPT 52, XLSM 23, XLSX 5 |
| Docling 2.159.0 † | 120 | 27 | DWG 55, DXF 36, PDF 13, PPTX 2, XLS 2, XLSM 9, XLSX 3 |
| PyMuPDF4LLM 2.2 †, PDF only | 856 | 611 | DOC 53, DOCX 137, DWG 55, DXF 36, PDF 14, PPT 52, PPTX 146, XLS 49, XLSM 149, XLSX 165 |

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

### The five formats one by one, new documents, first reading

Read with 556a7654, before the files were opened and the three PDF faults repaired, and before the last work on the
reader. The other readers' numbers are the same in both readings, so only DocTwill's rows differ from the tables above.

**File known**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 120 questions | 38.3 | 40.8 | 40.8 | 36.7 | 37.5 | 36.7 | 43.3 |
| DOCX | 120 questions | 48.3 | 53.3 | 54.2 | 55.8 | 54.2 | 47.5 | 14.2 |
| PPTX | 120 questions | 60.0 | 61.7 | 67.5 | 56.7 | 58.3 | 57.5 | 8.3 |
| XLSX | 120 questions | 44.2 | 37.5 | 40.0 | 37.5 | 39.2 | 35.0 | 11.7 |
| XLSM values | 38 makers | 53.5 | 54.4 | 50.0 | 34.2 | 29.4 | 25.4 | 10.1 |

**Whole index**

| Format | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 120 questions | 35.8 | 32.5 | 35.8 | 32.5 | 33.3 | 32.5 | 35.8 |
| DOCX | 120 questions | 39.2 | 39.2 | 39.2 | 38.3 | 38.3 | 36.7 | 15.8 |
| PPTX | 120 questions | 45.0 | 40.0 | 46.7 | 30.8 | 36.7 | 38.3 | 8.3 |
| XLSX | 120 questions | 28.3 | 20.0 | 22.5 | 16.7 | 16.7 | 15.8 | 11.7 |
| XLSM values | 38 makers | 29.8 | 21.9 | 27.2 | 13.6 | 11.8 | 14.0 | 10.1 |

## Formulas and macros of XLSM workbooks

Measured with the frozen build of 0.2.0; the blind set's block of the README's numbers stands under [Each set on its
own](#each-set-on-its-own). A block of its own, as the rules say: the questions about formulas, macros, controls, named ranges and steps. Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 41 makers | 11.9 | 8.3 | 12.7 | 5.0 | 4.4 | 7.2 | 2.1 |
| whole index | 41 makers | 8.5 | 4.1 | 7.1 | 4.1 | 2.9 | 3.3 | 2.1 |

The newly collected documents hold 1 such question and the new public files 5, from 5 makers, too few for a claim. With the file known, Tika answers 4 of those 5, `ingest()` and `load()` 3 and 3.

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures of the held-out workbooks, and `ingest()` names 253.

## Drawings, DWG and DXF

Measured with the frozen build of 0.2.0. A feature of DocTwill without a ranking: the other readers read drawings as raw text, where at all. Benchmark files:

| Scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| file known | 5 makers | 51.5 | 44.9 | 5.5 | 9.5 | 9.5 | 5.5 | 5.5 |
| whole index | 5 makers | 23.0 | 9.1 | 5.5 | 5.5 | 5.5 | 5.5 | 5.5 |

New public files, each format on its own and counted by its questions:

| Format, scope | Counted | DocTwill `ingest()` | DocTwill `load()` | Apache Tika 3.3.1 | Xberg 1.5.5 | MarkItDown 0.1.10 | Docling 2.159.0 † | PyMuPDF4LLM 2.2 †, PDF only |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DWG, file known | 55 questions | 74.5 | 67.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 |
| DWG, whole index | 55 questions | 54.5 | 18.2 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 |
| DXF, file known | 36 questions | 75.0 | 58.3 | 25.0 | 30.6 | 30.6 | 25.0 | 25.0 |
| DXF, whole index | 36 questions | 52.8 | 25.0 | 25.0 | 25.0 | 25.0 | 25.0 | 25.0 |

## Other formats, benchmark files

Measured with the frozen build of 0.2.0. Many of these formats have few questions; a single question moves their share by several points.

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

## Answers with Gemini Embedding 2

Measured with the frozen build of 0.2.0: the questions of the benchmark files and of the new documents were asked
again with one change: the encoder that turns
passages and questions into vectors for the search. In place of the small local encoder of the tables above (model2vec, a
static encoder of 256 dimensions), Gemini Embedding 2 on Vertex AI ranked them (768 dimensions, the document form for
passages and the query form for questions); with the file known it ranks the windows or units of that one file. Every
reader's text and hits (those of the last reading), the answer model, its prompt, the grading program and the rule of
the mean of the five stayed the same.

Only text of files with a recorded public address went to Google, and both encoders searched only those files: 4,290 of the
6,605 benchmark files have one, and so have all the newly collected documents. That leaves 564 of the 591 questions of the
benchmark files in the mean of the five formats (the other 27 are about files without one) and all 599 of the
new documents. The third set was not asked with Gemini. As the index is smaller, the local encoder's numbers differ a little from
those above.

**Benchmark files with a public address (564 of the 591 questions)**

| Reader | File known, local encoder | File known, Gemini | Whole index, local encoder | Whole index, Gemini |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 50.1 % (42.0 % to 57.2 %) | 64.5 % (58.0 % to 70.6 %) | 29.8 % (23.9 % to 35.3 %) | 62.6 % (55.8 % to 69.4 %) |
| DocTwill `load()` | 53.7 % (45.0 % to 62.1 %) | 66.6 % (61.8 % to 71.4 %) | 28.5 % (21.6 % to 35.9 %) | 60.7 % (56.1 % to 65.2 %) |
| Apache Tika 3.3.1 | 52.9 % (44.2 % to 59.9 %) | 62.7 % (57.4 % to 67.7 %) | 31.8 % (25.1 % to 38.3 %) | 59.0 % (54.0 % to 63.9 %) |
| Xberg 1.5.5 | 50.0 % (40.8 % to 58.4 %) | 61.4 % (55.1 % to 67.3 %) | 28.0 % (20.8 % to 36.3 %) | 56.5 % (50.1 % to 62.2 %) |
| MarkItDown 0.1.10 | 49.5 % (39.7 % to 58.3 %) | 58.1 % (51.4 % to 63.9 %) | 26.5 % (20.2 % to 33.2 %) | 53.7 % (47.6 % to 59.3 %) |
| Docling 2.159.0 † | 41.7 % (32.2 % to 50.2 %) | 51.5 % (46.4 % to 56.6 %) | 23.2 % (17.0 % to 30.0 %) | 48.6 % (44.0 % to 53.3 %) |
| PyMuPDF4LLM 2.2 †, its PDF share | 51.4 % | 61.8 % | 34.6 % | 56.0 % |

**Newly collected documents (all 599 questions)**

| Reader | File known, local encoder | File known, Gemini | Whole index, local encoder | Whole index, Gemini |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 49.9 % (45.6 % to 54.1 %) | 65.8 % (61.9 % to 69.7 %) | 37.3 % (33.3 % to 41.4 %) | 65.8 % (61.9 % to 69.7 %) |
| DocTwill `load()` | 49.2 % (44.9 % to 54.0 %) | 63.4 % (59.1 % to 67.7 %) | 31.2 % (27.4 % to 35.2 %) | 63.2 % (58.9 % to 67.5 %) |
| Apache Tika 3.3.1 | 50.5 % (46.2 % to 55.1 %) | 62.5 % (58.5 % to 66.5 %) | 34.9 % (31.1 % to 39.0 %) | 62.8 % (58.8 % to 66.9 %) |
| Xberg 1.5.5 | 44.2 % (40.0 % to 48.6 %) | 60.8 % (56.7 % to 65.4 %) | 26.4 % (22.8 % to 29.8 %) | 60.8 % (56.6 % to 65.3 %) |
| MarkItDown 0.1.10 | 43.7 % (39.5 % to 48.0 %) | 60.0 % (55.9 % to 64.1 %) | 27.4 % (23.6 % to 30.9 %) | 59.7 % (55.5 % to 63.8 %) |
| Docling 2.159.0 † | 40.4 % (36.2 % to 44.7 %) | 54.7 % (50.3 % to 58.8 %) | 27.5 % (23.8 % to 31.2 %) | 54.4 % (50.0 % to 58.5 %) |
| PyMuPDF4LLM 2.2 †, its PDF share | 43.3 % | 60.0 % | 35.8 % | 60.0 % |

Every reader answers far more with Gemini Embedding 2: 8.6 to 16.6 points more with the file known and 25.4 to 34.4
points more over the whole index, and more in each of the five formats; PyMuPDF4LLM, which we ran on PDF, 10.4 to
24.2 points more on PDF. `ingest()` gains 14.4 to 32.8 points and Tika 9.8 to 27.9, while the
two stay within 3.6 points of each other with either encoder: searching all files, the encoder matters more than the
reader. Paired on the
same questions, against Tika, with the local encoder and with Gemini:

- Benchmark files, file known: `ingest()` -2.8 points (-7.4 to +1.9) and +1.8 points (-4.7 to +9.0); `load()` +0.8 points (-2.7 to +4.6) and +3.9 points (+0.01 to +7.6).
- Benchmark files, whole index: `ingest()` -2.1 points (-6.6 to +2.8) and +3.6 points (-2.9 to +10.4); `load()` -3.3 points (-7.3 to +0.6) and +1.7 points (-1.6 to +4.8).
- New documents, file known: `ingest()` -0.6 points (-4.1 to +2.8) and +3.3 points (-0.04 to +6.8); `load()` -1.3 points (-4.3 to +1.8) and +0.9 points (-2.3 to +4.2).
- New documents, whole index: `ingest()` +2.4 points (-0.8 to +5.2) and +2.9 points (-0.5 to +6.5); `load()` -3.8 points (-6.5 to -1.3) and +0.4 points (-2.8 to +3.6).

With Gemini every interval of `ingest()` against Tika holds zero. Of `load()`'s, one leaves it out by a hair, with the file
known on the benchmark files (+3.9 points, +0.01 to +7.6); with the local encoder `load()`
trails Tika over the whole index of the new documents, as above. As for every answer row, the rules allow no claim.

## New public files

Five readers, DocTwill as the frozen build of 0.2.0, read all 104,049 public files in ten formats, PyMuPDF4LLM the 30,000 PDFs among them. One half
(54,133 files) was also used to find and repair faults before the freeze. The other half (49,916 files) was first
opened for this reading. A file counts as read when the reader finished it, also when it found no text in it, as in a
scan without OCR; a time-out counts only when it came again on a second reading. By half,
the share of files read and the share of the PDF words that a person sees:

| Reader | Files read, first half | Files read, second half | PDF words seen, first half | PDF words seen, second half |
| --- | ---: | ---: | ---: | ---: |
| DocTwill | 99.93 % of 54,133 | 99.94 % of 49,916 | 95.6 % | 95.0 % |
| Apache Tika | 99.46 % of 54,133 | 99.45 % of 49,916 | 97.6 % | 98.3 % |
| Xberg | 95.71 % of 54,133 | 95.10 % of 49,916 | 95.6 % | 96.0 % |
| MarkItDown | 86.79 % of 54,133 | 85.66 % of 49,916 | 76.3 % | 81.5 % |
| Docling † | 90.61 % of 54,133 | 89.60 % of 49,916 | 82.8 % | 85.6 % |
| PyMuPDF4LLM †, PDF only | 97.85 % of 17,001 | 97.85 % of 12,999 | 60.5 % | 63.7 % |

The first half was also used to find faults; the second was first opened for this reading. PDF words are counted on 14,940 and 11,411 PDFs. On the second half DocTwill is not measurably worse against the other readers: file by file the gaps on the two halves cannot be told apart (against Tika, the PDF words per file change by -0.12 points, -0.32 to +0.09), and the larger word-weighted PDF gap on the second half comes mostly from one large PDF on which DocTwill ran out of memory. This was measured with f017b3bd. Of its four hard stops, all on PDF, two read now: a file that took 300 s reads in 0.6 s since 0.2.0, with the same text, and that large PDF, a book of 24 MB, since 0.2.1. Neither release changed the output of the 6,605 benchmark files.

Over all files:

| Reader | Files read | Not read | Time-outs | Refused | Not supported | Crashes, memory stops |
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

One notice excuses every missing word of its file, and the readers give notices very differently: `load()` gives one on
67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling on 12 %. On the files for which no reader
gave a notice, `load()` still leaves out fewer words than every other reader, per 1,000 words: DOCX 0.20 against Tika's
0.33, PPTX 0.40 against Tika's 0.63, XLSX 0.0041 against Tika's 0.75, XLSM 0.030 against Tika's 0.26.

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
The third set of [answers to questions](#answers-to-questions) is about 395 files of the second half.

## Layout of PDF pages: olmOCR-bench

The scores of this section are those of the frozen build of 0.2.0; the overall scores that the README shows are in [the
README's numbers](#the-readmes-numbers-pdf-and-office-files-only). [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) by Ai2 is a public benchmark that anyone can run: data
revision `54a96a6fb6a2`, scored with [allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`, unchanged,
on all 1,403 pages ([how it was run](../benchmarks/independent/README.md)). OCR was off in every reader, so scanned pages and
formulas drawn as pictures cannot be read by any of them. How well a scan is read depends on the OCR model that you
choose, so we did not measure it; two of the eight categories are scans, where every reader scores what an empty page
scores; they narrow the gaps between the totals and change no order. The scores are the share of passed tests, with the
scorer's interval for the overall score; they are shown, and no claim rests on them. The pages are not new to DocTwill: the
last work on the layout of PDF pages was chosen partly by this benchmark's categories, and it measured the total over all
pages at each step, from 36.5 before that work to 39.5 after it; only the 330 pages of the development split were looked at
test by test.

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

This section holds the run of the frozen build of 0.2.0; the times and the memory that the README shows are in [the
first section](#the-readmes-numbers-pdf-and-office-files-only). Every reader read the same 2,000 public files,
drawn by their hash from the half of the new public files that was also
used to find faults (no speed work was done on them), one at a time, on AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB,
nothing else on them): three for the fast readers, four for Docling on every fourth file, two for PyMuPDF4LLM on every
second PDF. For the fast readers a file's time is the median of their three machines; Docling and PyMuPDF4LLM read each file
once, and DocTwill `load()` read the same files beside them on the same machine. Docling and PyMuPDF4LLM
ran on the CPU with their layout models.

Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
`load()` reads a PDF of four or more pages on up to four threads, Tika on the calling thread ([how each reader was
run](../benchmarks/speed/README.md)).

Seconds on the files that both read (the other reader's ÷ DocTwill `load()`'s):

| Reader | PDF | DOCX | PPTX | XLSX | XLSM | All files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `ingest()` | 43.9 to 36.0 (1.22) | 4.9 to 2.7 (1.83) | 7.2 to 3.4 (2.10) | 38.0 to 18.7 (2.03) | 30.8 to 7.3 (4.23) | 154.8 to 79.1 (1.96) |
| Apache Tika | 48.5 to 36.0 (1.35) | 8.7 to 2.6 (3.32) | 14.8 to 3.4 (4.42) | 35.8 to 18.7 (1.92) | 23.2 to 7.1 (3.25) | 139.6 to 71.9 (1.94) |
| Xberg | 60.3 to 36.0 (1.68) | 2.7 to 2.7 (1.01) | 1.1 to 3.4 (0.33) | 21.2 to 18.7 (1.14) | 16.5 to 7.3 (2.27) | 110.2 to 72.9 (1.51) |
| MarkItDown | 634.1 to 34.2 (18.54) | 111.5 to 2.7 (42.04) | 13.0 to 3.4 (3.80) | 609.0 to 18.6 (32.72) | 514.0 to 7.2 (71.17) | 1,935.7 to 69.9 (27.68) |
| Docling † | 7,236.8 to 24.2 (299.37) | 343.4 to 2.7 (125.68) | 545.6 to 3.4 (160.66) | 306.1 to 10.8 (28.34) | 563.7 to 7.1 (79.81) | 9,606.6 to 49.9 (192.38) |
| PyMuPDF4LLM †, PDF only | 1,740.2 to 36.4 (47.87) | | | | | 1,740.2 to 36.4 (47.87) |

Each reader over all 2,000 files, also DOC, XLS, PPT and drawings, so the values differ from those of the README.
Memory is the resident memory of a warm process while it reads a file, including what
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
DocTwill's times on this page are those of f017b3bd; 0.2.1 takes 1.4 % to 2.4 % more processor time on PDF ([why](#how-often-each-set-was-read)).

