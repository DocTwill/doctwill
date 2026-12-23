# Results against five other readers

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 3.3.1,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg) and
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, each with its default settings;
[Docling](https://github.com/docling-project/docling) 2.159.0; and
[PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2 with its layout model. OCR was off in every
reader, and so was Xberg's cache. DocTwill ran with its defaults: on request, the formulas of which it is sure come as
LaTeX ([Formulas](formulas.md)); this option was off in every test. † marks the two that read the page layout with a
model; DocTwill, Tika, Xberg and MarkItDown read by rules. Every number of DocTwill on this page was measured with
0.4.0, the version that `pip install` gives. Handing a page to a large language model is another approach, which this
page does not measure. [The rules for this version](../benchmarks/claims/CONDITIONS-040.md) were written before its
first score; every change to them and every exception is dated there. About half of the 104,049 public files, and the
score on olmOCR-bench, were also used during development.

## The README's numbers: PDF and Office files only

One section for each format, with the counts behind each number. Its tables hold the readers that we ran on that format,
so PyMuPDF4LLM stands only where a table is about PDF, the format it is made for. `load()`'s text is also what
`convert()` gives, and `ingest()`'s passages are what `convert(path, to="chunks")` gives; in the files of the benchmark
they are `doctwill` and `doctwill-ingest`. Bold is the best value of a column, not a proven lead, and we claim no
advantage from it. Equal values are all bold; the columns of right answers have none.

- **Words found** (recall): of the words that a person sees in a file, how many the reader gives. **Words really there**
  (precision): of the words that the reader gives, how many a person sees in the file, over the files for which it gave
  words. Both are averages over the files. What a person sees is taken from `pdftotext` for PDF, less the words that
  nobody sees; from the file's own XML for Word and PowerPoint; and from the sheets as LibreOffice shows them for Excel.
  `ingest()` is scored on the text it reads from the file: each passage's own content once, without the headings and
  column names that it repeats around a hit, the cell addresses it writes before table cells, the formulas, macros and
  input rules it writes in words, or the overview of a workbook.
- **What counts as a word of the file** follows [rules 16 to 19](../benchmarks/claims/CONDITIONS-040.md), for every
  reader alike. The marks of HTML, such as `<sub>`, are no words. Text of a slide that lies wholly under a later shape
  through which nothing shows counts neither way. Of the running heads and feet of a PDF the first copy counts; its
  later copies and the page numbers count neither way. A word that the end of a line divides in a PDF counts as its two
  halves, whether a reader joins it or not. None of these rules is blind, and all of them help DocTwill, some of them
  other readers too; the rules say by how much. So each section gives the shares by the rules of 0.3.2 as well, which
  have none of the four.
- **Merged cells:** of the values under a heading merged across columns, or beside a label merged down rows, the share
  that the output (Tika: XHTML) still ties to it, as an average over the files with such cells. A heading followed by
  empty cells does not count; an arrow (`←`, `↑`) that `ingest()` writes in such a cell counts as the text it points to.
  This test is not blind ([more](#merged-cells)).
- **All words together:** the same two measures over all words of these files, where a few very large files decide the
  result; most of all where a reader cuts the largest workbooks short or does not read them, and in PowerPoint, where
  Tika with its default settings also prints slide masters.
- **Left out without a notice:** the words of a file's own XML that a reader left out without a notice, per 1,000 words.
  This column has no bold, since the readers give notices very differently ([more](#the-five-formats-together)).
- **Failed:** an error, a time-out, a crash or out of memory. Every reader was given all 81,852 PDF and Office files
  among the 104,049 public files, not a sample. A file that a reader finished without finding text, such as a scan
  without OCR, is not counted here. A file of which a reader gave only a part counts as read, for every reader. As far
  as the readers say so themselves, that holds for 87 files of DocTwill (in 76 a damaged part is left out, in 11 it
  stops at a limit of its own), 60 of Tika (it stopped with an error after a part of the text) and 1,671 of Xberg (it
  cuts long sheets at a limit of its own); MarkItDown, Docling and PyMuPDF4LLM name none. Not among them are files with
  letters whose font does not tell which characters they are: DocTwill leaves such letters out and says so, in 1,412
  PDFs and 14 Word files.
- **No visible word:** of the files whose words are counted, those for which a reader gave none of them, whether it
  failed or finished. With OCR off, a scan gives no text in any reader.
- **Right answers:** the questions whose answer is in their file; all six question sets together as plain shares, and
  each set by the rule under [The six question sets](#the-six-question-sets).
- **Clear** and **beyond the measuring error**, where a difference has a 95 % interval: its nearer end lies at least a
  twentieth of the interval's width from zero, for ratios of times from 1. The interval comes from 2,000 random draws,
  for times from 10,000, and other draws would move its ends by less than that. Nearer to zero, a lead is on the edge of
  the measuring error, and we do not call it clear.
- **Time:** a multiple of `load()`'s, then the seconds (the times of all files from which every reader got text, added
  up; read one after the other, without a GPU), and the median time of a file. The ratios below each table stand with
  their 95 % intervals.

### PDF

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Failed, of 30,000 | No visible word, of 26,351 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.7 % | **98.1 %** | 86.0 % | **98.0 %** | **96.1 %** | **30** | 80 |
| DocTwill `ingest()` | 97.6 % | 97.3 % | 86.2 % | 97.9 % | 95.4 % | **30** | 80 |
| Tika | **98.0 %** | 93.2 % | 0.0 % | 97.9 % | 88.9 % | 43 | **67** |
| Xberg | 97.2 % | 96.7 % | 14.3 % | 97.4 % | 94.6 % | 41 | 91 |
| MarkItDown | 95.3 % | 93.9 % | 10.5 % | 79.5 % | 82.7 % | 240 | 265 |
| Docling † | 92.5 % | 96.6 % | **86.5 %** | 86.4 % | 94.2 % | 130 | 415 |
| PyMuPDF4LLM † | 95.5 % | 96.2 % | 5.4 % | 62.5 % | 95.4 % | 645 | 646 |

**First by the rules of 0.3.2, not by the new ones:** words found, all words together: Tika (97.9 %, `load()` 95.5 %).

Merged cells are counted on 552 tables of the public collection SciTSR, each cut out of a scientific paper
([more](#merged-cells)); Tika writes no tables for a PDF. PyMuPDF4LLM and Xberg mark merged cells of a PDF only when
asked for tables as HTML or as data; then they keep 50.6 % and 33.4 %. On merged cells Docling is first, but not surely
ahead of DocTwill; it is also first when empty cells are read as part of the heading before them. By the rule of 0.3.2,
which does not know the arrow, `ingest()` keeps 83.0 %.

Every reader was given all 30,000 PDFs among the public files, not a sample. Words are counted on the 26,351 PDFs in
which a person sees words; almost all the others are scans or have none. Words found, file by file against Tika:
`load()` gives more on 3,809 files, Tika on 12,143, both the same on 10,399; `ingest()` gives more on 3,729 files, Tika
on 12,478, both the same on 10,144.

**Words in PDF by the rules of 0.3.2**, without the four new ones, all of which help DocTwill:

| Reader | Words found | Words really there | Words found, all words together | Words really there, all words together |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.1 % | **97.8 %** | 95.5 % | **95.4 %** |
| DocTwill `ingest()` | 96.0 % | 96.9 % | 95.4 % | 94.7 % |
| Tika | **98.0 %** | 93.2 % | **97.9 %** | 89.1 % |
| Xberg | 96.2 % | 96.4 % | 95.8 % | 94.2 % |
| MarkItDown | 95.3 % | 93.9 % | 79.2 % | 83.0 % |
| Docling † | 91.1 % | 96.4 % | 84.0 % | 93.8 % |
| PyMuPDF4LLM † | 95.1 % | 96.0 % | 61.7 % | 95.1 % |

PyMuPDF4LLM read 29,355 of the 30,000 PDFs; 595 of its 645 failures were time-outs. On the 25,354 PDFs from which every
reader got text it needed 576 MiB (median) and at most 1,763; the memory of the other readers stands under [The five
formats together](#the-five-formats-together).

The share of all PDF words that a person sees, by half of the [public files](#public-files):

| Reader | First half | Second half | First half, rules of 0.3.2 | Second half, rules of 0.3.2 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.1 % | 97.8 % | 95.6 % | 95.2 % |
| DocTwill `ingest()` | 98.0 % | 97.8 % | 95.5 % | 95.1 % |
| Tika | 97.6 % | 98.4 % | 97.6 % | 98.3 % |
| Xberg | 97.2 % | 97.8 % | 95.6 % | 96.0 % |
| MarkItDown | 77.5 % | 82.2 % | 77.3 % | 81.9 % |
| Docling † | 85.2 % | 88.0 % | 82.8 % | 85.6 % |
| PyMuPDF4LLM † | 61.2 % | 64.3 % | 60.4 % | 63.4 % |

`load()` against each other reader, file by file: the PDF words that a person sees and that `load()` gives, minus those
that the other reader gives, in points (below zero: `load()` gives fewer), with the 95 % interval, and on how many PDFs
each gives more. PDF words are counted on 14,940 PDFs of the first half and 11,411 of the second.

| Reader | All PDFs | All PDFs, rules of 0.3.2 | First half | Second half | Second minus first | PDFs where `load()` gives more | PDFs where the other gives more |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Tika | −0.37 (−0.48 to −0.26) | −1.95 (−2.08 to −1.83) | −0.30 (−0.43 to −0.16) | −0.46 (−0.61 to −0.31) | −0.16 (−0.37 to +0.06) | 3,809 | 12,143 |
| Xberg | +0.43 (+0.32 to +0.55) | −0.14 (−0.28 to −0.01) | +0.44 (+0.27 to +0.60) | +0.42 (+0.26 to +0.58) | −0.02 (−0.26 to +0.22) | 8,420 | 7,045 |
| MarkItDown | +2.38 (+2.14 to +2.65) | +0.81 (+0.57 to +1.07) | +2.43 (+2.10 to +2.81) | +2.32 (+1.98 to +2.67) | −0.11 (−0.56 to +0.36) | 5,985 | 10,448 |
| Docling † | +5.19 (+4.96 to +5.42) | +4.94 (+4.71 to +5.19) | +5.23 (+4.93 to +5.54) | +5.14 (+4.80 to +5.50) | −0.09 (−0.56 to +0.35) | 16,277 | 2,994 |
| PyMuPDF4LLM † | +2.17 (+1.97 to +2.38) | +1.01 (+0.80 to +1.22) | +2.14 (+1.87 to +2.42) | +2.22 (+1.92 to +2.56) | +0.08 (−0.38 to +0.49) | 8,293 | 9,028 |

On the second half `load()` is not measurably worse against any other reader than on the first: every change between the
halves holds zero in its interval.

The layout of PDF pages stands under [Layout of PDF pages: olmOCR-bench](#layout-of-pdf-pages-olmocr-bench).

**Right answers in PDF**, searching all files:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 35.5 % | 34.9 % | 47.9 % | 38.4 % | 47.4 % | 28.0 % | 27.2 % |
| DocTwill `ingest()` | 38.2 % | 35.6 % | 50.0 % | 40.6 % | 45.9 % | 32.0 % | 40.4 % |
| Tika | 35.6 % | 33.6 % | 43.0 % | 39.9 % | 48.1 % | 30.1 % | 31.6 % |
| Xberg | 34.9 % | 32.2 % | 48.6 % | 36.2 % | 43.7 % | 28.9 % | 28.9 % |
| MarkItDown | 33.6 % | 27.5 % | 46.5 % | 34.1 % | 47.4 % | 28.7 % | 31.6 % |
| Docling † | 32.8 % | 30.2 % | 42.3 % | 31.2 % | 44.4 % | 29.1 % | 28.9 % |
| PyMuPDF4LLM † | 36.5 % | 33.6 % | 50.0 % | 34.1 % | 51.1 % | 27.7 % | 33.3 % |

Given the right file:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 49.4 % | 53.0 % | 68.3 % | 50.0 % | 61.5 % | 45.6 % | 34.2 % |
| DocTwill `ingest()` | 49.1 % | 49.7 % | 63.4 % | 50.0 % | 56.3 % | 51.2 % | 43.9 % |
| Tika | 50.8 % | 51.7 % | 63.4 % | 55.8 % | 63.7 % | 49.6 % | 37.7 % |
| Xberg | 49.0 % | 53.7 % | 64.1 % | 50.7 % | 60.0 % | 49.9 % | 33.3 % |
| MarkItDown | 45.6 % | 40.9 % | 62.7 % | 49.3 % | 57.8 % | 47.0 % | 34.2 % |
| Docling † | 45.3 % | 49.7 % | 58.5 % | 42.0 % | 57.8 % | 46.4 % | 35.1 % |
| PyMuPDF4LLM † | 50.1 % | 50.3 % | 64.1 % | 48.6 % | 63.0 % | 50.6 % | 43.9 % |

Behind the columns: all six sets 866 questions; set F 149 questions; set E 142 questions; set D 138 questions; set C 135
questions; set A 15 makers, 188 questions; set B 114 questions. Most right answers, all six sets: DocTwill `ingest()`
searching all files (38.2 %), Tika given the right file (50.8 %). On the blind set alone (149 questions): DocTwill
`ingest()` (35.6 %) and Xberg (53.7 %). None of these leads is clear of the next other reader.

**Time in PDF**, the 25,354 PDFs from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **545.2** | **10.2** |
| DocTwill `ingest()` | 1.3× | 685.6 | 12.7 |
| Tika | 1.7× | 901.4 | 16.3 |
| Xberg | 3.1× | 1,671 | 22.9 |
| MarkItDown | 37× | 20,244 | 303.4 |
| Docling † | 533× | 290,698 | 3,251.8 |
| PyMuPDF4LLM † | 80× | 43,689 | 588.9 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,449 to 896.6 (1.62, 1.56 to 1.68); Xberg 3,080 to 879.1 (3.50, 3.31 to 3.73); MarkItDown 26,172 to 699.9 (37.4,
36.6 to 38.2); Docling 336,337 to 680.9 (494, 478 to 510); PyMuPDF4LLM 45,953 to 582.2 (78.9, 77.2 to 80.6). Files that
took more than 300 seconds are in no ratio: Docling on 243; these numbers are not comparable ([why](#speed-and-memory)).

### Word

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 20,000 | No visible word, of 19,818 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | **99.6 %** | **99.6 %** | **99.95 %** | **99.4 %** | 0.11 | **0** | **0** |
| DocTwill `ingest()` | 99.93 % | 98.4 % | 97.6 % | 99.93 % | 98.3 % | 0.38 | **0** | **0** |
| Tika | 99.88 % | 97.4 % | 0.6 % | 99.87 % | 97.8 % | 0.29 | 40 | 4 |
| Xberg | 98.0 % | 97.8 % | 0.1 % | 98.9 % | 96.6 % | 4.2 | 76 | 21 |
| MarkItDown | 98.2 % | 97.5 % | 1.0 % | 97.8 % | 98.5 % | 4.8 | 51 | 29 |
| Docling † | 97.8 % | 93.2 % | 97.6 % | 97.9 % | 82.2 % | 12 | 79 | 26 |

Merged cells are counted on 2,417 Word files ([more](#merged-cells)). `load()` leads on merged cells; Docling's tables
as data come close (99.1 %). By the rule of 0.3.2, which does not know the arrow, `ingest()` keeps 75.2 %.

Every reader was given all 20,000 Word files among the public files. Words are counted on the 19,818 files in which a
person sees words; the others have none, or our reference program could not read them. Words found, file by file against
Tika: `load()` gives more on 816 files, Tika on 1,421, both the same on 17,581; `ingest()` gives more on 804 files, Tika
on 1,776, both the same on 17,238. On the words found, `load()` has the higher mean, but no clear lead: Tika gives more
of the words on more files (1,421 to 816).

**Words in Word by the rules of 0.3.2**, without the four new ones, all of which help DocTwill:

| Reader | Words found | Words really there | Words found, all words together | Words really there, all words together |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | **99.6 %** | **99.95 %** | **99.3 %** |
| DocTwill `ingest()` | 99.93 % | 98.4 % | 99.93 % | 98.2 % |
| Tika | 99.88 % | 97.4 % | 99.87 % | 97.8 % |
| Xberg | 98.0 % | 97.8 % | 98.9 % | 96.5 % |
| MarkItDown | 98.2 % | 97.5 % | 97.8 % | 98.5 % |
| Docling † | 97.8 % | 93.2 % | 97.9 % | 82.2 % |

**Right answers in Word**, searching all files:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 50.1 % | 52.4 % | 48.9 % | 53.8 % | 59.0 % | 52.0 % | 32.0 % |
| DocTwill `ingest()` | 55.0 % | 59.4 % | 58.6 % | 55.9 % | 63.2 % | 43.1 % | 37.9 % |
| Tika | 50.2 % | 47.6 % | 51.1 % | 54.5 % | 63.2 % | 58.5 % | 30.1 % |
| Xberg | 49.5 % | 48.3 % | 51.1 % | 53.8 % | 58.1 % | 50.2 % | 32.0 % |
| MarkItDown | 47.7 % | 49.7 % | 48.1 % | 51.7 % | 54.7 % | 51.4 % | 30.1 % |
| Docling † | 44.6 % | 46.2 % | 45.1 % | 46.9 % | 53.0 % | 35.9 % | 30.1 % |

Given the right file:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 68.0 % | 68.5 % | 74.4 % | 72.7 % | 69.2 % | 75.4 % | 49.5 % |
| DocTwill `ingest()` | 71.2 % | 75.5 % | 75.9 % | 76.2 % | 75.2 % | 57.7 % | 51.5 % |
| Tika | 67.8 % | 65.0 % | 75.9 % | 74.8 % | 71.8 % | 73.6 % | 46.6 % |
| Xberg | 67.7 % | 66.4 % | 73.7 % | 72.7 % | 71.8 % | 66.5 % | 49.5 % |
| MarkItDown | 69.2 % | 68.5 % | 77.4 % | 75.5 % | 70.9 % | 64.7 % | 49.5 % |
| Docling † | 59.9 % | 61.5 % | 64.7 % | 63.6 % | 64.1 % | 45.6 % | 43.7 % |

Behind the columns: all six sets 671 questions; set F 143 questions; set E 133 questions; set D 143 questions; set C 117
questions; set A 7 makers, 32 questions; set B 103 questions. Most right answers, all six sets: DocTwill `ingest()`
searching all files (55.0 %), DocTwill `ingest()` given the right file (71.2 %). On the blind set alone (143 questions):
DocTwill `ingest()` (59.4 %) and DocTwill `ingest()` (75.5 %). Clear of the next other reader: searching all files on
all six sets together and on the blind set. In set A Word rests on 7 makers, too few for a claim by our rules.

**Time in Word**, the 19,765 files from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **102.7** | **2.5** |
| DocTwill `ingest()` | 1.6× | 166.4 | 3.8 |
| Tika | 4.4× | 452.2 | 10.9 |
| Xberg | 1.3× | 133.0 | 3.5 |
| MarkItDown | 54× | 5,542 | 102.6 |
| Docling † | 206× | 21,111 | 86.0 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 479.9 to 108.7 (4.41, 4.30 to 4.54); Xberg 136.2 to 106.5 (1.28, 1.25 to 1.31); MarkItDown 5,619 to 104.2 (53.9,
52.8 to 54.9); Docling 21,515 to 106.3 (202, 190 to 216). No reader took more than 300 seconds for a file.

### PowerPoint

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 9,452 | No visible word, of 9,189 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.7 %** | 97.8 % | **99.99 %** | **99.6 %** | 96.7 % | 0.45 | 7 | **0** |
| DocTwill `ingest()` | 99.0 % | 97.1 % | 99.1 % | 98.8 % | 96.1 % | 0.37 | 7 | **0** |
| Tika | 99.6 % | 84.7 % | 0.7 % | **99.6 %** | 28.4 % | 0.83 | 9 | 3 |
| Xberg | 99.1 % | 87.0 % | 0.4 % | 99.4 % | 90.3 % | 3.2 | **5** | 9 |
| MarkItDown | 97.2 % | 86.5 % | 0.4 % | 97.5 % | 90.5 % | 14 | 34 | 36 |
| Docling † | 96.0 % | **98.6 %** | 98.6 % | 96.5 % | **97.2 %** | 20 | 35 | 34 |

**First by the rules of 0.3.2, not by the new ones:** words found: `load()` and Tika (99.6 %).

Merged cells are counted on 505 PowerPoint files ([more](#merged-cells)). `load()` leads on merged cells. By the rule of
0.3.2, which does not know the arrow, `ingest()` keeps 89.6 %.

Every reader was given all 9,452 PowerPoint files among the public files. Words are counted on the 9,189 files in which
a person sees words; almost all the others have none. Words found, file by file against Tika: `load()` gives more on 356
files, Tika on 1,023, both the same on 7,810; `ingest()` gives more on 297 files, Tika on 1,893, both the same on 6,999.
On the words found, `load()` has the higher mean, but no clear lead: Tika gives more of the words on more files (1,023
to 356). By the older reference, the plain text of the files, Xberg leads on the words found (99.6 % against `load()`'s
99.4 %).

**Words in PowerPoint by the rules of 0.3.2**, without the four new ones, all of which help DocTwill:

| Reader | Words found | Words really there | Words found, all words together | Words really there, all words together |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | 97.7 % | 99.2 % | 96.6 % |
| DocTwill `ingest()` | 98.9 % | 97.0 % | 98.4 % | 95.9 % |
| Tika | **99.6 %** | 84.7 % | **99.6 %** | 28.6 % |
| Xberg | 99.1 % | 87.1 % | 99.4 % | 90.3 % |
| MarkItDown | 97.2 % | 86.5 % | 97.5 % | 90.5 % |
| Docling † | 96.0 % | **98.6 %** | 96.5 % | **97.2 %** |

**Right answers in PowerPoint**, searching all files:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 44.5 % | 49.3 % | 57.5 % | 42.2 % | 41.7 % | 19.5 % | 35.5 % |
| DocTwill `ingest()` | 58.9 % | 59.9 % | 70.9 % | 57.1 % | 63.6 % | 19.6 % | 50.0 % |
| Tika | 47.5 % | 50.0 % | 57.5 % | 45.6 % | 48.5 % | 13.4 % | 41.8 % |
| Xberg | 35.0 % | 38.8 % | 41.8 % | 34.0 % | 35.6 % | 16.4 % | 27.3 % |
| MarkItDown | 38.7 % | 38.8 % | 43.3 % | 38.8 % | 43.9 % | 16.4 % | 32.7 % |
| Docling † | 44.3 % | 48.7 % | 58.2 % | 39.5 % | 43.2 % | 19.5 % | 36.4 % |

Given the right file:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 68.7 % | 75.0 % | 80.6 % | 65.3 % | 64.4 % | 51.6 % | 59.1 % |
| DocTwill `ingest()` | 70.3 % | 75.7 % | 79.9 % | 70.1 % | 71.2 % | 41.4 % | 57.3 % |
| Tika | 73.1 % | 80.9 % | 82.1 % | 68.7 % | 71.2 % | 48.1 % | 64.5 % |
| Xberg | 65.6 % | 71.1 % | 74.6 % | 66.0 % | 62.1 % | 47.5 % | 54.5 % |
| MarkItDown | 67.8 % | 74.3 % | 76.9 % | 66.0 % | 66.7 % | 48.5 % | 56.4 % |
| Docling † | 65.2 % | 73.7 % | 73.1 % | 59.9 % | 63.6 % | 50.6 % | 55.5 % |

Behind the columns: all six sets 706 questions; set F 152 questions; set E 134 questions; set D 147 questions; set C 132
questions; set A 4 makers, 31 questions; set B 110 questions. Most right answers, all six sets: DocTwill `ingest()`
searching all files (58.9 %), Tika given the right file (73.1 %). On the blind set alone (152 questions): DocTwill
`ingest()` (59.9 %) and Tika (80.9 %). Clear of the next other reader: searching all files on all six sets together. In
set A PowerPoint rests on 4 makers, too few for a claim by our rules.

**Time in PowerPoint**, the 9,140 files from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | 1.0× | 62.4 | 4.3 |
| DocTwill `ingest()` | 1.8× | 113.4 | 7.2 |
| Tika | 12× | 777.3 | 39.9 |
| Xberg | **0.9×** | **58.1** | **4.0** |
| MarkItDown | 12× | 771.0 | 39.6 |
| Docling † | 322× | 20,081 | 527.0 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 788.9 to 63.2 (12.5, 12.0 to 13.0); Xberg 58.6 to 62.9 (0.93, 0.90 to 0.97); MarkItDown 774.4 to 62.8 (12.3, 11.5
to 13.2); Docling 20,097 to 62.8 (320, 304 to 337). No reader took more than 300 seconds for a file.

### Excel

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 15,000 | No visible word, of 14,892 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **97.2 %** | **99.0 %** | 99.5 % | **99.6 %** | 0.00053 | **2** | **0** |
| DocTwill `ingest()` | **99.5 %** | 92.5 % | 80.6 % | **99.7 %** | 98.7 % | 0.066 | **2** | **0** |
| Tika | 99.2 % | 90.3 % | 2.0 % | 97.4 % | 90.9 % | 0.099 | 5 | 4 |
| Xberg | 92.6 % | 90.3 % | 1.9 % | 22.0 % | 88.0 % | 1.3 | 29 | 26 |
| MarkItDown | 92.6 % | 68.7 % | 1.9 % | 31.0 % | 74.6 % | 16 | 349 | 338 |
| Docling † | 94.3 % | 75.3 % | 94.4 % | 51.2 % | 83.7 % | 17 | 295 | 282 |

Merged cells are counted on 4,577 Excel workbooks ([more](#merged-cells)). `load()` leads on merged cells, `ingest()` is
behind Docling. By the rule of 0.3.2, which does not know the arrow, `ingest()` keeps 73.4 %.

Every reader was given all 15,000 Excel workbooks among the public files. Words are counted on the 14,892 workbooks for
which our reference, what LibreOffice shows, holds words. Words found, file by file against Tika: `load()` gives more on
967 files, Tika on 1,009, both the same on 12,916; `ingest()` gives more on 1,045 files, Tika on 1,158, both the same on
12,689. On the words found, `load()` has the higher mean, but no clear lead: Tika gives more of the words on more files
(1,009 to 967). By the older reference, which takes only the cells with text on the visible sheets and no numbers, Tika
leads on the words found (99.87 % against `load()`'s 98.2 % and `ingest()`'s 98.3 %).

**Words in Excel by the rules of 0.3.2**, without the four new ones, all of which help DocTwill:

| Reader | Words found | Words really there | Words found, all words together | Words really there, all words together |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **97.2 %** | 99.5 % | **99.6 %** |
| DocTwill `ingest()` | **99.5 %** | 92.5 % | **99.7 %** | 98.7 % |
| Tika | 99.2 % | 90.3 % | 97.4 % | 90.9 % |
| Xberg | 92.6 % | 90.3 % | 22.0 % | 88.0 % |
| MarkItDown | 92.6 % | 68.7 % | 31.0 % | 74.6 % |
| Docling † | 94.3 % | 75.3 % | 51.2 % | 83.7 % |

Values count the way the sheet shows them, so 12.5 % and not 0.125. Over all words together, a few very large workbooks
decide the result. Xberg, MarkItDown and Docling cut the largest short or do not read them, and give 22.0 %, 31.0 % and
51.2 % of all Excel words, `load()` 99.5 % and Tika 97.4 %.

**Right answers in Excel**, searching all files:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 27.3 % | 33.1 % | 34.3 % | 33.8 % | 22.2 % | 20.3 % | 13.2 % |
| DocTwill `ingest()` | 28.8 % | 31.8 % | 32.8 % | 37.2 % | 28.1 % | 12.5 % | 18.9 % |
| Tika | 25.9 % | 34.5 % | 31.3 % | 30.3 % | 20.9 % | 18.8 % | 12.3 % |
| Xberg | 26.7 % | 31.8 % | 32.8 % | 30.3 % | 23.5 % | 21.9 % | 14.2 % |
| MarkItDown | 12.3 % | 11.5 % | 13.4 % | 16.6 % | 5.2 % | 17.2 % | 13.2 % |
| Docling † | 16.0 % | 19.6 % | 13.4 % | 22.8 % | 12.4 % | 17.2 % | 9.4 % |

Given the right file:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 58.8 % | 66.2 % | 69.4 % | 64.1 % | 58.2 % | 56.2 % | 30.2 % |
| DocTwill `ingest()` | 58.8 % | 67.6 % | 59.0 % | 63.4 % | 57.5 % | 65.6 % | 37.7 % |
| Tika | 58.9 % | 64.9 % | 66.4 % | 63.4 % | 62.7 % | 54.7 % | 32.1 % |
| Xberg | 54.9 % | 56.8 % | 59.7 % | 60.7 % | 60.1 % | 57.8 % | 29.2 % |
| MarkItDown | 50.9 % | 54.7 % | 58.2 % | 56.6 % | 49.7 % | 56.2 % | 27.4 % |
| Docling † | 34.7 % | 37.8 % | 32.8 % | 41.4 % | 31.4 % | 39.1 % | 25.5 % |

Behind the columns: all six sets 750 questions; set F 148 questions; set E 134 questions; set D 145 questions; set C 153
questions; set A 64 questions; set B 106 questions. Most right answers, all six sets: DocTwill `ingest()` searching all
files (28.8 %), Tika given the right file (58.9 %). On the blind set alone (148 questions): Tika (34.5 %) and DocTwill
`ingest()` (67.6 %). None of these leads is clear of the next other reader.

**Time in Excel**, the 14,577 workbooks from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **128.5** | **1.3** |
| DocTwill `ingest()` | 2.4× | 304.0 | 2.7 |
| Tika | 5.1× | 650.9 | 6.7 |
| Xberg | 4.8× | 615.5 | 5.0 |
| MarkItDown | 76× | 9,819 | 46.6 |
| Docling † | 79× | 10,184 | 31.9 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,473 to 333.6 (4.42, 4.06 to 4.77); Xberg 918.2 to 330.8 (2.78, 2.54 to 3.03); MarkItDown 10,029 to 131.6 (76.2,
72.9 to 79.6); Docling 12,915 to 179.9 (71.8, 67.2 to 76.7). No reader took more than 300 seconds for a file.

### Excel with macros

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 7,400 | No visible word, of 6,957 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **94.3 %** | **99.0 %** | 97.8 % | **97.4 %** | 0.0054 | **0** | **2** |
| DocTwill `ingest()` | **98.5 %** | 84.0 % | 74.7 % | **98.1 %** | 94.5 % | 0.100 | **0** | **2** |
| Tika | 98.2 % | 63.4 % | 0.4 % | 76.2 % | 49.1 % | 0.45 | 9 | 11 |
| Xberg | 89.7 % | 65.7 % | 0.1 % | 28.4 % | 55.1 % | 8.5 | 40 | 41 |
| MarkItDown | 88.7 % | 35.2 % | 0.1 % | 29.8 % | 26.9 % | 46 | 406 | 346 |
| Docling † | 93.2 % | 55.4 % | 93.0 % | 52.4 % | 43.1 % | 270 | 185 | 169 |

Merged cells are counted on 3,345 Excel workbooks with macros ([more](#merged-cells)). `load()` leads on merged cells,
`ingest()` is behind Docling. By the rule of 0.3.2, which does not know the arrow, `ingest()` keeps 65.6 %.

Every reader was given all 7,400 Excel workbooks with macros among the public files. Words are counted on the 6,957
workbooks for which our reference, what LibreOffice shows, holds words; for 277 there is none. Words found, file by file
against Tika: `load()` gives more on 794 files, Tika on 1,119, both the same on 5,044; `ingest()` gives more on 973
files, Tika on 1,105, both the same on 4,879. On the words found, `ingest()` has the higher mean, but no clear lead:
Tika gives more of the words on more files (1,105 to 973). By the older reference, which takes only the cells with text
on the visible sheets and no numbers, Tika leads on the words found (99.7 % against `load()`'s 97.1 % and `ingest()`'s
97.1 %).

**Words in Excel with macros by the rules of 0.3.2**, without the four new ones, all of which help DocTwill:

| Reader | Words found | Words really there | Words found, all words together | Words really there, all words together |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **94.2 %** | 97.8 % | **97.4 %** |
| DocTwill `ingest()` | **98.5 %** | 83.9 % | **98.1 %** | 94.5 % |
| Tika | 98.2 % | 63.4 % | 76.2 % | 49.1 % |
| Xberg | 89.7 % | 65.7 % | 28.4 % | 55.1 % |
| MarkItDown | 88.7 % | 35.2 % | 29.8 % | 26.8 % |
| Docling † | 93.2 % | 55.4 % | 52.4 % | 43.1 % |

**Right answers in Excel with macros**, searching all files:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 18.9 % | 21.9 % | 23.9 % | 23.9 % | 29.0 % | 8.8 % | 18.1 % |
| DocTwill `ingest()` | 25.3 % | 28.1 % | 31.9 % | 29.3 % | 37.1 % | 16.1 % | 23.0 % |
| Tika | 17.7 % | 18.5 % | 20.9 % | 24.2 % | 28.2 % | 10.1 % | 17.2 % |
| Xberg | 16.3 % | 13.7 % | 20.6 % | 25.6 % | 31.0 % | 5.3 % | 14.9 % |
| MarkItDown | 2.4 % | 2.3 % | 2.3 % | 4.6 % | 2.3 % | 2.0 % | 3.9 % |
| Docling † | 10.9 % | 9.6 % | 15.0 % | 14.5 % | 21.6 % | 2.6 % | 12.7 % |

Given the right file:

| Reader | All six sets | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 49.2 % | 60.8 % | 59.3 % | 59.4 % | 60.9 % | 22.8 % | 51.0 % |
| DocTwill `ingest()` | 44.2 % | 46.7 % | 57.8 % | 52.0 % | 56.0 % | 22.3 % | 44.0 % |
| Tika | 43.6 % | 47.3 % | 54.7 % | 57.0 % | 58.9 % | 20.9 % | 43.9 % |
| Xberg | 38.5 % | 35.9 % | 51.1 % | 48.2 % | 56.0 % | 14.9 % | 43.0 % |
| MarkItDown | 23.5 % | 28.7 % | 26.6 % | 36.1 % | 28.4 % | 9.9 % | 21.9 % |
| Docling † | 22.9 % | 22.6 % | 30.9 % | 26.6 % | 36.2 % | 11.7 % | 24.1 % |

Behind the columns: all six sets 864 questions; set F 57 makers, 127 questions; set E 51 makers, 140 questions; set D 55
makers, 132 questions; set C 58 makers, 138 questions; set A 42 makers, 220 questions; set B 38 makers, 107 questions.
Most right answers, all six sets: DocTwill `ingest()` searching all files (25.3 %), DocTwill `load()` given the right
file (49.2 %). On the blind set alone (127 questions; the shares are means over their 57 makers): DocTwill `ingest()`
(28.1 %) and DocTwill `load()` (60.8 %). Clear of the next other reader: searching all files on all six sets together
and on the blind set; given the right file on all six sets together and on the blind set. The questions on formulas and
macros are a block of their own, under [Formulas and macros of XLSM workbooks](#formulas-and-macros-of-xlsm-workbooks).

**Time in Excel with macros**, the 6,680 workbooks from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **103.2** | **5.4** |
| DocTwill `ingest()` | 4.8× | 499.2 | 19.3 |
| Tika | 5.7× | 583.1 | 29.6 |
| Xberg | 5.5× | 564.6 | 28.5 |
| MarkItDown | 98× | 10,147 | 406.3 |
| Docling † | 92× | 9,466 | 328.0 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,317 to 194.9 (6.76, 6.31 to 7.31); Xberg 883.4 to 218.4 (4.04, 3.82 to 4.29); MarkItDown 10,594 to 107.5 (98.5,
93.4 to 104); Docling 15,316 to 158.3 (96.8, 91.8 to 102). No reader took more than 300 seconds for a file.

### Merged cells

A heading can span several columns of a table, and a label several rows. Can one still tell from a reader's output which
values belong to it? For each column under such a heading the test takes the first value below it, for each row beside
such a label the first value to its right, and counts how many of these pairs the output still ties together: by a span,
by the text repeated in the cells that it covers (in a passage also in the line right above the row) or an arrow there
that points to it, or by a joined name such as `2023 / Revenue` or `2023 Revenue`; in Office files only `ingest()`
writes the second. A cell in which a reader ran several columns together keeps nothing. The text once with empty cells
after it does not count, since an empty cell looks the same. The first column and the first row are left out, because
there every reader writes the text, and so is a title over the whole table. For `ingest()` one passage has to show the
tie. The output is what one hands to a language model: Markdown, and for Tika its XHTML, because the plain text of the
other columns holds no tables.

This test is not blind: merged cells have been a goal of DocTwill from the beginning, an [earlier
study](../benchmarks/engines/merged/README.md) of our own and about half of the public files were used in its
development, and unreleased states of this version were counted by it before the release ([rule
15](../benchmarks/claims/CONDITIONS-040.md)). The test looks at places, not at meaning: a merged cell among the values
counts like a heading, and so does a title whose merge stops before the table does. The PDFs hold one table each, all
from scientific papers, so finding a table on a full page is not tested, and we do not know whether the models of
Docling and PyMuPDF4LLM were trained on them.

As a control, LibreOffice wrote 800 of these files, 200 of each Office format, as HTML, and the same program read them:
23,620 of 23,894 pairs were kept, in the 788 files that it could write. LibreOffice leaves out hidden columns but counts
them in its spans, computes formulas anew and writes some rows too short; with nothing hidden, 50 lost pairs remain.

- **Merged cells:** the share of the pairs that the output keeps, as in the tables above: an average over the files,
  with its 95 % interval. A file that a reader did not finish counts as nothing kept.
- **Rule of 0.3.2:** where `ingest()` does not repeat a long text in a covered cell, it writes `←` or `↑` there. A cell
  with nothing but such an arrow is read as the text of the nearest filled cell to its left or above it, in the same
  table and the same passage. That helps DocTwill, and no other reader that we know writes such an arrow. So `ingest()`
  has a second row, by the rule of 0.3.2, for which an arrow is a sign like any other; it takes no part in the bold
  values.
- **Second half:** the same on the second half of the [public files](#public-files).
- **Across columns, down rows, both ways:** the same for headings that span columns, for labels that span rows and for
  cells that span both.
- **Minus the best other reader:** both calls of DocTwill, with the 95 % interval. By the rule DocTwill leads only where
  this interval lies above 0 over all files and in each half of them (SciTSR has no halves), also with the lines above a
  table counted. We do not call it a lead either where the structured tables of another reader keep as much as that call
  does in the column, or more.
- **Lines above a table counted:** a heading that a reader writes in a line of its own above a table does not count as
  kept, because the line does not say over which columns it stood. That is a judgement of ours. So DocTwill and Docling
  were counted once more, with such a line read as a heading of all columns; the other readers, counted so in Word,
  PowerPoint and PDF, stay behind them.
- **False pairs:** how often the nearest value outside the merged cell stands under it or beside it all the same. Less
  is better.
- **Empty cells filled:** many people, and language models, read a heading with empty cells after it as a span. So both
  shares once more, with an empty cell read as the text of the nearest filled cell to its left or, for labels, above it.
- **Made-up tables:** 100 layouts for each format (PDF, Word, PowerPoint and Excel), drawn by our program from the hash
  of the commit that made the rule. In the PDFs a line is drawn around every cell, so they say nothing about tables
  without such lines. Counted is how many merged cells have all their pairs and no false one, and how many tables have
  every text in its place as well. `ingest()` gives passages and no whole tables, so for it only the merged cells are
  counted.
- **Structured tables:** the same count on the tables that DocTwill (`include_table_cells=True`), Xberg and Docling also
  offer to programs; PyMuPDF4LLM writes its tables as HTML with spans when asked (`table_output="html"`), counted here
  in the same way; MarkItDown and Tika have none.

**Merged cells in PDF**: 552 of the 3,000 tables in the test part of
[SciTSR](https://github.com/Academic-Hammer/SciTSR), a public collection made by others, with 2,629 pairs from 492
papers; the other tables have no such pair. Each table is cut out of a scientific paper as a PDF of its own. The 30,000
PDFs of the other columns cannot be used, since a PDF does not say which cells are merged. Tika writes a PDF as lines of
text, without tables, so it can neither keep a pair there nor make a false one.

| Reader | Merged cells | 95 % interval | Across columns | Down rows | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.0 % | 83.0 to 88.8 | 84.8 % | **87.6 %** | 1.2 % |
| DocTwill `ingest()` | 86.2 % | 83.2 to 88.9 | 84.9 % | **87.6 %** | 1.2 % |
| DocTwill `ingest()`, rule of 0.3.2 | 83.0 % | 79.8 to 86.0 | 80.8 % | 87.6 % | 1.2 % |
| Tika | 0.0 % | 0.0 to 0.0 | 0.0 % | 0.0 % | **0.0 %** |
| Xberg | 14.3 % | 11.6 to 17.2 | 16.5 % | 4.9 % | 0.7 % |
| MarkItDown | 10.5 % | 8.3 to 12.8 | 12.5 % | 1.3 % | 1.4 % |
| Docling † | **86.5 %** | 83.6 to 89.1 | **88.3 %** | 78.2 % | 1.5 % |
| PyMuPDF4LLM † | 5.4 % | 3.8 to 7.1 | 2.5 % | 13.8 % | 0.5 % |

PyMuPDF4LLM and Xberg mark merged cells of a PDF only when asked for tables as HTML or as data; then they keep 50.6 %
and 33.4 %.

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.9 % | 1.5 % | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 87.2 % | 2.0 % | **100.0 %** | not counted |
| DocTwill `ingest()`, rule of 0.3.2 | 84.1 % | 1.8 % | 74.0 % | not counted |
| Tika | 0.0 % | **0.0 %** | 0.0 % | 0.0 % |
| Xberg | 39.1 % | 5.2 % | 3.2 % | 0.0 % |
| MarkItDown | 17.6 % | 4.1 % | 1.3 % | 0.0 % |
| Docling † | **87.8 %** | 2.5 % | 31.3 % | 0.0 % |
| PyMuPDF4LLM † | 9.6 % | 4.4 % | 8.5 % | 0.0 % |

| Minus the best other reader, points | All tables |
| --- | ---: |
| DocTwill `load()` | −0.5 (−3.9 to +3.0) |
| DocTwill `ingest()` | −0.3 (−3.8 to +3.1) |
| DocTwill `ingest()`, rule of 0.3.2 | −3.5 (−7.1 to +0.1) |
| DocTwill `load()`, lines above a table counted | +2.4 (−0.5 to +5.5) |
| DocTwill `ingest()`, lines above a table counted | +2.9 (−0.1 to +6.0) |
| DocTwill `ingest()`, rule of 0.3.2, lines above a table counted | −0.2 (−3.5 to +3.1) |

The best other reader is Docling: neither call is surely ahead or surely behind. With the lines above a table counted,
`load()` keeps 89.3 %, `ingest()` 89.8 % (86.7 % by the rule of 0.3.2) and Docling 86.9 %. All readers by merged cells:
Docling, DocTwill `ingest()`, DocTwill `load()`, Xberg, MarkItDown, PyMuPDF4LLM, Tika; with empty cells filled: the same
order.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **85.7 %** | 1.2 % | **100.0 %** | **100.0 %** |
| Xberg | 33.4 % | 1.4 % | 29.1 % | 0.0 % |
| Docling † | 85.2 % | 1.6 % | 30.3 % | 0.0 % |
| PyMuPDF4LLM † | 50.6 % | **0.9 %** | 61.4 % | 49.0 % |

**Merged cells in Word**: 2,417 of the 20,000 public Word files, from 933 makers, with 53,867 pairs in 8,046 tables: all
in which our program found such a pair. Our program cannot read the XML of 36 more files; they are left out for every
reader, and we do not know how many of them have such a pair.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | 99.3 to 99.8 | **99.6 %** | **99.7 %** | **99.4 %** | **99.96 %** | **0.1 %** |
| DocTwill `ingest()` | 97.6 % | 96.7 to 98.3 | 97.8 % | 96.7 % | 99.3 % | 98.1 % | **0.1 %** |
| DocTwill `ingest()`, rule of 0.3.2 | 75.2 % | 70.2 to 79.3 | 76.9 % | 64.7 % | 95.5 % | 84.9 % | 0.1 % |
| Tika | 0.6 % | 0.3 to 1.0 | 0.5 % | 1.1 % | 0.02 % | 0.2 % | 3.1 % |
| Xberg | 0.1 % | 0.01 to 0.3 | 0.2 % | 0.01 % | 0.3 % | 0.1 % | **0.1 %** |
| MarkItDown | 1.0 % | 0.5 to 1.6 | 0.9 % | 0.5 % | 1.7 % | 0.8 % | 3.8 % |
| Docling † | 97.6 % | 96.4 to 98.6 | 97.6 % | 97.5 % | 97.3 % | 98.4 % | **0.1 %** |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | **0.1 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 97.7 % | 4.7 % | **100.0 %** | not counted |
| DocTwill `ingest()`, rule of 0.3.2 | 75.4 % | 1.9 % | 74.0 % | not counted |
| Tika | 75.2 % | 9.8 % | 3.0 % | 0.0 % |
| Xberg | 97.5 % | 5.7 % | 0.0 % | 0.0 % |
| MarkItDown | 48.3 % | 10.0 % | 1.2 % | 0.0 % |
| Docling † | 97.6 % | 5.4 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()` | −0.1 (−1.3 to +1.2) | −0.4 (−2.0 to +1.4) | +0.2 (−1.0 to +1.5) |
| DocTwill `ingest()`, rule of 0.3.2 | −22.5 (−27.5 to −18.5) | −24.3 (−30.0 to −19.5) | −20.7 (−25.2 to −16.7) |
| DocTwill `load()`, lines above a table counted | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()`, lines above a table counted | +0.0 (−1.2 to +1.3) | −0.3 (−1.9 to +1.4) | +0.3 (−0.9 to +1.6) |
| DocTwill `ingest()`, rule of 0.3.2, lines above a table counted | −22.1 (−27.1 to −18.1) | −24.0 (−29.5 to −19.2) | −20.4 (−24.9 to −16.5) |

The best other reader is Docling: `load()` leads; `ingest()` is neither surely ahead nor surely behind. Docling's tables
as data keep 99.1 %, too close to `load()` to call a difference (+0.5 points, −0.2 to +1.5); DocTwill's own tables as
data keep 99.96 %. With the lines above a table counted, `load()` keeps 99.6 %, `ingest()` 97.7 % (75.5 % by the rule of
0.3.2) and Docling 97.6 %. All readers by merged cells: DocTwill `load()`, DocTwill `ingest()` = Docling, MarkItDown,
Tika, Xberg; with empty cells filled: DocTwill `load()`, DocTwill `ingest()`, Docling, Xberg, Tika, MarkItDown. Xberg
did not finish 11 of these files, MarkItDown 15 and Docling 17.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | 0.03 % | **100.0 %** | **100.0 %** |
| Xberg | 0.1 % | 0.1 % | 0.0 % | 0.0 % |
| Docling † | 99.1 % | **0.0 %** | **100.0 %** | **100.0 %** |

**Merged cells in PowerPoint**: 505 of the 9,452 public PowerPoint files, from 273 makers, with 5,773 pairs in 1,171
tables: all in which our program found such a pair. Tables that lie wholly beside their slide are left out for every
reader, since nobody sees them. Our program cannot read the XML of 2 more files; they are left out for every reader, and
we do not know how many of them have such a pair.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | 99.97 to 100.0 | **100.0 %** | **99.99 %** | **100.0 %** | **100.0 %** | 0.01 % |
| DocTwill `ingest()` | 99.1 % | 98.3 to 99.7 | 98.6 % | 98.6 % | 99.98 % | **100.0 %** | 0.1 % |
| DocTwill `ingest()`, rule of 0.3.2 | 89.6 % | 86.4 to 92.4 | 89.9 % | 85.4 % | 97.0 % | 94.7 % | 0.1 % |
| Tika | 0.7 % | 0.1 to 1.6 | 0.01 % | 0.7 % | 0.5 % | 0.0 % | 0.03 % |
| Xberg | 0.4 % | 0.01 to 0.9 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| MarkItDown | 0.4 % | 0.03 to 0.9 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| Docling † | 98.6 % | 97.4 to 99.5 | 99.3 % | 98.1 % | 98.7 % | **100.0 %** | 0.01 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | **0.4 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 99.1 % | 4.3 % | **100.0 %** | not counted |
| DocTwill `ingest()`, rule of 0.3.2 | 89.8 % | 1.6 % | 74.0 % | not counted |
| Tika | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| Xberg | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| MarkItDown | 97.8 % | 6.4 % | 0.0 % | 0.0 % |
| Docling † | 98.6 % | 6.0 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()` | +0.5 (−0.7 to +1.9) | +1.9 (+0.1 to +4.3) | −0.7 (−2.4 to +0.7) |
| DocTwill `ingest()`, rule of 0.3.2 | −9.0 (−12.4 to −6.0) | −8.5 (−13.2 to −4.1) | −9.4 (−13.3 to −6.0) |
| DocTwill `load()`, lines above a table counted | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()`, lines above a table counted | +0.5 (−0.7 to +1.9) | +1.9 (+0.1 to +4.3) | −0.7 (−2.4 to +0.7) |
| DocTwill `ingest()`, rule of 0.3.2, lines above a table counted | −8.8 (−12.2 to −5.9) | −8.1 (−12.6 to −3.9) | −9.4 (−13.3 to −6.0) |

The best other reader is Docling: `load()` leads; `ingest()` is neither surely ahead nor surely behind. With the lines
above a table counted, `load()` keeps 99.99 %, `ingest()` 99.1 % (89.8 % by the rule of 0.3.2) and Docling 98.6 %. All
readers by merged cells: DocTwill `load()`, DocTwill `ingest()`, Docling, Tika, Xberg = MarkItDown; with empty cells
filled: DocTwill `load()`, Tika = Xberg, DocTwill `ingest()`, Docling, MarkItDown. MarkItDown did not finish 5 of these
files and Docling 1.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | 0.01 % | **100.0 %** | **100.0 %** |
| Xberg | 0.4 % | **0.0 %** | 0.0 % | 0.0 % |
| Docling † | 98.7 % | **0.0 %** | **100.0 %** | **100.0 %** |

**Merged cells in Excel**: 4,577 of the 15,000 public Excel workbooks, from 1,094 makers, with 383,317 pairs in 27,581
worksheets: all in which our program found such a pair. In 123 of these files the covered cells hold the text as well,
so a reader passes there that only copies cells. Our program cannot read the XML of one more file; that one is left out
for every reader, and we do not know whether it has such a pair.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | 97.7 to 99.87 | **99.1 %** | **98.6 %** | **100.0 %** | **99.8 %** | **0.02 %** |
| DocTwill `ingest()` | 80.6 % | 76.5 to 84.1 | 80.7 % | 75.6 % | 95.8 % | 79.4 % | 0.8 % |
| DocTwill `ingest()`, rule of 0.3.2 | 73.4 % | 68.6 to 77.7 | 73.4 % | 66.4 % | 92.0 % | 74.5 % | 0.8 % |
| Tika | 2.0 % | 0.5 to 5.0 | 1.7 % | 2.2 % | 1.4 % | 0.9 % | 0.03 % |
| Xberg | 1.9 % | 0.4 to 4.8 | 1.6 % | 2.0 % | 1.4 % | 0.9 % | **0.02 %** |
| MarkItDown | 1.9 % | 0.4 to 4.8 | 1.6 % | 2.0 % | 1.4 % | 0.9 % | 0.05 % |
| Docling † | 94.4 % | 92.2 to 96.4 | 94.6 % | 94.1 % | 97.9 % | 98.4 % | 0.1 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.04 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 81.7 % | 3.8 % | **100.0 %** | not counted |
| DocTwill `ingest()`, rule of 0.3.2 | 74.4 % | 2.5 % | 88.1 % | not counted |
| Tika | 95.5 % | 10.8 % | 0.0 % | 0.0 % |
| Xberg | 97.2 % | 10.9 % | 0.0 % | 0.0 % |
| MarkItDown | 88.0 % | 10.4 % | 0.0 % | 0.0 % |
| Docling † | 94.5 % | 8.5 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +4.6 (+2.2 to +7.1) | +4.7 (+2.2 to +7.3) | +4.5 (+2.0 to +7.2) |
| DocTwill `ingest()` | −13.8 (−18.2 to −10.0) | −13.8 (−18.2 to −9.9) | −13.8 (−18.7 to −9.7) |
| DocTwill `ingest()`, rule of 0.3.2 | −21.1 (−25.9 to −16.8) | −21.0 (−25.9 to −16.6) | −21.2 (−26.3 to −16.7) |
| DocTwill `load()`, lines above a table counted | +2.5 (+0.3 to +4.9) | +2.5 (+0.3 to +4.9) | +2.5 (+0.3 to +5.0) |
| DocTwill `ingest()`, lines above a table counted | −9.6 (−13.9 to −6.0) | −9.6 (−13.9 to −6.0) | −9.7 (−14.5 to −5.8) |
| DocTwill `ingest()`, rule of 0.3.2, lines above a table counted | −16.9 (−21.4 to −13.0) | −16.8 (−21.4 to −12.8) | −17.1 (−21.9 to −12.8) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 99.0 %, `ingest()` 86.9 % (79.6 % by the rule of 0.3.2) and Docling 96.5 %. All readers by merged cells: DocTwill
`load()`, Docling, DocTwill `ingest()`, Tika, Xberg = MarkItDown; with empty cells filled: DocTwill `load()`, Xberg,
Tika, Docling, MarkItDown, DocTwill `ingest()`. Tika did not finish 1 of these files, Xberg 4, MarkItDown 109 and
Docling 90.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.02 %** | **100.0 %** | **100.0 %** |
| Xberg | 1.9 % | **0.02 %** | 0.0 % | 0.0 % |
| Docling † | 94.4 % | 0.03 % | **100.0 %** | **100.0 %** |

**Merged cells in Excel with macros**: 3,345 of the 7,400 public Excel workbooks with macros, from 1,332 makers, with
195,820 pairs in 12,030 worksheets: all in which our program found such a pair. In 10 of these files the covered cells
hold the text as well, so a reader passes there that only copies cells.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | 98.4 to 99.5 | **98.8 %** | **98.8 %** | **99.99 %** | **99.4 %** | **0.02 %** |
| DocTwill `ingest()` | 74.7 % | 71.6 to 77.7 | 74.7 % | 68.1 % | 96.8 % | 76.9 % | 1.4 % |
| DocTwill `ingest()`, rule of 0.3.2 | 65.6 % | 61.3 to 69.4 | 65.8 % | 53.8 % | 95.1 % | 72.9 % | 1.3 % |
| Tika | 0.4 % | 0.3 to 0.6 | 0.5 % | 0.5 % | 0.5 % | 0.4 % | 0.1 % |
| Xberg | 0.1 % | 0.05 to 0.2 | 0.1 % | 0.1 % | 0.3 % | 0.02 % | 0.04 % |
| MarkItDown | 0.1 % | 0.1 to 0.2 | 0.2 % | 0.2 % | 0.2 % | 0.02 % | 0.2 % |
| Docling † | 93.0 % | 91.6 to 94.3 | 93.0 % | 91.4 % | 97.2 % | 96.0 % | 0.1 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled |
| --- | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.1 %** |
| DocTwill `ingest()` | 77.0 % | 5.0 % |
| DocTwill `ingest()`, rule of 0.3.2 | 68.0 % | 4.1 % |
| Tika | 91.2 % | 15.1 % |
| Xberg | 92.7 % | 15.3 % |
| MarkItDown | 79.5 % | 14.0 % |
| Docling † | 93.0 % | 11.6 % |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +6.0 (+4.7 to +7.5) | +6.3 (+4.8 to +7.8) | +5.8 (+4.2 to +7.5) |
| DocTwill `ingest()` | −18.3 (−21.3 to −15.4) | −18.4 (−21.8 to −15.1) | −18.3 (−21.4 to −15.2) |
| DocTwill `ingest()`, rule of 0.3.2 | −27.4 (−32.0 to −23.4) | −27.7 (−32.5 to −23.3) | −27.2 (−31.8 to −22.8) |
| DocTwill `load()`, lines above a table counted | +3.1 (+2.1 to +4.1) | +3.1 (+2.0 to +4.2) | +3.1 (+1.8 to +4.4) |
| DocTwill `ingest()`, lines above a table counted | −11.6 (−14.0 to −9.4) | −11.5 (−14.1 to −9.0) | −11.7 (−14.3 to −9.1) |
| DocTwill `ingest()`, rule of 0.3.2, lines above a table counted | −20.7 (−25.5 to −16.8) | −20.8 (−25.6 to −16.7) | −20.5 (−25.3 to −16.4) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 99.1 %, `ingest()` 84.4 % (with 7.5 % false pairs; 75.4 % by the rule of 0.3.2, with 7.4 % false pairs) and
Docling 96.0 %. All readers by merged cells: DocTwill `load()`, Docling, DocTwill `ingest()`, Tika, Xberg = MarkItDown;
with empty cells filled: DocTwill `load()`, Docling, Xberg, Tika, MarkItDown, DocTwill `ingest()`. Tika did not finish 1
of these files, Xberg 14, MarkItDown 233 and Docling 67.

| Structured tables | Merged cells | False pairs |
| --- | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.02 %** |
| Xberg | 0.1 % | 0.04 % |
| Docling † | 93.3 % | 0.1 % |

### The five formats together

The readers that we ran on all five formats, that is, all but PyMuPDF4LLM. Right answers are the mean of the five
formats, each format once, all question sets together; time, memory and failures count the PDF and Office files
together.

| Reader | Right answers, all files | Right answers, right file | Time | Seconds | Median of a file, ms | Memory, MiB | Highest of 75,516 files, MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 35.2 % | 58.8 % | **1.0×** | **942.1** | **4.6** | **148** | **947** |
| DocTwill `ingest()` | 41.3 % | 58.7 % | 1.9× | 1,769 | 7.3 | 200 | 1,985 |
| Tika | 35.4 % | 58.9 % | 3.6× | 3,365 | 14.4 | 731 | 4,643 |
| Xberg | 32.5 % | 55.1 % | 3.2× | 3,042 | 7.9 | 224 | 4,000 |
| MarkItDown | 26.9 % | 51.4 % | 49× | 46,523 | 129.3 | 263 | 2,665 |
| Docling † | 29.7 % | 45.6 % | 373× | 351,539 | 611.9 | 1,180 | 5,915 |

Memory: the median file, at its highest while it is read; every process reads files of one format only. Right answers:
3,857 questions. Time and memory: the 75,516 PDF and Office files from which every reader got text. In all, 81,852 were
read; on the others a reader may have needed more memory.

Memory by format, MiB: the median file / the highest of the files from which every reader got text (PDF 25,354, Word
19,765, PowerPoint 9,140, Excel 14,577, Excel with macros 6,680).

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 219 / 947 | **103** / 424 | 192 / 435 | **113** / **383** | **116** / **497** |
| DocTwill `ingest()` | **214** / **709** | 112 / 348 | 198 / 462 | 450 / 1,985 | 264 / 1,410 |
| Tika | 688 / 4,643 | 610 / 2,437 | 870 / 2,440 | 738 / 3,799 | 860 / 1,475 |
| Xberg | 298 / 4,000 | 113 / **272** | **86** / **132** | 275 / 562 | 265 / 602 |
| MarkItDown | 274 / 2,665 | 224 / 1,299 | 540 / 1,952 | 270 / 2,019 | 269 / 1,391 |
| Docling † | 2,615 / 5,915 | 952 / 2,440 | 1,188 / 2,857 | 944 / 2,959 | 989 / 3,033 |

| Reader | Failed, of 81,852 | Failed, per 10,000 files | No visible word, of 77,207 | No visible word, per 10,000 files |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **39** | **5** | **82** | **11** |
| DocTwill `ingest()` | **39** | **5** | **82** | **11** |
| Tika | 106 | 13 | 89 | 12 |
| Xberg | 191 | 23 | 188 | 24 |
| MarkItDown | 1,080 | 132 | 1,014 | 131 |
| Docling † | 724 | 88 | 926 | 120 |

On the blind set three first places are clear of the next other reader: `ingest()` on Word and Excel files with macros,
all files searched; `load()` on Excel files with macros, with the right file; `ingest()`'s lead with all files searched
on PowerPoint, 9.9 points, and `ingest()`'s lead with the right file on Word, 7.0 points, and Tika's lead with the right
file on PowerPoint, 5.3 points, lie on the edge of the measuring error. With all six sets together four are: `ingest()`
with all files searched on Word, PowerPoint and Excel with macros, and `load()` with the right file on Excel with
macros; Tika's lead with the right file on PowerPoint, 2.8 points, lies on the edge of the measuring error. With about
140 questions to a format, as on the blind set, a share is exact to about 11 points; with all six sets together, 670 to
870 questions, to about 5. The comparison that we fixed before the run is the mean of the five formats; the leads in
single formats are a first look. No second judge has graded these answers, so under our own rules we claim no advantage
from these leads.

**Words left out without a notice.** One notice excuses every missing word of its file, and the readers give notices
very differently: `load()` gives one on 67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling
on 12 %. On the files for which no reader gave a notice, `load()` still leaves out fewer words than every other reader
in DOCX, XLSX and XLSM, per 1,000 words: DOCX 0.13 against Tika's 0.34, XLSX 0.0050 against Tika's 0.56, XLSM 0.033
against Tika's 0.26. In PPTX `load()` leaves out 0.85 per 1,000 words, Tika 0.52.

### Each set on its own

The mean of the five formats, each format once, on the questions whose answer is in their file, and the difference to
Tika in points, paired by question, with its 95 % interval. Only set F is blind. The other five were known, and partly
used, while the reader was being developed. What each set holds stands under [The six question
sets](#the-six-question-sets). Where an interval holds zero, the gap may be chance. No second judge has graded these
answers, so under our own rules we claim no advantage from these leads.

Searching all files:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw (blind) | 719 | 38.3 % | 42.9 % | 36.8 % | +1.5 (−0.9 to +4.0) | +6.1 (+2.5 to +9.9) |
| Set E, public files, third draw | 683 | 42.5 % | 48.8 % | 40.8 % | +1.7 (−0.8 to +4.5) | +8.1 (+4.1 to +11.9) |
| Set D, public files, second draw | 705 | 38.4 % | 44.0 % | 38.9 % | −0.5 (−3.0 to +2.4) | +5.2 (+1.4 to +9.0) |
| Set C, public files, first draw | 675 | 39.9 % | 47.6 % | 41.8 % | −1.9 (−4.9 to +1.0) | +5.8 (+1.9 to +9.9) |
| Set A, benchmark files | 535 | 25.7 % | 24.7 % | 26.2 % | −0.5 (−4.9 to +3.8) | −1.5 (−6.7 to +3.1) |
| Set B, newly collected documents | 540 | 25.2 % | 34.0 % | 26.6 % | −1.4 (−4.0 to +1.2) | +7.4 (+3.9 to +10.6) |

Given the right file:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw (blind) | 719 | 64.7 % | 63.0 % | 62.0 % | +2.8 (−0.03 to +5.5) | +1.1 (−2.9 to +4.8) |
| Set E, public files, third draw | 683 | 70.4 % | 67.2 % | 68.5 % | +1.9 (−0.8 to +4.8) | −1.3 (−5.0 to +2.6) |
| Set D, public files, second draw | 705 | 62.3 % | 62.3 % | 64.0 % | −1.6 (−4.9 to +1.5) | −1.6 (−5.3 to +2.0) |
| Set C, public files, first draw | 675 | 62.8 % | 63.3 % | 65.7 % | −2.8 (−5.9 to +0.3) | −2.4 (−5.9 to +1.2) |
| Set A, benchmark files | 535 | 50.3 % | 47.6 % | 49.4 % | +1.0 (−3.4 to +5.3) | −1.7 (−7.5 to +3.7) |
| Set B, newly collected documents | 540 | 44.8 % | 46.9 % | 45.0 % | −0.2 (−3.3 to +3.0) | +1.9 (−2.0 to +5.6) |

Searching all files, `load()`'s text gives 35.2 % right answers, Tika's 35.4 %; in each question set the gap may be
chance. Given the right file, `ingest()` answers 58.7 % of the questions right, Tika 58.9 %; in each question set the
gap may be chance. Searching all files, `ingest()` answers more questions right than Tika: on the blind set by 6.1
points, on the third draw of the public files by 8.1, on the second draw of the public files by 5.2, on the first draw
of the public files by 5.8 and on the newly collected documents by 7.4, beyond the measuring error; in the other set the
gap may be chance.

`ingest()` minus Tika on the blind set by format, in points. Searching all files: Word +11.9, PowerPoint +9.9, Excel
with macros +9.6, PDF +2.0, Excel −2.7. Given the right file: Word +10.5, Excel +2.7, Excel with macros −0.5, PDF −2.0,
PowerPoint −5.3. Beyond the measuring error, each format on its own: Word searching all files; Excel with macros
searching all files; Word given the right file.

## Answers to questions

One open model, Qwen3.8 Flash Next run in four bits, answered questions from the first three hits that a search finds in
one reader's text, at most 1,600 characters each, and a fixed program graded the answers. The questions were written and
checked by Claude agents, not by people. *Searching all files*: the search runs in all files at once. *Given the right
file*: in the one file that holds the answer. A hit of `ingest()` is one of its search units with the excerpt that it
gives for it; the text of `load()` and of the other readers is cut into windows of 256 words, after the marks of HTML
have left it. The search sees each window without the other marks that are not words (the rules of a table and the bars
between its cells, the asterisks of bold text, quotation marks, brackets, braces and backticks), the same for every
reader that is cut into windows; the answering model gets the window with them. So the column of `load()` compares text
with text. `ingest()`'s search units are left as they are; they hold what the text of `load()` does not: formulas and
macros in words, an overview of a workbook, speaker notes, and the headings and column names around a hit. This
corrected method was chosen after the scores of earlier versions were known; it was fixed before the first score of this
version.

<a id="how-often-each-set-was-read"></a>
<a id="the-five-question-sets"></a>

### The six question sets

Six question sets stand side by side, the blind one first. Only set F is blind. The other five were known, and partly
used, while the reader was being developed.

- **Set F, public files, fourth draw**: blind. Two AI sessions that have not worked on the reader wrote it; it was
  frozen before the code was final and graded only after the release. 1,120 questions on 400 files, 127 of them in the
  block on formulas and macros of workbooks (120 written for it and 7 others that ask about the same). 98 more, on 53
  files, ask about [merged cells](#questions-about-merged-cells); they stand by themselves and are in no mean.
- **Set E, public files, third draw**: not blind. 1,114 questions on 395 files, 117 of them in the block on formulas and
  macros of workbooks; six further questions were left out before its first grading, for the reason given in [the
  rules](../benchmarks/claims/CONDITIONS-032.md).
- **Set D, public files, second draw**: not blind. 1,120 questions on 410 files, 120 of them in the block on formulas
  and macros of workbooks.
- **Set C, public files, first draw**: not blind. 994 questions on 395 files.
- **Set A, benchmark files**: not blind. Files of the benchmark corpus, chosen by their SHA-256.
- **Set B, newly collected documents**: not blind. 200 documents, 40 in each of the five main formats, from makers,
  languages and programs that the benchmark corpus does not have.

|  | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Questions with an answer in their file, the five main formats | 719 | 683 | 705 | 675 | 535 | 540 |
| Files of these questions | 300 | 299 | 300 | 298 | 193 | 200 |
| Runs graded, earlier versions included | 1 | 2 | 5 | 7 | 9 | 9 |

After the grading we published the questions of all six sets, their answers and the list of their files, each with its
address, the day we fetched it and its SHA-256: [benchmarks/questions](../benchmarks/questions). The files belong to
their makers and are not copied there. What names a private person or holds a secret is left out, and the list says how
many.

Every set is computed by the same rule, with 2,000 resamplings of each format's files for the intervals. The main number
is the mean of the five main formats (PDF, DOCX, PPTX, XLSX, and XLSM by its values, text, tables and charts), each
format counting once. A format counts by the mean over its makers where one maker made more than a fifth of its files,
and the XLSM values always do; else by its questions. Beside each value stands its 95 % interval.

**Searching all files**

| Reader | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 38.3 % (34.1 % to 42.5 %) | 42.5 % (38.1 % to 47.0 %) | 38.4 % (34.1 % to 42.6 %) | 39.9 % (35.6 % to 44.2 %) | 25.7 % (18.8 % to 33.5 %) | 25.2 % (21.3 % to 29.3 %) |
| DocTwill `ingest()` | 42.9 % (39.0 % to 47.2 %) | 48.8 % (44.6 % to 53.4 %) | 44.0 % (39.8 % to 48.0 %) | 47.6 % (43.5 % to 51.7 %) | 24.7 % (19.0 % to 30.2 %) | 34.0 % (29.7 % to 38.4 %) |
| Tika | 36.8 % (32.5 % to 41.1 %) | 40.8 % (36.4 % to 45.4 %) | 38.9 % (34.7 % to 43.0 %) | 41.8 % (37.3 % to 46.2 %) | 26.2 % (19.5 % to 32.4 %) | 26.6 % (22.7 % to 30.7 %) |
| Xberg | 33.0 % (28.8 % to 37.2 %) | 39.0 % (34.8 % to 43.3 %) | 36.0 % (31.5 % to 40.3 %) | 38.4 % (33.8 % to 42.8 %) | 24.5 % (17.4 % to 32.2 %) | 23.5 % (19.6 % to 27.5 %) |
| MarkItDown | 26.0 % (22.4 % to 29.5 %) | 30.7 % (26.9 % to 34.6 %) | 29.1 % (25.3 % to 33.0 %) | 30.7 % (27.0 % to 34.3 %) | 23.1 % (15.9 % to 30.7 %) | 22.3 % (18.7 % to 26.1 %) |
| Docling † | 30.9 % (27.0 % to 34.6 %) | 34.8 % (31.2 % to 38.8 %) | 31.0 % (27.0 % to 34.9 %) | 34.9 % (30.9 % to 39.0 %) | 20.9 % (14.8 % to 27.6 %) | 23.5 % (19.8 % to 27.5 %) |

**Given the right file**

| Reader | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 64.7 % (61.0 % to 68.6 %) | 70.4 % (66.5 % to 74.1 %) | 62.3 % (57.6 % to 66.9 %) | 62.8 % (58.5 % to 67.4 %) | 50.3 % (41.2 % to 58.6 %) | 44.8 % (40.0 % to 49.5 %) |
| DocTwill `ingest()` | 63.0 % (59.0 % to 67.1 %) | 67.2 % (63.0 % to 71.4 %) | 62.3 % (58.1 % to 66.6 %) | 63.3 % (59.0 % to 67.6 %) | 47.6 % (38.8 % to 55.3 %) | 46.9 % (42.1 % to 51.6 %) |
| Tika | 62.0 % (58.2 % to 65.9 %) | 68.5 % (64.5 % to 72.7 %) | 64.0 % (59.7 % to 68.2 %) | 65.7 % (61.3 % to 70.2 %) | 49.4 % (41.3 % to 56.2 %) | 45.0 % (40.3 % to 49.8 %) |
| Xberg | 56.8 % (52.6 % to 60.9 %) | 64.6 % (60.4 % to 68.8 %) | 59.7 % (55.0 % to 64.0 %) | 62.0 % (57.6 % to 66.6 %) | 47.3 % (37.6 % to 55.9 %) | 41.9 % (37.1 % to 47.0 %) |
| MarkItDown | 53.5 % (49.4 % to 57.8 %) | 60.4 % (56.2 % to 64.4 %) | 56.7 % (52.1 % to 61.4 %) | 54.7 % (50.4 % to 58.9 %) | 45.3 % (35.5 % to 54.1 %) | 37.9 % (33.5 % to 42.3 %) |
| Docling † | 49.1 % (44.9 % to 53.0 %) | 52.0 % (48.0 % to 56.2 %) | 46.7 % (42.7 % to 51.0 %) | 50.6 % (46.5 % to 54.9 %) | 38.7 % (29.7 % to 47.0 %) | 36.8 % (32.3 % to 41.5 %) |

PyMuPDF4LLM, which we ran on PDF only, has no mean of the five formats; its shares of each set stand under [PDF](#pdf),
beside those of the other readers on PDF.

### Questions about merged cells

A block of set F by itself, in no mean ([rule 4](../benchmarks/claims/CONDITIONS-040.md)): 98 questions on 53 files in
which only the text of a merged cell tells one value from the others. Every question counts alike; the interval comes
from 2,000 draws of the files. With 8 to 24 questions to a format, one question moves a share by 4 to 12 points.

Searching all files:

| Reader | All 98 questions | PDF, 24 | Word, 18 | PowerPoint, 8 | Excel, 24 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 20.4 % (10.6 % to 31.4 %) | 29.2 % | 27.8 % | 12.5 % | 25.0 % | 4.2 % |
| DocTwill `ingest()` | 27.6 % (16.9 % to 38.9 %) | 41.7 % | 38.9 % | 25.0 % | 29.2 % | 4.2 % |
| Tika | 24.5 % (13.8 % to 36.1 %) | 37.5 % | 27.8 % | 25.0 % | 25.0 % | 8.3 % |
| Xberg | 16.3 % (8.5 % to 25.8 %) | 20.8 % | 27.8 % | 0.0 % | 25.0 % | 0.0 % |
| MarkItDown | 13.3 % (5.2 % to 22.7 %) | 25.0 % | 33.3 % | 12.5 % | 0.0 % | 0.0 % |
| Docling † | 9.2 % (3.3 % to 15.6 %) | 25.0 % | 0.0 % | 12.5 % | 8.3 % | 0.0 % |

Given the right file:

| Reader | All 98 questions | PDF, 24 | Word, 18 | PowerPoint, 8 | Excel, 24 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 38.8 % (26.3 % to 52.2 %) | 37.5 % | 50.0 % | 62.5 % | 41.7 % | 20.8 % |
| DocTwill `ingest()` | 45.9 % (33.7 % to 59.0 %) | 45.8 % | 55.6 % | 50.0 % | 54.2 % | 29.2 % |
| Tika | 44.9 % (32.4 % to 58.5 %) | 45.8 % | 50.0 % | 62.5 % | 58.3 % | 20.8 % |
| Xberg | 34.7 % (23.2 % to 46.8 %) | 25.0 % | 55.6 % | 37.5 % | 45.8 % | 16.7 % |
| MarkItDown | 39.8 % (28.0 % to 52.1 %) | 33.3 % | 61.1 % | 50.0 % | 45.8 % | 20.8 % |
| Docling † | 14.3 % (7.2 % to 22.2 %) | 25.0 % | 5.6 % | 37.5 % | 16.7 % | 0.0 % |

PyMuPDF4LLM, which we ran on PDF only, answered 25.0 % of the 24 questions on PDF files right searching all files and
33.3 % given the right file.

### Questions without an answer in the file

These questions are not in the main number. For each reader: how often its answer rightly said that the file does not
hold the answer, and in brackets how often it gave an answer all the same. A reader whose search found no passage for
the question gets neither, so the two need not add up to 100 % ([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md), 21
December). PyMuPDF4LLM, which we ran on PDF only, is left out: most of these questions are about other formats.

**Searching all files**

| Reader | Set F, public files, fourth draw (blind), 70 questions | Set E, public files, third draw, 64 questions | Set D, public files, second draw, 52 questions | Set C, public files, first draw, 69 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.6 % (1.4 %) | 98.4 % (1.6 %) | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| DocTwill `ingest()` | 97.1 % (2.9 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 98.6 % (1.4 %) | 98.4 % (1.6 %) | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Xberg | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 98.3 % (1.7 %) |
| Docling † | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 100.0 % (0.0 %) | 96.6 % (3.4 %) |

**Given the right file**

| Reader | Set F, public files, fourth draw (blind), 70 questions | Set E, public files, third draw, 64 questions | Set D, public files, second draw, 52 questions | Set C, public files, first draw, 69 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 95.7 % (1.4 %) | 98.4 % (1.6 %) | 98.1 % (0.0 %) | 94.2 % (5.8 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 94.3 % (2.9 %) | 98.4 % (1.6 %) | 98.1 % (0.0 %) | 98.6 % (1.4 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 97.1 % (1.4 %) | 96.9 % (3.1 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (1.8 %) | 98.3 % (1.7 %) |
| Xberg | 97.1 % (1.4 %) | 100.0 % (0.0 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown | 95.7 % (0.0 %) | 98.4 % (1.6 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 98.2 % (0.0 %) | 96.6 % (3.4 %) |
| Docling † | 92.9 % (2.9 %) | 100.0 % (0.0 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 91.1 % (1.8 %) | 91.5 % (3.4 %) |

### DOC, XLS and PPT of the public files

One table for each format, not in the mean, counted by the questions, shares in %. A reader that reads fewer than half
of a format's public files has no row: MarkItDown under DOC and PPT.

**DOC** (set F (blind) 35 questions; set E 45 questions; set D 43 questions; set C 46 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 40.0 | 65.7 | 48.9 | 75.6 | 41.9 | 58.1 | 56.5 | 78.3 |
| DocTwill `ingest()` | 45.7 | 74.3 | 48.9 | 62.2 | 46.5 | 58.1 | 54.3 | 76.1 |
| Tika | 40.0 | 62.9 | 53.3 | 75.6 | 44.2 | 60.5 | 54.3 | 76.1 |
| Xberg | 45.7 | 71.4 | 51.1 | 68.9 | 34.9 | 58.1 | 54.3 | 76.1 |
| Docling † | 42.9 | 65.7 | 44.4 | 64.4 | 27.9 | 44.2 | 43.5 | 60.9 |

**XLS** (set F (blind) 36 questions; set E 45 questions; set D 43 questions; set C 43 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 13.9 | 50.0 | 15.6 | 60.0 | 25.6 | 69.8 | 14.0 | 69.8 |
| DocTwill `ingest()` | 22.2 | 63.9 | 46.7 | 71.1 | 34.9 | 62.8 | 27.9 | 55.8 |
| Tika | 22.2 | 66.7 | 20.0 | 68.9 | 30.2 | 76.7 | 9.3 | 72.1 |
| Xberg | 13.9 | 44.4 | 17.8 | 46.7 | 25.6 | 65.1 | 16.3 | 69.8 |
| MarkItDown | 5.6 | 27.8 | 2.2 | 57.8 | 7.0 | 51.2 | 4.7 | 62.8 |
| Docling † | 11.1 | 16.7 | 6.7 | 17.8 | 16.3 | 34.9 | 7.0 | 32.6 |

**PPT** (set F (blind) 33 questions; set E 47 questions; set D 46 questions; set C 48 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 36.4 | 60.6 | 51.1 | 78.7 | 47.8 | 73.9 | 43.8 | 81.2 |
| DocTwill `ingest()` | 48.5 | 69.7 | 68.1 | 78.7 | 47.8 | 54.3 | 66.7 | 81.2 |
| Tika | 39.4 | 63.6 | 55.3 | 76.6 | 43.5 | 67.4 | 50.0 | 83.3 |
| Xberg | 42.4 | 63.6 | 55.3 | 76.6 | 47.8 | 69.6 | 43.8 | 83.3 |
| Docling † | 42.4 | 54.5 | 55.3 | 80.9 | 43.5 | 63.0 | 45.8 | 85.4 |

### Questions without text, public files

Given the right file, how many questions a reader had no text for: it gave no text for the question's file, so there was
no passage to send. All formats of a set together, also those that a reader does not support.

| Reader | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 19 | 6 | 37 | 13 |
| DocTwill `ingest()` | 19 | 6 | 37 | 11 |
| Tika | 78 | 67 | 111 | 65 |
| Xberg | 58 | 61 | 89 | 71 |
| MarkItDown | 182 | 169 | 221 | 204 |
| Docling † | 115 | 119 | 162 | 120 |

### What rule 16 changes in the search

The marks of HTML leave a text before it is cut into windows; [rule 16](../benchmarks/claims/CONDITIONS-040.md) added
`<sub>` and long comments to them. The model answered once, from windows cut so. The search alone, without the model,
was run with and without this change, for 1,256 questions of set A and for 98,705 more on the benchmark files, nearly
all of them made by a program. The table says for how many of them the first hit with the answer comes to another place
among the first five, and in brackets how often an answer came into the first three hits or fell out of them.

| Reader | Set A, all files | Set A, right file | Made by a program, all files | Made by a program, right file |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 1 | 1 | 242 (47 gained, 38 lost) | 709 (147 gained, 131 lost) |
| DocTwill `ingest()` | 0 | 0 | 4 (3 gained, 0 lost) | 17 (16 gained, 0 lost) |
| Tika | 0 | 0 | 0 | 0 |
| Xberg | 1 | 0 | 281 (53 gained, 46 lost) | 655 (111 gained, 115 lost) |
| MarkItDown | 0 | 0 | 21 (2 gained, 4 lost) | 13 (1 gained, 2 lost) |
| Docling † | 0 | 0 | 1 | 1 |

PyMuPDF4LLM, which we ran on PDF only: 0 and 0 of set A's questions, 1 and 0 of the program's.

## Formulas and macros of XLSM workbooks

A block of its own, as the rules say: the questions about formulas, macros, controls, named ranges and steps. **Four
sets have such a block**: 127 questions from 46 makers in set F (blind), 117 from 43 makers in set E, 120 from 53 makers
in set D and 118 from 41 makers in set A (the others not blind). Each share is the mean over the makers of its set, not
a share of its questions. In sets F, E and D Tika ran as installed and, given the right file, also with its extraction
of macros switched on; in set A as installed only. In set F, Tika with macros on was asked 120 of the 127 questions; the
difference is counted on these. The last columns give the difference in points, with its 95 % interval. No second judge
has graded these answers, so under our own rules we claim no advantage from these leads.

Given the right file:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on | `ingest()` minus Tika | `ingest()` minus Tika, macros on |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F (blind) | 5.3 % | 29.7 % | 4.9 % | 23.0 % | +24.8 (+16.3 to +33.0) | +7.4 (−1.1 to +15.2) |
| Set E | 5.0 % | 23.2 % | 5.2 % | 18.6 % | +17.9 (+7.4 to +28.7) | +4.5 (−5.4 to +15.1) |
| Set D | 6.1 % | 30.2 % | 0.9 % | 19.3 % | +29.3 (+19.9 to +39.1) | +10.9 (+0.6 to +21.8) |

Searching all files:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: |
| Set F (blind) | 1.1 % | 4.7 % | 1.3 % | +3.4 (0.0 to +7.1) |
| Set E | 2.1 % | 12.1 % | 1.6 % | +10.6 (+3.9 to +17.9) |
| Set D | 0.5 % | 17.8 % | 0.9 % | +16.8 (+9.0 to +25.5) |

Searching all files, Tika with macros on stands in no column: it was tried only in an index without the sets' other new
files, and gave 3.0 % right answers in set F, 1.9 % in set E and 1.9 % in set D.

Set A, benchmark files, 41 makers, 118 questions:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 4.5 % | 9.5 % |
| DocTwill `ingest()` | 7.7 % | 13.2 % |
| Tika | 5.1 % | 10.9 % |
| Xberg | 2.4 % | 5.4 % |
| MarkItDown | 0.8 % | 2.3 % |
| Docling † | 3.7 % | 6.4 % |

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures in the workbooks checked, and `ingest()` names 260.

## Drawings, DWG and DXF

Of the six readers, only DocTwill reads DWG files ([rule 20](../benchmarks/claims/CONDITIONS-040.md)): it gives text
from 4,454 of 4,473. Tika gives a few words from 196, 49 characters in the median one; Xberg gives text from 1,
MarkItDown from 7 and Docling from 1. Of 325 questions about them, `ingest()` answers 203 with the right file and
`load()` 190, the other readers none. PyMuPDF4LLM, which is made for PDF, was given none. Other programs read DWG files
too; none of them is in this benchmark. Xberg and MarkItDown hand out a DXF file as it stands, as raw text, so we say
nothing of the kind about DXF.

That we say this of DWG was decided after the counts were known. Until then our rules kept drawings [without a
ranking](../benchmarks/claims/CONDITIONS.md), and for DXF that stays so. No second judge has graded the answers, so we
claim no advantage from them.

Public files. With text: the reader did not fail and gave at least 20 characters. Almost empty: it finished with less.

| Reader | DWG, with text, of 4,473 | DWG, failed | DWG, almost empty | DXF, with text, of 4,796 | DXF, failed | DXF, almost empty |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| DocTwill `ingest()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| Tika | 196 | 387 | 3,890 | 55 | 0 | 4,741 |
| Xberg | 1 | 4,470 | 2 | 4,768 | 27 | 1 |
| MarkItDown | 7 | 4,449 | 17 | 4,110 | 685 | 1 |
| Docling † | 1 | 4,472 | 0 | 0 | 4,796 | 0 |

Right answers, counted, in all six question sets and in the blind one alone:

| Reader | DWG, all files, of 325 | DWG, right file, of 325 | DXF, all files, of 287 | DXF, right file, of 287 | Set F: DWG, all files, of 40 | Set F: DWG, right file, of 40 | Set F: DXF, all files, of 38 | Set F: DXF, right file, of 38 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 36 | 190 | 16 | 125 | 1 | 20 | 6 | 12 |
| DocTwill `ingest()` | 102 | 203 | 68 | 128 | 11 | 22 | 9 | 13 |
| Tika | 0 | 0 | 0 | 12 | 0 | 0 | 0 | 0 |
| Xberg | 0 | 0 | 0 | 25 | 0 | 0 | 0 | 1 |
| MarkItDown | 0 | 0 | 0 | 25 | 0 | 0 | 0 | 0 |
| Docling † | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

Public files by question set, one table for each format, counted by the questions, shares in %. A reader that reads
fewer than half of a format's public files has no row: Xberg, MarkItDown and Docling under DWG; Docling under DXF.

**DWG** (set F (blind) 40 questions; set E 44 questions; set D 41 questions; set C 51 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 2.5 | 50.0 | 27.3 | 75.0 | 9.8 | 56.1 | 13.7 | 64.7 |
| DocTwill `ingest()` | 27.5 | 55.0 | 45.5 | 70.5 | 26.8 | 68.3 | 45.1 | 68.6 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |

**DXF** (set F (blind) 38 questions; set E 40 questions; set D 38 questions; set C 27 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 15.8 | 31.6 | 2.5 | 60.0 | 5.3 | 50.0 | 0.0 | 51.9 |
| DocTwill `ingest()` | 23.7 | 34.2 | 30.0 | 52.5 | 18.4 | 50.0 | 33.3 | 63.0 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Xberg | 0.0 | 2.6 | 0.0 | 15.0 | 0.0 | 0.0 | 0.0 | 7.4 |
| MarkItDown | 0.0 | 0.0 | 0.0 | 20.0 | 0.0 | 0.0 | 0.0 | 7.4 |

Benchmark files, DWG and DXF together (5 makers, 154 questions):

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 4.2 | 41.7 |
| DocTwill `ingest()` | 19.2 | 50.7 |
| Tika | 0.0 | 0.0 |
| Xberg | 0.0 | 4.0 |
| MarkItDown | 0.0 | 4.0 |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points. The readers that we ran
on all of them; shares in %.

| Format, scope | Counted | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling † |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, all files | 6 makers, 26 questions | 30.6 | 44.4 | 29.2 | 30.6 | 31.9 | 30.6 |
| CSV, right file | 6 makers, 26 questions | 75.0 | 65.3 | 83.3 | 83.3 | 75.0 | 75.0 |
| DOC, all files | 3 makers, 13 questions | 31.5 | 31.5 | 27.8 | 27.8 | 0.0 | 24.1 |
| DOC, right file | 3 makers, 13 questions | 75.9 | 88.9 | 55.6 | 72.2 | 0.0 | 85.2 |
| EML, all files | 2 makers, 9 questions | 70.0 | 90.0 | 12.5 | 47.5 | 25.0 | 25.0 |
| EML, right file | 2 makers, 9 questions | 100.0 | 90.0 | 12.5 | 90.0 | 87.5 | 47.5 |
| HTML, all files | 2 makers, 14 questions | 33.3 | 41.7 | 29.2 | 29.2 | 29.2 | 33.3 |
| HTML, right file | 2 makers, 14 questions | 41.7 | 45.8 | 37.5 | 41.7 | 50.0 | 37.5 |
| JSON, all files | 7 makers, 21 questions | 23.8 | 21.4 | 7.1 | 23.8 | 7.1 | 0.0 |
| JSON, right file | 7 makers, 21 questions | 56.7 | 59.0 | 49.5 | 56.7 | 49.5 | 0.0 |
| JSONL, all files | 1 maker, 4 questions | 75.0 | 75.0 | 75.0 | 50.0 | 75.0 | 0.0 |
| JSONL, right file | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 |
| MD, all files | 1 maker, 10 questions | 60.0 | 70.0 | 60.0 | 50.0 | 60.0 | 70.0 |
| MD, right file | 1 maker, 10 questions | 70.0 | 90.0 | 80.0 | 70.0 | 70.0 | 80.0 |
| ODS, all files | 6 makers, 16 questions | 33.3 | 30.6 | 22.2 | 33.3 | 0.0 | 22.2 |
| ODS, right file | 6 makers, 16 questions | 69.4 | 69.4 | 66.7 | 69.4 | 0.0 | 66.7 |
| ODT, all files | 1 maker, 5 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 40.0 |
| ODT, right file | 1 maker, 5 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 40.0 |
| PPS, all files | 1 maker, 6 questions | 33.3 | 66.7 | 33.3 | 66.7 | 50.0 | 33.3 |
| PPS, right file | 1 maker, 6 questions | 66.7 | 66.7 | 66.7 | 66.7 | 0.0 | 66.7 |
| PPT, all files | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 0.0 | 33.3 |
| PPT, right file | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 0.0 | 33.3 |
| RTF, all files | 1 maker, 2 questions | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| RTF, right file | 1 maker, 2 questions | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 | 0.0 |
| TXT, all files | 1 maker, 11 questions | 27.3 | 18.2 | 36.4 | 27.3 | 18.2 | 18.2 |
| TXT, right file | 1 maker, 11 questions | 27.3 | 36.4 | 45.5 | 45.5 | 45.5 | 45.5 |
| XHTML, all files | 1 maker, 3 questions | 33.3 | 0.0 | 33.3 | 0.0 | 33.3 | 33.3 |
| XHTML, right file | 1 maker, 3 questions | 33.3 | 66.7 | 33.3 | 0.0 | 33.3 | 33.3 |
| XLS, all files | 9 makers, 38 questions | 17.6 | 20.7 | 17.6 | 21.3 | 17.6 | 11.1 |
| XLS, right file | 9 makers, 38 questions | 50.6 | 55.3 | 46.5 | 54.4 | 55.7 | 36.3 |
| XML, all files | 7 makers, 29 questions | 14.3 | 10.7 | 23.8 | 4.8 | 14.3 | 0.0 |
| XML, right file | 7 makers, 29 questions | 60.7 | 60.7 | 64.3 | 58.3 | 60.7 | 0.0 |

0.0 also stands where a reader does not support a format; for example, MarkItDown reads no DOC and no PPT.

## Public files

DocTwill, with `load()` and with `ingest()`, and four other readers were given all 104,049 public files in ten formats;
PyMuPDF4LLM was given the 30,000 PDFs among them, and its results stand under [PDF](#pdf). The hash of the files divides
them into two halves; files that DocTwill had read before the halves were fixed count in the first: 54,133 and 49,916
files. The first, and a few files of the second, were also used during development; of a part of the second only the
sums of the words were known. A file counts as read when the reader finished it, also when it found no text in it, as in
a scan without OCR; a time-out counts only when it came again on a second reading. The share of files read, by half:

| Reader | Files read, first half | Files read, second half |
| --- | ---: | ---: |
| DocTwill `load()` | 99.94 % | 99.96 % |
| DocTwill `ingest()` | 99.94 % | 99.96 % |
| Tika | 99.46 % | 99.45 % |
| Xberg | 95.72 % | 95.11 % |
| MarkItDown | 86.78 % | 85.66 % |
| Docling † | 90.61 % | 89.60 % |

Over all 104,049 files:

| Reader | Files read | Not read | Time-outs | Refused | Not supported | Crashes, memory stops |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 104,000 | 49 | 1 | 41 | 7 | 0 |
| DocTwill `ingest()` | 103,999 | 50 | 1 | 41 | 7 | 1 |
| Tika | 103,480 | 569 | 0 | 568 | 0 | 1 |
| Xberg | 99,287 | 4,762 | 4 | 254 | 4,497 | 7 |
| MarkItDown | 89,735 | 14,314 | 771 | 1,077 | 12,466 | 0 |
| Docling † | 93,776 | 10,273 | 123 | 850 | 9,268 | 32 |

DocTwill crashed on none of them. For one old Excel file, `ingest()` gave more text than the 128 MiB that we let every
reader write; so did Tika.

DocTwill writes a running head or foot that the file's tags or its pages prove once, and lists its later copies and the
page numbers in `metadata["page_furniture"]`; such copies count neither way ([rule
18](../benchmarks/claims/CONDITIONS-040.md)). DOC, XLS and PPT come from one public collection. The first, second, third
and fourth draws of [answers to questions](#answers-to-questions) are about 395, 410, 395 and 400 files of the second
half.

## Layout of PDF pages: olmOCR-bench

[olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) by Ai2 is a public benchmark that anyone can run:
data revision `54a96a6fb6a2`, scored with [allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`,
unchanged, on all its pages ([how it was run](../benchmarks/independent/README.md)). OCR was off in every reader, so
scanned pages and formulas drawn as pictures cannot be read by any of them. By default, DocTwill gives formulas as text
and so passes only one of the 2,927 ArXiv tests, which ask for LaTeX; its option for LaTeX was off here. How well a scan
is read depends on the OCR model that you choose, so we did not measure it; two of the eight categories are scans, where
every reader scores what an empty page scores; they narrow the gaps between the totals and change no order. Each
category shows the share of its tests passed. Overall, the benchmark's own score, is the mean of the eight categories,
with the scorer's interval. These scores are shown, and no claim rests on them. The benchmark scores the text of a page,
which is what `load()` gives, so `ingest()`, which gives passages for search, was not run on it. DocTwill's score on
this benchmark was also used during its development.

| Reader | ArXiv (2,927 tests) | Old scans math (458 tests) | Tables (1,022 tests) | Old scans (526 tests) | Headers & footers (760 tests) | Multi column (884 tests) | Long tiny text (442 tests) | Base (1,394 tests) | Overall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 0.0 | 0.0 | 67.9 | 13.3 | 41.1 | 71.6 | 49.3 | 86.9 | 41.3 ± 1.0 |
| Docling † | 0.0 | 0.0 | 64.1 | 13.3 | 92.1 | 71.2 | 52.3 | 86.7 | 47.4 ± 1.0 |
| PyMuPDF4LLM † | 0.0 | 0.0 | 60.5 | 13.3 | 38.6 | 66.7 | 33.7 | 87.2 | 37.5 ± 1.0 |
| Xberg | 24.5 | 0.0 | 33.0 | 13.3 | 44.9 | 60.2 | 27.1 | 86.9 | 36.2 ± 1.0 |
| Tika | 0.0 | 0.0 | 0.1 | 13.3 | 42.6 | 58.3 | 47.1 | 87.3 | 31.1 ± 0.9 |
| MarkItDown | 0.0 | 0.0 | 19.9 | 13.3 | 39.1 | 39.3 | 31.2 | 86.8 | 28.7 ± 1.0 |

Where another reader passes more tests than `load()`: ArXiv, 0.0 against Xberg 24.5; Headers & footers, 41.1 against
Docling 92.1, Xberg 44.9, Tika 42.6; Long tiny text, 49.3 against Docling 52.3; Base, 86.9 against PyMuPDF4LLM 87.2,
Tika 87.3. Counted over all 8,413 tests at once, more than a third of them on ArXiv, the shares are: Docling 41.5 %,
Xberg 39.6 %, `load()` 37.3 %, PyMuPDF4LLM 34.9 %, Tika 27.8 % and MarkItDown 26.9 %. There Xberg stands before
`load()`.

On two public PDF benchmarks made by others, DocTwill is level with Docling, without a model. On one of them, ParseBench
2, it is behind PyMuPDF4LLM ([the three public benchmarks](../benchmarks/independent/PUBLIC-BENCHMARKS.md)).

## Speed and memory

The times of the README's five formats stand in their sections under [its
numbers](#the-readmes-numbers-pdf-and-office-files-only), their memory under [The five formats
together](#the-five-formats-together); the older Office formats and drawings stand below. DocTwill was given all 104,049
[public files](#public-files), every other reader those in the formats that it takes, except what it had not finished
when words and failures were counted: that stands in its failures and its time in no column, which favours the readers
that ran out of time there. So the numbers of files over 300 seconds are not comparable: those of DocTwill are all that
it has, those of the others come on top of what they had not finished before. The test ran on 116 rented AWS m7i.2xlarge
machines (8 vCPU on 4 cores, 32 GiB, no GPU, nothing else on them), in 424 blocks. The files of each format were cut
into blocks of about 250. One machine read a block with all readers that take the format, one after the other in an
order that turns from block to block, each in a new process, one file at a time and with at most 300 seconds for a file.
Readers get faster while they run, so each process first read up to 200 other files of the format, which are not
counted. Every reader read a file once, and a time is only compared with times of the same block. For the intervals the
blocks were drawn again 10,000 times. We call a reader quicker only where the interval lies on one side of 1, by at
least a twentieth of its width, and DocTwill only where the ratio also holds in each of the two halves of the public
files.

Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
DocTwill reads a PDF of two pages or more, and larger Office files, on up to four threads, Tika on the calling thread
([how each reader was run](../benchmarks/speed/README.md)).

The five formats together, on the files that both read, seconds of the other reader to seconds of `load()`, and their
ratio with its 95 % interval: Tika 5,508 to 1,597 (3.45, 3.33 to 3.57), Xberg 5,076 to 1,598 (3.18, 3.05 to 3.32),
MarkItDown 53,189 to 1,106 (48.1, 47.3 to 48.9) and Docling 406,181 to 1,188 (342, 333 to 351).

The older Office formats and drawings are in none of the averages. In the same form, with the number of files that both
read, that is, whose text has at least one letter or digit:

- **DOC**, 5,000 files: Tika 78.6 to 22.1 (3.55, 3.37 to 3.76) on 4,995; Xberg 30.7 to 21.6 (1.42, 1.35 to 1.50) on
  4,959; Docling 16,396 to 20.6 (795, 743 to 853) on 4,894. MarkItDown takes none.
- **XLS**, 4,928 files: Tika 191.8 to 34.0 (5.64, 5.36 to 5.92) on 4,862; Xberg 82.5 to 24.0 (3.44, 3.09 to 3.83) on
  4,745; MarkItDown 3,214 to 23.8 (135, 128 to 142) on 4,828; Docling 8,951 to 30.4 (294, 271 to 323) on 4,782.
- **PPT**, 3,000 files: Tika 174.8 to 15.3 (11.4, 11.0 to 11.8) on 2,981; Xberg 25.3 to 15.2 (1.67, 1.50 to 1.83) on
  2,920; Docling 6,883 to 15.0 (458, 434 to 482) on 2,961. MarkItDown takes none.
- **DWG**, 4,473 files: Tika 3.6 to 184.2 (0.02, 0.01 to 0.02) on 2,465, with text from only 196. Xberg, MarkItDown and
  Docling take none.
- **DXF**, 4,796 files: Tika 0.3 to 0.3 (0.97, 0.49 to 2.95) on 55, with text from only 55; Xberg 344.2 to 158.8 (2.17,
  2.02 to 2.33) on 4,766; MarkItDown 113.4 to 131.8 (0.86, 0.80 to 0.93) on 4,108. Docling takes none.

No reader took more than 300 seconds for one of these files.

Where another reader takes less time than `load()` on the files that both read: PowerPoint against Xberg (58.6 s to 62.9
s); DWG against Tika (3.6 s to 184.2 s), which gives text from only 196 of 4,473 files; DXF against MarkItDown (113.4 s
to 131.8 s). No clear difference in time: DXF against Tika.

Where another reader takes less time than `ingest()` on the files that both read: Word against Xberg (136.2 s to 171.4
s); PowerPoint against Xberg (58.6 s to 114.3 s); DOC against Xberg (30.7 s to 46.2 s); XLS against Xberg (82.5 s to
106.7 s); DWG against Tika (3.6 s to 331.6 s), which gives text from only 196 of 4,473 files; DXF against MarkItDown
(113.4 s to 284.4 s). No clear difference in time: Excel with macros against Xberg; DXF against Tika; DXF against Xberg.

Their memory, MiB: the median file / the highest of the files from which every reader with a number got text (DOC 4,855,
XLS 4,493, PPT 2,890, DWG 4,471, DXF 4,108). Too few: it read fewer than half of the files.

| Reader | DOC | XLS | PPT | DWG | DXF |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 115 / 448 | **123** / **362** | **126** / 370 | 263 / 3,143 | 192 / 1,491 |
| DocTwill `ingest()` | 119 / 459 | 133 / 695 | 132 / 375 | 313 / 4,242 | 236 / 1,634 |
| Tika | 616 / 1,449 | 1,076 / 2,405 | 754 / 4,713 | too few | too few |
| Xberg | **98** / **149** | 198 / 367 | 153 / **352** | takes none | 215 / **420** |
| MarkItDown | takes none | 251 / 1,269 | takes none | takes none | **185** / 582 |
| Docling † | 1,146 / 4,384 | 1,101 / 5,115 | 1,315 / 4,203 | takes none | takes none |

The first document, for nearly every process the same PDF, from the start of the process to the end of the file, the
median over the processes that read PDF:

| Reader | First document, ms |
| --- | ---: |
| DocTwill `load()` | 68 |
| DocTwill `ingest()` | 159 |
| Tika | 1,116 |
| Xberg | 234 |
| MarkItDown | 2,133 |
| Docling † | 12,063 |
| PyMuPDF4LLM † | 1,901 |
