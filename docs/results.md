# Results against five other readers

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 3.3.1,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg) and
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, each with its default settings;
[Docling](https://github.com/docling-project/docling) 2.159.0; and
[PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2 with its layout model. OCR was off in every
reader, and so was Xberg's cache. DocTwill ran with its defaults: on request, the formulas of which it is sure come as
LaTeX ([Formulas](formulas.md)); this option was off in every test. † marks the two that read the page layout with a
model; DocTwill, Tika, Xberg and MarkItDown read by rules. Newer versions of three readers were out and not measured:
Tika 4, since August 2026 (4.3.0 is the newest), PyMuPDF4LLM 2.3 and Docling 2.159.2. Every number of DocTwill on this page was measured with
0.4.0, the version that `pip install` gives. Handing a page to a large language model is another approach, which this
page does not measure. [The rules for this version](../benchmarks/claims/CONDITIONS-040.md) were written before its
first score, but the search and who grades were chosen after scores with an older search were known; every change to
them and every exception is dated there. About half of the 104,049 public files, and the score on olmOCR-bench, were
also used during development.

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
- **Right answers:** the questions whose answer is in their file, each counted once; in the mean of the five formats
  each format counts once. A reply is right when two of three language models call it right; what each of them says
  stands under [Each grader on its own](#each-grader-on-its-own).
- **Clear** and **beyond the measuring error**, where a difference has a 95 % interval: its nearer end lies at least a
  twentieth of the interval's width from zero, for ratios of times from 1. The interval comes from 2,000 random draws,
  for times from 10,000, and other draws would move its ends by less than that. Nearer to zero, a lead is on the edge of
  the measuring error, and we do not call it clear. Of right answers a lead is called so only where two of three graders
  and each of the three alone show it; a lead of DocTwill's over all questions must have the same sign on the one set
  that was not known, too, a lead over DocTwill need not ([rule 22](../benchmarks/claims/CONDITIONS-040.md)).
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

**Right answers in PDF**, 803 questions, each share with its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 80.3 % (76.4 % to 83.9 %) | 81.6 % (77.9 % to 85.0 %) |
| DocTwill `ingest()` | 81.8 % (78.1 % to 85.4 %) | 81.1 % (77.4 % to 84.6 %) |
| Tika | 80.2 % (76.5 % to 83.7 %) | 80.7 % (77.1 % to 84.1 %) |
| Xberg | 77.7 % (73.9 % to 81.4 %) | 78.8 % (75.2 % to 82.5 %) |
| MarkItDown | 77.3 % (73.5 % to 81.0 %) | 78.0 % (74.1 % to 81.8 %) |
| Docling † | 76.3 % (72.4 % to 80.1 %) | 77.6 % (73.8 % to 81.4 %) |
| PyMuPDF4LLM † | 77.5 % (73.5 % to 81.3 %) | 77.5 % (73.6 % to 81.3 %) |

Most right answers: DocTwill `ingest()` searching all files (81.8 %; the lead of 1.6 points may be chance), DocTwill
`load()` given the right file (81.6 %; the lead of 0.9 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, `ingest()` is
ahead of Xberg, MarkItDown, Docling and PyMuPDF4LLM; against Tika the gap may be chance. Searching all files, `load()`
is ahead of MarkItDown and Docling; against Tika, Xberg and PyMuPDF4LLM the gap is not clear. Given the right file,
`ingest()` is ahead of MarkItDown, Docling and PyMuPDF4LLM; against Tika and Xberg the gap is not clear. Given the right
file, `load()` is ahead of Xberg, MarkItDown, Docling and PyMuPDF4LLM; against Tika the gap may be chance.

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

**Right answers in Word**, 627 questions, each share with its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 96.3 % (94.8 % to 97.8 %) | 95.9 % (94.3 % to 97.3 %) |
| DocTwill `ingest()` | 95.1 % (93.4 % to 96.6 %) | 93.8 % (91.8 % to 95.7 %) |
| Tika | 95.9 % (94.2 % to 97.3 %) | 94.3 % (92.3 % to 96.0 %) |
| Xberg | 94.4 % (92.6 % to 96.2 %) | 93.9 % (91.9 % to 95.8 %) |
| MarkItDown | 94.6 % (92.4 % to 96.4 %) | 93.6 % (91.4 % to 95.6 %) |
| Docling † | 93.0 % (90.9 % to 95.0 %) | 92.7 % (90.5 % to 94.8 %) |

Most right answers: DocTwill `load()` searching all files (96.3 %; the lead of 0.5 points may be chance), DocTwill
`load()` given the right file (95.9 %; the lead of 1.6 points is clear of the next other reader with each of the three
graders).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, no gap of
`ingest()` is a lead: against Tika, Xberg, MarkItDown and Docling the gap is not clear. Searching all files, `load()` is
ahead of Xberg and Docling; against Tika and MarkItDown the gap is not clear. Given the right file, no gap of `ingest()`
is a lead: against Tika, Xberg, MarkItDown and Docling the gap may be chance. Given the right file, `load()` is ahead of
Tika, Xberg, MarkItDown and Docling.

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

**Right answers in PowerPoint**, 671 questions, each share with its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 88.2 % (85.3 % to 91.0 %) | 87.8 % (84.9 % to 90.4 %) |
| DocTwill `ingest()` | 91.7 % (89.0 % to 94.1 %) | 90.8 % (88.2 % to 93.0 %) |
| Tika | 91.5 % (88.9 % to 93.8 %) | 91.5 % (88.9 % to 93.9 %) |
| Xberg | 87.5 % (84.4 % to 90.3 %) | 87.3 % (84.1 % to 90.2 %) |
| MarkItDown | 89.4 % (86.4 % to 92.2 %) | 90.0 % (87.0 % to 92.6 %) |
| Docling † | 87.2 % (83.9 % to 90.2 %) | 86.6 % (83.5 % to 89.5 %) |

Most right answers: DocTwill `ingest()` searching all files (91.7 %; the lead of 0.1 points may be chance), Tika given
the right file (91.5 %; the lead of 0.7 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, `ingest()` is
ahead of Xberg and Docling; against Tika and MarkItDown the gap is not clear. Searching all files, `load()` is behind
Tika; against Xberg, MarkItDown and Docling the gap may be chance. Given the right file, `ingest()` is ahead of Xberg
and Docling; against Tika and MarkItDown the gap may be chance. Given the right file, `load()` is behind Tika; against
Xberg, MarkItDown and Docling the gap is not clear.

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

**Right answers in Excel**, 700 questions, each share with its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 85.1 % (82.0 % to 88.1 %) | 86.0 % (83.0 % to 89.0 %) |
| DocTwill `ingest()` | 85.6 % (82.7 % to 88.4 %) | 86.1 % (83.3 % to 88.7 %) |
| Tika | 83.3 % (80.1 % to 86.3 %) | 85.4 % (82.2 % to 88.5 %) |
| Xberg | 83.1 % (79.9 % to 86.5 %) | 85.6 % (82.6 % to 88.6 %) |
| MarkItDown | 78.0 % (74.4 % to 81.8 %) | 82.3 % (79.1 % to 85.8 %) |
| Docling † | 79.7 % (76.3 % to 83.4 %) | 83.7 % (80.2 % to 87.0 %) |

Most right answers: DocTwill `ingest()` searching all files (85.6 %; the lead of 2.3 points may be chance), DocTwill
`ingest()` given the right file (86.1 %; the lead of 0.6 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, `ingest()` is
ahead of MarkItDown and Docling; against Tika and Xberg the gap may be chance. Searching all files, `load()` is ahead of
MarkItDown; against Tika, Xberg and Docling the gap is not clear. Given the right file, `ingest()` is ahead of
MarkItDown; against Tika, Xberg and Docling the gap may be chance. Given the right file, `load()` is ahead of
MarkItDown; against Tika, Xberg and Docling the gap may be chance.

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

**Right answers in Excel with macros**, 824 questions, each share with its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 80.9 % (77.1 % to 84.8 %) | 84.3 % (81.2 % to 87.5 %) |
| DocTwill `ingest()` | 81.1 % (77.1 % to 84.7 %) | 86.9 % (84.1 % to 89.5 %) |
| Tika | 77.1 % (73.2 % to 81.0 %) | 80.1 % (76.7 % to 83.4 %) |
| Xberg | 71.8 % (67.6 % to 76.0 %) | 76.0 % (72.1 % to 79.7 %) |
| MarkItDown | 64.7 % (60.2 % to 69.3 %) | 72.1 % (68.0 % to 76.2 %) |
| Docling † | 70.4 % (65.9 % to 74.7 %) | 75.0 % (71.1 % to 78.6 %) |

Most right answers: DocTwill `ingest()` searching all files (81.1 %; the lead of 4.0 points is clear, but not with each
of the three graders), DocTwill `ingest()` given the right file (86.9 %; the lead of 6.8 points is clear over all
questions, but the one set that was not known does not show it). The questions on formulas and macros are a block of
their own, under [Formulas and macros of XLSM workbooks](#formulas-and-macros-of-xlsm-workbooks).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, `ingest()` is
ahead of Xberg, MarkItDown and Docling; against Tika the gap is not clear. Searching all files, `load()` is ahead of
Tika, Xberg, MarkItDown and Docling. Given the right file, `ingest()` is ahead of Xberg, MarkItDown and Docling; against
Tika the gap is not clear. Given the right file, `load()` is ahead of Tika, Xberg, MarkItDown and Docling.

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
| DocTwill `load()` | 86.2 % | 87.1 % | **1.0×** | **942.1** | **4.6** | **148** | **947** |
| DocTwill `ingest()` | 87.0 % | 87.7 % | 1.9× | 1,769 | 7.3 | 200 | 1,985 |
| Tika | 85.6 % | 86.4 % | 3.6× | 3,365 | 14.4 | 731 | 4,643 |
| Xberg | 82.9 % | 84.3 % | 3.2× | 3,042 | 7.9 | 224 | 4,000 |
| MarkItDown | 80.8 % | 83.2 % | 49× | 46,523 | 129.3 | 263 | 2,665 |
| Docling † | 81.3 % | 83.1 % | 373× | 351,539 | 611.9 | 1,180 | 5,915 |

Memory: the median file, at its highest while it is read; every process reads files of one format only. Right answers:
3,625 questions. Time and memory: the 75,516 PDF and Office files from which every reader got text. In all, 81,852 were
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

Of the ten first places in single formats one is clear of the next other reader with each of the three graders: `load()`
on Word, with the right file; `ingest()`'s lead with all files searched on Excel with macros, 4.0 points, is clear, but
not with each of the three graders; `ingest()`'s lead with the right file on Excel with macros, 6.8 points, is clear
over all questions, but the one set that was not known does not show it. With 630 to 820 questions to a format, a share
is exact to about 5 points. The comparison that we fixed before the run is the mean of the five formats; the leads in
single formats are a first look.

**Words left out without a notice.** One notice excuses every missing word of its file, and the readers give notices
very differently: `load()` gives one on 67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling
on 12 %. On the files for which no reader gave a notice, `load()` still leaves out fewer words than every other reader
in DOCX, XLSX and XLSM, per 1,000 words: DOCX 0.13 against Tika's 0.34, XLSX 0.0050 against Tika's 0.56, XLSM 0.033
against Tika's 0.26. In PPTX `load()` leaves out 0.85 per 1,000 words, Tika 0.52.

## Answers to questions

One open model, Qwen3.8 Flash Next in NVIDIA's four-bit version on vLLM, answered questions from what a search found in
one reader's text. The questions were written and checked by Claude agents, not by people. Three language models graded
the answers, TypeSafe Jev 1.16, Gemini 4 Hydrogen and Qwen3.8 Flash Next with thinking; two of three decide ([rule
22](../benchmarks/claims/CONDITIONS-040.md)). Each saw the question, the expected answer and the reply, but neither the
reader nor the search; one of them, Qwen, had written the replies. What each of them says, and what a fixed program
says, stands under [Each grader on its own](#each-grader-on-its-own).

*Searching all files*: the search runs in all files at once. *Given the right file*: in the one file that holds the
answer. The search is the same for every reader ([rule 21](../benchmarks/claims/CONDITIONS-040.md)). It looks for
passages by their meaning, with vectors of Microsoft's open encoder harrier-oss-v1-0.6b, and by their words, with BM25;
it joins both lists by rank, and the open reranker Qwen3-Reranker-4B puts the first 30 passages in order. The answering
model gets the passages in this order until 8,000 characters are full, the same amount of text for every reader (over
all files every reader fills them; given the right file, where a file may have less to give, 6,270 on average for
`ingest()` and 5,489 to 6,157 for the others). Text that two of them share is given once, for every reader; that helps
`ingest()` most, because its passages share the most (over all files 9.8 % of its text would have stood there twice, 2.2
to 3.3 % of the others'; given the right file 13.6 % and 3.1 to 5.7 %). With a fixed number of passages instead,
`ingest()` would get less text than the others, because its passages are shorter. Runs of blanks are shortened in every
reader's text; that helps Docling alone, which draws its tables to an even width.


With all files searched, text of the right file was among the passages for 94.5 % (MarkItDown) to 97.1 % (`ingest()`) of
the questions of the five formats, so the two ways lie close together: 0.7 to 2.4 points in the mean of the five
formats. In Word and PowerPoint they are level: most readers even have a few more right answers with all files searched,
and that is chance.

A passage of `ingest()` is one of its search units: the search reads its text, the model gets the excerpt that goes with
it. The text of `load()` and of the other readers is cut into windows of 256 words, after the marks of HTML have left
it; search and model read the same window. So the column of `load()` compares text with text. The units of `ingest()`
hold what the text of `load()` does not: formulas and macros in words, an overview of a workbook, speaker notes, and the
headings and column names around a hit.

The choice of this search is not blind: we made it when the scores with an older one were known, for every reader. No
setting was tried on the blind set or chosen by a score. Both searches stand side by side under [The same questions with
the first search](#the-same-questions-with-the-first-search).

5,993 questions were asked. 3,625 of them have their answer in a file of the five main formats (PDF, DOCX, PPTX, XLSX,
and XLSM by its values, text, tables and charts) and make the main number. Every question counts once, and in the mean
each format counts once. Questions on formulas and macros, on drawings, on other formats and on merged cells, and those
whose answer is not in the file, stand in tables of their own. For the 95 % intervals the files were drawn again 2,000
times.

After the grading we published the questions of all six sets, their answers and the list of their files, each with its
address, the day we fetched it and its SHA-256: [benchmarks/questions](../benchmarks/questions). The files belong to
their makers and are not copied there. What names a private person or holds a secret is left out there, and here too:
the 250 files that the lists leave out are neither in the index nor in the questions, for any reader, and 50 more
questions about private people or account numbers were not asked. 5,993 questions stay ([rule
21](../benchmarks/claims/CONDITIONS-040.md)).

### The mean of the five formats

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 86.2 % (84.8 % to 87.5 %) | 87.1 % (85.8 % to 88.3 %) |
| DocTwill `ingest()` | 87.0 % (85.6 % to 88.4 %) | 87.7 % (86.5 % to 89.0 %) |
| Tika | 85.6 % (84.2 % to 87.0 %) | 86.4 % (85.1 % to 87.7 %) |
| Xberg | 82.9 % (81.4 % to 84.4 %) | 84.3 % (82.9 % to 85.7 %) |
| MarkItDown | 80.8 % (79.2 % to 82.4 %) | 83.2 % (81.7 % to 84.7 %) |
| Docling † | 81.3 % (79.7 % to 82.9 %) | 83.1 % (81.7 % to 84.6 %) |

PyMuPDF4LLM, which we ran on PDF only, has no such mean; its shares stand under [PDF](#pdf).

DocTwill minus each other reader, in points, paired by question, with the 95 % interval:

| DocTwill minus | `ingest()`, all files | `load()`, all files | `ingest()`, right file | `load()`, right file |
| --- | ---: | ---: | ---: | ---: |
| Tika | +1.5 (+0.4 to +2.6) | +0.6 (−0.3 to +1.6) | +1.3 (+0.3 to +2.3) | +0.7 (−0.3 to +1.7) |
| Xberg | +4.1 (+2.9 to +5.3) | +3.3 (+2.3 to +4.3) | +3.4 (+2.2 to +4.5) | +2.8 (+1.7 to +3.8) |
| MarkItDown | +6.2 (+4.9 to +7.5) | +5.4 (+4.1 to +6.6) | +4.5 (+3.3 to +5.8) | +3.9 (+2.7 to +5.1) |
| Docling † | +5.7 (+4.4 to +7.0) | +4.9 (+3.7 to +6.0) | +4.6 (+3.3 to +5.9) | +4.0 (+2.8 to +5.1) |

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders. Searching all files, `ingest()` is
ahead of Tika, Xberg, MarkItDown and Docling. Searching all files, `load()` is ahead of Xberg, MarkItDown and Docling;
against Tika the gap may be chance. Given the right file, `ingest()` is ahead of Tika, Xberg, MarkItDown and Docling.
Given the right file, `load()` is ahead of Xberg, MarkItDown and Docling; against Tika the gap may be chance.

### Questions about merged cells

A block by itself, in no mean ([rule 4](../benchmarks/claims/CONDITIONS-040.md)): 90 questions on 49 files in which only
the text of a merged cell tells one value from the others. Every question counts alike; the interval comes from 2,000
draws of the files. With 6 to 24 questions to a format, one question moves a share by 4 to 17 points.

Searching all files:

| Reader | All 90 questions | PDF, 24 | Word, 13 | PowerPoint, 6 | Excel, 23 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 76.7 % (65.4 % to 86.7 %) | 79.2 % | 92.3 % | 83.3 % | 73.9 % | 66.7 % |
| DocTwill `ingest()` | 82.2 % (73.3 % to 90.3 %) | 87.5 % | 84.6 % | 50.0 % | 91.3 % | 75.0 % |
| Tika | 81.1 % (71.4 % to 89.4 %) | 87.5 % | 84.6 % | 83.3 % | 82.6 % | 70.8 % |
| Xberg | 66.7 % (55.8 % to 77.2 %) | 58.3 % | 92.3 % | 100.0 % | 69.6 % | 50.0 % |
| MarkItDown | 71.1 % (59.5 % to 80.9 %) | 87.5 % | 84.6 % | 83.3 % | 69.6 % | 45.8 % |
| Docling † | 74.4 % (64.2 % to 84.0 %) | 87.5 % | 84.6 % | 100.0 % | 82.6 % | 41.7 % |

Given the right file:

| Reader | All 90 questions | PDF, 24 | Word, 13 | PowerPoint, 6 | Excel, 23 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.0 % (70.2 % to 88.9 %) | 87.5 % | 76.9 % | 83.3 % | 87.0 % | 66.7 % |
| DocTwill `ingest()` | 83.3 % (74.2 % to 91.6 %) | 91.7 % | 84.6 % | 50.0 % | 91.3 % | 75.0 % |
| Tika | 82.2 % (73.4 % to 90.1 %) | 91.7 % | 92.3 % | 66.7 % | 78.3 % | 75.0 % |
| Xberg | 71.1 % (60.2 % to 82.0 %) | 58.3 % | 92.3 % | 100.0 % | 82.6 % | 54.2 % |
| MarkItDown | 74.4 % (63.1 % to 84.3 %) | 87.5 % | 84.6 % | 83.3 % | 73.9 % | 54.2 % |
| Docling † | 76.7 % (67.0 % to 85.4 %) | 91.7 % | 84.6 % | 100.0 % | 82.6 % | 45.8 % |

PyMuPDF4LLM, which we ran on PDF only, answered 70.8 % of the 24 questions on PDF files right searching all files and
70.8 % given the right file.

No gap between a call of DocTwill and another reader is a lead here, searching all files or given the right file.

### Questions without an answer in the file

These 341 questions are not in the main number. For each reader: how often its answer rightly said that the file does
not hold the answer, and in brackets how often it gave an answer all the same. A reader whose search found no passage
for the question gets neither, so the two need not add up to 100 % ([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md),
21 December). PyMuPDF4LLM, which we ran on PDF only, is left out: most of these questions are about other formats.

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 97.1 % (2.9 %) | 97.4 % (1.8 %) |
| DocTwill `ingest()` | 97.1 % (2.9 %) | 97.9 % (1.2 %) |
| Tika | 97.4 % (2.6 %) | 97.4 % (1.5 %) |
| Xberg | 97.1 % (2.9 %) | 96.8 % (1.8 %) |
| MarkItDown | 97.4 % (2.6 %) | 96.5 % (2.3 %) |
| Docling † | 96.5 % (3.5 %) | 95.3 % (2.1 %) |

### DOC, XLS and PPT

Not in the mean; 178 questions on DOC, 205 questions on XLS and 174 questions on PPT.

| Reader | DOC, all files | DOC, right file | XLS, all files | XLS, right file | PPT, all files | PPT, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 94.9 % | 94.4 % | 75.6 % | 82.0 % | 92.5 % | 92.5 % |
| DocTwill `ingest()` | 93.8 % | 92.7 % | 84.9 % | 88.3 % | 95.4 % | 95.4 % |
| Tika | 94.4 % | 93.8 % | 75.6 % | 83.9 % | 93.1 % | 93.1 % |
| Xberg | 93.3 % | 93.3 % | 75.1 % | 83.9 % | 89.7 % | 89.7 % |
| MarkItDown | takes none | takes none | 76.1 % | 85.9 % | takes none | takes none |
| Docling † | 92.1 % | 90.4 % | 72.2 % | 78.5 % | 88.5 % | 87.4 % |

### Questions without text

Given the right file, how many of all questions a reader had no text for: it gave no text for the question's file, so
there was no passage to send. Questions on formats that a reader does not support are among them.

| Reader | Questions without text |
| --- | ---: |
| DocTwill `load()` | 69 |
| DocTwill `ingest()` | 67 |
| Tika | 452 |
| Xberg | 454 |
| MarkItDown | 975 |
| Docling † | 913 |

## Formulas and macros of XLSM workbooks

A block of its own, as the rules say: 454 questions about formulas, macros, controls, named ranges and steps, from 168
makers. Each share is the mean over these makers, not a share of the questions. Every reader ran as installed; Tika also
with its extraction of macros switched on. Tika with macros on was asked 323 of the 454 questions; the difference is
counted on these. Searching all files, that row was asked in a smaller index only, without the other new files, so it
has no number here.

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 18.9 % (14.5 % to 23.5 %) | 18.8 % (14.3 % to 23.5 %) |
| DocTwill `ingest()` | 58.7 % (52.9 % to 64.3 %) | 61.6 % (56.0 % to 67.0 %) |
| Tika | 17.7 % (13.4 % to 22.3 %) | 17.2 % (13.1 % to 21.7 %) |
| Tika, macros on | asked in a smaller index | 61.8 % (55.0 % to 68.0 %) |
| Xberg | 15.2 % (11.4 % to 19.4 %) | 14.8 % (11.0 % to 18.9 %) |
| MarkItDown | 15.4 % (11.5 % to 19.6 %) | 14.4 % (10.6 % to 18.7 %) |
| Docling † | 14.9 % (10.7 % to 19.1 %) | 15.0 % (10.9 % to 19.2 %) |

| `ingest()` minus | Searching all files | Given the right file |
| --- | ---: | ---: |
| Tika | +40.9 (+35.1 to +46.6) | +44.3 (+38.3 to +49.7) |
| Tika, macros on | asked in a smaller index | +1.0 (−6.0 to +8.2) |

The gap between `ingest()` and Tika with macros on may be chance; `ingest()` is ahead of Tika as installed beyond the
measuring error with each of the three graders, given the right file and searching all files. `load()` leaves formulas
and macros out of its text. Given the right file, it is behind Tika with macros on beyond the measuring error with each
of the three graders, −51.7 (−58.4 to −44.6), and its gap to Tika as installed may be chance, +1.5 (−2.3 to +5.4);
searching all files, its gap to Tika as installed may be chance, +1.2 (−1.9 to +4.6).

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures in the workbooks checked, and `ingest()` names 260.

## Drawings, DWG and DXF

Of the six readers, only DocTwill reads DWG files ([rule 20](../benchmarks/claims/CONDITIONS-040.md)): it gives text
from 4,454 of 4,473. Tika gives a few words from 196, 49 characters in the median one; Xberg gives text from 1,
MarkItDown from 7 and Docling from 1. Of 320 questions about them, `ingest()` answers 271 with the right file and
`load()` 271, the other readers none. PyMuPDF4LLM, which is made for PDF, was given none. Other programs read DWG files
too; none of them is in this benchmark. Xberg and MarkItDown hand out a DXF file as it stands, as raw text, so we say
nothing of the kind about DXF.

That we say this of DWG was decided after the counts were known. Until then our rules kept drawings [without a
ranking](../benchmarks/claims/CONDITIONS.md), and for DXF that stays so.

Public files. With text: the reader did not fail and gave at least 20 characters. Almost empty: it finished with less.

| Reader | DWG, with text, of 4,473 | DWG, failed | DWG, almost empty | DXF, with text, of 4,796 | DXF, failed | DXF, almost empty |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| DocTwill `ingest()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| Tika | 196 | 387 | 3,890 | 55 | 0 | 4,741 |
| Xberg | 1 | 4,470 | 2 | 4,768 | 27 | 1 |
| MarkItDown | 7 | 4,449 | 17 | 4,110 | 685 | 1 |
| Docling † | 1 | 4,472 | 0 | 0 | 4,796 | 0 |

Right answers, counted:

| Reader | DWG, all files, of 320 | DWG, right file, of 320 | DXF, all files, of 281 | DXF, right file, of 281 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 266 | 271 | 175 | 183 |
| DocTwill `ingest()` | 264 | 271 | 167 | 182 |
| Tika | 0 | 0 | 17 | 25 |
| Xberg | 0 | 0 | 94 | 134 |
| MarkItDown | 0 | 0 | 69 | 109 |
| Docling † | 0 | 0 | 0 | 0 |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points. The readers that we ran
on all of them; shares in %.

| Format, scope | Counted | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling † |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, all files | 6 makers, 26 questions | 86.1 | 94.4 | 84.7 | 84.7 | 86.1 | 90.3 |
| CSV, right file | 6 makers, 26 questions | 97.2 | 94.4 | 93.1 | 98.6 | 98.6 | 98.6 |
| DOC, all files | 3 makers, 13 questions | 100.0 | 92.6 | 100.0 | 100.0 | 0.0 | 100.0 |
| DOC, right file | 3 makers, 13 questions | 96.3 | 92.6 | 100.0 | 100.0 | 0.0 | 96.3 |
| EML, all files | 2 makers, 8 questions | 87.5 | 100.0 | 12.5 | 87.5 | 75.0 | 25.0 |
| EML, right file | 2 makers, 8 questions | 87.5 | 100.0 | 12.5 | 75.0 | 100.0 | 37.5 |
| HTML, all files | 2 makers, 14 questions | 100.0 | 100.0 | 100.0 | 100.0 | 95.8 | 100.0 |
| HTML, right file | 2 makers, 14 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 |
| JSON, all files | 7 makers, 21 questions | 97.6 | 83.3 | 69.0 | 83.3 | 54.8 | 0.0 |
| JSON, right file | 7 makers, 21 questions | 100.0 | 100.0 | 100.0 | 100.0 | 92.9 | 0.0 |
| JSONL, all files | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 |
| JSONL, right file | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 75.0 | 100.0 | 0.0 |
| MD, all files | 1 maker, 10 questions | 100.0 | 90.0 | 100.0 | 100.0 | 100.0 | 100.0 |
| MD, right file | 1 maker, 10 questions | 90.0 | 90.0 | 100.0 | 100.0 | 90.0 | 100.0 |
| ODS, all files | 6 makers, 16 questions | 77.8 | 83.3 | 72.2 | 83.3 | 0.0 | 83.3 |
| ODS, right file | 6 makers, 16 questions | 88.9 | 88.9 | 88.9 | 88.9 | 0.0 | 83.3 |
| ODT, all files | 1 maker, 1 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 |
| ODT, right file | 1 maker, 1 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 |
| PPS, all files | 1 maker, 6 questions | 100.0 | 83.3 | 100.0 | 100.0 | 83.3 | 83.3 |
| PPS, right file | 1 maker, 6 questions | 83.3 | 66.7 | 100.0 | 100.0 | 0.0 | 83.3 |
| PPT, all files | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 0.0 | 33.3 |
| PPT, right file | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 0.0 | 33.3 |
| TXT, all files | 1 maker, 11 questions | 90.9 | 81.8 | 81.8 | 81.8 | 81.8 | 90.9 |
| TXT, right file | 1 maker, 11 questions | 81.8 | 100.0 | 90.9 | 90.9 | 90.9 | 100.0 |
| XHTML, all files | 1 maker, 3 questions | 100.0 | 100.0 | 100.0 | 66.7 | 100.0 | 100.0 |
| XHTML, right file | 1 maker, 3 questions | 100.0 | 100.0 | 100.0 | 66.7 | 100.0 | 100.0 |
| XLS, all files | 9 makers, 38 questions | 53.6 | 74.3 | 53.2 | 51.4 | 48.1 | 54.4 |
| XLS, right file | 9 makers, 38 questions | 71.3 | 89.8 | 72.8 | 68.5 | 64.9 | 68.1 |
| XML, all files | 7 makers, 29 questions | 90.5 | 90.5 | 81.0 | 97.6 | 94.0 | 0.0 |
| XML, right file | 7 makers, 29 questions | 97.6 | 97.6 | 92.9 | 97.6 | 97.6 | 0.0 |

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
and fourth draws of [answers to questions](#answers-to-questions) are about 366, 385, 362 and 380 files of the second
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

## Each grader on its own

The numbers of right answers on this page are the verdicts of two of three language models, TypeSafe Jev 1.16, Gemini 4
Hydrogen and Qwen3.8 Flash Next with thinking, except here and beside the first search ([rule
22](../benchmarks/claims/CONDITIONS-040.md)). Each of the three graded every reply alone. Qwen had written the replies,
for all readers alike, and was not told whose passages it had. All three gave the same verdict, right, wrong or refused,
on 97.1 % of the 71,334 replies. What two of three say, Jev says on 98.1 %, Hydrogen on 99.7 %, Qwen on 99.3 % and the
program on 92.1 % of them. Where a grader gave no verdict, its word counts as wrong: Qwen gave none on 64 of them.

On 237 replies that a Claude agent had labelled in December, asked once when the wording was fixed, two of three agree
with the label on 96.6 % (94.1 % to 98.7 %), Jev on 95.4 % (92.4 % to 97.9 %), Hydrogen on 96.2 % (93.7 % to 98.3 %),
Qwen on 97.0 % (94.5 % to 98.7 %) and the program on 86.5 % (81.5 % to 91.1 %).

A lead is claimed only where two of three and each of the three alone show it beyond the measuring error. The fixed
program compares numbers and words by rules; it graded alone before and is no longer asked for a lead. It refuses many
right replies, in the second draw of December those of `ingest()` most. So we wrote down before the grading that the
models may raise the share of `ingest()` more than that of the others. They did not: in the mean of the five formats
they raised it by 8.6 points, that of the others by 8.3 to 9.1, searching all files, and by 8.7 points, that of the
others by 8.1 to 9.6, given the right file.

These leads of DocTwill's are claimed on this page although the program does not show them: `load()` over Xberg on Word,
searching all files; `load()` over Tika, Xberg, MarkItDown and Docling on Word, given the right file; `ingest()` over
Docling on Excel, searching all files; `ingest()` over MarkItDown on Excel, given the right file; `load()` over
MarkItDown on Excel, given the right file. Nor does the program show this loss, which this page names: `load()` behind
Tika on PowerPoint, given the right file.

Right answers in %: two of three / Jev / Hydrogen / Qwen / the program. The mean of the five formats:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 86.2 / 84.9 / 86.2 / 85.7 / 77.3 | 87.1 / 85.8 / 87.1 / 86.6 / 77.6 |
| DocTwill `ingest()` | 87.0 / 85.5 / 87.2 / 86.4 / 78.5 | 87.7 / 86.2 / 87.9 / 87.2 / 79.0 |
| Tika | 85.6 / 84.1 / 85.6 / 85.1 / 76.5 | 86.4 / 84.9 / 86.6 / 85.9 / 76.8 |
| Xberg | 82.9 / 81.4 / 83.1 / 82.5 / 74.2 | 84.3 / 82.5 / 84.5 / 83.8 / 75.4 |
| MarkItDown | 80.8 / 79.3 / 80.8 / 80.4 / 72.2 | 83.2 / 81.5 / 83.2 / 82.7 / 74.2 |
| Docling † | 81.3 / 80.1 / 81.4 / 81.0 / 73.0 | 83.1 / 81.6 / 83.2 / 82.7 / 75.0 |

By format, searching all files:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.3 / 79.3 / 80.2 / 80.1 / 69.9 | 96.3 / 95.7 / 96.2 / 96.0 / 89.0 | 88.2 / 87.6 / 88.4 / 87.8 / 79.3 | 85.1 / 81.7 / 85.3 / 84.0 / 76.7 | 80.9 / 80.2 / 80.9 / 80.7 / 71.7 |
| DocTwill `ingest()` | 81.8 / 80.4 / 82.1 / 81.7 / 71.5 | 95.1 / 94.1 / 95.2 / 93.9 / 87.4 | 91.7 / 91.4 / 91.8 / 91.2 / 84.6 | 85.6 / 82.0 / 85.9 / 84.4 / 76.6 | 81.1 / 79.7 / 81.2 / 80.7 / 72.2 |
| Tika | 80.2 / 79.2 / 80.0 / 80.2 / 70.0 | 95.9 / 94.7 / 95.9 / 95.4 / 88.7 | 91.5 / 90.8 / 91.8 / 90.9 / 82.3 | 83.3 / 79.6 / 83.4 / 81.9 / 74.3 | 77.1 / 76.3 / 77.1 / 76.9 / 67.1 |
| Xberg | 77.7 / 76.5 / 78.1 / 77.5 / 67.4 | 94.4 / 93.3 / 94.4 / 94.1 / 87.4 | 87.5 / 86.9 / 87.8 / 87.2 / 78.8 | 83.1 / 80.1 / 82.9 / 82.0 / 74.9 | 71.8 / 70.4 / 72.2 / 71.6 / 62.4 |
| MarkItDown | 77.3 / 76.3 / 77.5 / 77.3 / 67.1 | 94.6 / 93.6 / 94.4 / 93.9 / 87.7 | 89.4 / 88.7 / 89.6 / 89.1 / 80.0 | 78.0 / 74.7 / 77.9 / 77.0 / 71.0 | 64.7 / 63.2 / 64.8 / 64.6 / 55.1 |
| Docling † | 76.3 / 75.2 / 76.2 / 76.3 / 66.4 | 93.0 / 92.2 / 93.0 / 92.7 / 85.3 | 87.2 / 86.6 / 87.5 / 86.7 / 79.1 | 79.7 / 77.1 / 79.7 / 78.9 / 72.6 | 70.4 / 69.2 / 70.4 / 70.3 / 61.8 |

Given the right file:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 81.6 / 80.8 / 81.6 / 81.3 / 71.6 | 95.9 / 94.9 / 95.7 / 95.2 / 87.1 | 87.8 / 87.3 / 88.1 / 87.5 / 76.8 | 86.0 / 83.1 / 86.1 / 84.9 / 77.7 | 84.3 / 83.0 / 84.2 / 84.0 / 74.8 |
| DocTwill `ingest()` | 81.1 / 80.2 / 81.6 / 80.8 / 71.6 | 93.8 / 92.3 / 93.9 / 93.0 / 85.8 | 90.8 / 90.2 / 90.9 / 90.6 / 83.0 | 86.1 / 82.7 / 86.0 / 85.0 / 78.0 | 86.9 / 85.8 / 86.9 / 86.4 / 76.7 |
| Tika | 80.7 / 79.5 / 80.6 / 80.7 / 71.0 | 94.3 / 93.5 / 94.3 / 93.6 / 85.8 | 91.5 / 90.3 / 92.1 / 91.2 / 79.3 | 85.4 / 82.3 / 85.9 / 84.1 / 77.4 | 80.1 / 79.1 / 80.1 / 79.9 / 70.3 |
| Xberg | 78.8 / 77.3 / 79.2 / 78.7 / 69.1 | 93.9 / 93.1 / 93.9 / 93.3 / 86.9 | 87.3 / 86.3 / 87.8 / 87.2 / 77.3 | 85.6 / 81.7 / 85.4 / 84.3 / 77.3 | 76.0 / 73.9 / 76.3 / 75.5 / 66.1 |
| MarkItDown | 78.0 / 76.7 / 78.2 / 78.0 / 68.2 | 93.6 / 92.7 / 93.6 / 92.8 / 86.8 | 90.0 / 89.3 / 90.3 / 89.6 / 79.9 | 82.3 / 78.6 / 82.0 / 81.1 / 74.9 | 72.1 / 70.4 / 72.1 / 71.8 / 61.4 |
| Docling † | 77.6 / 76.6 / 77.6 / 77.5 / 68.1 | 92.7 / 91.2 / 92.7 / 92.0 / 85.2 | 86.6 / 86.4 / 87.0 / 86.3 / 79.0 | 83.7 / 80.4 / 83.7 / 82.7 / 77.0 | 75.0 / 73.5 / 75.0 / 74.9 / 65.9 |

PyMuPDF4LLM, which we ran on PDF only: 77.5 / 76.2 / 77.7 / 77.5 / 68.0 searching all files, 77.5 / 76.5 / 77.7 / 77.5 /
68.0 given the right file.

The blocks beside the mean:

| Reader | Formulas and macros, all files | Formulas and macros, right file | Merged cells, all files | Merged cells, right file | DWG, answers counted, all files | DWG, answers counted, right file | DXF, answers counted, all files | DXF, answers counted, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 18.9 / 20.0 / 18.9 / 18.6 / 13.3 | 18.8 / 19.6 / 18.8 / 18.4 / 13.6 | 76.7 / 75.6 / 76.7 / 74.4 / 71.1 | 80.0 / 77.8 / 80.0 / 77.8 / 74.4 | 266 / 258 / 270 / 265 / 256 | 271 / 263 / 274 / 270 / 258 | 175 / 168 / 176 / 173 / 165 | 183 / 174 / 184 / 183 / 168 |
| DocTwill `ingest()` | 58.7 / 61.0 / 58.3 / 58.3 / 41.9 | 61.6 / 63.4 / 62.3 / 61.3 / 44.4 | 82.2 / 81.1 / 82.2 / 80.0 / 74.4 | 83.3 / 82.2 / 83.3 / 81.1 / 75.6 | 264 / 257 / 267 / 264 / 256 | 271 / 263 / 274 / 271 / 263 | 167 / 158 / 167 / 167 / 155 | 182 / 172 / 183 / 181 / 173 |
| Tika | 17.7 / 17.8 / 17.7 / 17.5 / 14.2 | 17.2 / 17.2 / 17.2 / 17.3 / 13.0 | 81.1 / 80.0 / 81.1 / 78.9 / 74.4 | 82.2 / 81.1 / 82.2 / 80.0 / 75.6 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 17 / 17 / 17 / 16 / 15 | 25 / 24 / 25 / 23 / 20 |
| Xberg | 15.2 / 15.2 / 15.4 / 14.9 / 12.0 | 14.8 / 14.3 / 14.8 / 14.6 / 11.9 | 66.7 / 66.7 / 67.8 / 65.6 / 60.0 | 71.1 / 71.1 / 72.2 / 70.0 / 64.4 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 94 / 91 / 95 / 94 / 86 | 134 / 131 / 134 / 133 / 124 |
| MarkItDown | 15.4 / 15.2 / 14.8 / 14.8 / 10.1 | 14.4 / 14.4 / 13.7 / 14.4 / 10.5 | 71.1 / 71.1 / 72.2 / 71.1 / 64.4 | 74.4 / 75.6 / 75.6 / 74.4 / 67.8 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 69 / 65 / 69 / 69 / 64 | 109 / 101 / 109 / 106 / 98 |
| Docling † | 14.9 / 15.4 / 15.3 / 14.0 / 10.0 | 15.0 / 15.3 / 15.3 / 14.0 / 9.7 | 74.4 / 74.4 / 74.4 / 73.3 / 68.9 | 76.7 / 76.7 / 76.7 / 75.6 / 72.2 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 / 0 |

DocTwill minus each other reader by the program's grades, in points, with the 95 % interval:

| DocTwill minus | `ingest()`, all files | `load()`, all files | `ingest()`, right file | `load()`, right file |
| --- | ---: | ---: | ---: | ---: |
| Tika | +2.0 (+0.8 to +3.2) | +0.9 (−0.2 to +2.0) | +2.3 (+1.0 to +3.5) | +0.8 (−0.3 to +2.0) |
| Xberg | +4.3 (+2.9 to +5.6) | +3.1 (+1.9 to +4.4) | +3.7 (+2.3 to +5.0) | +2.2 (+1.0 to +3.4) |
| MarkItDown | +6.3 (+4.8 to +7.6) | +5.1 (+3.7 to +6.5) | +4.8 (+3.3 to +6.2) | +3.4 (+1.9 to +4.7) |
| Docling † | +5.4 (+4.0 to +6.8) | +4.3 (+3.0 to +5.6) | +4.0 (+2.7 to +5.4) | +2.5 (+1.3 to +3.8) |

## The same questions with the first search

The questions had been asked once before, with an older search, which is no longer how such a search is built. It
compared vectors of 256 numbers from a small encoder, without BM25 and without a reranker, and the model got the first
three passages, at most 1,600 characters each: over all files 3,391 characters on average for `ingest()`, 4,146 to 4,421
for the others. That held the scores of all readers down: for at least 354 of the 409 questions that `ingest()` missed
over all files, the answer did not stand in these passages. So all questions were asked again ([rule
21](../benchmarks/claims/CONDITIONS-040.md)). The questions, the texts of the readers and the answering model are the
same; the model runs in another four-bit version on another engine, which gave the same outcome on 194 of 200 requests.

Both are graded by the fixed program here, the only grader that the first search had, and both are counted on the
questions that were asked again; the first search had looked through all files, those that our public lists leave out
among them. Right answers in %, with the first search → with this one. The mean of the five formats, with the change in
points and its 95 % interval:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 35.1 → 77.3 (+42.2, +40.1 to +44.1) | 58.7 → 77.6 (+18.9, +17.1 to +20.5) |
| DocTwill `ingest()` | 41.1 → 78.5 (+37.3, +35.4 to +39.2) | 58.7 → 79.0 (+20.3, +18.6 to +22.0) |
| Tika | 35.1 → 76.5 (+41.4, +39.5 to +43.3) | 58.5 → 76.8 (+18.2, +16.4 to +19.9) |
| Xberg | 32.2 → 74.2 (+42.0, +40.0 to +43.9) | 54.8 → 75.4 (+20.5, +18.9 to +22.1) |
| MarkItDown | 26.6 → 72.2 (+45.5, +43.5 to +47.5) | 51.3 → 74.2 (+22.9, +21.2 to +24.6) |
| Docling † | 29.6 → 73.0 (+43.5, +41.5 to +45.5) | 45.4 → 75.0 (+29.6, +27.8 to +31.3) |

By format, searching all files:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 34.7 → 69.9 | 50.6 → 89.0 | 43.5 → 79.3 | 27.6 → 76.7 | 19.3 → 71.7 |
| DocTwill `ingest()` | 37.7 → 71.5 | 55.0 → 87.4 | 58.7 → 84.6 | 28.7 → 76.6 | 25.5 → 72.2 |
| Tika | 34.1 → 70.0 | 50.9 → 88.7 | 46.5 → 82.3 | 26.0 → 74.3 | 17.8 → 67.1 |
| Xberg | 33.4 → 67.4 | 50.1 → 87.4 | 34.1 → 78.8 | 27.0 → 74.9 | 16.5 → 62.4 |
| MarkItDown | 32.1 → 67.1 | 48.0 → 87.7 | 37.7 → 80.0 | 12.9 → 71.0 | 2.5 → 55.1 |
| Docling † | 31.5 → 66.4 | 45.1 → 85.3 | 43.7 → 79.1 | 16.3 → 72.6 | 11.3 → 61.8 |

Given the right file:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 48.2 → 71.6 | 68.1 → 87.1 | 68.4 → 76.8 | 59.6 → 77.7 | 49.2 → 74.8 |
| DocTwill `ingest()` | 48.4 → 71.6 | 71.1 → 85.8 | 69.9 → 83.0 | 60.1 → 78.0 | 44.1 → 76.7 |
| Tika | 49.1 → 71.0 | 67.9 → 85.8 | 73.0 → 79.3 | 59.3 → 77.4 | 43.3 → 70.3 |
| Xberg | 47.2 → 69.1 | 67.6 → 86.9 | 65.3 → 77.3 | 55.9 → 77.3 | 38.2 → 66.1 |
| MarkItDown | 43.6 → 68.2 | 68.7 → 86.8 | 67.7 → 79.9 | 52.4 → 74.9 | 24.0 → 61.4 |
| Docling † | 43.5 → 68.1 | 60.3 → 85.2 | 64.8 → 79.0 | 35.6 → 77.0 | 23.1 → 65.9 |

PyMuPDF4LLM, which we ran on PDF only: 35.1 → 68.0 searching all files, 48.9 → 68.0 given the right file.

The blocks beside the mean:

| Reader | Formulas and macros, all files | Formulas and macros, right file | Merged cells, all files | Merged cells, right file | DWG, answers counted, all files | DWG, answers counted, right file | DXF, answers counted, all files | DXF, answers counted, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 2.5 → 13.3 | 9.2 → 13.6 | 16.7 → 71.1 | 33.3 → 74.4 | 36 → 256 | 188 → 258 | 15 → 165 | 120 → 168 |
| DocTwill `ingest()` | 12.6 → 41.9 | 26.5 → 44.4 | 24.4 → 74.4 | 42.2 → 75.6 | 101 → 256 | 201 → 263 | 65 → 155 | 124 → 173 |
| Tika | 3.5 → 14.2 | 8.3 → 13.0 | 20.0 → 74.4 | 40.0 → 75.6 | 0 → 0 | 0 → 0 | 0 → 15 | 12 → 20 |
| Xberg | 2.4 → 12.0 | 5.8 → 11.9 | 13.3 → 60.0 | 31.1 → 64.4 | 0 → 0 | 0 → 0 | 0 → 86 | 25 → 124 |
| MarkItDown | 0.4 → 10.1 | 3.1 → 10.5 | 10.0 → 64.4 | 35.6 → 67.8 | 0 → 0 | 0 → 0 | 0 → 64 | 24 → 98 |
| Docling † | 2.7 → 10.0 | 4.7 → 9.7 | 7.8 → 68.9 | 12.2 → 72.2 | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 |

### What rule 16 changes in the first search

The marks of HTML leave a text before it is cut into windows; [rule 16](../benchmarks/claims/CONDITIONS-040.md) added
`<sub>` and long comments to them. The model answered once, from windows cut so. The first search alone, without the
model, was run with and without this change, for 1,256 questions of set A and for 98,705 more on the benchmark files,
nearly all of them made by a program. The table says for how many of them the first hit with the answer comes to another
place among the first five, and in brackets how often an answer came into the first three hits or fell out of them.

| Reader | Set A, all files | Set A, right file | Made by a program, all files | Made by a program, right file |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 1 | 1 | 242 (47 gained, 38 lost) | 709 (147 gained, 131 lost) |
| DocTwill `ingest()` | 0 | 0 | 4 (3 gained, 0 lost) | 17 (16 gained, 0 lost) |
| Tika | 0 | 0 | 0 | 0 |
| Xberg | 1 | 0 | 281 (53 gained, 46 lost) | 655 (111 gained, 115 lost) |
| MarkItDown | 0 | 0 | 21 (2 gained, 4 lost) | 13 (1 gained, 2 lost) |
| Docling † | 0 | 0 | 1 | 1 |

PyMuPDF4LLM, which we ran on PDF only: 0 and 0 of set A's questions, 1 and 0 of the program's.

## Each set on its own

Everything above counts all questions as one. They came in six sets, and only here do the sets stand apart. Only set F
is blind. The other five were known, and partly used, while the reader was being developed.

<a id="how-often-each-set-was-read"></a>
<a id="the-five-question-sets"></a>

### The six question sets

- **Set F, public files, fourth draw**: blind. Two AI sessions that have not worked on the reader wrote it; it was
  frozen before the code was final and graded only after the release, once with each search. 1,063 questions on 380
  files, 121 of them in the block on formulas and macros of workbooks (114 written for it and 7 others that ask about
  the same). 90 more, on 49 files, ask about [merged cells](#questions-about-merged-cells); they stand by themselves and
  are in no mean.
- **Set E, public files, third draw**: not blind. 1,014 questions on 362 files, 102 of them in the block on formulas and
  macros of workbooks; six further questions were left out before its first grading, for the reason given in [the
  rules](../benchmarks/claims/CONDITIONS-032.md).
- **Set D, public files, second draw**: not blind. 1,044 questions on 385 files, 107 of them in the block on formulas
  and macros of workbooks.
- **Set C, public files, first draw**: not blind. 920 questions on 366 files.
- **Set A, benchmark files**: not blind. Files of the benchmark corpus, chosen by their SHA-256.
- **Set B, newly collected documents**: not blind. 197 documents, 38 to 40 in each of the five main formats, from
  makers, languages and programs that the benchmark corpus does not have.

|  | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Questions with an answer in their file, the five main formats | 676 | 618 | 652 | 614 | 533 | 532 |
| Files of these questions | 282 | 270 | 276 | 270 | 192 | 197 |
| Runs graded, earlier versions included | 2 | 3 | 6 | 8 | 10 | 10 |

Every set is computed by the same rule, with 2,000 resamplings of each format's files for the intervals. The main number
of a set is the mean of the five main formats, each format counting once. A format counts by the mean over its makers
where one maker made more than a fifth of its files, and the XLSM values always do; else by its questions. Beside each
value stands its 95 % interval.

### Right answers by set

**Searching all files**

| Reader | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.1 % (83.1 % to 89.1 %) | 90.3 % (87.1 % to 93.2 %) | 86.8 % (83.3 % to 90.1 %) | 89.1 % (85.8 % to 92.1 %) | 78.4 % (72.9 % to 83.5 %) | 89.1 % (86.1 % to 91.8 %) |
| DocTwill `ingest()` | 87.2 % (84.2 % to 90.2 %) | 90.4 % (87.5 % to 93.1 %) | 87.2 % (83.9 % to 90.2 %) | 90.3 % (87.4 % to 92.9 %) | 82.0 % (77.1 % to 86.1 %) | 89.8 % (86.5 % to 92.6 %) |
| Tika | 86.4 % (83.3 % to 89.5 %) | 89.8 % (87.0 % to 92.4 %) | 84.8 % (81.3 % to 88.2 %) | 89.2 % (86.0 % to 92.0 %) | 77.5 % (72.4 % to 82.3 %) | 87.8 % (84.7 % to 90.7 %) |
| Xberg | 83.4 % (80.0 % to 86.6 %) | 87.0 % (83.4 % to 90.2 %) | 84.6 % (80.7 % to 88.1 %) | 86.5 % (82.9 % to 89.9 %) | 73.1 % (67.4 % to 78.6 %) | 85.9 % (82.3 % to 89.1 %) |
| MarkItDown | 80.4 % (76.7 % to 84.0 %) | 86.7 % (83.1 % to 90.1 %) | 80.5 % (76.4 % to 84.5 %) | 84.3 % (80.5 % to 87.9 %) | 71.4 % (66.0 % to 76.5 %) | 85.0 % (81.5 % to 88.2 %) |
| Docling † | 82.6 % (79.1 % to 86.0 %) | 84.5 % (81.0 % to 87.8 %) | 81.0 % (77.1 % to 84.9 %) | 85.3 % (81.8 % to 88.9 %) | 76.5 % (70.7 % to 81.8 %) | 83.8 % (80.0 % to 87.2 %) |

**Given the right file**

| Reader | Set F, public files, fourth draw (blind) | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 87.3 % (84.5 % to 90.0 %) | 90.5 % (87.7 % to 93.2 %) | 85.9 % (82.3 % to 89.2 %) | 88.8 % (85.6 % to 91.8 %) | 82.8 % (78.0 % to 87.0 %) | 89.2 % (86.3 % to 91.9 %) |
| DocTwill `ingest()` | 87.1 % (84.1 % to 90.0 %) | 89.3 % (86.4 % to 92.0 %) | 87.2 % (83.9 % to 90.2 %) | 89.4 % (86.4 % to 92.3 %) | 82.6 % (77.8 % to 86.9 %) | 89.8 % (86.5 % to 92.7 %) |
| Tika | 85.8 % (82.9 % to 88.8 %) | 90.3 % (87.4 % to 93.1 %) | 84.9 % (81.3 % to 88.2 %) | 88.3 % (85.1 % to 91.3 %) | 80.3 % (75.5 % to 84.7 %) | 89.0 % (85.6 % to 92.0 %) |
| Xberg | 84.2 % (81.0 % to 87.2 %) | 87.2 % (83.8 % to 90.2 %) | 84.4 % (80.6 % to 88.0 %) | 86.3 % (82.7 % to 89.6 %) | 77.7 % (72.8 % to 82.1 %) | 87.4 % (84.0 % to 90.3 %) |
| MarkItDown | 82.6 % (79.1 % to 86.0 %) | 88.6 % (85.2 % to 91.8 %) | 80.6 % (76.6 % to 84.5 %) | 83.9 % (80.0 % to 87.5 %) | 76.3 % (71.1 % to 81.1 %) | 87.3 % (83.9 % to 90.4 %) |
| Docling † | 85.1 % (81.9 % to 88.2 %) | 84.8 % (81.3 % to 88.1 %) | 80.4 % (76.3 % to 84.2 %) | 86.4 % (82.9 % to 89.7 %) | 79.8 % (74.5 % to 84.2 %) | 84.7 % (80.8 % to 88.1 %) |

PyMuPDF4LLM, which we ran on PDF only, has no mean of the five formats; its shares of each set stand below, under PDF.

### DocTwill and Tika by set

The mean of the five formats, each format once, on the questions whose answer is in their file, and the difference to
Tika in points, paired by question, with its 95 % interval; the verdicts of two of three graders. Nothing is claimed for
a single set ([rule 22](../benchmarks/claims/CONDITIONS-040.md)).

Searching all files:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw (blind) | 676 | 86.1 % | 87.2 % | 86.4 % | −0.3 (−2.6 to +1.9) | +0.9 (−2.0 to +3.6) |
| Set E, public files, third draw | 618 | 90.3 % | 90.4 % | 89.8 % | +0.5 (−1.7 to +2.6) | +0.6 (−1.7 to +2.9) |
| Set D, public files, second draw | 652 | 86.8 % | 87.2 % | 84.8 % | +2.0 (−0.2 to +4.2) | +2.4 (+0.5 to +4.4) |
| Set C, public files, first draw | 614 | 89.1 % | 90.3 % | 89.2 % | −0.1 (−2.2 to +1.9) | +1.1 (−1.1 to +3.4) |
| Set A, benchmark files | 533 | 78.4 % | 82.0 % | 77.5 % | +0.9 (−2.3 to +3.7) | +4.5 (+0.5 to +8.5) |
| Set B, newly collected documents | 532 | 89.1 % | 89.8 % | 87.8 % | +1.3 (−1.0 to +3.6) | +2.0 (−0.8 to +4.8) |

Given the right file:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw (blind) | 676 | 87.3 % | 87.1 % | 85.8 % | +1.5 (−0.8 to +3.6) | +1.2 (−1.4 to +3.8) |
| Set E, public files, third draw | 618 | 90.5 % | 89.3 % | 90.3 % | +0.2 (−2.0 to +2.3) | −1.0 (−3.9 to +1.7) |
| Set D, public files, second draw | 652 | 85.9 % | 87.2 % | 84.9 % | +1.0 (−1.3 to +3.2) | +2.3 (+0.4 to +4.2) |
| Set C, public files, first draw | 614 | 88.8 % | 89.4 % | 88.3 % | +0.5 (−1.9 to +2.9) | +1.1 (−1.2 to +3.6) |
| Set A, benchmark files | 533 | 82.8 % | 82.6 % | 80.3 % | +2.5 (−0.7 to +5.3) | +2.3 (−1.1 to +5.7) |
| Set B, newly collected documents | 532 | 89.2 % | 89.8 % | 89.0 % | +0.2 (−2.3 to +3.0) | +0.7 (−1.7 to +3.3) |

### The five formats by set

**PDF**, shares in %:

| Reader | Set F (blind), all files | Set F (blind), right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 77.9 | 81.4 | 88.4 | 91.7 | 67.5 | 65.9 | 79.3 | 78.4 | 84.9 | 88.4 | 91.2 | 89.5 |
| DocTwill `ingest()` | 79.3 | 81.4 | 90.9 | 90.9 | 66.7 | 64.3 | 81.0 | 80.2 | 90.8 | 83.7 | 89.5 | 88.6 |
| Tika | 80.0 | 80.7 | 86.8 | 86.8 | 65.1 | 65.1 | 80.2 | 78.4 | 85.3 | 86.8 | 90.4 | 92.1 |
| Xberg | 76.4 | 75.0 | 83.5 | 85.1 | 63.5 | 63.5 | 76.7 | 76.7 | 85.5 | 86.6 | 89.5 | 89.5 |
| MarkItDown | 74.3 | 76.4 | 87.6 | 90.1 | 61.1 | 57.1 | 79.3 | 77.6 | 84.7 | 84.7 | 86.0 | 86.8 |
| Docling † | 76.4 | 77.9 | 85.1 | 89.3 | 61.1 | 59.5 | 78.4 | 78.4 | 79.6 | 82.6 | 81.6 | 81.6 |
| PyMuPDF4LLM † | 70.7 | 70.7 | 86.8 | 89.3 | 63.5 | 60.3 | 79.3 | 75.0 | 87.9 | 87.5 | 87.7 | 88.6 |

Behind the columns: set F 140 questions; set E 121 questions; set D 126 questions; set C 116 questions; set A 15 makers,
186 questions; set B 114 questions.

**Word**, shares in %:

| Reader | Set F (blind), all files | Set F (blind), right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 94.6 | 94.6 | 96.0 | 96.8 | 97.7 | 93.8 | 97.2 | 97.2 | 84.5 | 89.3 | 98.1 | 98.1 |
| DocTwill `ingest()` | 92.2 | 91.5 | 95.2 | 91.3 | 96.9 | 96.1 | 95.4 | 93.5 | 89.3 | 87.7 | 96.1 | 98.1 |
| Tika | 93.0 | 89.1 | 95.2 | 96.0 | 96.1 | 94.6 | 97.2 | 94.4 | 89.3 | 89.3 | 99.0 | 98.1 |
| Xberg | 93.0 | 90.7 | 95.2 | 94.4 | 96.9 | 95.3 | 95.4 | 94.4 | 79.2 | 87.5 | 94.2 | 96.1 |
| MarkItDown | 94.6 | 92.2 | 92.9 | 93.7 | 95.3 | 94.6 | 98.1 | 94.4 | 79.2 | 83.9 | 96.1 | 96.1 |
| Docling † | 88.4 | 89.1 | 92.1 | 92.9 | 96.9 | 94.6 | 94.4 | 93.5 | 87.5 | 87.5 | 94.2 | 94.2 |

Behind the columns: set F 129 questions; set E 126 questions; set D 129 questions; set C 108 questions; set A 7 makers,
32 questions; set B 103 questions. In set A Word rests on 7 makers, too few for a claim by our rules.

**PowerPoint**, shares in %:

| Reader | Set F (blind), all files | Set F (blind), right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.2 | 86.2 | 91.6 | 89.9 | 84.5 | 85.2 | 90.3 | 88.7 | 87.1 | 87.1 | 90.9 | 90.9 |
| DocTwill `ingest()` | 90.3 | 89.7 | 91.6 | 89.9 | 90.1 | 90.8 | 94.4 | 91.9 | 83.5 | 83.9 | 95.5 | 94.5 |
| Tika | 91.0 | 90.3 | 92.4 | 93.3 | 89.4 | 91.5 | 93.5 | 91.9 | 86.0 | 82.4 | 93.6 | 93.6 |
| Xberg | 85.5 | 85.5 | 89.1 | 89.9 | 86.6 | 85.9 | 90.3 | 89.5 | 87.5 | 83.9 | 87.3 | 88.2 |
| MarkItDown | 87.6 | 87.6 | 89.9 | 89.9 | 88.0 | 89.4 | 91.9 | 92.7 | 78.7 | 81.8 | 93.6 | 94.5 |
| Docling † | 84.8 | 86.2 | 88.2 | 86.6 | 84.5 | 84.5 | 90.3 | 88.7 | 90.6 | 83.9 | 89.1 | 89.1 |

Behind the columns: set F 145 questions; set E 119 questions; set D 142 questions; set C 124 questions; set A 4 makers,
31 questions; set B 110 questions. In set A PowerPoint rests on 4 makers, too few for a claim by our rules.

**Excel**, shares in %:

| Reader | Set F (blind), all files | Set F (blind), right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 85.6 | 87.8 | 85.6 | 84.0 | 91.8 | 91.8 | 87.7 | 84.8 | 73.4 | 85.9 | 79.0 | 80.0 |
| DocTwill `ingest()` | 90.6 | 89.2 | 84.8 | 86.4 | 88.8 | 90.3 | 85.5 | 86.2 | 79.7 | 82.8 | 79.0 | 78.0 |
| Tika | 84.2 | 86.3 | 87.2 | 85.6 | 89.6 | 89.6 | 86.2 | 87.0 | 67.2 | 81.2 | 75.0 | 79.0 |
| Xberg | 83.5 | 88.5 | 84.8 | 84.0 | 88.8 | 88.1 | 87.0 | 87.7 | 68.8 | 81.2 | 77.0 | 80.0 |
| MarkItDown | 80.6 | 84.9 | 79.2 | 84.0 | 81.3 | 81.3 | 76.1 | 80.4 | 67.2 | 78.1 | 78.0 | 83.0 |
| Docling † | 84.9 | 90.6 | 79.2 | 78.4 | 79.1 | 79.9 | 82.6 | 88.4 | 68.8 | 85.9 | 77.0 | 78.0 |

Behind the columns: set F 139 questions; set E 125 questions; set D 134 questions; set C 138 questions; set A 64
questions; set B 100 questions.

**Excel with macros**, shares in %:

| Reader | Set F (blind), all files | Set F (blind), right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.2 | 86.6 | 89.7 | 89.9 | 92.7 | 92.7 | 90.7 | 94.8 | 62.1 | 63.1 | 86.4 | 87.7 |
| DocTwill `ingest()` | 83.7 | 83.7 | 89.5 | 88.0 | 93.3 | 94.3 | 95.1 | 95.4 | 66.5 | 74.9 | 88.7 | 89.6 |
| Tika | 83.7 | 82.7 | 87.3 | 89.9 | 83.7 | 83.7 | 88.6 | 89.8 | 59.5 | 61.8 | 81.0 | 82.3 |
| Xberg | 78.6 | 81.2 | 82.6 | 82.6 | 87.2 | 89.3 | 83.0 | 83.3 | 44.4 | 49.2 | 81.8 | 83.2 |
| MarkItDown | 64.8 | 71.7 | 83.7 | 85.5 | 76.7 | 80.7 | 76.2 | 74.1 | 47.0 | 53.1 | 71.4 | 75.9 |
| Docling † | 78.5 | 81.8 | 77.9 | 76.8 | 83.5 | 83.5 | 80.9 | 82.7 | 56.1 | 58.9 | 77.3 | 80.5 |

Behind the columns: set F 55 makers, 123 questions; set E 46 makers, 127 questions; set D 50 makers, 121 questions; set
C 54 makers, 128 questions; set A 42 makers, 220 questions; set B 37 makers, 105 questions.

### DOC, XLS, PPT and drawings by set

One table for each format, not in the mean, counted by the questions, shares in %. A reader that reads fewer than half
of a format's public files has no row: MarkItDown under DOC and PPT; Xberg, MarkItDown and Docling under DWG; Docling
under DXF.

**DOC** (set F (blind) 33 questions; set E 43 questions; set D 43 questions; set C 46 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 90.9 | 93.9 | 95.3 | 93.0 | 95.3 | 93.0 | 95.7 | 97.8 |
| DocTwill `ingest()` | 87.9 | 84.8 | 95.3 | 93.0 | 95.3 | 95.3 | 97.8 | 97.8 |
| Tika | 90.9 | 93.9 | 90.7 | 90.7 | 95.3 | 93.0 | 97.8 | 95.7 |
| Xberg | 90.9 | 87.9 | 86.0 | 90.7 | 97.7 | 93.0 | 95.7 | 97.8 |
| Docling † | 87.9 | 87.9 | 95.3 | 93.0 | 83.7 | 81.4 | 97.8 | 97.8 |

**XLS** (set F (blind) 36 questions; set E 45 questions; set D 43 questions; set C 43 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 75.0 | 80.6 | 86.7 | 91.1 | 81.4 | 81.4 | 79.1 | 79.1 |
| DocTwill `ingest()` | 88.9 | 91.7 | 95.6 | 93.3 | 86.0 | 88.4 | 76.7 | 79.1 |
| Tika | 83.3 | 83.3 | 80.0 | 84.4 | 81.4 | 88.4 | 81.4 | 86.0 |
| Xberg | 77.8 | 88.9 | 82.2 | 88.9 | 86.0 | 86.0 | 76.7 | 83.7 |
| MarkItDown | 75.0 | 88.9 | 77.8 | 91.1 | 93.0 | 97.7 | 86.0 | 83.7 |
| Docling † | 69.4 | 80.6 | 77.8 | 80.0 | 79.1 | 79.1 | 79.1 | 81.4 |

**PPT** (set F (blind) 33 questions; set E 47 questions; set D 46 questions; set C 45 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 84.8 | 87.9 | 95.7 | 95.7 | 93.5 | 89.1 | 93.3 | 95.6 |
| DocTwill `ingest()` | 100.0 | 93.9 | 97.9 | 100.0 | 91.3 | 91.3 | 93.3 | 95.6 |
| Tika | 93.9 | 93.9 | 93.6 | 91.5 | 93.5 | 95.7 | 95.6 | 95.6 |
| Xberg | 93.9 | 93.9 | 83.0 | 80.9 | 91.3 | 93.5 | 95.6 | 95.6 |
| Docling † | 87.9 | 87.9 | 93.6 | 93.6 | 80.4 | 78.3 | 95.6 | 93.3 |

**DWG** (set F (blind) 40 questions; set E 40 questions; set D 40 questions; set C 51 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.0 | 80.0 | 97.5 | 97.5 | 85.0 | 85.0 | 84.3 | 88.2 |
| DocTwill `ingest()` | 85.0 | 85.0 | 95.0 | 97.5 | 82.5 | 85.0 | 78.4 | 80.4 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |

**DXF** (set F (blind) 37 questions; set E 35 questions; set D 38 questions; set C 27 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 48.6 | 56.8 | 82.9 | 80.0 | 63.2 | 65.8 | 74.1 | 81.5 |
| DocTwill `ingest()` | 51.4 | 51.4 | 74.3 | 74.3 | 68.4 | 68.4 | 70.4 | 77.8 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Xberg | 24.3 | 27.0 | 31.4 | 42.9 | 26.3 | 55.3 | 37.0 | 63.0 |
| MarkItDown | 13.5 | 16.2 | 22.9 | 40.0 | 18.4 | 28.9 | 29.6 | 48.1 |

Benchmark files (set A), DWG and DXF together (5 makers, 154 questions):

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 63.6 | 68.2 |
| DocTwill `ingest()` | 63.6 | 65.0 |
| Tika | 0.0 | 0.0 |
| Xberg | 4.0 | 8.0 |
| MarkItDown | 8.0 | 8.0 |

### Formulas and macros by set

**Four sets have such a block**: 121 questions from 44 makers in set F (blind), 102 from 39 makers in set E, 107 from 48
makers in set D and 118 from 41 makers in set A (the others not blind). Each share is the mean over the makers of its
set. In sets F, E and D Tika ran as installed and, given the right file, also with its extraction of macros switched on;
in set A as installed only. The last columns give the difference in points, with its 95 % interval.

Given the right file:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on | `ingest()` minus Tika | `ingest()` minus Tika, macros on |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F (blind) | 13.6 % | 57.8 % | 12.5 % | 57.0 % | +45.3 (+36.7 to +54.5) | +2.7 (−7.8 to +12.4) |
| Set E | 9.9 % | 62.3 % | 12.0 % | 62.3 % | +50.3 (+40.5 to +60.6) | 0.0 (−11.1 to +12.0) |
| Set D | 8.8 % | 66.9 % | 8.6 % | 66.4 % | +58.3 (+46.7 to +69.8) | +0.5 (−12.3 to +12.6) |

Searching all files:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: |
| Set F (blind) | 14.4 % | 53.4 % | 12.5 % | +40.9 (+31.4 to +50.6) |
| Set E | 11.6 % | 59.7 % | 10.8 % | +49.0 (+39.3 to +58.8) |
| Set D | 11.2 % | 63.4 % | 12.1 % | +51.3 (+38.4 to +64.3) |

Searching all files, Tika with macros on stands in no column: it was asked only in an index without the sets' other new
files, and gave 49.2 % right answers in set F, 55.3 % in set E and 57.5 % in set D.

Set A, benchmark files, 41 makers, 118 questions:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 31.3 % | 33.7 % |
| DocTwill `ingest()` | 52.4 % | 54.4 % |
| Tika | 27.1 % | 28.4 % |
| Xberg | 23.0 % | 23.6 % |
| MarkItDown | 23.2 % | 21.8 % |
| Docling † | 27.1 % | 28.7 % |

### Questions without an answer in the file, by set

**Searching all files**

| Reader | Set F, public files, fourth draw (blind), 66 questions | Set E, public files, third draw, 58 questions | Set D, public files, second draw, 44 questions | Set C, public files, first draw, 59 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 58 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.0 % (3.0 %) | 98.3 % (1.7 %) | 97.7 % (2.3 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 98.5 % (1.5 %) | 94.8 % (5.2 %) | 97.7 % (2.3 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 100.0 % (0.0 %) |
| Tika | 100.0 % (0.0 %) | 96.6 % (3.4 %) | 100.0 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 96.6 % (3.4 %) |
| Xberg | 95.5 % (4.5 %) | 96.6 % (3.4 %) | 100.0 % (0.0 %) | 96.6 % (3.4 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |
| MarkItDown | 98.5 % (1.5 %) | 96.6 % (3.4 %) | 100.0 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |
| Docling † | 97.0 % (3.0 %) | 96.6 % (3.4 %) | 100.0 % (0.0 %) | 93.2 % (6.8 %) | 96.4 % (3.6 %) | 96.6 % (3.4 %) |

**Given the right file**

| Reader | Set F, public files, fourth draw (blind), 66 questions | Set E, public files, third draw, 58 questions | Set D, public files, second draw, 44 questions | Set C, public files, first draw, 59 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 58 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.0 % (1.5 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 96.6 % (3.4 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 98.5 % (0.0 %) | 96.6 % (3.4 %) | 97.7 % (0.0 %) | 98.3 % (1.7 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 98.5 % (0.0 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 96.6 % (3.4 %) | 94.6 % (1.8 %) | 98.3 % (1.7 %) |
| Xberg | 97.0 % (1.5 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 96.6 % (3.4 %) | 92.9 % (1.8 %) | 98.3 % (1.7 %) |
| MarkItDown | 95.5 % (1.5 %) | 96.6 % (3.4 %) | 97.7 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| Docling † | 98.5 % (0.0 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 93.2 % (6.8 %) | 91.1 % (1.8 %) | 93.1 % (1.7 %) |

### Questions without text, by set

| Reader | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 16 | 3 | 36 | 13 |
| DocTwill `ingest()` | 16 | 3 | 36 | 11 |
| Tika | 76 | 55 | 110 | 65 |
| Xberg | 58 | 52 | 86 | 71 |
| MarkItDown | 177 | 153 | 218 | 201 |
| Docling † | 107 | 104 | 159 | 120 |

### The blind set with twice the text for the model

A control ([rule 21](../benchmarks/claims/CONDITIONS-040.md)): the questions of set F once more, with 16,000 characters
for the answering model in place of 8,000, from the same order of passages. It replaces no number. The shares are the
verdicts of two of three graders. The order of the readers changes both times.

| Reader | Searching all files, 8,000 | Searching all files, 16,000 | Given the right file, 8,000 | Given the right file, 16,000 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.1 % (83.1 % to 89.1 %) | 88.3 % (85.3 % to 91.1 %) | 87.3 % (84.5 % to 90.0 %) | 87.9 % (85.1 % to 90.5 %) |
| DocTwill `ingest()` | 87.2 % (84.2 % to 90.2 %) | 88.4 % (85.5 % to 91.2 %) | 87.1 % (84.1 % to 90.0 %) | 88.2 % (85.3 % to 90.9 %) |
| Tika | 86.4 % (83.3 % to 89.5 %) | 87.8 % (84.9 % to 90.7 %) | 85.8 % (82.9 % to 88.8 %) | 87.9 % (84.9 % to 90.7 %) |
| Xberg | 83.4 % (80.0 % to 86.6 %) | 85.1 % (81.9 % to 88.2 %) | 84.2 % (81.0 % to 87.2 %) | 85.1 % (81.9 % to 88.1 %) |
| MarkItDown | 80.4 % (76.7 % to 84.0 %) | 82.2 % (78.5 % to 85.7 %) | 82.6 % (79.1 % to 86.0 %) | 84.3 % (80.8 % to 87.7 %) |
| Docling † | 82.6 % (79.1 % to 86.0 %) | 84.4 % (80.8 % to 87.6 %) | 85.1 % (81.9 % to 88.2 %) | 86.1 % (83.0 % to 89.1 %) |


### The sets with the first search

The share of right answers with the first search → with this one, on the same questions, both by the fixed program's
grades ([more](#the-same-questions-with-the-first-search)). Searching all files:

| Reader | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 38.3 → 80.8 | 42.9 → 84.8 | 39.4 → 80.6 | 39.2 → 80.2 | 25.7 → 67.5 | 25.4 → 75.2 |
| DocTwill `ingest()` | 42.6 → 82.8 | 49.5 → 85.5 | 44.4 → 81.7 | 47.6 → 81.1 | 24.8 → 69.9 | 34.2 → 75.2 |
| Tika | 36.2 → 81.5 | 41.5 → 84.1 | 39.2 → 77.5 | 40.6 → 80.6 | 26.2 → 66.5 | 26.8 → 72.7 |
| Xberg | 32.1 → 77.4 | 39.7 → 81.6 | 36.8 → 77.0 | 37.2 → 79.9 | 24.5 → 62.9 | 23.7 → 71.6 |
| MarkItDown | 25.6 → 73.8 | 30.7 → 81.6 | 29.6 → 74.1 | 29.7 → 76.2 | 23.2 → 60.5 | 22.5 → 71.5 |
| Docling † | 30.8 → 77.3 | 35.6 → 79.8 | 31.2 → 75.3 | 34.1 → 78.5 | 21.0 → 65.9 | 23.7 → 68.6 |

Given the right file:

| Reader | Set F (blind) | Set E | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 64.9 → 81.7 | 71.0 → 86.4 | 63.1 → 78.0 | 61.9 → 79.0 | 50.6 → 71.6 | 45.4 → 73.4 |
| DocTwill `ingest()` | 62.9 → 82.4 | 67.9 → 86.0 | 62.5 → 80.5 | 63.8 → 80.7 | 48.0 → 73.1 | 47.4 → 74.9 |
| Tika | 61.8 → 79.7 | 68.8 → 84.6 | 64.3 → 77.5 | 64.4 → 78.7 | 49.6 → 69.8 | 45.6 → 74.0 |
| Xberg | 56.4 → 78.4 | 65.0 → 82.2 | 60.0 → 76.7 | 60.8 → 79.9 | 47.5 → 67.3 | 42.5 → 71.9 |
| MarkItDown | 53.6 → 75.5 | 60.7 → 83.5 | 57.3 → 73.9 | 54.2 → 75.5 | 45.5 → 65.8 | 38.3 → 73.8 |
| Docling † | 49.3 → 80.5 | 52.3 → 80.5 | 46.9 → 73.9 | 49.8 → 79.4 | 39.0 → 69.6 | 37.2 → 70.4 |
