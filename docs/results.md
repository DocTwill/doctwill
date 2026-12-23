# Results against five other readers

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 3.3.1,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg) and
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, each with its default settings;
[Docling](https://github.com/docling-project/docling) 2.159.0; and
[PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2 with its layout model. OCR was off in every
reader, and so was Xberg's cache. † marks the two that read the page layout with a model; DocTwill, Tika, Xberg and
MarkItDown read by rules. Every number of DocTwill on this page was measured with 0.3.2 (`pip install doctwill==0.3.2`);
the next measurement is that of 0.4.0. Handing a page to a large language model is another approach, which this page does not measure. [The rules for
this version](../benchmarks/claims/CONDITIONS-032.md) were written before its first score; every change to them and
every exception is dated there. About half of the 104,049 public files, and the score on olmOCR-bench, were also used
during development.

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
- **Merged cells:** of the values under a heading merged across columns, or beside a label merged down rows, the share
  that the output (Tika: XHTML) still ties to it, as an average over the files with such cells. A heading followed by
  empty cells does not count, and this test is not blind ([more](#merged-cells)).
- **All words together:** the same two measures over all words of these files, where a few very large files decide the
  result; most of all where a reader cuts the largest workbooks short or does not read them, and in PowerPoint, where
  Tika with its default settings also prints slide masters.
- **Left out without a notice:** the words of a file's own XML that a reader left out without a notice, per 1,000 words.
  This column has no bold, since the readers give notices very differently ([more](#the-five-formats-together)).
- **Failed:** an error, a time-out, a crash or out of memory. Every reader was given all 81,852 PDF and Office files
  among the 104,049 public files, not a sample. A file that a reader finished without finding text, such as a scan
  without OCR, is not counted here.
- **No visible word:** of the files whose words are counted, those for which a reader gave none of them, whether it
  failed or finished. With OCR off, a scan gives no text in any reader.
- **Right answers:** the questions whose answer is in their file; all five question sets together as plain shares, and
  each set by the rule under [The five question sets](#the-five-question-sets).
- **Time:** a multiple of `load()`'s, then the seconds over the files from which every reader got text, and the median
  time of a file. The ratios below each table stand with their 95 % intervals.

### PDF

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Failed, of 30,000 | No visible word, of 26,351 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.5 % | **98.0 %** | 57.2 % | 95.8 % | **95.9 %** | **30** | 104 |
| DocTwill `ingest()` | 96.4 % | 97.1 % | 57.2 % | 95.7 % | 95.1 % | **30** | 104 |
| Tika | **98.0 %** | 93.2 % | 0.0 % | **97.9 %** | 89.1 % | 43 | **67** |
| Xberg | 96.2 % | 96.4 % | 14.3 % | 95.8 % | 94.2 % | 41 | 91 |
| MarkItDown | 95.3 % | 93.9 % | 10.5 % | 79.2 % | 83.0 % | 240 | 265 |
| Docling † | 91.1 % | 96.4 % | **86.5 %** | 84.0 % | 93.8 % | 130 | 415 |
| PyMuPDF4LLM † | 95.1 % | 96.0 % | 5.4 % | 61.7 % | 95.1 % | 645 | 646 |

Merged cells are counted on 552 tables of the public collection SciTSR, each cut out of a scientific paper
([more](#merged-cells)); Tika writes no tables for a PDF. PyMuPDF4LLM and Xberg mark merged cells of a PDF only when
asked for tables as HTML or as data; then they keep 50.6 % and 33.4 %. Docling leads on merged cells, also when empty
cells are read as part of the heading before them. Docling's tables as data keep 85.2 %, more than DocTwill.

Every reader was given all 30,000 PDFs among the public files, not a sample. Words are counted on the 26,351 PDFs in
which a person sees words; almost all the others are scans or have none. Words found, file by file against Tika:
`load()` gives more on 2,712 files, Tika on 14,779, both the same on 8,860; `ingest()` gives more on 2,651 files, Tika
on 15,251, both the same on 8,449.

PyMuPDF4LLM read 29,355 of the 30,000 PDFs; 595 of its 645 failures were time-outs. It needed 580 MiB (median, at most
1,719); the memory of the other readers stands under [The five formats together](#the-five-formats-together).

The share of all PDF words that a person sees, by half of the [public files](#public-files):

| Reader | First half | Second half |
| --- | ---: | ---: |
| DocTwill `load()` | 95.5 % | 96.1 % |
| DocTwill `ingest()` | 95.5 % | 96.0 % |
| Tika | 97.6 % | 98.3 % |
| Xberg | 95.6 % | 96.0 % |
| MarkItDown | 77.3 % | 81.9 % |
| Docling † | 82.8 % | 85.6 % |
| PyMuPDF4LLM † | 60.4 % | 63.4 % |

`load()` against each other reader, file by file: the PDF words that a person sees and that `load()` gives, minus those
that the other reader gives, in points (below zero: `load()` gives fewer), with the 95 % interval, and on how many PDFs
each gives more. PDF words are counted on 14,940 PDFs of the first half and 11,411 of the second.

| Reader | All PDFs | First half | Second half | Second minus first | PDFs where `load()` gives more | PDFs where the other gives more |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Tika | −1.48 (−1.59 to −1.38) | −1.40 (−1.54 to −1.27) | −1.59 (−1.74 to −1.43) | −0.18 (−0.39 to +0.03) | 2,712 | 14,779 |
| Xberg | +0.33 (+0.22 to +0.44) | +0.33 (+0.18 to +0.48) | +0.32 (+0.16 to +0.49) | −0.01 (−0.23 to +0.21) | 9,588 | 6,635 |
| MarkItDown | +1.28 (+1.03 to +1.53) | +1.33 (+1.00 to +1.71) | +1.20 (+0.88 to +1.55) | −0.13 (−0.64 to +0.35) | 4,627 | 13,272 |
| Docling † | +5.41 (+5.20 to +5.63) | +5.45 (+5.16 to +5.76) | +5.36 (+5.03 to +5.69) | −0.09 (−0.55 to +0.34) | 17,474 | 3,006 |
| PyMuPDF4LLM † | +1.48 (+1.26 to +1.68) | +1.46 (+1.18 to +1.73) | +1.50 (+1.20 to +1.81) | +0.04 (−0.36 to +0.47) | 8,124 | 10,691 |

On the second half `load()` is not measurably worse against any other reader than on the first: every change between the
halves holds zero in its interval, the one against Tika only just.

The layout of PDF pages stands under [Layout of PDF pages: olmOCR-bench](#layout-of-pdf-pages-olmocr-bench).

**Right answers in PDF**, searching all files:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 35.8 % | 46.5 % | 39.9 % | 44.4 % | 27.5 % | 32.5 % |
| DocTwill `ingest()` | 34.4 % | 43.7 % | 34.8 % | 43.7 % | 31.1 % | 30.7 % |
| Tika | 36.0 % | 43.0 % | 39.9 % | 48.1 % | 30.1 % | 31.6 % |
| Xberg | 35.0 % | 49.3 % | 35.5 % | 43.0 % | 28.8 % | 28.1 % |
| MarkItDown | 34.9 % | 46.5 % | 34.1 % | 47.4 % | 28.7 % | 31.6 % |
| Docling † | 33.3 % | 42.3 % | 31.2 % | 44.4 % | 29.1 % | 28.9 % |
| PyMuPDF4LLM † | 37.1 % | 50.0 % | 34.1 % | 51.1 % | 27.7 % | 33.3 % |

Given the right file:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 49.5 % | 68.3 % | 50.0 % | 62.2 % | 47.4 % | 38.6 % |
| DocTwill `ingest()` | 45.2 % | 60.6 % | 44.9 % | 53.3 % | 46.2 % | 35.1 % |
| Tika | 50.6 % | 63.4 % | 55.8 % | 63.7 % | 49.6 % | 37.7 % |
| Xberg | 48.4 % | 65.5 % | 50.7 % | 60.0 % | 49.9 % | 34.2 % |
| MarkItDown | 46.6 % | 62.7 % | 49.3 % | 57.8 % | 47.0 % | 34.2 % |
| Docling † | 44.4 % | 58.5 % | 42.0 % | 57.8 % | 46.4 % | 35.1 % |
| PyMuPDF4LLM † | 50.1 % | 64.1 % | 48.6 % | 63.0 % | 50.6 % | 43.9 % |

Behind the columns: all five sets 717 questions; set E 142 questions; set D 138 questions; set C 135 questions; set A 15
makers, 188 questions; set B 114 questions. Most right answers, all five sets: PyMuPDF4LLM searching all files (37.1 %),
Tika given the right file (50.6 %). On the blind set alone (142 questions): PyMuPDF4LLM (50.0 %) and DocTwill `load()`
(68.3 %). None of these leads is clear of the next other reader.

**Time in PDF**, 29,978 of the 30,000 PDFs, counted on the 25,350 from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **890.5** | **13.9** |
| DocTwill `ingest()` | 1.2× | 1,071 | 16.7 |
| Tika | **1.0×** | 913.1 | 16.5 |
| Xberg | 1.9× | 1,685 | 23.2 |
| MarkItDown | 23× | 20,222 | 300.7 |
| Docling † | 335× | 297,901 | 3,273.9 |
| PyMuPDF4LLM † | 50× | 44,100 | 591.2 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,437 to 1,470 (0.98, 0.93 to 1.02); Xberg 3,092 to 1,469 (2.11, 2.00 to 2.23); MarkItDown 26,147 to 1,163 (22.5,
22.0 to 22.9); Docling 344,507 to 1,125 (306, 296 to 316); PyMuPDF4LLM 46,311 to 946.4 (48.9, 47.9 to 49.9). Files that
took more than 300 seconds are in no ratio: Docling on 238.

### Word

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 20,000 | No visible word, of 19,818 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | **99.6 %** | **99.6 %** | **99.94 %** | **99.3 %** | 0.20 | **1** | **0** |
| DocTwill `ingest()` | 99.92 % | 98.3 % | 99.0 % | 99.91 % | 98.0 % | 0.53 | **1** | **0** |
| Tika | 99.88 % | 97.4 % | 0.6 % | 99.87 % | 97.8 % | 0.29 | 40 | 4 |
| Xberg | 98.0 % | 97.8 % | 0.1 % | 98.9 % | 96.5 % | 4.2 | 76 | 21 |
| MarkItDown | 98.2 % | 97.5 % | 1.0 % | 97.8 % | 98.5 % | 4.8 | 51 | 29 |
| Docling † | 97.8 % | 93.2 % | 97.6 % | 97.9 % | 82.2 % | 12 | 79 | 26 |

Merged cells are counted on 2,417 Word files ([more](#merged-cells)). `load()` leads on merged cells; Docling's tables
as data come close (99.1 %).

Every reader was given all 20,000 Word files among the public files. Words are counted on the 19,818 files in which a
person sees words; the others have none, or our reference program could not read them. Words found, file by file against
Tika: `load()` gives more on 816 files, Tika on 1,300, both the same on 17,702; `ingest()` gives more on 808 files, Tika
on 1,618, both the same on 17,392. On the words found, `load()` has the higher mean, but no clear lead: Tika gives more
of the words on more files (1,300 to 816).

**Right answers in Word**, searching all files:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 50.0 % | 52.6 % | 53.8 % | 59.8 % | 52.0 % | 29.1 % |
| DocTwill `ingest()` | 47.7 % | 51.1 % | 51.0 % | 56.4 % | 36.3 % | 32.0 % |
| Tika | 50.9 % | 51.1 % | 54.5 % | 63.2 % | 58.5 % | 30.1 % |
| Xberg | 49.6 % | 50.4 % | 53.8 % | 58.1 % | 50.2 % | 32.0 % |
| MarkItDown | 47.2 % | 48.1 % | 51.7 % | 54.7 % | 51.4 % | 30.1 % |
| Docling † | 44.1 % | 45.1 % | 46.9 % | 53.0 % | 35.9 % | 30.1 % |

Given the right file:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 68.2 % | 76.7 % | 72.0 % | 70.9 % | 75.4 % | 47.6 % |
| DocTwill `ingest()` | 64.2 % | 72.2 % | 69.9 % | 70.9 % | 53.0 % | 40.8 % |
| Tika | 68.6 % | 75.9 % | 74.8 % | 71.8 % | 73.6 % | 46.6 % |
| Xberg | 67.8 % | 73.7 % | 72.7 % | 70.9 % | 66.5 % | 49.5 % |
| MarkItDown | 69.3 % | 77.4 % | 75.5 % | 70.9 % | 64.7 % | 49.5 % |
| Docling † | 59.5 % | 64.7 % | 63.6 % | 64.1 % | 45.6 % | 43.7 % |

Behind the columns: all five sets 528 questions; set E 133 questions; set D 143 questions; set C 117 questions; set A 7
makers, 32 questions; set B 103 questions. Most right answers, all five sets: Tika searching all files (50.9 %),
MarkItDown given the right file (69.3 %). On the blind set alone (133 questions): DocTwill `load()` (52.6 %) and
MarkItDown (77.4 %). None of these leads is clear of the next other reader. In set A Word rests on 7 makers, too few for
a claim by our rules.

**Time in Word**, 19,999 of the 20,000 files, counted on the 19,765 from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **112.7** | **2.5** |
| DocTwill `ingest()` | 1.5× | 173.3 | 3.7 |
| Tika | 4.1× | 456.3 | 11.0 |
| Xberg | 1.2× | 135.6 | 3.6 |
| MarkItDown | 50× | 5,648 | 105.8 |
| Docling † | 189× | 21,248 | 86.7 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 485.0 to 121.0 (4.01, 3.91 to 4.12); Xberg 138.9 to 118.2 (1.17, 1.14 to 1.21); MarkItDown 5,727 to 115.1 (49.8,
48.8 to 50.7); Docling 21,667 to 117.6 (184, 173 to 196). No reader took more than 300 seconds for a file.

### PowerPoint

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 9,452 | No visible word, of 9,189 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.7 %** | 97.3 % | **99.99 %** | **99.7 %** | 95.5 % | 0.36 | 8 | **1** |
| DocTwill `ingest()` | 99.2 % | 96.5 % | 86.0 % | 99.2 % | 94.8 % | 3.4 | 10 | 3 |
| Tika | 99.6 % | 84.7 % | 0.7 % | 99.6 % | 28.6 % | 0.83 | 9 | 3 |
| Xberg | 99.1 % | 87.1 % | 0.4 % | 99.4 % | 90.3 % | 3.2 | **5** | 9 |
| MarkItDown | 97.2 % | 86.5 % | 0.4 % | 97.5 % | 90.5 % | 14 | 34 | 36 |
| Docling † | 96.0 % | **98.6 %** | 98.6 % | 96.5 % | **97.2 %** | 20 | 35 | 34 |

Merged cells are counted on 505 PowerPoint files ([more](#merged-cells)). `load()` leads on merged cells, `ingest()` is
behind Docling.

Every reader was given all 9,452 PowerPoint files among the public files. Words are counted on the 9,189 files in which
a person sees words; almost all the others have none. Words found, file by file against Tika: `load()` gives more on 346
files, Tika on 911, both the same on 7,932; `ingest()` gives more on 277 files, Tika on 2,850, both the same on 6,062.
On the words found, `load()` has the higher mean, but no clear lead: Tika gives more of the words on more files (911 to
346).

**Right answers in PowerPoint**, searching all files:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 41.5 % | 55.2 % | 43.5 % | 36.4 % | 18.5 % | 34.5 % |
| DocTwill `ingest()` | 52.7 % | 65.7 % | 49.7 % | 54.5 % | 17.6 % | 48.2 % |
| Tika | 46.8 % | 57.5 % | 45.6 % | 48.5 % | 13.4 % | 41.8 % |
| Xberg | 34.3 % | 42.5 % | 34.7 % | 35.6 % | 16.4 % | 27.3 % |
| MarkItDown | 38.6 % | 43.3 % | 38.8 % | 43.9 % | 16.4 % | 32.7 % |
| Docling † | 43.1 % | 58.2 % | 39.5 % | 43.2 % | 19.5 % | 36.4 % |

Given the right file:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 66.6 % | 77.6 % | 66.7 % | 63.6 % | 51.0 % | 60.0 % |
| DocTwill `ingest()` | 67.0 % | 78.4 % | 63.3 % | 66.7 % | 49.1 % | 61.8 % |
| Tika | 70.9 % | 82.1 % | 68.7 % | 71.2 % | 48.1 % | 64.5 % |
| Xberg | 64.1 % | 74.6 % | 66.0 % | 62.1 % | 47.5 % | 54.5 % |
| MarkItDown | 66.1 % | 76.9 % | 66.0 % | 66.7 % | 48.5 % | 56.4 % |
| Docling † | 62.8 % | 73.1 % | 59.9 % | 63.6 % | 50.6 % | 55.5 % |

Behind the columns: all five sets 554 questions; set E 134 questions; set D 147 questions; set C 132 questions; set A 4
makers, 31 questions; set B 110 questions. Most right answers, all five sets: DocTwill `ingest()` searching all files
(52.7 %), Tika given the right file (70.9 %). On the blind set alone (134 questions): DocTwill `ingest()` (65.7 %) and
Tika (82.1 %). Clear of the next other reader: searching all files on all five sets together. In set A PowerPoint rests
on 4 makers, too few for a claim by our rules.

**Time in PowerPoint**, the 9,138 files from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | 1.0× | 122.7 | 6.4 |
| DocTwill `ingest()` | 1.7× | 203.1 | 11.3 |
| Tika | 6.3× | 776.1 | 39.7 |
| Xberg | **0.5×** | **57.8** | **4.0** |
| MarkItDown | 6.2× | 756.9 | 38.8 |
| Docling † | 163× | 19,970 | 527.8 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 787.2 to 124.0 (6.35, 6.17 to 6.54); Xberg 58.3 to 123.8 (0.47, 0.46 to 0.48); MarkItDown 759.4 to 123.4 (6.15,
5.78 to 6.59); Docling 19,993 to 123.2 (162, 154 to 170). No reader took more than 300 seconds for a file.

### Excel

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 15,000 | No visible word, of 14,892 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **97.2 %** | **98.4 %** | 98.8 % | **99.6 %** | 0.00035 | 4 | 2 |
| DocTwill `ingest()` | **99.5 %** | 92.7 % | 69.4 % | **99.7 %** | 99.0 % | 0.080 | **3** | **1** |
| Tika | 99.2 % | 90.3 % | 2.0 % | 97.4 % | 90.9 % | 0.099 | 5 | 4 |
| Xberg | 92.6 % | 90.3 % | 1.9 % | 22.0 % | 88.0 % | 1.3 | 29 | 26 |
| MarkItDown | 92.6 % | 68.7 % | 1.9 % | 31.0 % | 74.6 % | 16 | 349 | 338 |
| Docling † | 94.3 % | 75.3 % | 94.4 % | 51.2 % | 83.7 % | 17 | 295 | 282 |

Merged cells are counted on 4,577 Excel workbooks ([more](#merged-cells)). `load()` keeps the most merged cells; if a
line above a table counts as a heading of all its columns, its lead over Docling is not certain (+1.9 points, −0.3 to
+4.4). On merged cells, `ingest()` is behind Docling.

Every reader was given all 15,000 Excel workbooks among the public files. Words are counted on the 14,892 workbooks for
which our reference, what LibreOffice shows, holds words. Words found, file by file against Tika: `load()` gives more on
986 files, Tika on 790, both the same on 13,116; `ingest()` gives more on 1,058 files, Tika on 971, both the same on
12,863. By the older reference, which takes only the cells with text on the visible sheets and no numbers, Tika leads on
the words found (99.88 % against `load()`'s 98.2 % and `ingest()`'s 98.3 %).

Values count the way the sheet shows them, so 12.5 % and not 0.125. Over all words together, a few very large workbooks
decide the result. Xberg, MarkItDown and Docling cut the largest short or do not read them, and give 22.0 %, 31.0 % and
51.2 % of all Excel words, `load()` 98.8 % and Tika 97.4 %.

What a person sees in a workbook is what LibreOffice shows. We made this reference twice, for all readers alike ([rule
14](../benchmarks/claims/CONDITIONS-032.md)): the first one lacked some sheets, most of them with a name that is not
plain ASCII, and the cells that a file stores without an address. With the second, 4,153 workbooks are counted that were
not before (3,961 because of lost sheets, 189 because of cells without an address and 3 for other reasons), and 2 no
longer are. Of the 17,696 counted both times, 1,925 hold other words now: 1,778 because a lost sheet is there, 46
because of cells without an address, 75 only in numbers and dates (such as the day of the run), 21 because a cell shows
the folder in which LibreOffice ran and 5 for other reasons.

**Right answers in Excel**, searching all files:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 26.2 % | 34.3 % | 34.5 % | 22.9 % | 18.8 % | 14.2 % |
| DocTwill `ingest()` | 30.7 % | 37.3 % | 37.9 % | 31.4 % | 18.8 % | 18.9 % |
| Tika | 23.8 % | 31.3 % | 30.3 % | 20.9 % | 18.8 % | 12.3 % |
| Xberg | 25.2 % | 32.8 % | 30.3 % | 22.9 % | 21.9 % | 14.2 % |
| MarkItDown | 12.5 % | 13.4 % | 16.6 % | 5.2 % | 17.2 % | 13.2 % |
| Docling † | 15.1 % | 13.4 % | 22.8 % | 12.4 % | 17.2 % | 9.4 % |

Given the right file:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 57.5 % | 70.9 % | 64.1 % | 58.8 % | 56.2 % | 30.2 % |
| DocTwill `ingest()` | 56.0 % | 55.2 % | 64.1 % | 57.5 % | 64.1 % | 38.7 % |
| Tika | 57.5 % | 66.4 % | 63.4 % | 62.7 % | 54.7 % | 32.1 % |
| Xberg | 54.5 % | 59.7 % | 60.7 % | 60.1 % | 57.8 % | 29.2 % |
| MarkItDown | 50.0 % | 58.2 % | 56.6 % | 49.7 % | 56.2 % | 27.4 % |
| Docling † | 33.9 % | 32.8 % | 41.4 % | 31.4 % | 39.1 % | 25.5 % |

Behind the columns: all five sets 602 questions; set E 134 questions; set D 145 questions; set C 153 questions; set A 64
questions; set B 106 questions. Most right answers, all five sets: DocTwill `ingest()` searching all files (30.7 %),
DocTwill `load()` and Tika given the right file (57.5 %). On the blind set alone (134 questions): DocTwill `ingest()`
(37.3 %) and DocTwill `load()` (70.9 %). Clear of the next other reader: searching all files on all five sets together.

**Time in Excel**, 14,999 of the 15,000 workbooks, counted on the 14,577 from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **247.2** | **1.4** |
| DocTwill `ingest()` | 2.0× | 495.1 | 2.8 |
| Tika | 2.6× | 653.9 | 6.6 |
| Xberg | 2.5× | 621.5 | 5.1 |
| MarkItDown | 41× | 10,019 | 47.4 |
| Docling † | 42× | 10,269 | 32.3 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,463 to 630.1 (2.32, 2.22 to 2.43); Xberg 926.1 to 643.7 (1.44, 1.33 to 1.56); MarkItDown 10,230 to 253.7 (40.3,
39.0 to 41.7); Docling 13,035 to 335.7 (38.8, 36.6 to 41.2). No reader took more than 300 seconds for a file. Other than
in the table, which leaves out the files that another reader did not read, Xberg takes less time than `ingest()` on the
14,964 workbooks that both read (926.1 s to 1,343 s).

### Excel with macros

| Reader | Words found | Words really there | Merged cells | Words found, all words together | Words really there, all words together | Left out without a notice | Failed, of 7,400 | No visible word, of 6,957 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **94.3 %** | **98.1 %** | **94.1 %** | **97.7 %** | 0.0050 | **6** | **6** |
| DocTwill `ingest()` | **98.5 %** | 84.2 % | 58.5 % | 93.1 % | 94.7 % | 0.097 | 12 | 8 |
| Tika | 98.2 % | 63.4 % | 0.4 % | 76.2 % | 49.1 % | 0.45 | 9 | 11 |
| Xberg | 89.7 % | 65.7 % | 0.1 % | 28.4 % | 55.1 % | 8.5 | 40 | 41 |
| MarkItDown | 88.7 % | 35.2 % | 0.1 % | 29.8 % | 26.8 % | 46 | 406 | 346 |
| Docling † | 93.2 % | 55.4 % | 93.0 % | 52.4 % | 43.1 % | 270 | 185 | 169 |

Merged cells are counted on 3,345 Excel workbooks with macros ([more](#merged-cells)). `load()` leads on merged cells,
`ingest()` is behind Docling.

Every reader was given all 7,400 Excel workbooks with macros among the public files. Words are counted on the 6,957
workbooks for which our reference, what LibreOffice shows, holds words; for 277 there is none. Words found, file by file
against Tika: `load()` gives more on 749 files, Tika on 969, both the same on 5,239; `ingest()` gives more on 947 files,
Tika on 948, both the same on 5,062. On the words found, `load()` has the higher mean, but no clear lead: Tika gives
more of the words on more files (969 to 749). By the older reference, which takes only the cells with text on the
visible sheets and no numbers, Tika leads on the words found (99.7 % against `load()`'s 97.1 % and `ingest()`'s 97.1 %).

**Right answers in Excel with macros**, searching all files:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 19.1 % | 23.9 % | 24.2 % | 32.8 % | 8.7 % | 19.4 % |
| DocTwill `ingest()` | 24.8 % | 32.5 % | 29.6 % | 39.7 % | 14.2 % | 23.4 % |
| Tika | 17.9 % | 20.9 % | 24.2 % | 28.2 % | 10.1 % | 17.2 % |
| Xberg | 17.1 % | 20.6 % | 25.6 % | 31.0 % | 5.4 % | 14.9 % |
| MarkItDown | 2.6 % | 2.3 % | 4.6 % | 2.3 % | 2.0 % | 3.9 % |
| Docling † | 11.4 % | 15.0 % | 14.5 % | 21.6 % | 2.6 % | 12.7 % |

Given the right file:

| Reader | All five sets | Set E (blind) | Set D | Set C | Set A | Set B |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 47.6 % | 58.7 % | 60.3 % | 61.5 % | 21.7 % | 51.4 % |
| DocTwill `ingest()` | 43.8 % | 58.2 % | 52.5 % | 58.0 % | 22.6 % | 42.3 % |
| Tika | 43.6 % | 54.7 % | 57.0 % | 58.9 % | 20.9 % | 43.9 % |
| Xberg | 39.2 % | 51.1 % | 48.2 % | 56.0 % | 14.9 % | 43.0 % |
| MarkItDown | 22.8 % | 26.6 % | 36.1 % | 28.4 % | 9.9 % | 21.9 % |
| Docling † | 23.3 % | 30.9 % | 26.6 % | 36.2 % | 11.7 % | 24.1 % |

Behind the columns: all five sets 737 questions; set E 51 makers, 140 questions; set D 55 makers, 132 questions; set C
58 makers, 138 questions; set A 42 makers, 220 questions; set B 38 makers, 107 questions. Most right answers, all five
sets: DocTwill `ingest()` searching all files (24.8 %), DocTwill `load()` given the right file (47.6 %). On the blind
set alone (140 questions, counted by their 51 makers): DocTwill `ingest()` (32.5 %) and DocTwill `load()` (58.7 %).
Clear of the next other reader: searching all files on all five sets together and on the blind set; given the right file
on all five sets together. The questions on formulas and macros are a block of their own, under [Formulas and macros of
XLSM workbooks](#formulas-and-macros-of-xlsm-workbooks).

**Time in Excel with macros**, the 6,680 workbooks from which every reader got text:

| Reader | Time | Seconds | Median of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **198.2** | **8.0** |
| DocTwill `ingest()` | 3.1× | 615.6 | 21.2 |
| Tika | 2.9× | 584.3 | 29.4 |
| Xberg | 2.8× | 564.0 | 28.2 |
| MarkItDown | 51× | 10,121 | 408.2 |
| Docling † | 48× | 9,501 | 324.1 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,246 to 392.5 (3.18, 3.00 to 3.40); Xberg 869.3 to 467.0 (1.86, 1.72 to 2.02); MarkItDown 10,569 to 207.4 (51.0,
48.6 to 53.7); Docling 15,383 to 333.1 (46.2, 43.7 to 48.9). No reader took more than 300 seconds for a file. Other than
in the table, which leaves out the files that another reader did not read, `ingest()` takes less time than Tika on the
7,336 workbooks that both read (1,004 s to 1,233 s).

### Merged cells

A heading can span several columns of a table, and a label several rows. Can one still tell from a reader's output which
values belong to it? For each column under such a heading the test takes the first value below it, for each row beside
such a label the first value to its right, and counts how many of these pairs the output still ties together: by a span,
by the text repeated in the cells that it covers (in a passage also in the line right above the row), or by a joined
name such as `2023 / Revenue` or `2023 Revenue`; in Office files only `ingest()` writes the second. A cell in which a
reader ran several columns together keeps nothing. The text once with empty cells after it does not count, since an
empty cell looks the same. The first column and the first row are left out, because there every reader writes the text,
and so is a title over the whole table. For `ingest()` one passage has to show the tie. The output is what one hands to
a language model: Markdown, and for Tika its XHTML, because the plain text of the other columns holds no tables.

This test is not blind: merged cells have been a goal of DocTwill from the beginning, and an [earlier
study](../benchmarks/engines/merged/README.md) of our own and about half of the public files were used in its
development. But DocTwill 0.3.2 was released before the rule of this test was written ([rule
15](../benchmarks/claims/CONDITIONS-032.md)). The test looks at places, not at meaning: a merged cell among the values
counts like a heading, and so does a title whose merge stops before the table does. The PDFs hold one table each, all
from scientific papers, so finding a table on a full page is not tested, and we do not know whether the models of
Docling and PyMuPDF4LLM were trained on them.

As a control, LibreOffice wrote 800 of these files, 200 of each Office format, as HTML, and the same program read them:
23,654 of 23,928 pairs were kept, in the 788 files that it could write. LibreOffice leaves out hidden columns but counts
them in its spans, computes formulas anew and writes some rows too short; with nothing hidden, 50 lost pairs remain.
After the first totals were known, two faults of our program were repaired and all readers counted again; only the
values of `ingest()` moved, up by 0.4 to 1.9 points ([rule 15](../benchmarks/claims/CONDITIONS-032.md)).

- **Merged cells:** the share of the pairs that the output keeps, as in the tables above: an average over the files,
  with its 95 % interval. A file that a reader did not finish counts as nothing kept.
- **Second half:** the same on the second half of the [public files](#public-files), of which only a few files were used
  during development.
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
| DocTwill `load()` | 57.2 % | 52.9 to 61.4 | 53.5 % | 69.1 % | 1.1 % |
| DocTwill `ingest()` | 57.2 % | 52.9 to 61.4 | 53.5 % | 69.2 % | 1.1 % |
| Tika | 0.0 % | 0.0 to 0.0 | 0.0 % | 0.0 % | **0.0 %** |
| Xberg | 14.3 % | 11.6 to 17.2 | 16.5 % | 4.9 % | 0.7 % |
| MarkItDown | 10.5 % | 8.3 to 12.8 | 12.5 % | 1.3 % | 1.4 % |
| Docling † | **86.5 %** | 83.6 to 89.1 | **88.3 %** | **78.2 %** | 1.5 % |
| PyMuPDF4LLM † | 5.4 % | 3.8 to 7.1 | 2.5 % | 13.8 % | 0.5 % |

PyMuPDF4LLM and Xberg mark merged cells of a PDF only when asked for tables as HTML or as data; then they keep 50.6 %
and 33.4 %. Docling's tables as data keep 85.2 %, more than DocTwill.

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 62.1 % | 1.6 % | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 62.1 % | 1.6 % | **100.0 %** | not counted |
| Tika | 0.0 % | **0.0 %** | 0.0 % | 0.0 % |
| Xberg | 39.1 % | 5.2 % | 3.2 % | 0.0 % |
| MarkItDown | 17.6 % | 4.1 % | 1.3 % | 0.0 % |
| Docling † | **87.8 %** | 2.5 % | 31.3 % | 0.0 % |
| PyMuPDF4LLM † | 9.6 % | 4.4 % | 8.5 % | 0.0 % |

| Minus the best other reader, points | All tables |
| --- | ---: |
| DocTwill `load()` | −29.3 (−33.7 to −24.9) |
| DocTwill `ingest()` | −29.3 (−33.7 to −24.9) |
| DocTwill `load()`, lines above a table counted | −14.0 (−17.6 to −10.3) |
| DocTwill `ingest()`, lines above a table counted | −28.9 (−33.3 to −24.5) |

The best other reader is Docling: both calls are behind. With the lines above a table counted, `load()` keeps 72.9 %
(with 16.1 % false pairs), `ingest()` 57.9 % and Docling 86.9 %. All readers by merged cells: Docling, DocTwill `load()`
= DocTwill `ingest()`, Xberg, MarkItDown, PyMuPDF4LLM, Tika; with empty cells filled: the same order.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 56.8 % | 1.0 % | **100.0 %** | **100.0 %** |
| Xberg | 33.4 % | 1.4 % | 29.1 % | 0.0 % |
| Docling † | **85.2 %** | 1.6 % | 30.3 % | 0.0 % |
| PyMuPDF4LLM † | 50.6 % | **0.9 %** | 61.4 % | 49.0 % |

**Merged cells in Word**: 2,417 of the 20,000 public Word files, from 933 makers, with 53,867 pairs in 8,046 tables: all
in which our program found such a pair. Our program cannot read the XML of 36 more files; they are left out for every
reader, and we do not know how many of them have such a pair.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | 99.3 to 99.8 | **99.6 %** | **99.8 %** | **99.4 %** | **99.96 %** | 0.04 % |
| DocTwill `ingest()` | 99.0 % | 98.5 to 99.4 | 99.1 % | 99.1 % | 99.1 % | 99.5 % | **0.02 %** |
| Tika | 0.6 % | 0.3 to 1.0 | 0.5 % | 1.1 % | 0.02 % | 0.2 % | 3.1 % |
| Xberg | 0.1 % | 0.01 to 0.3 | 0.2 % | 0.01 % | 0.3 % | 0.1 % | 0.1 % |
| MarkItDown | 1.0 % | 0.5 to 1.6 | 0.9 % | 0.5 % | 1.7 % | 0.8 % | 3.8 % |
| Docling † | 97.6 % | 96.4 to 98.6 | 97.6 % | 97.5 % | 97.3 % | 98.4 % | 0.1 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | 0.04 % | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 99.0 % | **0.02 %** | **100.0 %** | not counted |
| Tika | 75.2 % | 9.8 % | 3.0 % | 0.0 % |
| Xberg | 97.5 % | 5.7 % | 0.0 % | 0.0 % |
| MarkItDown | 48.3 % | 10.0 % | 1.2 % | 0.0 % |
| Docling † | 97.6 % | 5.4 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()` | +1.4 (+0.4 to +2.6) | +1.3 (+0.1 to +2.9) | +1.5 (+0.4 to +2.6) |
| DocTwill `load()`, lines above a table counted | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()`, lines above a table counted | +1.4 (+0.4 to +2.6) | +1.3 (+0.1 to +2.9) | +1.5 (+0.4 to +2.6) |

The best other reader is Docling: `load()` leads; `ingest()` is ahead of it in the column, but Docling's tables as data
keep more, so we do not call that a lead. Docling's tables as data keep 99.1 %, too close to `load()` to call a
difference (+0.5 points, −0.2 to +1.5); DocTwill's own tables as data keep 99.96 %. With the lines above a table
counted, `load()` keeps 99.6 %, `ingest()` 99.0 % and Docling 97.6 %. All readers by merged cells: DocTwill `load()`,
DocTwill `ingest()`, Docling, MarkItDown, Tika, Xberg; with empty cells filled: DocTwill `load()`, DocTwill `ingest()`,
Docling, Xberg, Tika, MarkItDown. Xberg did not finish 11 of these files, MarkItDown 15 and Docling 17.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | 0.01 % | **100.0 %** | **100.0 %** |
| Xberg | 0.1 % | 0.1 % | 0.0 % | 0.0 % |
| Docling † | 99.1 % | **0.0 %** | **100.0 %** | **100.0 %** |

**Merged cells in PowerPoint**: 505 of the 9,452 public PowerPoint files, from 273 makers, with 5,807 pairs in 1,173
tables: all in which our program found such a pair. Our program cannot read the XML of 2 more files; they are left out
for every reader, and we do not know how many of them have such a pair.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | 99.97 to 100.0 | **100.0 %** | **99.99 %** | **100.0 %** | **100.0 %** | 0.01 % |
| DocTwill `ingest()` | 86.0 % | 81.9 to 89.8 | 86.8 % | 79.2 % | 98.0 % | 92.1 % | 0.4 % |
| Tika | 0.7 % | 0.1 to 1.6 | 0.01 % | 0.7 % | 0.5 % | 0.0 % | 0.03 % |
| Xberg | 0.4 % | 0.01 to 0.9 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| MarkItDown | 0.4 % | 0.03 to 0.9 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| Docling † | 98.6 % | 97.4 to 99.5 | 99.3 % | 98.1 % | 98.7 % | **100.0 %** | 0.01 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | **0.4 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 97.5 % | 3.6 % | 67.7 % | not counted |
| Tika | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| Xberg | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| MarkItDown | 97.8 % | 6.4 % | 0.0 % | 0.0 % |
| Docling † | 98.6 % | 6.0 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()` | −12.6 (−16.7 to −8.7) | −12.7 (−18.4 to −7.4) | −12.5 (−16.9 to −8.6) |
| DocTwill `load()`, lines above a table counted | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()`, lines above a table counted | −10.9 (−14.6 to −7.4) | −9.7 (−14.7 to −5.0) | −12.0 (−16.2 to −8.2) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 99.99 %, `ingest()` 87.7 % and Docling 98.6 %. All readers by merged cells: DocTwill `load()`, Docling, DocTwill
`ingest()`, Tika, Xberg = MarkItDown; with empty cells filled: DocTwill `load()`, Tika = Xberg, Docling, MarkItDown,
DocTwill `ingest()`. MarkItDown did not finish 5 of these files and Docling 1.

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
| DocTwill `load()` | **98.4 %** | 97.1 to 99.5 | **98.5 %** | **97.9 %** | **99.8 %** | **99.4 %** | **0.02 %** |
| DocTwill `ingest()` | 69.4 % | 64.6 to 73.8 | 69.5 % | 62.4 % | 90.0 % | 68.8 % | 0.7 % |
| Tika | 2.0 % | 0.5 to 5.0 | 1.7 % | 2.2 % | 1.4 % | 0.9 % | 0.03 % |
| Xberg | 1.9 % | 0.4 to 4.8 | 1.6 % | 2.0 % | 1.4 % | 0.9 % | **0.02 %** |
| MarkItDown | 1.9 % | 0.4 to 4.8 | 1.6 % | 2.0 % | 1.4 % | 0.9 % | 0.05 % |
| Docling † | 94.4 % | 92.2 to 96.4 | 94.6 % | 94.1 % | 97.9 % | 98.4 % | 0.1 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.4 %** | **0.04 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 76.9 % | 3.7 % | 65.1 % | not counted |
| Tika | 95.5 % | 10.8 % | 0.0 % | 0.0 % |
| Xberg | 97.2 % | 10.9 % | 0.0 % | 0.0 % |
| MarkItDown | 88.0 % | 10.4 % | 0.0 % | 0.0 % |
| Docling † | 94.5 % | 8.5 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +4.0 (+1.6 to +6.6) | +4.1 (+1.7 to +6.8) | +3.9 (+1.4 to +6.7) |
| DocTwill `ingest()` | −25.0 (−29.8 to −20.7) | −24.9 (−29.9 to −20.5) | −25.1 (−30.2 to −20.6) |
| DocTwill `load()`, lines above a table counted | +1.9 (−0.3 to +4.4) | +1.9 (−0.3 to +4.4) | +1.9 (−0.3 to +4.5) |
| DocTwill `ingest()`, lines above a table counted | −19.8 (−24.4 to −15.8) | −19.7 (−24.4 to −15.7) | −19.8 (−24.6 to −15.7) |

The best other reader is Docling: `load()` is ahead of it in the column, but not surely when the lines above a table are
counted, so we do not call that a lead; `ingest()` is behind. With the lines above a table counted, `load()` keeps
98.4 %, `ingest()` 76.7 % and Docling 96.5 %. All readers by merged cells: DocTwill `load()`, Docling, DocTwill
`ingest()`, Tika, Xberg = MarkItDown; with empty cells filled: DocTwill `load()`, Xberg, Tika, Docling, MarkItDown,
DocTwill `ingest()`. `load()` did not finish 1 of these files, `ingest()` 1, Tika 1, Xberg 4, MarkItDown 109 and Docling
90.

| Structured tables | Merged cells | False pairs | Made-up tables, merged cells right | Made-up tables, whole tables right |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.4 %** | **0.02 %** | **100.0 %** | **100.0 %** |
| Xberg | 1.9 % | **0.02 %** | 0.0 % | 0.0 % |
| Docling † | 94.4 % | 0.03 % | **100.0 %** | **100.0 %** |

**Merged cells in Excel with macros**: 3,345 of the 7,400 public Excel workbooks with macros, from 1,332 makers, with
195,820 pairs in 12,030 worksheets: all in which our program found such a pair. In 10 of these files the covered cells
hold the text as well, so a reader passes there that only copies cells.

| Reader | Merged cells | 95 % interval | Second half | Across columns | Down rows | Both ways | False pairs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.1 %** | 97.4 to 98.7 | **97.9 %** | **97.9 %** | **99.2 %** | **98.7 %** | **0.03 %** |
| DocTwill `ingest()` | 58.5 % | 53.9 to 62.8 | 58.5 % | 46.4 % | 88.6 % | 63.9 % | 1.6 % |
| Tika | 0.4 % | 0.3 to 0.6 | 0.5 % | 0.5 % | 0.5 % | 0.4 % | 0.1 % |
| Xberg | 0.1 % | 0.05 to 0.2 | 0.1 % | 0.1 % | 0.3 % | 0.02 % | 0.04 % |
| MarkItDown | 0.1 % | 0.1 to 0.2 | 0.2 % | 0.2 % | 0.2 % | 0.02 % | 0.2 % |
| Docling † | 93.0 % | 91.6 to 94.3 | 93.0 % | 91.4 % | 97.2 % | 96.0 % | 0.1 % |

| Reader | Merged cells, empty cells filled | False pairs, empty cells filled |
| --- | ---: | ---: |
| DocTwill `load()` | **98.1 %** | **0.1 %** |
| DocTwill `ingest()` | 66.5 % | 5.3 % |
| Tika | 91.2 % | 15.1 % |
| Xberg | 92.7 % | 15.3 % |
| MarkItDown | 79.5 % | 14.0 % |
| Docling † | 93.0 % | 11.6 % |

| Minus the best other reader, points | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | +5.1 (+3.8 to +6.6) | +5.3 (+3.8 to +6.8) | +5.0 (+3.3 to +6.8) |
| DocTwill `ingest()` | −34.6 (−39.6 to −30.0) | −34.7 (−40.0 to −29.7) | −34.4 (−39.3 to −29.8) |
| DocTwill `load()`, lines above a table counted | +2.2 (+1.1 to +3.3) | +2.1 (+1.0 to +3.2) | +2.2 (+1.0 to +3.6) |
| DocTwill `ingest()`, lines above a table counted | −24.2 (−28.5 to −20.4) | −24.9 (−29.8 to −20.7) | −23.5 (−27.5 to −19.7) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 98.2 %, `ingest()` 71.8 % and Docling 96.0 %. All readers by merged cells: DocTwill `load()`, Docling, DocTwill
`ingest()`, Tika, Xberg = MarkItDown; with empty cells filled: DocTwill `load()`, Docling, Xberg, Tika, MarkItDown,
DocTwill `ingest()`. `load()` did not finish 2 of these files, `ingest()` 5, Tika 1, Xberg 14, MarkItDown 233 and
Docling 67.

| Structured tables | Merged cells | False pairs |
| --- | ---: | ---: |
| DocTwill `load()` | **98.1 %** | **0.03 %** |
| Xberg | 0.1 % | 0.04 % |
| Docling † | 93.3 % | 0.1 % |

### The five formats together

The readers that we ran on all five formats, that is, all but PyMuPDF4LLM. Right answers are the mean of the five
formats, each format once, all question sets together; time, memory and failures count the PDF and Office files
together.

| Reader | Right answers, all files | Right answers, right file | Time | Seconds | Median of a file, ms | Memory, MiB | Largest, MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 34.5 % | 57.9 % | **1.0×** | **1,571** | **5.5** | **170** | **1,327** |
| DocTwill `ingest()` | 38.1 % | 55.2 % | 1.6× | 2,558 | 8.4 | 230 | 1,929 |
| Tika | 35.1 % | 58.2 % | 2.2× | 3,384 | 14.5 | 729 | 4,211 |
| Xberg | 32.3 % | 54.8 % | 1.9× | 3,063 | 7.9 | 223 | 4,057 |
| MarkItDown | 27.1 % | 51.0 % | 30× | 46,767 | 129.7 | 263 | 2,665 |
| Docling † | 29.4 % | 44.8 % | 228× | 358,889 | 621.7 | 1,180 | 5,780 |

Memory: the median file, at its highest while it is read; every process reads files of one format only. Largest: the
highest of all files counted. Right answers: 3,138 questions. Time and memory: 81,828 of the 81,852 PDF and Office
files, counted on the 75,510 from which every reader got text.

Memory by format, the median file / the highest of all files, MiB:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **238** / **1,327** | 121 / 553 | 220 / 1,082 | **114** / **456** | **120** / **448** |
| DocTwill `ingest()` | 245 / 1,344 | 121 / 638 | 261 / 1,125 | 433 / 1,929 | 245 / 1,290 |
| Tika | 694 / 2,960 | 609 / 1,833 | 861 / 2,675 | 781 / 4,211 | 843 / 1,497 |
| Xberg | 300 / 4,057 | **112** / **273** | **85** / **131** | 287 / 643 | 266 / 633 |
| MarkItDown | 274 / 2,665 | 224 / 1,300 | 528 / 1,952 | 271 / 2,019 | 269 / 1,397 |
| Docling † | 2,628 / 5,780 | 959 / 2,432 | 1,187 / 2,849 | 942 / 2,959 | 992 / 3,047 |

| Reader | Failed, of 81,852 | Failed, per 10,000 files | No visible word, of 77,207 | No visible word, per 10,000 files |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **49** | **6** | 113 | 15 |
| DocTwill `ingest()` | 56 | 7 | 116 | 15 |
| Tika | 106 | 13 | **89** | **12** |
| Xberg | 191 | 23 | 188 | 24 |
| MarkItDown | 1,080 | 132 | 1,014 | 131 |
| Docling † | 724 | 88 | 926 | 120 |

On the blind set one first place is clear of the next other reader: `ingest()` on Excel files with macros, all files
searched. With all five sets together four are: `ingest()` with all files searched on PowerPoint, Excel and Excel with
macros, and `load()` with the right file on Excel with macros; Tika's lead with the right file on PowerPoint, 4.0
points, lies on the edge of the measuring error. With about 140 questions to a format, as on the blind set, a share is
exact to about 10 points; with all five sets together, 530 to 740 questions, to about 5. The comparison that we fixed
before the run is the mean of the five formats; the leads in single formats are a first look. No second judge has graded
these answers, so under our own rules we claim no advantage from these leads.

**Words left out without a notice.** One notice excuses every missing word of its file, and the readers give notices
very differently: `load()` gives one on 67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling
on 12 %. On the files for which no reader gave a notice, `load()` still leaves out fewer words than every other reader
in XLSX and XLSM, per 1,000 words: XLSX 0.0023 against Tika's 0.75, XLSM 0.030 against Tika's 0.26. In DOCX and PPTX no
reader leaves out the fewest in each half of the files.

### Each set on its own

The mean of the five formats, each format once, on the questions whose answer is in their file, and the difference to
Tika in points, paired by question, with its 95 % interval. Only set E is blind. The other four were known, and partly
used, while the reader was being developed. What each set holds stands under [The five question
sets](#the-five-question-sets). Where an interval holds zero, the gap may be chance. No second judge has graded these
answers, so under our own rules we claim no advantage from these leads.

Searching all files:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set E, public files, third draw (blind) | 683 | 42.5 % | 46.1 % | 40.8 % | +1.7 (−1.2 to +4.7) | +5.3 (+1.3 to +9.1) |
| Set D, public files, second draw | 705 | 39.2 % | 40.6 % | 38.9 % | +0.3 (−2.2 to +3.1) | +1.7 (−2.2 to +5.7) |
| Set C, public files, first draw | 675 | 39.3 % | 45.1 % | 41.8 % | −2.5 (−5.4 to +0.4) | +3.3 (−1.0 to +7.5) |
| Set A, benchmark files | 535 | 25.1 % | 23.6 % | 26.2 % | −1.1 (−4.6 to +2.8) | −2.6 (−7.6 to +2.5) |
| Set B, newly collected documents | 540 | 25.9 % | 30.6 % | 26.6 % | −0.7 (−3.3 to +2.2) | +4.1 (+0.5 to +7.4) |

Given the right file:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set E, public files, third draw (blind) | 683 | 70.4 % | 64.9 % | 68.5 % | +1.9 (−1.0 to +4.8) | −3.6 (−7.7 to +0.3) |
| Set D, public files, second draw | 705 | 62.6 % | 58.9 % | 64.0 % | −1.3 (−4.5 to +1.7) | −5.0 (−8.8 to −1.1) |
| Set C, public files, first draw | 675 | 63.4 % | 61.3 % | 65.7 % | −2.2 (−5.2 to +0.7) | −4.4 (−8.4 to −0.8) |
| Set A, benchmark files | 535 | 50.4 % | 47.0 % | 49.4 % | +1.0 (−2.8 to +5.2) | −2.4 (−7.6 to +2.9) |
| Set B, newly collected documents | 540 | 45.6 % | 43.7 % | 45.0 % | +0.6 (−2.4 to +3.7) | −1.2 (−5.3 to +2.5) |

Searching all files, `load()`'s text gives 34.5 % right answers, Tika's 35.1 %; in each question set the gap may be
chance. Given the right file, Tika answers more questions right than `ingest()`: on the second draw of the public files
by 5.0 points and on the first draw of the public files by 4.4, beyond the measuring error; in the other three sets the
gap may be chance. Searching all files, `ingest()` answers more questions right than Tika: on the blind set by 5.3
points and on the newly collected documents by 4.1, beyond the measuring error; in the other three sets the gap may be
chance.

`ingest()` minus Tika on the blind set by format, in points. Searching all files: Excel with macros +11.6, PowerPoint
+8.2, Excel +6.0, PDF +0.7, Word 0.0. Given the right file: Excel with macros +3.4, PDF −2.8, PowerPoint −3.7, Word
−3.8, Excel −11.2. Beyond the measuring error, each format on its own: Excel with macros searching all files; Excel
given the right file.

## Answers to questions

One open model, Qwen3.8 Flash Next run in four bits, answered questions from the first three hits that a search finds in
one reader's text, at most 1,600 characters each, and a fixed program graded the answers. The questions were written and
checked by Claude agents, not by people. *Searching all files*: the search runs in all files at once. *Given the right
file*: in the one file that holds the answer. A hit of `ingest()` is one of its search units with the excerpt that it
gives for it; the text of `load()` and of the other readers is cut into windows of 256 words. The search sees each
window without the marks that are not words (the rules of a table and the bars between its cells, the asterisks of bold
text, quotation marks, brackets, braces and backticks), the same for every reader that is cut into windows; the
answering model gets the window as the reader wrote it. So the column of `load()` compares text with text. `ingest()`'s
search units are left as they are; they hold what the text of `load()` does not: formulas and macros in words, an
overview of a workbook, speaker notes, and the headings and column names around a hit. This corrected method was chosen
after the scores of the previous version were known; it was fixed before the first score of this version.

<a id="how-often-each-set-was-read"></a>

### The five question sets

Five question sets stand side by side, the blind one first. Only set E is blind. The other four were known, and partly
used, while the reader was being developed.

- **Set E, public files, third draw**: blind. Two AI sessions that have not worked on the reader wrote it; it was frozen
  before the code was final and graded only after the release. 1,114 questions on 395 files, 117 of them in the block on
  formulas and macros of workbooks; six further questions were left out before the grading, for the reason given in [the
  rules](../benchmarks/claims/CONDITIONS-032.md).
- **Set D, public files, second draw**: not blind. 1,120 questions on 410 files, 120 of them in the block on formulas
  and macros of workbooks.
- **Set C, public files, first draw**: not blind. 994 questions on 395 files.
- **Set A, benchmark files**: not blind. Files of the benchmark corpus, chosen by their SHA-256.
- **Set B, newly collected documents**: not blind. 200 documents, 40 in each of the five main formats, from makers,
  languages and programs that the benchmark corpus does not have.

|  | Set E, public files, third draw (blind) | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: |
| Questions with an answer in their file, the five main formats | 683 | 705 | 675 | 535 | 540 |
| Files of these questions | 299 | 300 | 298 | 193 | 200 |
| Runs graded, earlier versions included | 1 | 4 | 6 | 8 | 8 |

After the grading we published the questions of all five sets, their answers and the list of their files, each with its
address, the day we fetched it and its SHA-256: [benchmarks/questions](../benchmarks/questions). The files belong to
their makers and are not copied there. What names a private person or holds a secret is left out, and the list says how
many.

Every set is computed by the same rule, with 2,000 resamplings of each format's files for the intervals. The main number
is the mean of the five main formats (PDF, DOCX, PPTX, XLSX, and XLSM by its values, text, tables and charts), each
format counting once. A format counts by the mean over its makers where one maker made more than a fifth of its files,
and the XLSM values always do; else by its questions. Beside each value stands its 95 % interval.

**Searching all files**

| Reader | Set E, public files, third draw (blind) | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 42.5 % (38.0 % to 47.1 %) | 39.2 % (34.8 % to 43.5 %) | 39.3 % (34.9 % to 43.4 %) | 25.1 % (18.2 % to 32.6 %) | 25.9 % (21.9 % to 30.3 %) |
| DocTwill `ingest()` | 46.1 % (41.5 % to 50.7 %) | 40.6 % (36.1 % to 44.8 %) | 45.1 % (40.6 % to 49.5 %) | 23.6 % (18.2 % to 29.1 %) | 30.6 % (26.5 % to 35.0 %) |
| Tika | 40.8 % (36.4 % to 45.4 %) | 38.9 % (34.7 % to 43.0 %) | 41.8 % (37.3 % to 46.2 %) | 26.2 % (19.5 % to 32.4 %) | 26.6 % (22.7 % to 30.7 %) |
| Xberg | 39.1 % (34.8 % to 43.4 %) | 36.0 % (31.6 % to 40.4 %) | 38.1 % (33.6 % to 42.5 %) | 24.5 % (17.4 % to 32.2 %) | 23.3 % (19.4 % to 27.4 %) |
| MarkItDown | 30.7 % (26.9 % to 34.6 %) | 29.1 % (25.3 % to 33.0 %) | 30.7 % (27.0 % to 34.3 %) | 23.1 % (15.9 % to 30.7 %) | 22.3 % (18.7 % to 26.1 %) |
| Docling † | 34.8 % (31.2 % to 38.8 %) | 31.0 % (27.0 % to 34.9 %) | 34.9 % (30.9 % to 39.0 %) | 20.9 % (14.8 % to 27.6 %) | 23.5 % (19.8 % to 27.5 %) |

**Given the right file**

| Reader | Set E, public files, third draw (blind) | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 70.4 % (66.3 % to 74.3 %) | 62.6 % (57.9 % to 67.1 %) | 63.4 % (59.1 % to 67.8 %) | 50.4 % (41.3 % to 58.6 %) | 45.6 % (41.0 % to 50.8 %) |
| DocTwill `ingest()` | 64.9 % (60.9 % to 69.2 %) | 58.9 % (54.6 % to 63.4 %) | 61.3 % (57.1 % to 65.7 %) | 47.0 % (38.3 % to 54.2 %) | 43.7 % (39.3 % to 48.4 %) |
| Tika | 68.5 % (64.5 % to 72.7 %) | 64.0 % (59.7 % to 68.2 %) | 65.7 % (61.3 % to 70.2 %) | 49.4 % (41.3 % to 56.2 %) | 45.0 % (40.3 % to 49.8 %) |
| Xberg | 64.9 % (60.7 % to 69.1 %) | 59.7 % (55.0 % to 64.0 %) | 61.8 % (57.4 % to 66.5 %) | 47.3 % (37.6 % to 55.9 %) | 42.1 % (37.3 % to 47.3 %) |
| MarkItDown | 60.4 % (56.2 % to 64.4 %) | 56.7 % (52.1 % to 61.4 %) | 54.7 % (50.4 % to 58.9 %) | 45.3 % (35.5 % to 54.1 %) | 37.9 % (33.5 % to 42.3 %) |
| Docling † | 52.0 % (48.0 % to 56.2 %) | 46.7 % (42.7 % to 51.0 %) | 50.6 % (46.5 % to 54.9 %) | 38.7 % (29.7 % to 47.0 %) | 36.8 % (32.3 % to 41.5 %) |

PyMuPDF4LLM, which we ran on PDF only, has no mean of the five formats; its shares of each set stand under [PDF](#pdf),
beside those of the other readers on PDF.

### Questions without an answer in the file

These questions are not in the main number. For each reader: how often its answer rightly said that the file does not
hold the answer, and in brackets how often it gave an answer all the same. A reader whose search found no passage for
the question gets neither, so the two need not add up to 100 % ([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md), 21
December). PyMuPDF4LLM, which we ran on PDF only, is left out: most of these questions are about other formats.

**Searching all files**

| Reader | Set E, public files, third draw (blind), 64 questions | Set D, public files, second draw, 52 questions | Set C, public files, first draw, 69 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.4 % (1.6 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 98.2 % (1.8 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 98.4 % (1.6 %) | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 98.2 % (1.8 %) | 100.0 % (0.0 %) |
| Xberg | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.6 % (1.4 %) | 100.0 % (0.0 %) | 98.3 % (1.7 %) |
| Docling † | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 97.1 % (2.9 %) | 100.0 % (0.0 %) | 96.6 % (3.4 %) |

**Given the right file**

| Reader | Set E, public files, third draw (blind), 64 questions | Set D, public files, second draw, 52 questions | Set C, public files, first draw, 69 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 59 questions |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.4 % (1.6 %) | 98.1 % (0.0 %) | 97.1 % (2.9 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 100.0 % (0.0 %) | 98.1 % (0.0 %) | 98.6 % (1.4 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 96.9 % (3.1 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (1.8 %) | 98.3 % (1.7 %) |
| Xberg | 100.0 % (0.0 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 94.6 % (0.0 %) | 100.0 % (0.0 %) |
| MarkItDown | 98.4 % (1.6 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 98.2 % (0.0 %) | 96.6 % (3.4 %) |
| Docling † | 100.0 % (0.0 %) | 98.1 % (0.0 %) | 95.7 % (4.3 %) | 91.1 % (1.8 %) | 91.5 % (3.4 %) |

### DOC, XLS and PPT of the public files

One table for each format, not in the mean, counted by the questions, shares in %. A reader that reads fewer than half
of a format's public files has no row: MarkItDown under DOC and PPT.

**DOC** (set E (blind) 45 questions; set D 43 questions; set C 46 questions)

| Reader | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 51.1 | 77.8 | 41.9 | 60.5 | 54.3 | 76.1 |
| DocTwill `ingest()` | 55.6 | 68.9 | 41.9 | 51.2 | 47.8 | 69.6 |
| Tika | 53.3 | 75.6 | 44.2 | 60.5 | 54.3 | 76.1 |
| Xberg | 51.1 | 68.9 | 34.9 | 58.1 | 50.0 | 71.7 |
| Docling † | 44.4 | 64.4 | 27.9 | 44.2 | 43.5 | 60.9 |

**XLS** (set E (blind) 45 questions; set D 43 questions; set C 43 questions)

| Reader | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 15.6 | 60.0 | 27.9 | 69.8 | 11.6 | 69.8 |
| DocTwill `ingest()` | 44.4 | 62.2 | 30.2 | 55.8 | 27.9 | 51.2 |
| Tika | 20.0 | 68.9 | 30.2 | 76.7 | 9.3 | 72.1 |
| Xberg | 17.8 | 46.7 | 25.6 | 65.1 | 16.3 | 69.8 |
| MarkItDown | 2.2 | 57.8 | 7.0 | 51.2 | 4.7 | 62.8 |
| Docling † | 6.7 | 17.8 | 16.3 | 34.9 | 7.0 | 32.6 |

**PPT** (set E (blind) 47 questions; set D 46 questions; set C 48 questions)

| Reader | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 51.1 | 80.9 | 43.5 | 69.6 | 43.8 | 85.4 |
| DocTwill `ingest()` | 70.2 | 74.5 | 52.2 | 60.9 | 54.2 | 75.0 |
| Tika | 55.3 | 76.6 | 43.5 | 67.4 | 50.0 | 83.3 |
| Xberg | 55.3 | 76.6 | 47.8 | 69.6 | 43.8 | 83.3 |
| Docling † | 55.3 | 80.9 | 43.5 | 63.0 | 45.8 | 85.4 |

### Questions without text, public files

Given the right file, how many questions a reader had no text for: it gave no text for the question's file, so there was
no passage to send. All formats of a set together, also those that a reader does not support.

| Reader | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | 6 | 37 | 13 |
| DocTwill `ingest()` | 6 | 37 | 11 |
| Tika | 67 | 111 | 65 |
| Xberg | 61 | 89 | 71 |
| MarkItDown | 169 | 221 | 204 |
| Docling † | 119 | 162 | 120 |

## Formulas and macros of XLSM workbooks

A block of its own, as the rules say: the questions about formulas, macros, controls, named ranges and steps. **Three
sets have such a block**: 117 questions from 43 makers in set E (blind), 120 from 53 makers in set D and 118 from 41
makers in set A (both not blind). In sets E and D Tika ran as installed and, given the right file, also with its
extraction of macros switched on; in set A as installed only. The last columns give the difference in points, with its
95 % interval. No second judge has graded these answers, so under our own rules we claim no advantage from these leads.

Given the right file:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on | `ingest()` minus Tika | `ingest()` minus Tika, macros on |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set E (blind) | 6.6 % | 24.0 % | 5.2 % | 18.6 % | +18.7 (+7.9 to +29.7) | +5.3 (−5.2 to +16.1) |
| Set D | 5.5 % | 31.5 % | 0.9 % | 19.3 % | +30.5 (+20.9 to +40.5) | +12.2 (+1.7 to +23.5) |

Searching all files:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: |
| Set E (blind) | 1.6 % | 12.1 % | 1.6 % | +10.6 (+3.9 to +17.9) |
| Set D | 0.5 % | 19.4 % | 0.9 % | +18.4 (+10.4 to +26.9) |

Searching all files, Tika with macros on stands in no column: it was tried only in an index without the sets' other new
files, and gave 1.9 % right answers in each set.

Set A, benchmark files, 41 makers, 118 questions:

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 3.3 % | 10.9 % |
| DocTwill `ingest()` | 7.7 % | 13.3 % |
| Tika | 5.1 % | 10.9 % |
| Xberg | 2.4 % | 5.4 % |
| MarkItDown | 0.8 % | 2.3 % |
| Docling † | 3.7 % | 6.4 % |

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures in the workbooks checked, and `ingest()` names 260.

## Drawings, DWG and DXF

A feature of DocTwill without a ranking: the other readers read drawings as raw text, where at all. Public files, one
table for each format, counted by the questions, shares in %. A reader that reads fewer than half of a format's public
files has no row: Xberg, MarkItDown and Docling under DWG; Docling under DXF.

**DWG** (set E (blind) 44 questions; set D 41 questions; set C 51 questions)

| Reader | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 27.3 | 75.0 | 9.8 | 58.5 | 11.8 | 62.7 |
| DocTwill `ingest()` | 38.6 | 68.2 | 29.3 | 68.3 | 52.9 | 72.5 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |

**DXF** (set E (blind) 40 questions; set D 38 questions; set C 27 questions)

| Reader | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 2.5 | 60.0 | 5.3 | 50.0 | 0.0 | 51.9 |
| DocTwill `ingest()` | 27.5 | 52.5 | 18.4 | 44.7 | 37.0 | 66.7 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Xberg | 0.0 | 15.0 | 0.0 | 0.0 | 0.0 | 7.4 |
| MarkItDown | 0.0 | 20.0 | 0.0 | 0.0 | 0.0 | 7.4 |

Benchmark files, DWG and DXF together (5 makers, 154 questions):

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 4.2 | 41.3 |
| DocTwill `ingest()` | 18.0 | 48.9 |
| Tika | 0.0 | 0.0 |
| Xberg | 0.0 | 4.0 |
| MarkItDown | 0.0 | 4.0 |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points. The readers that we ran
on all of them; shares in %.

| Format, scope | Counted | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling † |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, all files | 6 makers, 26 questions | 26.4 | 44.4 | 29.2 | 30.6 | 31.9 | 30.6 |
| CSV, right file | 6 makers, 26 questions | 75.0 | 65.3 | 83.3 | 83.3 | 75.0 | 75.0 |
| DOC, all files | 3 makers, 13 questions | 31.5 | 38.9 | 27.8 | 27.8 | 0.0 | 24.1 |
| DOC, right file | 3 makers, 13 questions | 92.6 | 79.6 | 55.6 | 72.2 | 0.0 | 85.2 |
| EML, all files | 2 makers, 9 questions | 70.0 | 90.0 | 12.5 | 47.5 | 25.0 | 25.0 |
| EML, right file | 2 makers, 9 questions | 100.0 | 100.0 | 12.5 | 90.0 | 87.5 | 47.5 |
| HTML, all files | 2 makers, 14 questions | 33.3 | 41.7 | 29.2 | 29.2 | 29.2 | 33.3 |
| HTML, right file | 2 makers, 14 questions | 41.7 | 41.7 | 37.5 | 41.7 | 50.0 | 37.5 |
| JSON, all files | 7 makers, 21 questions | 23.8 | 21.4 | 7.1 | 23.8 | 7.1 | 0.0 |
| JSON, right file | 7 makers, 21 questions | 56.7 | 59.0 | 49.5 | 56.7 | 49.5 | 0.0 |
| JSONL, all files | 1 maker, 4 questions | 75.0 | 75.0 | 75.0 | 50.0 | 75.0 | 0.0 |
| JSONL, right file | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 |
| MD, all files | 1 maker, 10 questions | 60.0 | 50.0 | 60.0 | 50.0 | 60.0 | 70.0 |
| MD, right file | 1 maker, 10 questions | 70.0 | 70.0 | 80.0 | 70.0 | 70.0 | 80.0 |
| ODS, all files | 6 makers, 16 questions | 33.3 | 30.6 | 22.2 | 33.3 | 0.0 | 22.2 |
| ODS, right file | 6 makers, 16 questions | 69.4 | 69.4 | 66.7 | 69.4 | 0.0 | 66.7 |
| ODT, all files | 1 maker, 5 questions | 100.0 | 80.0 | 100.0 | 100.0 | 0.0 | 40.0 |
| ODT, right file | 1 maker, 5 questions | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 40.0 |
| PPS, all files | 1 maker, 6 questions | 33.3 | 66.7 | 33.3 | 66.7 | 50.0 | 33.3 |
| PPS, right file | 1 maker, 6 questions | 66.7 | 66.7 | 66.7 | 66.7 | 0.0 | 66.7 |
| PPT, all files | 1 maker, 3 questions | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 |
| PPT, right file | 1 maker, 3 questions | 33.3 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 |
| RTF, all files | 1 maker, 2 questions | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| RTF, right file | 1 maker, 2 questions | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 | 0.0 |
| TXT, all files | 1 maker, 11 questions | 27.3 | 18.2 | 36.4 | 27.3 | 18.2 | 18.2 |
| TXT, right file | 1 maker, 11 questions | 27.3 | 54.5 | 45.5 | 45.5 | 45.5 | 45.5 |
| XHTML, all files | 1 maker, 3 questions | 33.3 | 0.0 | 33.3 | 0.0 | 33.3 | 33.3 |
| XHTML, right file | 1 maker, 3 questions | 33.3 | 66.7 | 33.3 | 0.0 | 33.3 | 33.3 |
| XLS, all files | 9 makers, 38 questions | 17.6 | 18.9 | 17.6 | 21.3 | 17.6 | 11.1 |
| XLS, right file | 9 makers, 38 questions | 54.4 | 46.5 | 46.5 | 54.4 | 55.7 | 36.3 |
| XML, all files | 7 makers, 29 questions | 16.7 | 10.7 | 23.8 | 4.8 | 14.3 | 0.0 |
| XML, right file | 7 makers, 29 questions | 60.7 | 60.7 | 64.3 | 58.3 | 60.7 | 0.0 |

0.0 also stands where a reader does not support a format; for example, MarkItDown reads no DOC and no PPT.

## Public files

DocTwill, with `load()` and with `ingest()`, and four other readers were given all 104,049 public files in ten formats;
PyMuPDF4LLM was given the 30,000 PDFs among them, and its results stand under [PDF](#pdf). The hash of the files divides
them into two halves; files that DocTwill had read before the halves were fixed count in the first: 54,133 and 49,916
files. The first, and a few files of the second, were also used during development. A file counts as read when the
reader finished it, also when it found no text in it, as in a scan without OCR; a time-out counts only when it came
again on a second reading. The share of files read, by half:

| Reader | Files read, first half | Files read, second half |
| --- | ---: | ---: |
| DocTwill `load()` | 99.93 % | 99.95 % |
| DocTwill `ingest()` | 99.93 % | 99.95 % |
| Tika | 99.46 % | 99.45 % |
| Xberg | 95.72 % | 95.11 % |
| MarkItDown | 86.78 % | 85.66 % |
| Docling † | 90.61 % | 89.60 % |

Over all 104,049 files:

| Reader | Files read | Not read | Time-outs | Refused | Not supported | Crashes, memory stops |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 103,989 | 60 | 1 | 52 | 7 | 0 |
| DocTwill `ingest()` | 103,982 | 67 | 1 | 59 | 7 | 0 |
| Tika | 103,480 | 569 | 0 | 568 | 0 | 1 |
| Xberg | 99,287 | 4,762 | 4 | 254 | 4,497 | 7 |
| MarkItDown | 89,735 | 14,314 | 771 | 1,077 | 12,466 | 0 |
| Docling † | 93,776 | 10,273 | 123 | 850 | 9,268 | 32 |

DocTwill leaves out running heads, running feet and page numbers that the file's tags or its pages prove, and lists them
in `metadata["page_furniture"]`; the reference counts such lines on every page. DOC, XLS and PPT come from one public
collection. The first, second and third draws of [answers to questions](#answers-to-questions) are about 395, 410 and
395 files of the second half.

## Layout of PDF pages: olmOCR-bench

[olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) by Ai2 is a public benchmark that anyone can run:
data revision `54a96a6fb6a2`, scored with [allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`,
unchanged, on all its pages ([how it was run](../benchmarks/independent/README.md)). OCR was off in every reader, so
scanned pages and formulas drawn as pictures cannot be read by any of them. How well a scan is read depends on the OCR
model that you choose, so we did not measure it; two of the eight categories are scans, where every reader scores what
an empty page scores; they narrow the gaps between the totals and change no order. Each category shows the share of its
tests passed. Overall, the benchmark's own score, is the mean of the eight categories, with the scorer's interval. These
scores are shown, and no claim rests on them. The benchmark scores the text of a page, which is what `load()` gives, so
`ingest()`, which gives passages for search, was not run on it. DocTwill's score on this benchmark was also used during
its development.

| Reader | ArXiv (2,927 tests) | Old scans math (458 tests) | Tables (1,022 tests) | Old scans (526 tests) | Headers & footers (760 tests) | Multi column (884 tests) | Long tiny text (442 tests) | Base (1,394 tests) | Overall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 0.0 | 0.0 | 59.8 | 13.3 | 52.8 | 67.6 | 44.6 | 86.9 | 40.6 ± 0.9 |
| Docling † | 0.0 | 0.0 | 64.1 | 13.3 | 92.1 | 71.2 | 52.3 | 86.7 | 47.4 ± 0.9 |
| PyMuPDF4LLM † | 0.0 | 0.0 | 60.5 | 13.3 | 38.6 | 66.7 | 33.7 | 87.2 | 37.5 ± 1.0 |
| Xberg | 24.5 | 0.0 | 33.0 | 13.3 | 44.9 | 60.2 | 27.1 | 86.9 | 36.2 ± 1.0 |
| Tika | 0.0 | 0.0 | 0.1 | 13.3 | 42.6 | 58.3 | 47.1 | 87.3 | 31.1 ± 0.9 |
| MarkItDown | 0.0 | 0.0 | 19.9 | 13.3 | 39.1 | 39.3 | 31.2 | 86.8 | 28.7 ± 0.9 |

Where another reader passes more tests than `load()`: ArXiv, 0.0 against Xberg 24.5; Tables, 59.8 against Docling 64.1,
PyMuPDF4LLM 60.5; Headers & footers, 52.8 against Docling 92.1; Multi column, 67.6 against Docling 71.2; Long tiny text,
44.6 against Docling 52.3, Tika 47.1; Base, 86.9 against PyMuPDF4LLM 87.2, Tika 87.3. Counted over all 8,413 tests at
once, more than a third of them on ArXiv, the shares are: Docling 41.5 %, Xberg 39.6 %, `load()` 36.7 %, PyMuPDF4LLM
34.9 %, Tika 27.8 % and MarkItDown 26.9 %. There Xberg stands before `load()`.

## Speed and memory

The times of each format stand in its section under [the README's
numbers](#the-readmes-numbers-pdf-and-office-files-only), the memory under [The five formats
together](#the-five-formats-together). Every reader was given all 104,049 [public files](#public-files) in the formats
that it takes, except those that it had not finished when words and failures were counted: they stand in its failures
and their time in no column, which favours the readers that ran out of time there. No reader had finished 27 of the
files, so 104,022 were timed. The test ran on 100 rented AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB, nothing
else on them), in 424 blocks. The files of each format were cut into blocks of about 250. One machine read a block with
all readers that take the format, one after the other in an order that turns from block to block, each in a new process,
one file at a time and with at most 300 seconds for a file. Readers get faster while they run, so each process first
read up to 200 other files of the format, which are not counted. Every reader read a file once, and a time is only
compared with times of the same block. For the intervals the blocks were drawn again 10,000 times. We call a reader
quicker only where the interval lies on one side of 1, and DocTwill only where the ratio also holds in each of the two
halves of the public files.

Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
`load()` reads a PDF of four or more pages on up to four threads, Tika on the calling thread ([how each reader was
run](../benchmarks/speed/README.md)).

PDF and Office files together, on the files that both read, seconds of the other reader to seconds of `load()`, and
their ratio with its 95 % interval: Tika 5,419 to 2,738 (1.98, 1.92 to 2.04), Xberg 5,085 to 2,821 (1.80, 1.73 to 1.88),
MarkItDown 53,432 to 1,862 (28.7, 28.2 to 29.2) and Docling 414,585 to 2,035 (204, 198 to 210). Where another reader
takes less time than `load()` on the files that both read: PowerPoint against Xberg (58.3 s to 123.8 s). No clear
difference in time: PDF against Tika.

Where another reader takes less time than `ingest()` on the files that both read: PDF against Tika (1,437 s to 1,763 s);
Word against Xberg (138.9 s to 179.9 s); PowerPoint against Xberg (58.3 s to 204.9 s); Excel against Xberg (926.1 s to
1,343 s); Excel with macros against Xberg (857.4 s to 1,127 s).

The first document, for nearly every process the same PDF, from the start of the process to the end of the file, the
median over the processes that read PDF:

| Reader | First document, ms |
| --- | ---: |
| DocTwill `load()` | 72 |
| DocTwill `ingest()` | 169 |
| Tika | 1,131 |
| Xberg | 233 |
| MarkItDown | 2,142 |
| Docling † | 12,035 |
| PyMuPDF4LLM † | 1,898 |
