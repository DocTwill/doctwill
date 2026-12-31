# Results against five other readers

**30 December 2026** · [DocTwill 0.7.0 benchmark report (PDF)](https://github.com/DocTwill/doctwill/raw/d959825464fa929d56c012ca0e013902bdce7075/benchmarks/doctwill-report.pdf) · [Graded questions](../benchmarks/questions/graded-0.7.0/README.md) · [Protocol](../benchmarks/claims/CONDITIONS-070.md)

The first seven pages cover the release rerun and the follow-up on main. The detailed comparison below and the historical appendix retain their original versions.

DocTwill and five other readers read the same files: [Apache Tika](https://tika.apache.org/) 4.3.0,
[Xberg](https://github.com/xberg-io/xberg) 1.5.5 (formerly Kreuzberg) and
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, each with its default settings;
[Docling](https://github.com/docling-project/docling) 2.159.0; and
[PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2 with its layout model. OCR was off in every
reader, and so was Xberg's cache. DocTwill ran with its defaults: on request, the formulas of which it is sure come as
LaTeX ([Formulas](formulas.md)); this option was off in every test. † marks the two that read the page layout with a
model; DocTwill, Tika, Xberg and MarkItDown read by rules. Tika gives Markdown by default, and that stands in the tables
as Tika; its plain text stands below it, and a lead of DocTwill over Tika is claimed only where both show it ([rule
24](../benchmarks/claims/CONDITIONS-040.md)). Newer versions were out and not measured: PyMuPDF4LLM 2.3 and Docling
2.159.2. Every DocTwill result in the historical tables below was measured with 0.5.0, but for time and memory, which were measured
with 0.4.0 ([rule 29](../benchmarks/claims/CONDITIONS-050.md)), and three counts that name 0.4.0 in their place. Handing
a page to a large language model is another approach, which this page does not measure. No set of questions is blind for
0.5.0: all six were public before it was finished. Some of the [rules](../benchmarks/claims/CONDITIONS-040.md) were
settled when results were known; every change is dated there. About half of the 104,049 public files, and the score on
olmOCR-bench, were also used during development.

## Answers to questions

File → reader → its text as it comes, in chunks → search → the first chunks, up to 8,000 characters → Qwen3.8 Flash Next
answers → three models grade, two of three decide ([more](#how-the-questions-were-asked-and-graded)).

### The mean of the five formats

**Ahead of DocTwill beyond the measuring error:** of `load()` Tika by 1.5 points (0.5 to 2.5) over all files.

↑ higher is better, ↓ lower is better.

Accuracy with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 84.2 % (82.7 % to 85.6 %) | 86.3 % (85.0 % to 87.6 %) | 94.2 % | 88.9 % | 93.9 % | 89.9 % |
| DocTwill `ingest()` | 87.2 % (85.8 % to 88.5 %) | 88.4 % (87.1 % to 89.6 %) | 94.7 % | 90.8 % | 94.5 % | 91.3 % |
| Tika | 85.7 % (84.3 % to 87.0 %) | 87.5 % (86.2 % to 88.7 %) | 93.7 % | 89.5 % | 93.7 % | 90.5 % |
| Tika, plain text | 85.9 % (84.6 % to 87.3 %) | 86.7 % (85.5 % to 88.0 %) | 93.8 % | 89.7 % | 93.1 % | 89.8 % |
| Xberg | 81.9 % (80.4 % to 83.4 %) | 83.5 % (82.0 % to 84.9 %) | 92.7 % | 87.0 % | 92.5 % | 87.7 % |
| MarkItDown | 80.7 % (79.2 % to 82.3 %) | 82.9 % (81.3 % to 84.4 %) | 93.4 % | 86.6 % | 92.9 % | 87.6 % |
| Docling † | 76.0 % (74.2 % to 77.5 %) | 77.3 % (75.7 % to 78.8 %) | 92.4 % | 83.4 % | 92.5 % | 84.2 % |

The model gets 8,000 characters as the reader wrote them: of `load()`'s 12.9 % are marks of HTML, nearly all of tables,
of Docling's 40.7 % are blanks and dashes that draw its tables. So their numbers may say less about how well they read
than about the room that their tables take. That is likely, and not proved.

What the 8,000 characters hold, searching all files, in shares of the characters, and the words of a request on average.
There is no arrow: blanks, marks and addresses take room, but they also carry something, such as the form of a table.

| Reader | Runs of blanks and dashes | Marks of HTML | Addresses of links and pictures | Words in a request |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 1.1 % | 12.9 % | 0.6 % | 1,197 |
| DocTwill `ingest()` | 0.6 % | 0.3 % | 0.5 % | 1,432 |
| Tika | 1.2 % | 0.7 % | 1.9 % | 1,423 |
| Tika, plain text | 3.9 % | 0.0 % | 0.0 % | 1,505 |
| Xberg | 3.5 % | 0.1 % | 0.8 % | 1,271 |
| MarkItDown | 3.0 % | 0.6 % | 0.6 % | 1,324 |
| Docling † | 40.7 % | 0.8 % | 0.4 % | 824 |

PyMuPDF4LLM, which we ran on PDF only, has no such mean; its shares stand under [PDF](#pdf).

DocTwill minus each other reader in accuracy, in points, paired by question, with the 95 % interval; above 0 is better
for DocTwill:

| DocTwill minus | `ingest()`, all files | `load()`, all files | `ingest()`, right file | `load()`, right file |
| --- | ---: | ---: | ---: | ---: |
| Tika | +1.5 (+0.4 to +2.7) | −1.5 (−2.5 to −0.5) | +0.9 (−0.2 to +1.9) | −1.2 (−2.1 to −0.2) |
| Tika, plain text | +1.3 (+0.2 to +2.3) | −1.8 (−2.8 to −0.7) | +1.7 (+0.6 to +2.7) | −0.4 (−1.3 to +0.6) |
| Xberg | +5.3 (+4.2 to +6.5) | +2.3 (+1.2 to +3.4) | +4.9 (+3.7 to +6.1) | +2.8 (+1.8 to +3.9) |
| MarkItDown | +6.5 (+5.2 to +7.7) | +3.4 (+2.2 to +4.6) | +5.5 (+4.2 to +6.8) | +3.4 (+2.3 to +4.5) |
| Docling † | +11.2 (+9.9 to +12.6) | +8.2 (+6.9 to +9.5) | +11.1 (+9.7 to +12.5) | +9.0 (+7.8 to +10.3) |

`ingest()` has the highest accuracy: over all files 1.5 points above Tika's Markdown and 1.3 above its plain text, in
the right file 0.9 and 1.7. We do not call that a lead: over all files a few questions decide it, and in the right file
the 0.9 points may be chance. *Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and
ahead of Tika: of both its Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg, MarkItDown
and Docling; against Tika a few questions decide the gap, and we do not call it a lead. Searching all files, `load()` is
ahead of Xberg, MarkItDown and Docling and behind Tika. Given the right file, `ingest()` is ahead of Xberg, MarkItDown
and Docling; against Tika the gap may be chance. Given the right file, `load()` is ahead of Xberg, MarkItDown and
Docling; against Tika the gap is not clear.

### How the questions were asked and graded

One open model, Qwen3.8 Flash Next in NVIDIA's four-bit version on vLLM, answered questions from what a search found in
one reader's text. The questions were written and checked by Claude agents, not by people. Three language models graded
the answers, TypeSafe Jev 1.16, Gemini 4 Hydrogen and Qwen3.8 Flash Next with thinking; two of three decide ([rule
22](../benchmarks/claims/CONDITIONS-040.md)). Each saw the question, the expected answer and the reply, but neither the
reader nor the search; one of them, Qwen, had written the replies. What each of them says stands under [Each grader on
its own](#each-grader-on-its-own). Requests that are new with 0.5.0 went to the same model on a machine of our own. On
2,000 stored requests its replies were right 0.1 points less often than the stored ones (−0.7 to +0.5), which may be
chance ([rule 29](../benchmarks/claims/CONDITIONS-050.md)).

*Searching all files*: the search runs in all files at once. *Given the right file*: in the one file that holds the
answer. The search is the same for every reader ([rule 21](../benchmarks/claims/CONDITIONS-040.md)), and the text of a
reader goes into it and to the answering model exactly as the reader gives it ([rule
26](../benchmarks/claims/CONDITIONS-040.md)): every passage of every request is one chunk of the reader's own text,
letter for letter, and [a program](../benchmarks/questions/untouched.py) proves it before anything is graded. The search
looks for passages by their meaning, with vectors of Microsoft's open encoder harrier-oss-v1-0.6b, and by their words,
with BM25; it joins both lists by rank, and the open reranker Qwen3-Reranker-4B puts the first 30 passages in order. The
answering model gets the passages in this order, each whole, until 8,000 characters are full, where the last one is cut:
the same amount of text for every reader (over all files every reader fills them; given the right file, where a file may
have less to give, 6,698 on average for `ingest()` and 5,659 to 6,369 for the others). What two passages share stands
there twice; that takes much room from `ingest()`, because its passages share much. With a fixed number of passages
instead, `ingest()` would get less text than the others, because its passages are shorter. The 8,000 characters count
all that a reader writes, also the blanks and dashes with which Docling draws its tables to an even width, the marks of
HTML in the tables of `load()`, and the long addresses of pictures and links in Tika's Markdown and in the text of
Xberg.

With all files searched, the recall of the right file is 93.8 % (Docling) to 97.2 % (Tika): for so many questions of the
five formats the model got text of the right file, so the two ways lie close together: 1.2 to 2.2 points in the mean of
the five formats. In Word they are level: most readers even have a slightly higher accuracy with all files searched, and
that is chance.

A passage of `ingest()` is one of its search units: the search reads its text, the model gets the excerpt that goes with
it. The text of `load()` and of the other readers is cut into windows of 256 words; search and model read the same
window. So the column of `load()` compares text with text. The units of `ingest()` hold what the text of `load()` does
not: formulas and macros in words, an overview of a workbook, speaker notes, and the headings and column names around a
hit.

No setting of the search was tried on set F, and none was chosen by a score.

5,993 questions were asked. 3,625 of them have their answer in a file of the five main formats (PDF, DOCX, PPTX, XLSX,
and XLSM by its values, text, tables and charts) and make the main number. Every question counts once, and in the mean
each format counts once. Questions on formulas and macros, on drawings, on other formats and on merged cells, and those
whose answer is not in the file, stand in tables of their own. For the 95 % intervals the files were drawn again 2,000
times.

**Accuracy:** the share of the questions that a language model answers right from the reader's text. **Precision of the
answers:** the share of right answers among those that the model gives; where it says that the text does not tell or
where it has no passage, it gives none. **F1 of the answers:** the harmonic mean of precision and accuracy, for the five
formats together that of their two means. Only questions whose answer is in their file count, each once; in the mean of
the five formats each format counts once. A reply is right when two of three language models call it right; what each of
them says stands under [Each grader on its own](#each-grader-on-its-own). One row for each question:
[graded-0.5.0](../benchmarks/questions/graded-0.5.0). What *clear* and *beyond the measuring error* mean stands [with
the other measures](#the-readmes-numbers-pdf-and-office-files-only).

The questions of all six sets are public, with their answers and the list of their files, each with its address, the day
we fetched it and its SHA-256: [benchmarks/questions](../benchmarks/questions). The files belong to their makers and are
not copied there. What names a private person or holds a secret is left out there, and here too: the 250 files that the
lists leave out are neither in the index nor in the questions, for any reader, and 50 more questions about private
people or account numbers were not asked. 5,993 questions stay ([rule 21](../benchmarks/claims/CONDITIONS-040.md)).


### Questions about merged cells

**Ahead of DocTwill beyond the measuring error:** of `load()` Tika's plain text by 11.1 points (1.1 to 22.0) over all
files.

A block by itself, in no mean ([rule 4](../benchmarks/claims/CONDITIONS-040.md)): 90 questions on 49 files in which only
the text of a merged cell tells one value from the others. Every question counts alike; the interval comes from 2,000
draws of the files. With 6 to 24 questions to a format, one question moves a share by 4 to 17 points.

Accuracy ↑ searching all files, with precision and F1 of the answers:

| Reader | All 90 questions | Precision ↑, all files | F1 ↑, all files | PDF, 24 | Word, 13 | PowerPoint, 6 | Excel, 23 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 70.0 % (59.8 % to 80.2 %) | 91.3 % | 79.2 % | 83.3 % | 84.6 % | 100.0 % | 65.2 % | 45.8 % |
| DocTwill `ingest()` | 83.3 % (73.9 % to 91.7 %) | 97.4 % | 89.8 % | 83.3 % | 84.6 % | 50.0 % | 91.3 % | 83.3 % |
| Tika | 80.0 % (70.9 % to 88.3 %) | 84.7 % | 82.3 % | 79.2 % | 92.3 % | 83.3 % | 82.6 % | 70.8 % |
| Tika, plain text | 81.1 % (71.9 % to 89.7 %) | 86.9 % | 83.9 % | 87.5 % | 76.9 % | 100.0 % | 82.6 % | 70.8 % |
| Xberg | 64.4 % (52.4 % to 75.0 %) | 84.1 % | 73.0 % | 75.0 % | 84.6 % | 100.0 % | 65.2 % | 33.3 % |
| MarkItDown | 71.1 % (59.5 % to 80.9 %) | 87.7 % | 78.5 % | 87.5 % | 76.9 % | 100.0 % | 69.6 % | 45.8 % |
| Docling † | 58.9 % (47.1 % to 70.5 %) | 89.8 % | 71.1 % | 83.3 % | 69.2 % | 100.0 % | 56.5 % | 20.8 % |

Accuracy ↑ given the right file, with precision and F1 of the answers:

| Reader | All 90 questions | Precision ↑, right file | F1 ↑, right file | PDF, 24 | Word, 13 | PowerPoint, 6 | Excel, 23 | Excel with macros, 24 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 73.3 % (63.4 % to 82.0 %) | 86.8 % | 79.5 % | 83.3 % | 84.6 % | 100.0 % | 65.2 % | 58.3 % |
| DocTwill `ingest()` | 84.4 % (74.5 % to 92.7 %) | 97.4 % | 90.5 % | 87.5 % | 84.6 % | 50.0 % | 91.3 % | 83.3 % |
| Tika | 80.0 % (71.3 % to 88.5 %) | 82.8 % | 81.4 % | 83.3 % | 84.6 % | 83.3 % | 82.6 % | 70.8 % |
| Tika, plain text | 83.3 % (74.1 % to 91.7 %) | 88.2 % | 85.7 % | 91.7 % | 76.9 % | 100.0 % | 91.3 % | 66.7 % |
| Xberg | 65.6 % (53.8 % to 76.4 %) | 84.3 % | 73.8 % | 75.0 % | 84.6 % | 100.0 % | 73.9 % | 29.2 % |
| MarkItDown | 73.3 % (62.0 % to 83.3 %) | 86.8 % | 79.5 % | 87.5 % | 76.9 % | 100.0 % | 69.6 % | 54.2 % |
| Docling † | 62.2 % (50.6 % to 73.0 %) | 90.3 % | 73.7 % | 87.5 % | 69.2 % | 100.0 % | 56.5 % | 29.2 % |

PyMuPDF4LLM, which we ran on PDF only, answered 58.3 % of the 24 questions on PDF files right searching all files and
58.3 % given the right file.

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg and Docling; against Tika and MarkItDown
the gap is not clear. Searching all files, `load()` is behind Tika's plain text; against Xberg, MarkItDown and Docling
the gap is not clear. Given the right file, `ingest()` is ahead of Xberg and Docling; against Tika and MarkItDown the
gap may be chance. Given the right file, no gap of `load()` is a lead: against Tika, Xberg, MarkItDown and Docling the
gap is not clear.

### Questions without an answer in the file

These 341 questions are not in the main number. For each reader: how often its answer rightly said that the file does
not hold the answer ↑, and in brackets how often it gave an answer all the same ↓. A reader whose search found no
passage for the question gets neither, so the two need not add up to 100 %
([CONDITIONS.md](../benchmarks/claims/CONDITIONS.md), 21 December). PyMuPDF4LLM, which we ran on PDF only, is left out:
most of these questions are about other formats.

| Reader | Searching all files | Given the right file |
| --- | ---: | ---: |
| DocTwill `load()` | 97.1 % (2.9 %) | 97.1 % (2.1 %) |
| DocTwill `ingest()` | 97.1 % (2.9 %) | 97.9 % (1.2 %) |
| Tika | 97.9 % (2.1 %) | 97.1 % (2.1 %) |
| Tika, plain text | 97.1 % (2.9 %) | 96.5 % (2.6 %) |
| Xberg | 96.8 % (3.2 %) | 95.9 % (2.6 %) |
| MarkItDown | 96.8 % (3.2 %) | 96.5 % (2.3 %) |
| Docling † | 97.9 % (2.1 %) | 96.8 % (1.2 %) |

### DOC, XLS and PPT

**Ahead of DocTwill beyond the measuring error:** on XLS of `load()` Tika by 7.8 points (2.0 to 13.9) over all files.

Accuracy ↑, not in the mean; 178 questions on DOC, 205 questions on XLS and 174 questions on PPT.

| Reader | DOC, all files | DOC, right file | XLS, all files | XLS, right file | PPT, all files | PPT, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 94.9 % | 93.8 % | 72.7 % | 81.0 % | 93.7 % | 92.0 % |
| DocTwill `ingest()` | 95.5 % | 93.3 % | 84.4 % | 85.9 % | 97.1 % | 97.7 % |
| Tika | 95.5 % | 92.7 % | 80.5 % | 85.4 % | 88.5 % | 89.7 % |
| Tika, plain text | 96.1 % | 94.9 % | 79.5 % | 83.4 % | 93.7 % | 94.3 % |
| Xberg | 91.0 % | 91.0 % | 74.6 % | 81.5 % | 90.8 % | 89.7 % |
| MarkItDown | takes none | takes none | 74.6 % | 81.5 % | takes none | takes none |
| Docling † | 86.5 % | 85.4 % | 61.0 % | 64.4 % | 89.1 % | 87.9 % |

### Questions without text

Given the right file, how many of all questions a reader had no text for: it gave no text for the question's file, so
there was no passage to send. Questions on formats that a reader does not support are among them.

| Reader | Questions without text ↓ |
| --- | ---: |
| DocTwill `load()` | 69 |
| DocTwill `ingest()` | 67 |
| Tika | 441 |
| Tika, plain text | 447 |
| Xberg | 454 |
| MarkItDown | 975 |
| Docling † | 845 |

## The README's numbers: PDF and Office files only

One section for each format, with the counts behind each number. Its tables hold the readers that we ran on that format,
so PyMuPDF4LLM stands only where a table is about PDF, the format it is made for. `load()`'s text is also what
`convert()` gives, and `ingest()`'s passages are what `convert(path, to="chunks")` gives; in the files of the benchmark
they are `doctwill` and `doctwill-ingest`. Bold is the best value of a column, not a proven lead, and we claim no
advantage from it. Equal values are all bold; the columns of accuracy have none. ↑ higher is better, ↓ lower is better.
Shares have one decimal; from 99.85 % on and below 0.05 % they have two, so that none reads as 100.0 or 0.0 that is not.

- **Recall:** the share of the words on the page that the reader gives. **Precision:** the share of its words that stand
  on the page, over the files for which it gave words. **F1:** one number for both, counted for each file; it is low
  when either is low, and zero where a reader gives no word. All three are averages over the files. By how much one
  reader is ahead of another in precision is counted on the files for which both gave words, so it is not the difference
  of the two shares. What a person sees is taken from `pdftotext` for PDF, less the words that nobody sees; from the
  file's own XML for Word and PowerPoint; and from the sheets as LibreOffice shows them for Excel. `ingest()` is scored
  on the text it reads from the file: each passage's own content once, without the headings and column names that it
  repeats around a hit, the cell addresses it writes before table cells, the formulas, macros and input rules it writes
  in words, or the overview of a workbook. One row for each file, and a program that counts these shares again:
  [benchmarks/words](../benchmarks/words).
- **What counts as a word of the file** follows [rules 16 to 19 and 24](../benchmarks/claims/CONDITIONS-040.md), for
  every reader alike. The marks of HTML, such as `<sub>`, `<u>` and `<mark>`, are no words. What stands in a file but
  not on its pages counts neither for nor against a reader: names of pictures and what stands in their brackets,
  addresses of links, bookmarks, names and values of form fields, notes pinned to a PDF page, names of sheets, numbers
  of pages and footnotes, and the labels that a reader sets above notes, charts and error values. Nor do the words and
  names of files that lie inside a document, such as a workbook in a slide deck: Tika reads such files by default,
  `load()` and `ingest()` do not. Text of a slide that lies wholly under a later shape through which nothing shows
  counts neither way. Of the running heads and feet of a PDF the first copy counts; its later copies and the page
  numbers count neither way. A word that the end of a line divides in a PDF counts as its two halves, whether a reader
  joins it or not. None of these rules is blind. Those on slides, running heads and divided words help DocTwill most,
  some of them other readers too; the one on marks of HTML helps the readers that write them, DocTwill too, and the one
  on what does not stand on the pages helps others more than DocTwill. So each section gives the numbers without the
  three as well.
- **What still counts as not there:** `NaN`, `None` and `Unnamed` where nothing stands; the title of a section that
  `ingest()` repeats in each passage, and its own sentences on conditional formats and hidden cells; values that Docling
  repeats in each merged cell; dates written another way than Excel shows them; page headers of Excel as raw codes, by
  Tika. Tables and charts that somebody pasted into a slide as a vector picture are missing in our reference
  ([#299](https://github.com/DocTwill/doctwill/issues/299)). On 871 public decks we counted, with DocTwill 0.4.0, what
  they change: with them the precision would be 0.9 points higher for `load()` and 1.2 points higher for Tika, and the
  recall 1.2 points lower for Xberg, MarkItDown and Docling, which do not read such pictures, and 0.2 points lower for
  `load()`. No number here is corrected for it, and we claim no lead on the words of slides.
- **Merged cells:** whether the output (Tika: Markdown or XHTML, whichever keeps more) still ties a value to the heading
  merged across columns above it, or to the label merged down rows beside it. Recall is the share of these pairs that it
  keeps, precision the share of right ones among the pairs that it ties together, where we know no other wrong pairs
  than those next to a merged cell; the tables below show F1, as an average over the files with such cells. A heading
  followed by empty cells does not count; the arrow signs that `ingest()` writes into the cell (`←`, `↑`) count as the
  text they point to. This test is not blind ([more](#merged-cells)).
- **All words together:** the same three measures over all words of these files, where a few very large files decide the
  result; most of all where a reader cuts the largest workbooks short or does not read them.
- **Left out without a notice:** the words of a file's own XML that a reader left out without a notice, per 1,000 words.
  This column has no bold, since the readers give notices very differently ([more](#the-five-formats-together)).
- **Failed:** an error, a time-out, a crash or out of memory. Every reader was given all 81,852 PDF and Office files
  among the 104,049 public files, not a sample. A file that a reader finished without finding text, such as a scan
  without OCR, is not counted here. A file of which a reader gave only a part counts as read, for every reader. As far
  as the readers say so themselves, that holds for 87 files of DocTwill (in 76 a damaged part is left out, in 11 it
  stops at a limit of its own), 50 of Tika (it stopped with an error after a part of the text; 49 as plain text) and
  1,671 of Xberg (it cuts long sheets at a limit of its own); MarkItDown, Docling and PyMuPDF4LLM name none. Not among
  them are files with letters whose font does not tell which characters they are: DocTwill leaves such letters out and
  says so, in 1,412 PDFs and 14 Word files. Nor are the 1,439 files in which `load()` says that it did not read a file
  embedded in them.
- **No visible word:** of the files whose words are counted, those for which a reader gave none of them, whether it
  failed or finished. With OCR off, a scan gives no text in any reader.
- **Accuracy,** its precision and its F1: those of the [answers](#answers-to-questions), for the questions on one
  format.
- **Clear** and **beyond the measuring error**, where a difference has a 95 % interval: its nearer end lies at least a
  twentieth of the interval's width from zero, for ratios of times from 1. The interval comes from 2,000 random draws,
  for times from 10,000, and other draws would move its ends by less than that. Nearer to zero, a lead is on the edge of
  the measuring error, and we do not call it clear. Of recall, precision and F1 a lead, ours or another reader's, is
  told only where the reader is also better on at least as many files as it is worse, and both hold in each half of the
  files ([rule 27](../benchmarks/claims/CONDITIONS-040.md)). Of accuracy a lead is called so only where two of three
  graders and each of the three alone show it; a lead of DocTwill's over all questions must have the same sign on set F
  alone, too, a lead over DocTwill need not ([rule 22](../benchmarks/claims/CONDITIONS-040.md)).
- **Time:** a multiple of `load()`'s, then the seconds (the times of all files from which every reader got text, added
  up; read one after the other, without a GPU), and the median time of a file. The ratios below each table stand with
  their 95 % intervals.

### PDF

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together | Failed ↓, of 30,000 | No visible word ↓, of 26,351 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.7 % | **98.1 %** | **97.5 %** | 86.9 % | **98.0 %** | **96.1 %** | **97.0 %** | **30** | 80 |
| DocTwill `ingest()` | 97.6 % | 97.3 % | 97.1 % | 87.0 % | 97.9 % | 95.4 % | 96.7 % | **30** | 80 |
| Tika | **98.1 %** | 95.5 % | 96.0 % | 0.0 % | 97.9 % | 92.4 % | 95.1 % | 43 | **68** |
| Tika, plain text | **98.1 %** | 96.0 % | 96.3 % | no tables | 97.9 % | 92.9 % | 95.3 % | 43 | **68** |
| Xberg | 97.2 % | 96.7 % | 96.3 % | 15.6 % | 97.4 % | 94.7 % | 96.0 % | 41 | 91 |
| MarkItDown | 95.3 % | 93.9 % | 93.4 % | 12.1 % | 79.5 % | 82.8 % | 81.1 % | 240 | 265 |
| Docling † | 92.5 % | 96.7 % | 92.9 % | **87.7 %** | 86.4 % | 94.3 % | 90.2 % | 130 | 415 |
| PyMuPDF4LLM † | 95.5 % | 97.1 % | 94.6 % | 6.2 % | 62.5 % | 95.9 % | 75.7 % | 645 | 652 |

**Ahead of DocTwill beyond the measuring error:** recall, of `load()` Tika by 0.41 points (0.31 to 0.50) and Tika's
plain text by 0.41 (0.31 to 0.50); of `ingest()` Tika by 0.45 points (0.35 to 0.55) and Tika's plain text by 0.45 (0.35
to 0.55).

**Without our three rules that help DocTwill most, these stand higher as well:** recall, Xberg (96.2 %) above `load()`
(96.1 %); recall, Xberg (96.2 %) above `ingest()` (96.0 %); F1, Tika's plain text (96.3 %) above `ingest()` (96.1 %);
recall, all words together, Tika (97.9 %), Tika's plain text (97.9 %) and Xberg (95.8 %) above `load()` (95.5 %);
recall, all words together, Xberg (95.8 %) above `ingest()` (95.4 %); F1, all words together, Tika's plain text (95.4 %)
above `ingest()` (95.2 %).

Merged cells are counted on 552 tables of the public collection SciTSR, each cut out of a scientific paper
([more](#merged-cells)); in these PDFs Tika writes no table. PyMuPDF4LLM and Xberg mark merged cells of a PDF only when
asked for tables as HTML or as data; then their F1 is 53.5 % and 34.8 %. On merged cells Docling is first, but not
surely ahead of DocTwill; it is also first when empty cells are read as part of the heading before them. Where the arrow
signs that `ingest()` writes into the cell do not count, the F1 of `ingest()` on merged cells is 84.0 %.

Every reader was given all 30,000 PDFs among the public files, not a sample. Words are counted on the 26,351 PDFs in
which a person sees words; almost all the others are scans or have none. Recall, file by file against Tika: `load()`
gives more on 3,649 files, Tika on 12,211, both the same on 10,491; `ingest()` gives more on 3,585 files, Tika on
12,540, both the same on 10,226. Against its plain text: `load()` gives more on 3,654 files, the plain text on 12,207,
both the same on 10,490; `ingest()` gives more on 3,588 files, the plain text on 12,537, both the same on 10,226.

**PDF without our three rules that help DocTwill most:**

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.1 % | **97.9 %** | **96.6 %** | 95.5 % | **95.7 %** | **95.6 %** |
| DocTwill `ingest()` | 96.0 % | 97.1 % | 96.1 % | 95.4 % | 95.1 % | 95.2 % |
| Tika | **98.1 %** | 95.5 % | 96.1 % | **97.9 %** | 92.5 % | 95.1 % |
| Tika, plain text | **98.1 %** | 96.0 % | 96.3 % | **97.9 %** | 93.0 % | 95.4 % |
| Xberg | 96.2 % | 96.6 % | 95.7 % | 95.8 % | 94.4 % | 95.1 % |
| MarkItDown | 95.3 % | 94.0 % | 93.4 % | 79.2 % | 83.1 % | 81.1 % |
| Docling † | 91.1 % | 96.5 % | 92.1 % | 84.0 % | 93.9 % | 88.7 % |
| PyMuPDF4LLM † | 95.1 % | 96.9 % | 94.3 % | 61.7 % | 95.6 % | 75.0 % |

PyMuPDF4LLM read 29,355 of the 30,000 PDFs; 595 of its 645 failures were time-outs. On the 25,306 PDFs from which every
reader got text it needed 576 MiB (median) and at most 1,763; the memory of the other readers stands under [The five
formats together](#the-five-formats-together).

Recall ↑ over all words of the PDFs together, by half of the [public files](#public-files):

| Reader | First half | Second half |
| --- | ---: | ---: |
| DocTwill `load()` | 98.1 % | 97.8 % |
| DocTwill `ingest()` | 98.0 % | 97.8 % |
| Tika | 97.6 % | 98.4 % |
| Tika, plain text | 97.6 % | 98.4 % |
| Xberg | 97.2 % | 97.8 % |
| MarkItDown | 77.5 % | 82.2 % |
| Docling † | 85.2 % | 88.0 % |
| PyMuPDF4LLM † | 61.2 % | 64.3 % |

The recall of `load()` on PDF minus that of each other reader, file by file, in points (below zero: `load()` gives fewer
words), with the 95 % interval, and on how many PDFs each gives more. PDF words are counted on 14,940 PDFs of the first
half and 11,411 of the second.

| Reader | All PDFs | First half | Second half | Second minus first | PDFs where `load()` gives more | PDFs where the other gives more |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Tika | −0.41 (−0.51 to −0.31) | −0.35 (−0.48 to −0.21) | −0.49 (−0.64 to −0.35) | −0.14 (−0.35 to +0.07) | 3,649 | 12,211 |
| Tika, plain text | −0.41 (−0.51 to −0.30) | −0.34 (−0.48 to −0.21) | −0.49 (−0.64 to −0.35) | −0.14 (−0.35 to +0.07) | 3,654 | 12,207 |
| Xberg | +0.43 (+0.31 to +0.55) | +0.44 (+0.27 to +0.60) | +0.42 (+0.26 to +0.59) | −0.02 (−0.24 to +0.22) | 8,419 | 7,046 |
| MarkItDown | +2.38 (+2.14 to +2.65) | +2.43 (+2.09 to +2.82) | +2.32 (+1.98 to +2.66) | −0.11 (−0.59 to +0.39) | 5,984 | 10,450 |
| Docling † | +5.19 (+4.96 to +5.41) | +5.23 (+4.93 to +5.54) | +5.14 (+4.80 to +5.47) | −0.09 (−0.57 to +0.36) | 16,276 | 2,994 |
| PyMuPDF4LLM † | +2.18 (+1.97 to +2.37) | +2.14 (+1.86 to +2.42) | +2.22 (+1.91 to +2.56) | +0.08 (−0.34 to +0.51) | 8,302 | 9,015 |

On the second half `load()` is not measurably worse against any other reader than on the first: every change between the
halves holds zero in its interval.

The layout of PDF pages stands under [Layout of PDF pages: olmOCR-bench](#layout-of-pdf-pages-olmocr-bench).

**Accuracy in PDF**, 803 questions, with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.8 % (77.0 % to 84.4 %) | 81.7 % (77.9 % to 85.2 %) | 94.1 % | 86.9 % | 93.6 % | 87.2 % |
| DocTwill `ingest()` | 81.6 % (77.9 % to 85.0 %) | 81.7 % (77.9 % to 85.2 %) | 93.4 % | 87.1 % | 92.8 % | 86.9 % |
| Tika | 80.1 % (76.0 % to 83.8 %) | 81.1 % (77.2 % to 84.6 %) | 93.2 % | 86.1 % | 93.3 % | 86.7 % |
| Tika, plain text | 80.4 % (76.8 % to 83.8 %) | 80.4 % (76.8 % to 83.8 %) | 93.5 % | 86.5 % | 92.0 % | 85.8 % |
| Xberg | 76.6 % (72.7 % to 80.3 %) | 77.2 % (73.6 % to 80.8 %) | 90.3 % | 82.9 % | 89.3 % | 82.8 % |
| MarkItDown | 77.6 % (73.7 % to 81.4 %) | 77.3 % (73.5 % to 81.1 %) | 93.1 % | 84.6 % | 91.7 % | 83.9 % |
| Docling † | 73.5 % (69.4 % to 77.4 %) | 73.8 % (70.1 % to 77.8 %) | 91.8 % | 81.6 % | 91.2 % | 81.6 % |
| PyMuPDF4LLM † | 77.8 % (73.9 % to 81.7 %) | 78.3 % (74.5 % to 82.2 %) | 93.0 % | 84.7 % | 92.1 % | 84.7 % |

Highest accuracy: DocTwill `ingest()` searching all files (81.6 %; the lead of 1.5 points may be chance), DocTwill
`load()` and DocTwill `ingest()` given the right file (81.7 %; the lead of 0.6 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg, MarkItDown, Docling and PyMuPDF4LLM;
against Tika the gap may be chance. Searching all files, `load()` is ahead of Xberg, MarkItDown, Docling and
PyMuPDF4LLM; against Tika the gap may be chance. Given the right file, `ingest()` is ahead of Xberg, MarkItDown, Docling
and PyMuPDF4LLM; against Tika the gap may be chance. Given the right file, `load()` is ahead of Xberg, MarkItDown,
Docling and PyMuPDF4LLM; against Tika the gap may be chance.

**Time in PDF**, the 25,306 PDFs from which every reader got text. Time was measured with 0.4.0. On the same files 0.5.0
takes 1.00 times as long with `load()` and 1.00 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **544** | **10.2** |
| DocTwill `ingest()` | 1.3× | 684 | 12.7 |
| Tika | 1.8× | 998 | 18.1 |
| Tika, plain text | 1.8× | 980 | 17.7 |
| Xberg | 3.1× | 1,666 | 22.9 |
| MarkItDown | 37× | 20,197 | 303.2 |
| Docling † | 534× | 290,132 | 3,255.0 |
| PyMuPDF4LLM † | 80× | 43,613 | 589.0 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,596 to 886.6 (1.80, 1.73 to 1.87); Tika's plain text 1,566 to 886.6 (1.77, 1.70 to 1.84); Xberg 3,066 to 875.5
(3.50, 3.31 to 3.73); MarkItDown 26,128 to 698.6 (37.4, 36.6 to 38.2); Docling 335,883 to 679.5 (494, 478 to 510);
PyMuPDF4LLM 45,884 to 580.8 (79.0, 77.3 to 80.6). Files that took more than 300 seconds are in no ratio: Docling on 242;
these numbers are not comparable ([why](#speed-and-memory)).

### Word

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together | Left out without a notice ↓ | Failed ↓, of 20,000 | No visible word ↓, of 19,818 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 99.96 % | 99.7 % | **99.8 %** | **99.6 %** | 99.95 % | **99.6 %** | **99.8 %** | 0.11 | **0** | **0** |
| DocTwill `ingest()` | 99.93 % | 98.6 % | 99.2 % | 97.9 % | 99.93 % | 98.5 % | 99.2 % | 0.38 | **0** | **0** |
| Tika | 99.94 % | 98.3 % | 98.9 % | 0.7 % | 99.93 % | 98.4 % | 99.2 % | 0.83 | **0** | **0** |
| Tika, plain text | **99.97 %** | 98.5 % | 99.0 % | no tables | **99.96 %** | 98.8 % | 99.4 % | 0.29 | **0** | **0** |
| Xberg | 98.0 % | **99.8 %** | 98.7 % | 0.1 % | 98.9 % | 97.6 % | 98.2 % | 4.23 | 76 | 23 |
| MarkItDown | 98.2 % | 99.6 % | 98.7 % | 1.0 % | 97.8 % | **99.6 %** | 98.7 % | 4.82 | 51 | 31 |
| Docling † | 97.8 % | 93.2 % | 94.0 % | 97.7 % | 97.9 % | 82.3 % | 89.4 % | 12.33 | 79 | 26 |

**Ahead of DocTwill beyond the measuring error:** precision, of `ingest()` Xberg by 1.22 points (1.10 to 1.36) and
MarkItDown by 1.09 (0.98 to 1.20). Recall, of `ingest()` Tika's plain text by 0.04 points (0.02 to 0.06).

Merged cells are counted on 2,417 Word files ([more](#merged-cells)). `load()` leads on merged cells; Docling's tables
as data come close (99.2 %). On the 90 [questions about merged cells](#questions-about-merged-cells) Tika's plain text
is ahead of `load()` beyond the measuring error, 75 right against 66 in the right file (not with each of the three
graders), 73 right against 63 over all files. Where the arrow signs that `ingest()` writes into the cell do not count,
the F1 of `ingest()` on merged cells is 77.8 %.

Every reader was given all 20,000 Word files among the public files. Words are counted on the 19,818 files in which a
person sees words; the others have none, or our reference program could not read them. Recall, file by file against
Tika: `load()` gives more on 1,759 files, Tika on 821, both the same on 17,238; `ingest()` gives more on 1,704 files,
Tika on 1,194, both the same on 16,920. Against its plain text: `load()` gives more on 462 files, the plain text on
1,565, both the same on 17,791; `ingest()` gives more on 451 files, the plain text on 1,917, both the same on 17,450.

Without our three rules that help DocTwill most, no number on words changes in Word.

**Accuracy in Word**, 627 questions, with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 95.5 % (93.7 % to 97.2 %) | 94.7 % (93.0 % to 96.4 %) | 97.4 % | 96.5 % | 96.0 % | 95.3 % |
| DocTwill `ingest()` | 95.9 % (94.2 % to 97.4 %) | 94.9 % (93.1 % to 96.5 %) | 97.6 % | 96.7 % | 96.3 % | 95.6 % |
| Tika | 94.7 % (92.9 % to 96.5 %) | 93.9 % (92.0 % to 95.8 %) | 96.1 % | 95.4 % | 95.3 % | 94.6 % |
| Tika, plain text | 95.5 % (93.8 % to 97.1 %) | 93.8 % (91.7 % to 95.7 %) | 96.9 % | 96.2 % | 95.6 % | 94.7 % |
| Xberg | 93.9 % (92.0 % to 95.7 %) | 93.8 % (91.8 % to 95.8 %) | 97.0 % | 95.5 % | 96.2 % | 95.0 % |
| MarkItDown | 94.9 % (92.9 % to 96.8 %) | 94.1 % (92.1 % to 96.0 %) | 98.0 % | 96.4 % | 96.6 % | 95.3 % |
| Docling † | 90.4 % (87.8 % to 92.9 %) | 89.8 % (87.2 % to 92.4 %) | 95.9 % | 93.1 % | 95.3 % | 92.4 % |

Highest accuracy: DocTwill `ingest()` searching all files (95.9 %; the lead of 1.0 points may be chance), DocTwill
`ingest()` given the right file (94.9 %; the lead of 0.8 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Docling; against Tika, Xberg and MarkItDown the
gap is not clear. Searching all files, `load()` is ahead of Docling; against Tika, Xberg and MarkItDown the gap is not
clear. Given the right file, `ingest()` is ahead of Docling; against Tika, Xberg and MarkItDown the gap may be chance.
Given the right file, `load()` is ahead of Docling; against Tika, Xberg and MarkItDown the gap may be chance.

**Time in Word**, the 19,730 files from which every reader got text. Time was measured with 0.4.0. On the same files
0.5.0 takes 1.01 times as long with `load()` and 1.00 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **102** | **2.5** |
| DocTwill `ingest()` | 1.6× | 166 | 3.8 |
| Tika | 2.9× | 292 | 7.3 |
| Tika, plain text | 2.8× | 288 | 7.2 |
| Xberg | 1.3× | 133 | 3.5 |
| MarkItDown | 54× | 5,524 | 102.6 |
| Docling † | 206× | 21,073 | 86.0 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 309.6 to 109.1 (2.84, 2.75 to 2.94); Tika's plain text 304.9 to 109.1 (2.79, 2.71 to 2.90); Xberg 135.9 to 106.3
(1.28, 1.25 to 1.31); MarkItDown 5,600 to 104.0 (53.9, 52.8 to 54.9); Docling 21,475 to 106.0 (203, 190 to 216). No
reader took more than 300 seconds for a file.

### PowerPoint

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together | Left out without a notice ↓ | Failed ↓, of 9,452 | No visible word ↓, of 9,189 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 99.7 % | 98.4 % | **98.8 %** | **99.99 %** | 99.6 % | 98.0 % | **98.8 %** | 0.43 | 7 | **0** |
| DocTwill `ingest()` | 99.0 % | 98.0 % | 98.3 % | 99.2 % | 98.8 % | 97.5 % | 98.2 % | 0.36 | 7 | **0** |
| Tika | 99.8 % | 95.1 % | 96.7 % | 0.8 % | 99.7 % | 91.4 % | 95.4 % | 1.33 | 7 | 5 |
| Tika, plain text | **99.86 %** | 95.3 % | 96.8 % | no tables | **99.8 %** | 91.7 % | 95.6 % | 0.91 | 7 | 5 |
| Xberg | 99.1 % | 98.6 % | 98.6 % | 0.5 % | 99.3 % | 97.8 % | 98.6 % | 3.21 | **5** | 9 |
| MarkItDown | 97.1 % | **98.9 %** | 97.4 % | 0.5 % | 97.4 % | **98.5 %** | 98.0 % | 14.44 | 34 | 36 |
| Docling † | 96.0 % | 98.8 % | 96.7 % | 98.7 % | 96.5 % | 97.7 % | 97.1 % | 20.24 | 35 | 34 |

**Ahead of DocTwill beyond the measuring error:** precision, of `load()` MarkItDown by 0.51 points (0.28 to 0.74); of
`ingest()` MarkItDown by 0.87 points (0.63 to 1.12) and Docling by 0.77 (0.54 to 1.02). Recall, of `load()` Tika's plain
text by 0.14 points (0.07 to 0.21); of `ingest()` Tika's plain text by 0.85 points (0.72 to 0.99) and Tika by 0.78 (0.65
to 0.91). Accuracy, of `load()` Tika by 4.2 points (1.9 to 6.4) over all files and by 3.7 (1.7 to 5.9) in the right
file. No clear lead: Docling has a higher mean precision than `load()`, by 0.41 points (0.18 to 0.64), but `load()` is
better on more files (1,443 against 1,180); Xberg has a higher mean precision than `ingest()`, by 0.55 points (0.34 to
0.78), but is not better on more files in each half of them; Xberg has a higher mean F1 than `ingest()`, by 0.39 points
(0.18 to 0.60), but `ingest()` is better on more files (2,459 against 2,225).

**Without our three rules that help DocTwill most, these stand higher as well:** recall, all words together, Xberg (99.3
%) above `load()` (99.2 %); F1, all words together, Xberg (98.6 %) above `load()` (98.6 %); F1, all words together,
MarkItDown (98.0 %) above `ingest()` (97.9 %).

Merged cells are counted on 505 PowerPoint files ([more](#merged-cells)). `load()` leads on merged cells. On the 90
[questions about merged cells](#questions-about-merged-cells) Tika's plain text is ahead of `load()` beyond the
measuring error, 75 right against 66 in the right file (not with each of the three graders), 73 right against 63 over
all files. Where the arrow signs that `ingest()` writes into the cell do not count, the F1 of `ingest()` on merged cells
is 90.8 %.

Every reader was given all 9,452 PowerPoint files among the public files. Words are counted on the 9,189 files in which
a person sees words; almost all the others have none. Recall, file by file against Tika: `load()` gives more on 173
files, Tika on 841, both the same on 8,175; `ingest()` gives more on 129 files, Tika on 1,755, both the same on 7,305.
Against its plain text: `load()` gives more on 121 files, the plain text on 1,216, both the same on 7,852; `ingest()`
gives more on 84 files, the plain text on 2,070, both the same on 7,035. By another reference, the plain text of the
files, Docling leads on precision (96.5 % against MarkItDown's 89.9 %).

**PowerPoint without our three rules that help DocTwill most:**

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 99.6 % | 98.4 % | **98.8 %** | 99.2 % | 98.0 % | **98.6 %** |
| DocTwill `ingest()` | 98.9 % | 98.0 % | 98.2 % | 98.4 % | 97.5 % | 97.9 % |
| Tika | 99.8 % | 95.1 % | 96.7 % | 99.7 % | 91.5 % | 95.4 % |
| Tika, plain text | **99.86 %** | 95.3 % | 96.8 % | **99.8 %** | 91.7 % | 95.6 % |
| Xberg | 99.1 % | 98.6 % | 98.6 % | 99.3 % | 97.8 % | **98.6 %** |
| MarkItDown | 97.1 % | **98.9 %** | 97.4 % | 97.4 % | **98.6 %** | 98.0 % |
| Docling † | 96.0 % | 98.8 % | 96.7 % | 96.5 % | 97.7 % | 97.1 % |

**Accuracy in PowerPoint**, 671 questions, with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 87.9 % (84.9 % to 90.8 %) | 88.5 % (85.5 % to 91.2 %) | 96.4 % | 92.0 % | 96.1 % | 92.2 % |
| DocTwill `ingest()` | 92.0 % (89.2 % to 94.4 %) | 92.5 % (90.0 % to 94.8 %) | 97.2 % | 94.5 % | 97.8 % | 95.1 % |
| Tika | 92.1 % (89.6 % to 94.5 %) | 92.3 % (89.8 % to 94.6 %) | 96.7 % | 94.4 % | 96.3 % | 94.2 % |
| Tika, plain text | 91.8 % (89.4 % to 94.1 %) | 92.0 % (89.5 % to 94.2 %) | 96.0 % | 93.8 % | 96.1 % | 94.0 % |
| Xberg | 87.0 % (83.9 % to 90.0 %) | 87.3 % (84.0 % to 90.3 %) | 95.1 % | 90.9 % | 95.3 % | 91.1 % |
| MarkItDown | 90.6 % (87.7 % to 93.2 %) | 90.9 % (88.0 % to 93.4 %) | 96.5 % | 93.5 % | 96.7 % | 93.7 % |
| Docling † | 86.3 % (83.0 % to 89.3 %) | 86.3 % (83.2 % to 89.2 %) | 95.9 % | 90.8 % | 95.4 % | 90.6 % |

Highest accuracy: Tika searching all files (92.1 %; the lead of 0.1 points may be chance), DocTwill `ingest()` given the
right file (92.5 %; the lead of 0.3 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg and Docling; against Tika and MarkItDown
the gap may be chance. Searching all files, `load()` is behind Tika; against Xberg, MarkItDown and Docling the gap is
not clear. Given the right file, `ingest()` is ahead of Xberg and Docling; against Tika and MarkItDown the gap is not
clear. Given the right file, `load()` is behind Tika; against Xberg, MarkItDown and Docling the gap is not clear.

**Time in PowerPoint**, the 9,114 files from which every reader got text. Time was measured with 0.4.0. On the same
files 0.5.0 takes 1.01 times as long with `load()` and 1.00 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | 1.0× | 62 | 4.3 |
| DocTwill `ingest()` | 1.8× | 113 | 7.2 |
| Tika | 6.9× | 428 | 21.2 |
| Tika, plain text | 6.7× | 417 | 21.0 |
| Xberg | **0.9×** | **58** | **4.0** |
| MarkItDown | 12× | 769 | 39.6 |
| Docling † | 322× | 20,043 | 528.5 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 431.8 to 62.1 (6.95, 6.52 to 7.51); Tika's plain text 419.8 to 62.1 (6.76, 6.36 to 7.28); Xberg 58.5 to 62.8 (0.93,
0.90 to 0.97); MarkItDown 772.7 to 62.7 (12.3, 11.5 to 13.2); Docling 20,062 to 62.7 (320, 304 to 337). No reader took
more than 300 seconds for a file.

### Excel

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together | Left out without a notice ↓ | Failed ↓, of 15,000 | No visible word ↓, of 14,892 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **98.5 %** | **98.8 %** | **99.2 %** | 99.5 % | **99.6 %** | **99.6 %** | <0.01 | **2** | **0** |
| DocTwill `ingest()` | **99.5 %** | 93.7 % | 95.9 % | 82.6 % | **99.7 %** | 98.7 % | 99.2 % | 0.07 | **2** | **0** |
| Tika | 99.3 % | 93.3 % | 94.8 % | 2.3 % | 97.4 % | 95.0 % | 96.2 % | 2.29 | 5 | 4 |
| Tika, plain text | 99.3 % | 93.3 % | 94.8 % | no tables | 97.4 % | 95.0 % | 96.2 % | 0.08 | 5 | 4 |
| Xberg | 92.6 % | 91.5 % | 90.0 % | 2.1 % | 22.0 % | 88.1 % | 35.2 % | 1.35 | 29 | 26 |
| MarkItDown | 92.6 % | 69.6 % | 75.2 % | 2.1 % | 31.0 % | 74.7 % | 43.8 % | 15.58 | 349 | 338 |
| Docling † | 94.3 % | 75.4 % | 79.0 % | 94.7 % | 51.2 % | 83.8 % | 63.6 % | 17.35 | 295 | 282 |

Merged cells are counted on 4,577 Excel workbooks ([more](#merged-cells)). `load()` leads on merged cells, `ingest()` is
behind Docling. On the 90 [questions about merged cells](#questions-about-merged-cells) Tika's plain text is ahead of
`load()` beyond the measuring error, 75 right against 66 in the right file (not with each of the three graders), 73
right against 63 over all files. Where the arrow signs that `ingest()` writes into the cell do not count, the F1 of
`ingest()` on merged cells is 76.2 %.

Every reader was given all 15,000 Excel workbooks among the public files. Words are counted on the 14,892 workbooks for
which our reference, what LibreOffice shows, holds words. Recall, file by file against Tika: `load()` gives more on 822
files, Tika on 741, both the same on 13,329; `ingest()` gives more on 928 files, Tika on 942, both the same on 13,022.
Against its plain text: `load()` gives more on 793 files, the plain text on 978, both the same on 13,121; `ingest()`
gives more on 890 files, the plain text on 1,158, both the same on 12,844. On recall, `load()` has the higher mean, but
no clear lead: Tika's plain text gives more of the words on more files (978 to 793). By another reference, which takes
only the cells with text on the visible sheets and no numbers, Tika's plain text leads on recall (99.92 % against
`load()`'s 98.2 % and `ingest()`'s 98.3 %).

Without our three rules that help DocTwill most, no number on words changes in Excel.

Values count the way the sheet shows them, so 12.5 % and not 0.125. Over all words together, a few very large workbooks
decide the result. Xberg, MarkItDown and Docling cut the largest short or do not read them, and give 22.0 %, 31.0 % and
51.2 % of all Excel words, `load()` 99.5 % and Tika 97.4 %.

**Accuracy in Excel**, 700 questions, with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 81.0 % (77.6 % to 84.3 %) | 83.6 % (80.4 % to 86.6 %) | 91.9 % | 86.1 % | 90.7 % | 87.0 % |
| DocTwill `ingest()` | 86.4 % (83.5 % to 89.0 %) | 87.6 % (84.9 % to 90.1 %) | 93.7 % | 89.9 % | 93.4 % | 90.4 % |
| Tika | 84.0 % (80.7 % to 87.1 %) | 86.7 % (83.9 % to 89.5 %) | 92.9 % | 88.2 % | 91.6 % | 89.1 % |
| Tika, plain text | 83.4 % (80.0 % to 86.6 %) | 84.9 % (81.8 % to 87.7 %) | 91.7 % | 87.4 % | 89.7 % | 87.2 % |
| Xberg | 81.1 % (77.9 % to 84.4 %) | 84.7 % (81.7 % to 87.8 %) | 93.0 % | 86.7 % | 92.5 % | 88.4 % |
| MarkItDown | 77.1 % (73.4 % to 81.1 %) | 81.0 % (77.5 % to 84.6 %) | 91.2 % | 83.6 % | 90.1 % | 85.3 % |
| Docling † | 66.9 % (62.6 % to 71.4 %) | 70.1 % (66.0 % to 74.4 %) | 90.2 % | 76.8 % | 91.4 % | 79.4 % |

Highest accuracy: DocTwill `ingest()` searching all files (86.4 %; the lead of 2.4 points may be chance), DocTwill
`ingest()` given the right file (87.6 %; the lead of 0.9 points may be chance).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg, MarkItDown and Docling; against Tika the
gap may be chance. Searching all files, `load()` is ahead of Docling; against Tika, Xberg and MarkItDown the gap is not
clear. Given the right file, `ingest()` is ahead of MarkItDown and Docling; against Tika and Xberg the gap is not clear.
Given the right file, `load()` is ahead of Docling; against Tika, Xberg and MarkItDown the gap is not clear.

**Time in Excel**, the 14,543 workbooks from which every reader got text. Time was measured with 0.4.0. On the same
files 0.5.0 takes 1.01 times as long with `load()` and 1.02 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **128** | **1.3** |
| DocTwill `ingest()` | 2.4× | 303 | 2.7 |
| Tika | 4.9× | 630 | 5.7 |
| Tika, plain text | 4.0× | 515 | 5.1 |
| Xberg | 4.8× | 614 | 5.0 |
| MarkItDown | 76× | 9,805 | 46.5 |
| Docling † | 79× | 10,173 | 31.8 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,429 to 325.7 (4.39, 4.06 to 4.71); Tika's plain text 1,139 to 325.7 (3.50, 3.23 to 3.77); Xberg 917.0 to 330.6
(2.77, 2.54 to 3.03); MarkItDown 10,016 to 131.4 (76.2, 72.9 to 79.6); Docling 12,903 to 179.7 (71.8, 67.2 to 76.7). No
reader took more than 300 seconds for a file.

### Excel with macros

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑ | Recall ↑, all words together | Precision ↑, all words together | F1 ↑, all words together | Left out without a notice ↓ | Failed ↓, of 7,400 | No visible word ↓, of 6,957 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **95.6 %** | **96.5 %** | **99.3 %** | 97.8 % | **97.4 %** | **97.6 %** | 0.01 | **0** | **2** |
| DocTwill `ingest()` | **98.5 %** | 85.1 % | 90.1 % | 77.9 % | **98.1 %** | 94.6 % | 96.3 % | 0.10 | **0** | **2** |
| Tika | 98.2 % | 66.3 % | 72.1 % | 0.7 % | 76.2 % | 50.7 % | 60.9 % | 3.49 | 2 | 10 |
| Tika, plain text | 98.2 % | 66.5 % | 72.2 % | no tables | 76.2 % | 50.4 % | 60.6 % | 0.06 | 2 | 10 |
| Xberg | 89.7 % | 66.7 % | 68.6 % | 0.2 % | 28.4 % | 55.3 % | 37.5 % | 8.54 | 40 | 41 |
| MarkItDown | 88.7 % | 35.6 % | 43.2 % | 0.2 % | 29.8 % | 26.9 % | 28.3 % | 45.69 | 406 | 346 |
| Docling † | 93.2 % | 55.7 % | 62.3 % | 93.9 % | 52.4 % | 43.1 % | 47.3 % | 269.68 | 185 | 169 |

Merged cells are counted on 3,345 Excel workbooks with macros ([more](#merged-cells)). `load()` leads on merged cells,
`ingest()` is behind Docling. On the 90 [questions about merged cells](#questions-about-merged-cells) Tika's plain text
is ahead of `load()` beyond the measuring error, 75 right against 66 in the right file (not with each of the three
graders), 73 right against 63 over all files. Where the arrow signs that `ingest()` writes into the cell do not count,
the F1 of `ingest()` on merged cells is 70.1 %.

Every reader was given all 7,400 Excel workbooks with macros among the public files. Words are counted on the 6,957
workbooks for which our reference, what LibreOffice shows, holds words; for 277 there is none. Recall, file by file
against Tika: `load()` gives more on 794 files, Tika on 960, both the same on 5,203; `ingest()` gives more on 977 files,
Tika on 945, both the same on 5,035. Against its plain text: `load()` gives more on 751 files, the plain text on 1,125,
both the same on 5,081; `ingest()` gives more on 918 files, the plain text on 1,117, both the same on 4,922. On recall,
`ingest()` has the higher mean, but no clear lead: Tika's plain text gives more of the words on more files (1,117 to
918). By another reference, which takes only the cells with text on the visible sheets and no numbers, Tika's plain text
leads on recall (99.7 % against `load()`'s 97.1 % and `ingest()`'s 97.1 %).

Without our three rules that help DocTwill most, no number on words changes in Excel with macros.

**Accuracy in Excel with macros**, 824 questions, with its 95 % interval, and precision and F1 of the answers:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Precision ↑, all files | F1 ↑, all files | Precision ↑, right file | F1 ↑, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 75.5 % (71.5 % to 79.4 %) | 83.0 % (79.8 % to 86.2 %) | 91.5 % | 82.7 % | 92.9 % | 87.7 % |
| DocTwill `ingest()` | 80.2 % (76.3 % to 84.0 %) | 85.1 % (82.1 % to 87.8 %) | 91.6 % | 85.5 % | 92.1 % | 88.5 % |
| Tika | 77.5 % (73.6 % to 81.2 %) | 83.4 % (80.3 % to 86.4 %) | 89.5 % | 83.1 % | 92.0 % | 87.5 % |
| Tika, plain text | 78.5 % (74.7 % to 82.1 %) | 82.4 % (78.9 % to 85.6 %) | 91.1 % | 84.4 % | 92.1 % | 87.0 % |
| Xberg | 70.8 % (66.5 % to 75.0 %) | 74.3 % (70.5 % to 78.1 %) | 88.2 % | 78.5 % | 89.0 % | 81.0 % |
| MarkItDown | 63.5 % (58.9 % to 68.1 %) | 71.1 % (67.0 % to 75.4 %) | 88.2 % | 73.8 % | 89.6 % | 79.3 % |
| Docling † | 62.7 % (58.5 % to 67.0 %) | 66.3 % (62.4 % to 70.2 %) | 88.4 % | 73.4 % | 89.4 % | 76.1 % |

Highest accuracy: DocTwill `ingest()` searching all files (80.2 %; the lead of 2.7 points may be chance), DocTwill
`ingest()` given the right file (85.1 %; the lead of 1.7 points may be chance). The questions on formulas and macros are
a block of their own, under [Formulas and macros of XLSM workbooks](#formulas-and-macros-of-xlsm-workbooks).

*Ahead* and *behind* mean: beyond the measuring error with each of the three graders, and ahead of Tika: of both its
Markdown and its plain text. Searching all files, `ingest()` is ahead of Xberg, MarkItDown and Docling; against Tika the
gap may be chance. Searching all files, `load()` is ahead of Xberg, MarkItDown and Docling; against Tika the gap may be
chance. Given the right file, `ingest()` is ahead of MarkItDown and Docling; against Tika and Xberg the gap is not
clear. Given the right file, `load()` is ahead of Xberg, MarkItDown and Docling; against Tika the gap may be chance.

**Time in Excel with macros**, the 6,643 workbooks from which every reader got text. Time was measured with 0.4.0. On
the same files 0.5.0 takes 1.06 times as long with `load()` and 0.98 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **103** | **5.4** |
| DocTwill `ingest()` | 4.8× | 495 | 19.3 |
| Tika | 5.4× | 555 | 25.1 |
| Tika, plain text | 4.5× | 467 | 22.2 |
| Xberg | 5.5× | 562 | 28.4 |
| MarkItDown | 98× | 10,100 | 405.2 |
| Docling † | 92× | 9,428 | 327.5 |

On the files that both read, seconds of the other reader to seconds of `load()`, and their ratio with its 95 % interval:
Tika 1,325 to 195.6 (6.77, 6.29 to 7.34); Tika's plain text 1,085 to 195.6 (5.55, 5.19 to 5.97); Xberg 880.0 to 218.0
(4.04, 3.81 to 4.29); MarkItDown 10,540 to 107.1 (98.4, 93.2 to 104); Docling 15,274 to 157.8 (96.8, 91.8 to 102). No
reader took more than 300 seconds for a file. Other than in the table, which leaves out the files that another reader
did not read, `ingest()` takes less time than Tika's plain text on the 7,310 workbooks that both read (766.6 s to 1,085
s).

### Merged cells

**Where DocTwill is behind:** `ingest()` is behind Docling on Excel and Excel with macros; on PDF Docling keeps the
most, but not surely more than DocTwill. On the 90 [questions about merged cells](#questions-about-merged-cells) Tika's
plain text is ahead of `load()` beyond the measuring error, 75 right against 66 in the right file (not with each of the
three graders), 73 right against 63 over all files.

A heading can span several columns of a table, and a label several rows. Can one still tell from a reader's output which
values belong to it? For each column under such a heading the test takes the first value below it, for each row beside
such a label the first value to its right, and counts how many of these pairs the output still ties together: by a span,
by the text repeated in the cells that it covers (in a passage also in the line right above the row) or an arrow sign
there that points to it, or by a joined name such as `2023 / Revenue` or `2023 Revenue`; in Office files only `ingest()`
writes the second. A cell in which a reader ran several columns together keeps nothing. The text once with empty cells
after it does not count, since an empty cell looks the same. The first column and the first row are left out, because
there every reader writes the text, and so is a title over the whole table. For `ingest()` one passage has to show the
tie. The output is what one hands to a language model: Markdown. Of Tika its XHTML was counted as well, and its row has,
for each format, the form that keeps more; its plain text holds no tables.

This test is not blind: merged cells have been a goal of DocTwill from the beginning, and a
[study](../benchmarks/engines/merged/README.md) of our own and about half of the public files were used in its
development ([rule 15](../benchmarks/claims/CONDITIONS-040.md)). The test looks at places, not at meaning: a merged cell
among the values counts like a heading, and so does a title whose merge stops before the table does. The PDFs hold one
table each, all from scientific papers, so finding a table on a full page is not tested, and we do not know whether the
models of Docling and PyMuPDF4LLM were trained on them.

Tika keeps few merged cells in Office files: its XHTML 0.6 %, 0.7 %, 2.0 % and 0.4 % in Word, PowerPoint, Excel and
Excel with macros, its Markdown the same, but 0.3 % in Excel with macros. Its XHTML does not say how far a cell reaches:
in 1,200 files with merged cells it has not one `colspan` or `rowspan`. Its Markdown writes a table whose cells hold
paragraphs as empty cells, with the texts below it: in 910 of the 11,026 public Word files with a table at least one
table is empty there, and some of these may be empty in the file, too. That is repaired in its code since 11 December
2026 and in no release yet ([TIKA-5107](https://issues.apache.org/jira/browse/TIKA-5107)).

As a control, LibreOffice wrote 800 of these files, 200 of each Office format, as HTML, and the same program read them:
23,620 of 23,894 pairs were kept, in the 788 files that it could write. LibreOffice leaves out hidden columns but counts
them in its spans, computes formulas anew and writes some rows too short; with nothing hidden, 50 lost pairs remain.

- **Recall:** the share of the pairs that the output keeps. **Precision:** the share of right ones among the pairs that
  it ties together; the wrong ones that we know are those next to a merged cell, and a file in which it ties no pair has
  none. **F1:** one number for both, counted for each file, as in the tables above. All are averages over the files. A
  file that a reader did not finish counts as nothing kept. Here, too, shares from 99.85 % on and below 0.05 % have two
  decimals.
- **Arrow signs:** where `ingest()` does not repeat a long text in a covered cell, it writes `←` or `↑` into the cell. A
  cell with nothing but such a sign is read as the text of the nearest filled cell to its left or above it, in the same
  table and the same passage. That helps DocTwill, and no other reader that we know writes such a sign. So `ingest()`
  has a second row, in which such a sign counts like any other; that row takes no part in the bold values. The arrows in
  the heads of the tables are something else.
- **F1, second half:** the same on the second half of the [public files](#public-files).
- **Across columns, down rows, both ways:** the same for headings that span columns, for labels that span rows and for
  cells that span both.
- **Minus the best other reader:** both calls of DocTwill, with the 95 % interval. By the rule DocTwill leads only where
  this interval lies above 0 over all files and in each half of them (SciTSR has no halves), also with the lines above a
  table counted, and by recall and F1 alike. We do not call it a lead either where the structured tables of another
  reader keep as much as that call does in the column, or more.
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
PDFs of the other columns cannot be used, since a PDF does not say which cells are merged. Tika writes these PDFs as
lines of text, without tables, so it can neither keep a pair there nor make a false one. In other PDF files its Markdown
does write tables with merged cells: in 482 of 29,957 public ones; how right they are, nobody has counted.

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | 95 % interval of F1 | Across columns ↑ | Down rows ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.0 % | **98.9 %** | 86.9 % | 83.9 to 89.6 | 84.8 % | **87.6 %** | 1.2 % |
| DocTwill `ingest()` | 86.2 % | 98.6 % | 87.0 % | 84.1 to 89.6 | 84.9 % | **87.6 %** | 1.2 % |
| DocTwill `ingest()`, arrow signs not counted | 83.0 % | 98.6 % | 84.0 % | 80.8 to 86.9 | 80.8 % | 87.6 % | 1.2 % |
| Tika | 0.0 % | no pair | 0.0 % | 0.0 to 0.0 | 0.0 % | 0.0 % | **0.0 %** |
| Xberg | 14.3 % | 95.3 % | 15.6 % | 12.7 to 18.6 | 16.5 % | 4.9 % | 0.7 % |
| MarkItDown | 10.5 % | 88.3 % | 12.1 % | 9.7 to 14.6 | 12.5 % | 1.3 % | 1.4 % |
| Docling † | **86.5 %** | 98.7 % | **87.7 %** | 85.0 to 90.2 | **88.3 %** | 78.2 % | 1.5 % |
| PyMuPDF4LLM † | 5.4 % | 87.5 % | 6.2 % | 4.6 to 8.0 | 2.5 % | 13.8 % | 0.5 % |

PyMuPDF4LLM and Xberg mark merged cells of a PDF only when asked for tables as HTML or as data; then their F1 is 53.5 %
and 34.8 %.

| Reader | Recall ↑, empty cells filled | False pairs ↓, empty cells filled | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.9 % | 1.5 % | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 87.2 % | 2.0 % | **100.0 %** | not counted |
| DocTwill `ingest()`, arrow signs not counted | 84.1 % | 1.8 % | 74.0 % | not counted |
| Tika | 0.0 % | **0.0 %** | 0.0 % | 0.0 % |
| Xberg | 39.1 % | 5.2 % | 3.2 % | 0.0 % |
| MarkItDown | 17.6 % | 4.1 % | 1.3 % | 0.0 % |
| Docling † | **87.8 %** | 2.5 % | 31.3 % | 0.0 % |
| PyMuPDF4LLM † | 9.6 % | 4.4 % | 8.5 % | 0.0 % |

| Minus the best other reader, points; above 0 is better for DocTwill | All tables |
| --- | ---: |
| DocTwill `load()`, recall | −0.5 (−3.9 to +3.0) |
| DocTwill `ingest()`, recall | −0.3 (−3.8 to +3.1) |
| DocTwill `ingest()`, arrow signs not counted, recall | −3.5 (−7.1 to +0.1) |
| DocTwill `load()`, F1 | −0.8 (−4.3 to +2.6) |
| DocTwill `ingest()`, F1 | −0.7 (−4.1 to +2.7) |
| DocTwill `ingest()`, arrow signs not counted, F1 | −3.7 (−7.4 to −0.1) |
| DocTwill `load()`, recall, lines above a table counted | +2.4 (−0.5 to +5.5) |
| DocTwill `ingest()`, recall, lines above a table counted | +2.9 (−0.1 to +6.0) |
| DocTwill `ingest()`, arrow signs not counted, recall, lines above a table counted | −0.2 (−3.5 to +3.1) |
| DocTwill `load()`, F1, lines above a table counted | +1.4 (−1.6 to +4.5) |
| DocTwill `ingest()`, F1, lines above a table counted | +1.9 (−1.1 to +4.9) |
| DocTwill `ingest()`, arrow signs not counted, F1, lines above a table counted | −1.1 (−4.5 to +2.2) |

The best other reader is Docling: neither call is surely ahead or surely behind. With the lines above a table counted,
`load()` keeps 89.3 %, `ingest()` 89.8 % (86.7 % where the arrow signs do not count) and Docling 86.9 %. All readers by
recall: Docling, DocTwill `ingest()`, DocTwill `load()`, Xberg, MarkItDown, PyMuPDF4LLM, Tika; with empty cells filled:
the same order.

| Structured tables | Recall ↑ | Precision ↑ | F1 ↑ | False pairs ↓ | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **85.7 %** | **98.8 %** | 86.5 % | 1.2 % | **100.0 %** | **100.0 %** |
| Xberg | 33.4 % | 97.2 % | 34.8 % | 1.4 % | 29.1 % | 0.0 % |
| Docling † | 85.2 % | 98.6 % | **86.6 %** | 1.6 % | 30.3 % | 0.0 % |
| PyMuPDF4LLM † | 50.6 % | 97.9 % | 53.5 % | **0.9 %** | 61.4 % | 49.0 % |

**Merged cells in Word**: 2,417 of the 20,000 public Word files, from 933 makers, with 53,867 pairs in 8,046 tables: all
in which our program found such a pair. Our program cannot read the XML of 36 more files; they are left out for every
reader, and we do not know how many of them have such a pair.

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | 95 % interval of F1 | F1 ↑, second half | Across columns ↑ | Down rows ↑ | Both ways ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | **99.87 %** | **99.6 %** | 99.4 to 99.8 | **99.5 %** | **99.7 %** | **99.4 %** | **99.96 %** | **0.1 %** |
| DocTwill `ingest()` | 97.6 % | 99.8 % | 97.9 % | 97.1 to 98.5 | 98.1 % | 96.7 % | 99.3 % | 98.1 % | **0.1 %** |
| DocTwill `ingest()`, arrow signs not counted | 75.2 % | 99.8 % | 77.8 % | 73.1 to 81.8 | 79.4 % | 64.7 % | 95.5 % | 84.9 % | 0.1 % |
| Tika | 0.6 % | 9.2 % | 0.7 % | 0.4 to 1.2 | 0.7 % | 1.1 % | 0.02 % | 0.2 % | 3.1 % |
| Xberg | 0.1 % | 26.4 % | 0.1 % | 0.01 to 0.3 | 0.2 % | 0.01 % | 0.3 % | 0.1 % | **0.1 %** |
| MarkItDown | 1.0 % | 9.6 % | 1.0 % | 0.6 to 1.4 | 0.9 % | 0.5 % | 1.7 % | 0.8 % | 3.8 % |
| Docling † | 97.6 % | 99.8 % | 97.7 % | 96.4 to 98.6 | 97.6 % | 97.5 % | 97.3 % | 98.4 % | **0.1 %** |

| Reader | Recall ↑, empty cells filled | False pairs ↓, empty cells filled | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.6 %** | **0.1 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 97.7 % | 4.7 % | **100.0 %** | not counted |
| DocTwill `ingest()`, arrow signs not counted | 75.4 % | 1.9 % | 74.0 % | not counted |
| Tika | 75.5 % | 9.8 % | 3.0 % | 0.0 % |
| Xberg | 97.5 % | 5.7 % | 0.0 % | 0.0 % |
| MarkItDown | 48.3 % | 10.0 % | 1.2 % | 0.0 % |
| Docling † | 97.6 % | 5.4 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points; above 0 is better for DocTwill | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()`, recall | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()`, recall | −0.1 (−1.3 to +1.2) | −0.4 (−2.0 to +1.4) | +0.2 (−1.0 to +1.5) |
| DocTwill `ingest()`, arrow signs not counted, recall | −22.5 (−27.5 to −18.5) | −24.3 (−30.0 to −19.5) | −20.7 (−25.2 to −16.7) |
| DocTwill `load()`, F1 | +1.9 (+1.0 to +3.1) | +1.9 (+0.8 to +3.5) | +1.9 (+1.0 to +3.1) |
| DocTwill `ingest()`, F1 | +0.2 (−1.0 to +1.5) | −0.1 (−1.7 to +1.6) | +0.5 (−0.7 to +1.8) |
| DocTwill `ingest()`, arrow signs not counted, F1 | −19.8 (−24.7 to −15.9) | −21.6 (−27.0 to −16.9) | −18.2 (−22.6 to −14.3) |
| DocTwill `load()`, recall, lines above a table counted | +2.0 (+1.0 to +3.2) | +2.0 (+0.8 to +3.6) | +2.0 (+1.0 to +3.1) |
| DocTwill `ingest()`, recall, lines above a table counted | +0.0 (−1.2 to +1.3) | −0.3 (−1.9 to +1.4) | +0.3 (−0.9 to +1.6) |
| DocTwill `ingest()`, arrow signs not counted, recall, lines above a table counted | −22.1 (−27.1 to −18.1) | −24.0 (−29.5 to −19.2) | −20.4 (−24.9 to −16.5) |
| DocTwill `load()`, F1, lines above a table counted | +1.9 (+1.0 to +3.1) | +1.9 (+0.7 to +3.5) | +1.9 (+0.9 to +3.0) |
| DocTwill `ingest()`, F1, lines above a table counted | +0.2 (−0.9 to +1.5) | −0.1 (−1.6 to +1.6) | +0.4 (−0.7 to +1.7) |
| DocTwill `ingest()`, arrow signs not counted, F1, lines above a table counted | −19.6 (−24.4 to −15.6) | −21.2 (−26.6 to −16.6) | −18.0 (−22.3 to −14.1) |

The best other reader is Docling: `load()` leads; `ingest()` is neither surely ahead nor surely behind. Docling's tables
as data keep 99.1 %, too close to `load()` to call a difference (+0.5 points, −0.2 to +1.5); DocTwill's own tables as
data keep 99.96 %. With the lines above a table counted, `load()` keeps 99.6 %, `ingest()` 97.7 % (75.5 % where the
arrow signs do not count) and Docling 97.6 %. All readers by recall: DocTwill `load()`, DocTwill `ingest()` = Docling,
MarkItDown, Tika, Xberg; with empty cells filled: DocTwill `load()`, DocTwill `ingest()`, Docling, Xberg, Tika,
MarkItDown. Xberg did not finish 11 of these files, MarkItDown 15 and Docling 17.

| Structured tables | Recall ↑ | Precision ↑ | F1 ↑ | False pairs ↓ | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | 99.95 % | **99.93 %** | 0.03 % | **100.0 %** | **100.0 %** |
| Xberg | 0.1 % | 26.4 % | 0.1 % | 0.1 % | 0.0 % | 0.0 % |
| Docling † | 99.1 % | **100.0 %** | 99.2 % | **0.0 %** | **100.0 %** | **100.0 %** |

**Merged cells in PowerPoint**: 505 of the 9,452 public PowerPoint files, from 273 makers, with 5,773 pairs in 1,171
tables: all in which our program found such a pair. Tables that lie wholly beside their slide are left out for every
reader, since nobody sees them. Our program cannot read the XML of 2 more files; they are left out for every reader, and
we do not know how many of them have such a pair.

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | 95 % interval of F1 | F1 ↑, second half | Across columns ↑ | Down rows ↑ | Both ways ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | 99.98 % | **99.99 %** | 99.96 to 100.0 | **99.98 %** | **99.99 %** | **100.0 %** | **100.0 %** | 0.01 % |
| DocTwill `ingest()` | 99.1 % | 99.8 % | 99.2 % | 98.4 to 99.7 | 98.8 % | 98.6 % | 99.98 % | **100.0 %** | 0.1 % |
| DocTwill `ingest()`, arrow signs not counted | 89.6 % | 99.7 % | 90.8 % | 87.8 to 93.4 | 91.2 % | 85.4 % | 97.0 % | 94.7 % | 0.1 % |
| Tika | 0.7 % | 83.3 % | 0.8 % | 0.1 to 1.8 | 0.01 % | 0.7 % | 0.5 % | 0.0 % | 0.03 % |
| Xberg | 0.4 % | **100.0 %** | 0.5 % | 0.02 to 1.0 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| MarkItDown | 0.4 % | **100.0 %** | 0.5 % | 0.1 to 1.1 | 0.01 % | 0.3 % | 0.5 % | 0.0 % | **0.0 %** |
| Docling † | 98.6 % | 99.98 % | 98.7 % | 97.6 to 99.6 | 99.4 % | 98.1 % | 98.7 % | **100.0 %** | 0.01 % |

| Reader | Recall ↑, empty cells filled | False pairs ↓, empty cells filled | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | **0.4 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 99.1 % | 4.3 % | **100.0 %** | not counted |
| DocTwill `ingest()`, arrow signs not counted | 89.8 % | 1.6 % | 74.0 % | not counted |
| Tika | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| Xberg | 99.8 % | 6.4 % | 0.0 % | 0.0 % |
| MarkItDown | 97.8 % | 6.4 % | 0.0 % | 0.0 % |
| Docling † | 98.6 % | 6.0 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points; above 0 is better for DocTwill | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()`, recall | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()`, recall | +0.5 (−0.7 to +1.9) | +1.9 (+0.1 to +4.3) | −0.7 (−2.4 to +0.7) |
| DocTwill `ingest()`, arrow signs not counted, recall | −9.0 (−12.4 to −6.0) | −8.5 (−13.2 to −4.1) | −9.4 (−13.3 to −6.0) |
| DocTwill `load()`, F1 | +1.3 (+0.4 to +2.4) | +2.0 (+0.4 to +4.3) | +0.6 (+0.1 to +1.4) |
| DocTwill `ingest()`, F1 | +0.4 (−0.8 to +1.7) | +1.6 (−0.2 to +3.9) | −0.6 (−2.1 to +0.7) |
| DocTwill `ingest()`, arrow signs not counted, F1 | −7.9 (−11.1 to −5.2) | −7.6 (−12.0 to −3.5) | −8.2 (−11.9 to −5.2) |
| DocTwill `load()`, recall, lines above a table counted | +1.4 (+0.5 to +2.6) | +2.2 (+0.5 to +4.6) | +0.7 (+0.1 to +1.5) |
| DocTwill `ingest()`, recall, lines above a table counted | +0.5 (−0.7 to +1.9) | +1.9 (+0.1 to +4.3) | −0.7 (−2.4 to +0.7) |
| DocTwill `ingest()`, arrow signs not counted, recall, lines above a table counted | −8.8 (−12.2 to −5.9) | −8.1 (−12.6 to −3.9) | −9.4 (−13.3 to −6.0) |
| DocTwill `load()`, F1, lines above a table counted | +1.3 (+0.4 to +2.5) | +2.2 (+0.5 to +4.5) | +0.6 (+0.1 to +1.4) |
| DocTwill `ingest()`, F1, lines above a table counted | +0.4 (−0.7 to +1.6) | +1.5 (−0.2 to +3.8) | −0.6 (−2.1 to +0.7) |
| DocTwill `ingest()`, arrow signs not counted, F1, lines above a table counted | −7.8 (−11.0 to −5.1) | −7.3 (−11.5 to −3.3) | −8.2 (−11.9 to −5.1) |

The best other reader is Docling: `load()` leads; `ingest()` is neither surely ahead nor surely behind. With the lines
above a table counted, `load()` keeps 99.99 %, `ingest()` 99.1 % (89.8 % where the arrow signs do not count) and Docling
98.6 %. All readers by recall: DocTwill `load()`, DocTwill `ingest()`, Docling, Tika, Xberg = MarkItDown; with empty
cells filled: DocTwill `load()`, Tika = Xberg, DocTwill `ingest()`, Docling, MarkItDown. MarkItDown did not finish 5 of
these files and Docling 1.

| Structured tables | Recall ↑ | Precision ↑ | F1 ↑ | False pairs ↓ | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.99 %** | 99.98 % | **99.99 %** | 0.01 % | **100.0 %** | **100.0 %** |
| Xberg | 0.4 % | **100.0 %** | 0.5 % | **0.0 %** | 0.0 % | 0.0 % |
| Docling † | 98.7 % | **100.0 %** | 98.8 % | **0.0 %** | **100.0 %** | **100.0 %** |

**Merged cells in Excel**: 4,577 of the 15,000 public Excel workbooks, from 1,094 makers, with 383,317 pairs in 27,581
worksheets: all in which our program found such a pair. In 123 of these files the covered cells hold the text as well,
so a reader passes there that only copies cells. Our program cannot read the XML of one more file; that one is left out
for every reader, and we do not know whether it has such a pair.

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | 95 % interval of F1 | F1 ↑, second half | Across columns ↑ | Down rows ↑ | Both ways ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **99.95 %** | **99.2 %** | 98.2 to 99.89 | **99.3 %** | **98.6 %** | **100.0 %** | **99.8 %** | **0.02 %** |
| DocTwill `ingest()` | 80.6 % | 98.1 % | 82.6 % | 78.5 to 86.0 | 82.7 % | 75.6 % | 95.8 % | 79.4 % | 0.8 % |
| DocTwill `ingest()`, arrow signs not counted | 73.3 % | 98.0 % | 76.2 % | 71.4 to 80.4 | 76.3 % | 66.3 % | 92.0 % | 74.5 % | 0.8 % |
| Tika | 2.0 % | 93.2 % | 2.3 % | 0.7 to 5.2 | 2.0 % | 2.2 % | 1.4 % | 0.9 % | 0.03 % |
| Xberg | 1.9 % | 90.8 % | 2.1 % | 0.5 to 5.0 | 1.8 % | 2.0 % | 1.4 % | 0.9 % | **0.02 %** |
| MarkItDown | 1.9 % | 77.6 % | 2.1 % | 0.5 to 5.0 | 1.8 % | 2.0 % | 1.4 % | 0.9 % | 0.05 % |
| Docling † | 94.4 % | 99.8 % | 94.7 % | 92.4 to 96.5 | 94.8 % | 94.1 % | 97.9 % | 98.4 % | 0.1 % |

| Reader | Recall ↑, empty cells filled | False pairs ↓, empty cells filled | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.04 %** | **100.0 %** | **100.0 %** |
| DocTwill `ingest()` | 81.7 % | 3.8 % | **100.0 %** | not counted |
| DocTwill `ingest()`, arrow signs not counted | 74.4 % | 2.5 % | 88.1 % | not counted |
| Tika | 95.7 % | 10.7 % | 0.0 % | 0.0 % |
| Xberg | 97.2 % | 10.9 % | 0.0 % | 0.0 % |
| MarkItDown | 88.0 % | 10.4 % | 0.0 % | 0.0 % |
| Docling † | 94.5 % | 8.5 % | **100.0 %** | **100.0 %** |

| Minus the best other reader, points; above 0 is better for DocTwill | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()`, recall | +4.6 (+2.2 to +7.1) | +4.7 (+2.2 to +7.3) | +4.5 (+2.0 to +7.2) |
| DocTwill `ingest()`, recall | −13.8 (−18.3 to −10.0) | −13.8 (−18.3 to −9.9) | −13.9 (−18.7 to −9.8) |
| DocTwill `ingest()`, arrow signs not counted, recall | −21.1 (−25.9 to −16.9) | −21.0 (−25.9 to −16.7) | −21.3 (−26.3 to −16.7) |
| DocTwill `load()`, F1 | +4.5 (+2.4 to +7.0) | +4.6 (+2.4 to +7.2) | +4.4 (+2.3 to +7.0) |
| DocTwill `ingest()`, F1 | −12.1 (−16.4 to −8.4) | −12.0 (−16.4 to −8.2) | −12.1 (−16.8 to −8.1) |
| DocTwill `ingest()`, arrow signs not counted, F1 | −18.4 (−23.2 to −14.3) | −18.3 (−23.1 to −14.2) | −18.5 (−23.5 to −14.1) |
| DocTwill `load()`, recall, lines above a table counted | +2.5 (+0.3 to +4.9) | +2.5 (+0.3 to +4.9) | +2.5 (+0.3 to +5.0) |
| DocTwill `ingest()`, recall, lines above a table counted | −9.7 (−13.9 to −6.1) | −9.6 (−13.9 to −6.0) | −9.8 (−14.5 to −5.8) |
| DocTwill `ingest()`, arrow signs not counted, recall, lines above a table counted | −16.9 (−21.5 to −13.0) | −16.8 (−21.5 to −12.8) | −17.1 (−21.9 to −12.8) |
| DocTwill `load()`, F1, lines above a table counted | +2.7 (+0.8 to +4.9) | +2.6 (+0.6 to +4.9) | +2.7 (+0.8 to +5.1) |
| DocTwill `ingest()`, F1, lines above a table counted | −9.4 (−13.4 to −6.0) | −9.3 (−13.3 to −5.8) | −9.5 (−13.9 to −5.7) |
| DocTwill `ingest()`, arrow signs not counted, F1, lines above a table counted | −15.6 (−20.0 to −11.8) | −15.5 (−19.9 to −11.7) | −15.8 (−20.4 to −11.7) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 99.0 %, `ingest()` 86.8 % (79.6 % where the arrow signs do not count) and Docling 96.5 %. All readers by recall:
DocTwill `load()`, Docling, DocTwill `ingest()`, Tika, Xberg = MarkItDown; with empty cells filled: DocTwill `load()`,
Xberg, Tika, Docling, MarkItDown, DocTwill `ingest()`. Tika did not finish 1 of these files, Xberg 4, MarkItDown 109 and
Docling 90.

| Structured tables | Recall ↑ | Precision ↑ | F1 ↑ | False pairs ↓ | Made-up tables, merged cells right ↑ | Made-up tables, whole tables right ↑ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **99.95 %** | **99.2 %** | **0.02 %** | **100.0 %** | **100.0 %** |
| Xberg | 1.9 % | 92.2 % | 2.1 % | **0.02 %** | 0.0 % | 0.0 % |
| Docling † | 94.4 % | **99.95 %** | 94.8 % | 0.03 % | **100.0 %** | **100.0 %** |

**Merged cells in Excel with macros**: 3,345 of the 7,400 public Excel workbooks with macros, from 1,332 makers, with
195,820 pairs in 12,030 worksheets: all in which our program found such a pair. In 10 of these files the covered cells
hold the text as well, so a reader passes there that only copies cells.

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | 95 % interval of F1 | F1 ↑, second half | Across columns ↑ | Down rows ↑ | Both ways ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **99.98 %** | **99.3 %** | 98.7 to 99.6 | **99.0 %** | **98.8 %** | **99.99 %** | **99.4 %** | **0.02 %** |
| DocTwill `ingest()` | 74.7 % | 96.2 % | 77.9 % | 75.1 to 80.6 | 78.0 % | 67.9 % | 96.8 % | 77.0 % | 1.4 % |
| DocTwill `ingest()`, arrow signs not counted | 65.6 % | 96.0 % | 70.1 % | 65.7 to 73.7 | 70.3 % | 53.7 % | 95.1 % | 72.9 % | 1.3 % |
| Tika | 0.4 % | 79.0 % | 0.7 % | 0.4 to 1.0 | 0.8 % | 0.5 % | 0.5 % | 0.4 % | 0.1 % |
| Xberg | 0.1 % | 52.1 % | 0.2 % | 0.1 to 0.3 | 0.2 % | 0.1 % | 0.3 % | 0.02 % | 0.04 % |
| MarkItDown | 0.1 % | 33.9 % | 0.2 % | 0.1 to 0.3 | 0.2 % | 0.2 % | 0.2 % | 0.02 % | 0.2 % |
| Docling † | 93.0 % | 99.8 % | 93.9 % | 92.5 to 95.0 | 93.8 % | 91.4 % | 97.2 % | 96.0 % | 0.1 % |

| Reader | Recall ↑, empty cells filled | False pairs ↓, empty cells filled |
| --- | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **0.1 %** |
| DocTwill `ingest()` | 76.9 % | 5.0 % |
| DocTwill `ingest()`, arrow signs not counted | 67.9 % | 4.1 % |
| Tika | 91.5 % | 15.0 % |
| Xberg | 92.7 % | 15.3 % |
| MarkItDown | 79.5 % | 14.0 % |
| Docling † | 93.0 % | 11.6 % |

| Minus the best other reader, points; above 0 is better for DocTwill | All files | First half | Second half |
| --- | ---: | ---: | ---: |
| DocTwill `load()`, recall | +6.0 (+4.7 to +7.5) | +6.3 (+4.8 to +7.8) | +5.8 (+4.2 to +7.5) |
| DocTwill `ingest()`, recall | −18.4 (−21.3 to −15.5) | −18.5 (−21.9 to −15.2) | −18.3 (−21.4 to −15.2) |
| DocTwill `ingest()`, arrow signs not counted, recall | −27.5 (−32.1 to −23.5) | −27.8 (−32.6 to −23.5) | −27.2 (−31.8 to −22.8) |
| DocTwill `load()`, F1 | +5.4 (+4.2 to +6.8) | +5.6 (+4.3 to +7.0) | +5.2 (+3.7 to +6.9) |
| DocTwill `ingest()`, F1 | −16.0 (−18.7 to −13.3) | −16.1 (−19.4 to −13.1) | −15.8 (−18.6 to −13.0) |
| DocTwill `ingest()`, arrow signs not counted, F1 | −23.8 (−28.4 to −20.0) | −24.1 (−28.8 to −20.0) | −23.5 (−28.2 to −19.3) |
| DocTwill `load()`, recall, lines above a table counted | +3.1 (+2.1 to +4.1) | +3.1 (+2.0 to +4.2) | +3.1 (+1.8 to +4.4) |
| DocTwill `ingest()`, recall, lines above a table counted | −11.7 (−14.0 to −9.4) | −11.7 (−14.3 to −9.2) | −11.7 (−14.3 to −9.1) |
| DocTwill `ingest()`, arrow signs not counted, recall, lines above a table counted | −20.7 (−25.5 to −16.9) | −20.9 (−25.7 to −16.8) | −20.5 (−25.3 to −16.4) |
| DocTwill `load()`, F1, lines above a table counted | +3.0 (+2.1 to +4.0) | +3.1 (+2.1 to +4.2) | +3.0 (+1.8 to +4.2) |
| DocTwill `ingest()`, F1, lines above a table counted | −11.9 (−14.1 to −9.8) | −12.1 (−14.6 to −9.7) | −11.6 (−14.0 to −9.3) |
| DocTwill `ingest()`, arrow signs not counted, F1, lines above a table counted | −19.2 (−23.8 to −15.7) | −19.6 (−24.2 to −15.9) | −18.9 (−23.6 to −15.0) |

The best other reader is Docling: `load()` leads; `ingest()` is behind. With the lines above a table counted, `load()`
keeps 99.1 %, `ingest()` 84.3 % (with 7.5 % false pairs; 75.3 % where the arrow signs do not count, with 7.4 % false
pairs) and Docling 96.0 %. All readers by recall: DocTwill `load()`, Docling, DocTwill `ingest()`, Tika, Xberg =
MarkItDown; with empty cells filled: DocTwill `load()`, Docling, Xberg, Tika, MarkItDown, DocTwill `ingest()`. Tika did
not finish 1 of these files, Xberg 14, MarkItDown 233 and Docling 67.

| Structured tables | Recall ↑ | Precision ↑ | F1 ↑ | False pairs ↓ |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.0 %** | **99.98 %** | **99.3 %** | **0.02 %** |
| Xberg | 0.1 % | 52.7 % | 0.2 % | 0.04 % |
| Docling † | 93.3 % | 99.8 % | 94.1 % | 0.1 % |

### The five formats together

The readers that we ran on all five formats, that is, all but PyMuPDF4LLM. Accuracy is the mean of the five formats,
each format once, over the 3,625 questions of all sets; failures count the PDF and Office files together.

| Reader | Recall of the right file ↑ | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 81,852 | Failed ↓, per 10,000 files | No visible word ↓, of 77,207 | No visible word ↓, per 10,000 files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.6 % | 84.2 % | 86.3 % | **39** | **5** | **82** | **11** |
| DocTwill `ingest()` | 97.1 % | 87.2 % | 88.4 % | **39** | **5** | **82** | **11** |
| Tika | 97.2 % | 85.7 % | 87.5 % | 57 | 7 | 87 | **11** |
| Tika, plain text | 96.9 % | 85.9 % | 86.7 % | 57 | 7 | 87 | **11** |
| Xberg | 95.9 % | 81.9 % | 83.5 % | 191 | 23 | 190 | 25 |
| MarkItDown | 94.5 % | 80.7 % | 82.9 % | 1,080 | 132 | 1,016 | 132 |
| Docling † | 93.8 % | 76.0 % | 77.3 % | 724 | 88 | 926 | 120 |

**Time and memory**, the 75,336 PDF and Office files from which every reader got text. Time and memory were measured
with 0.4.0. On the same files 0.5.0 takes 1.01 times as long with `load()` and 1.00 with `ingest()`.

| Reader | Time ↓ | Seconds ↓ | Median ↓ of a file, ms | Memory ↓, MiB | Highest ↓ of 75,336 files, MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **940** | **4.6** | **148** | **947** |
| DocTwill `ingest()` | 1.9× | 1,761 | 7.3 | 200 | 1,985 |
| Tika | 3.1× | 2,903 | 11.9 | 692 | 8,010 |
| Tika, plain text | 2.8× | 2,666 | 11.4 | 631 | 2,621 |
| Xberg | 3.2× | 3,033 | 7.9 | 224 | 4,000 |
| MarkItDown | 49× | 46,396 | 129.3 | 263 | 2,665 |
| Docling † | 373× | 350,849 | 612.1 | 1,180 | 5,915 |

Memory: the median file, at its highest while it is read; every process reads files of one format only. In all, 81,655
were read; on the others a reader may have needed more memory. The highest over all files that a reader read itself,
which are not the same for each: `load()` 1,259 MiB (77,757 files), `ingest()` 4,054 MiB (77,796 files), Tika 8,010 MiB
(78,227 files), Tika's plain text 4,822 MiB (78,224 files), Xberg 5,234 MiB (77,429 files), MarkItDown 2,665 MiB (76,742
files), Docling 8,193 MiB (76,364 files).

Memory ↓ by format, MiB, DocTwill with 0.4.0: the median file / the highest of the files from which every reader got
text (PDF 25,306, Word 19,730, PowerPoint 9,114, Excel 14,543, Excel with macros 6,643).

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 219 / 947 | **103** / 424 | 192 / 435 | **113** / **383** | **116** / **497** |
| DocTwill `ingest()` | **214** / **709** | 112 / 348 | 198 / 462 | 450 / 1,985 | 264 / 1,410 |
| Tika | 768 / 2,903 | 440 / 644 | 677 / 2,445 | 1,133 / 3,973 | 1,329 / 8,010 |
| Tika, plain text | 742 / 2,621 | 455 / 628 | 650 / 2,010 | 636 / 1,338 | 659 / 1,230 |
| Xberg | 298 / 4,000 | 113 / **272** | **86** / **132** | 275 / 562 | 265 / 602 |
| MarkItDown | 274 / 2,665 | 224 / 1,299 | 540 / 1,952 | 270 / 2,019 | 269 / 1,391 |
| Docling † | 2,615 / 5,915 | 952 / 2,440 | 1,188 / 2,857 | 944 / 2,959 | 989 / 3,033 |

On the F1 of the text `load()` is ahead of every other reader beyond the measuring error on Excel and Excel with macros;
on PDF `load()` has the highest mean, but Tika (9,251 against 8,599), Tika's plain text (10,088 against 7,260) and
MarkItDown (9,037 against 8,652) are better on more files. On Word and PowerPoint we claim no lead of ours on words:
their reference was repaired when results were known.

Of the ten first places in single formats none is clear of the next other reader with each of the three graders. With
630 to 820 questions to a format, a share is exact to about 5 points. The comparison that counts is the mean of the five
formats; the leads in single formats are a first look.

**Words left out without a notice.** One notice excuses every missing word of its file, and the readers give notices
very differently: `load()` gives one on 67 % of the XLSM files, Tika on 6 %, Xberg on 16 %, MarkItDown on 5 %, Docling
on 12 %. On the files for which no reader gave a notice, `load()` still leaves out fewer words than every other reader
in DOCX, XLSX and XLSM, per 1,000 words: DOCX 0.14 against Tika's 0.54 (0.24 as plain text), XLSX less than 0.01 against
Tika's 1.82 (0.73 as plain text), XLSM 0.03 against Tika's 4.87 (0.09 as plain text). In PPTX `load()` leaves out 0.84
per 1,000 words, Tika's plain text 0.54.

### Beside the pages, and markup

**Higher than DocTwill:** Tika with 96.5 % and Xberg with 52.7 % of all kinds, against 45.0 % by `load()` and 42.2 % by
`ingest()`. Tika gives the most of every kind but the names of sheets. In its text `load()` gives no name of a picture
or another file inside. In its text `ingest()` gives no address of a link in Excel and no name of a picture or another
file inside. By kind, also ahead beyond the measuring error: Xberg of both calls in names of pictures and other files
inside (Word and PowerPoint) and in names of form fields (PDF), and of `ingest()` in addresses of links (Excel with
macros); MarkItDown of both calls in names of pictures and other files inside (PowerPoint), and of `ingest()` in
addresses of links (Excel with macros); Docling of `ingest()` in addresses of links (Excel with macros).

Recall of what stands in a file but not on its pages, in %, the mean over the files ([rule
27](../benchmarks/claims/CONDITIONS-040.md)), counted on 12,214 public files drawn by lot from those that have such
things, the same for every reader; 1,416 PDFs, 2,193 Word files, 2,423 PowerPoint files, 2,095 Excel workbooks and 2,187
Excel workbooks with macros among them have one that their pages do not show. *All kinds* is the mean of the five
formats. A thing is found when its words stand in a row in the text that a reader returns. What a reader gives in fields
beside the text was not counted, for any reader. An address that a page shows, also without its `mailto:` or `http://`,
is text and counts above. That was decided after a first count, and it helps DocTwill most. Precision is not given: what
a reader writes beside the pages may come from anywhere in the file. One row for each file, and the program that counts
them: [benchmarks/metadata](../benchmarks/metadata).

| Reader | All kinds ↑ | Addresses of links ↑: PDF / Word / PowerPoint / Excel / Excel with macros | Names of pictures and other files inside ↑: Word / PowerPoint / Excel / Excel with macros | Names of sheets ↑: Excel / Excel with macros | Bookmarks ↑: PDF | Names of form fields ↑: PDF | Markup, share of the tokens |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 45.0 % | 83.9 / 83.5 / 60.1 / 72.5 / 52.9 % | 0.0 / 0.0 / 0.0 / 0.0 % | 100.0 / 99.97 % | 14.5 % | 0.1 % | 29.0 % |
| DocTwill `ingest()` | 42.2 % | 83.9 / 83.0 / 65.4 / 0.0 / 0.2 % | 0.0 / 0.0 / 0.0 / 0.0 % | 96.3 / 93.7 % | 14.3 % | 0.1 % | 11.2 % |
| Tika | **96.5 %** | 99.97 / 97.6 / 98.2 / 99.4 / 99.7 % | 97.3 / 92.1 / 96.0 / 96.5 % | 100.0 / 99.8 % | 100.0 % | 50.3 % | 20.1 % |
| Tika, plain text | 92.3 % | 99.97 / 0.2 / 6.3 / 96.2 / 89.6 % | 97.3 / 92.1 / 96.0 / 96.5 % | 100.0 / 99.8 % | 100.0 % | 51.0 % | 12.9 % |
| Xberg | 52.7 % | 2.2 / 76.4 / 0.8 / 0.6 / 8.3 % | 53.9 / 68.2 / 0.0 / 0.0 % | 95.0 / 88.7 % | 12.0 % | 5.0 % | 29.0 % |
| MarkItDown | 32.1 % | 0.9 / 81.7 / 6.2 / 0.6 / 8.4 % | 0.1 / 0.2 / 0.0 / 0.0 % | 98.4 / 96.0 % | 5.4 % | 0.1 % | 23.1 % |
| Docling † | 7.2 % | 26.7 / 67.4 / 58.2 / 2.2 / 3.3 % | 0.0 / 0.0 / 0.0 / 0.0 % | 0.3 / 2.3 % | 14.5 % | 0.1 % | 28.3 % |

**In fields beside the text.** `load()` also lists links, bookmarks, form fields and the names of pictures in its
metadata. Of the same items these fields hold: addresses of links, 97.5 % in PDF, 76.2 % in Word, 74.6 % in PowerPoint,
72.3 % in Excel and 50.7 % in Excel with macros; names of pictures and other files inside, 57.3 % in Word, 68.6 % in
PowerPoint, 89.0 % in Excel and 64.8 % in Excel with macros; bookmarks, 89.8 %; names of form fields, 83.9 %. That is no
comparison: what other readers give in fields was not counted.

Markup is the part of a reader's text that is form: tags, bars and dashes of tables, marks of headings and lists, runs
of blanks. It takes room in a model's context and is neither good nor bad by itself, so it has no arrow. Counted in
tokens of o200k on 4,248 public files drawn by lot and in characters on 12,435, the mean of the five formats. `load()`
and Xberg have the highest share of tokens, 29.0 % each; `load()` writes tables with merged cells as HTML: 42.9 % in
Excel and 51.4 % in Excel with macros; in characters it is Docling, with 43.0 %.

PyMuPDF4LLM, which we ran on PDF only, gives 3.7 % of all kinds there, `load()` 54.2 %; 16.4 % of its tokens are markup,
of `load()`'s 14.1 %.

## Formulas and macros of XLSM workbooks

**Ahead of DocTwill beyond the measuring error:** of `load()` Tika with macros on by 36.7 points (31.2 to 42.3) over all
files and by 43.9 (38.1 to 49.9) in the right file and Tika as installed by 3.2 (0.7 to 5.9) over all files.

A block of its own, as the rules say: 454 questions about formulas, macros, controls, named ranges and steps, from 168
makers. Each share is the mean over these makers, not a share of the questions. Every reader ran as installed; Tika also
with its extraction of macros switched on, for every file in which the search looks ([rule
28](../benchmarks/claims/CONDITIONS-040.md)).

| Reader | Accuracy ↑, all files | Accuracy ↑, right file |
| --- | ---: | ---: |
| DocTwill `load()` | 16.6 % (12.5 % to 21.1 %) | 18.0 % (13.8 % to 22.4 %) |
| DocTwill `ingest()` | 58.2 % (52.5 % to 64.1 %) | 62.0 % (56.1 % to 67.4 %) |
| Tika | 19.8 % (15.6 % to 24.3 %) | 19.7 % (15.4 % to 24.0 %) |
| Tika, plain text | 19.4 % (15.3 % to 23.9 %) | 19.2 % (15.0 % to 23.7 %) |
| Tika, macros on | 53.3 % (47.6 % to 58.7 %) | 61.9 % (56.5 % to 67.2 %) |
| Tika, plain text, macros on | 50.6 % (44.8 % to 56.2 %) | 60.6 % (55.4 % to 65.7 %) |
| Xberg | 15.1 % (11.2 % to 19.5 %) | 14.9 % (11.2 % to 19.2 %) |
| MarkItDown | 12.4 % (8.8 % to 16.3 %) | 13.4 % (9.7 % to 17.5 %) |
| Docling † | 14.2 % (10.1 % to 18.3 %) | 13.9 % (9.9 % to 18.0 %) |

| `ingest()` minus, points; above 0 is better for DocTwill | Searching all files | Given the right file |
| --- | ---: | ---: |
| Tika | +38.4 (+32.2 to +44.6) | +42.3 (+35.6 to +48.5) |
| Tika, plain text | +38.8 (+33.1 to +44.8) | +42.8 (+36.4 to +48.6) |
| Tika, macros on | +4.9 (−1.2 to +11.1) | +0.1 (−5.8 to +5.7) |
| Tika, plain text, macros on | +7.6 (+1.4 to +13.9) | +1.4 (−4.3 to +6.9) |

The gap between `ingest()` and Tika with macros on may be chance both times. `ingest()` is ahead of Tika as installed
beyond the measuring error with each of the three graders, given the right file and searching all files. `load()` leaves
formulas and macros out of its text. Given the right file, it is behind Tika with macros on beyond the measuring error
with each of the three graders, −43.9 (−49.9 to −38.1), as plain text −42.6 (−48.7 to −36.4), and its gap to Tika as
installed may be chance, −1.7 (−4.6 to +1.0), as plain text −1.2 (−4.7 to +2.0); searching all files, it is behind Tika
with macros on beyond the measuring error with each of the three graders, −36.7 (−42.3 to −31.2), as plain text −34.0
(−40.4 to −27.8), and it is behind Tika as installed beyond the measuring error with each of the three graders, −3.2
(−5.9 to −0.7), as plain text −2.8 (−6.2 to +0.6).

Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures in the workbooks checked, and `ingest()` of 0.4.0 names 260.

## Drawings, DWG and DXF

Of the six readers, only DocTwill reads DWG files ([rule 20](../benchmarks/claims/CONDITIONS-040.md)): it gives text
from 4,454 of 4,473. Tika gives a few words from 199 (as plain text from 196), 52 and 49 characters in the median one;
Xberg gives text from 1, MarkItDown from 7 and Docling from 1. Of 320 questions about them, `ingest()` answers 264 with
the right file and `load()` 266, the other readers none. PyMuPDF4LLM, which is made for PDF, was given none. Other
programs read DWG files too; none of them is in this benchmark. Xberg and MarkItDown hand out a DXF file as it stands,
as raw text, so we say nothing of the kind about DXF.

Public files. With text: the reader did not fail and gave at least 20 characters. Almost empty: it finished with less.

| Reader | DWG, with text ↑, of 4,473 | DWG, failed ↓ | DWG, almost empty ↓ | DXF, with text ↑, of 4,796 | DXF, failed ↓ | DXF, almost empty ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| DocTwill `ingest()` | **4,454** | 2 | 17 | **4,793** | 3 | 0 |
| Tika | 199 | 387 | 3,887 | 55 | 0 | 4,741 |
| Tika, plain text | 196 | 387 | 3,890 | 55 | 0 | 4,741 |
| Xberg | 1 | 4,470 | 2 | 4,768 | 27 | 1 |
| MarkItDown | 7 | 4,449 | 17 | 4,110 | 685 | 1 |
| Docling † | 1 | 4,472 | 0 | 0 | 4,796 | 0 |

Right answers ↑, counted:

| Reader | DWG, all files, of 320 | DWG, right file, of 320 | DXF, all files, of 281 | DXF, right file, of 281 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 263 | 266 | 170 | 185 |
| DocTwill `ingest()` | 259 | 264 | 170 | 185 |
| Tika | 0 | 0 | 17 | 27 |
| Tika, plain text | 0 | 0 | 16 | 27 |
| Xberg | 0 | 0 | 91 | 135 |
| MarkItDown | 0 | 0 | 67 | 106 |
| Docling † | 0 | 0 | 0 | 0 |

## Other formats, benchmark files

Many of these formats have few questions; a single question moves their share by several points. The readers that we ran
on all of them; accuracy ↑ in %.

| Format, scope | Counted | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, plain text | Xberg | MarkItDown | Docling † |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| CSV, all files | 6 makers, 26 questions | 79.2 | 83.3 | 84.7 | 84.7 | 90.3 | 84.7 | 79.2 |
| CSV, right file | 6 makers, 26 questions | 98.6 | 94.4 | 93.1 | 88.9 | 98.6 | 98.6 | 91.7 |
| DOC, all files | 3 makers, 13 questions | 96.3 | 100.0 | 100.0 | 100.0 | 79.6 | 0.0 | 100.0 |
| DOC, right file | 3 makers, 13 questions | 96.3 | 100.0 | 100.0 | 100.0 | 96.3 | 0.0 | 100.0 |
| EML, all files | 2 makers, 8 questions | 100.0 | 100.0 | 12.5 | 12.5 | 87.5 | 75.0 | 25.0 |
| EML, right file | 2 makers, 8 questions | 100.0 | 100.0 | 12.5 | 12.5 | 75.0 | 87.5 | 37.5 |
| HTML, all files | 2 makers, 14 questions | 100.0 | 100.0 | 95.8 | 95.8 | 100.0 | 95.8 | 100.0 |
| HTML, right file | 2 makers, 14 questions | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 |
| JSON, all files | 7 makers, 21 questions | 83.3 | 83.3 | 90.5 | 83.3 | 83.3 | 54.8 | 0.0 |
| JSON, right file | 7 makers, 21 questions | 100.0 | 100.0 | 100.0 | 92.9 | 100.0 | 100.0 | 0.0 |
| JSONL, all files | 1 maker, 4 questions | 100.0 | 100.0 | 75.0 | 100.0 | 100.0 | 100.0 | 0.0 |
| JSONL, right file | 1 maker, 4 questions | 100.0 | 100.0 | 100.0 | 100.0 | 75.0 | 100.0 | 0.0 |
| MD, all files | 1 maker, 10 questions | 90.0 | 100.0 | 90.0 | 90.0 | 90.0 | 100.0 | 90.0 |
| MD, right file | 1 maker, 10 questions | 90.0 | 90.0 | 90.0 | 90.0 | 90.0 | 90.0 | 90.0 |
| ODS, all files | 6 makers, 16 questions | 72.2 | 83.3 | 72.2 | 66.7 | 77.8 | 0.0 | 66.7 |
| ODS, right file | 6 makers, 16 questions | 77.8 | 88.9 | 72.2 | 72.2 | 77.8 | 0.0 | 72.2 |
| ODT, all files | 1 maker, 1 question | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 |
| ODT, right file | 1 maker, 1 question | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 0.0 | 100.0 |
| PPS, all files | 1 maker, 6 questions | 83.3 | 83.3 | 83.3 | 83.3 | 100.0 | 83.3 | 66.7 |
| PPS, right file | 1 maker, 6 questions | 100.0 | 83.3 | 83.3 | 100.0 | 100.0 | 0.0 | 83.3 |
| PPT, all files | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 |
| PPT, right file | 1 maker, 3 questions | 100.0 | 100.0 | 33.3 | 33.3 | 33.3 | 0.0 | 33.3 |
| TXT, all files | 1 maker, 11 questions | 81.8 | 100.0 | 72.7 | 81.8 | 90.9 | 81.8 | 90.9 |
| TXT, right file | 1 maker, 11 questions | 81.8 | 90.9 | 81.8 | 100.0 | 90.9 | 90.9 | 100.0 |
| XHTML, all files | 1 maker, 3 questions | 100.0 | 100.0 | 100.0 | 66.7 | 66.7 | 100.0 | 100.0 |
| XHTML, right file | 1 maker, 3 questions | 100.0 | 100.0 | 100.0 | 66.7 | 66.7 | 100.0 | 100.0 |
| XLS, all files | 9 makers, 38 questions | 55.5 | 78.0 | 56.9 | 55.5 | 50.0 | 48.1 | 52.5 |
| XLS, right file | 9 makers, 38 questions | 68.1 | 84.7 | 71.3 | 69.5 | 65.3 | 64.1 | 64.8 |
| XML, all files | 7 makers, 29 questions | 90.5 | 85.7 | 75.0 | 71.4 | 97.6 | 94.0 | 0.0 |
| XML, right file | 7 makers, 29 questions | 97.6 | 97.6 | 79.8 | 83.3 | 97.6 | 94.0 | 0.0 |

0.0 also stands where a reader does not support a format; for example, MarkItDown reads no DOC and no PPT.

## Public files

DocTwill, with `load()` and with `ingest()`, and four other readers were given all 104,049 public files in ten formats;
PyMuPDF4LLM was given the 30,000 PDFs among them, and its results stand under [PDF](#pdf). The hash of the files divides
them into two halves; files that DocTwill had read before the halves were fixed count in the first: 54,133 and 49,916
files. The first, and a few files of the second, were also used during development; of a part of the second only the
sums of the words were known. A file counts as read when the reader finished it, also when it found no text in it, as in
a scan without OCR; a time-out counts only when it came again on a second reading. The share of files read, by half:

| Reader | Files read ↑, first half | Files read ↑, second half |
| --- | ---: | ---: |
| DocTwill `load()` | 99.94 % | 99.96 % |
| DocTwill `ingest()` | 99.94 % | 99.96 % |
| Tika | 99.54 % | 99.56 % |
| Tika, plain text | 99.54 % | 99.56 % |
| Xberg | 95.72 % | 95.11 % |
| MarkItDown | 86.78 % | 85.66 % |
| Docling † | 90.61 % | 89.60 % |

Over all 104,049 files:

| Reader | Files read ↑ | Not read ↓ | Time-outs ↓ | Refused ↓ | Not supported ↓ | Crashes, memory stops ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 104,000 | 49 | 1 | 41 | 7 | 0 |
| DocTwill `ingest()` | 103,999 | 50 | 1 | 41 | 7 | 1 |
| Tika | 103,582 | 467 | 0 | 467 | 0 | 0 |
| Tika, plain text | 103,581 | 468 | 0 | 467 | 0 | 1 |
| Xberg | 99,287 | 4,762 | 4 | 254 | 4,497 | 7 |
| MarkItDown | 89,735 | 14,314 | 771 | 1,077 | 12,466 | 0 |
| Docling † | 93,776 | 10,273 | 123 | 850 | 9,268 | 32 |

DocTwill crashed on none of them. For one old Excel file, `ingest()` gave more text than the 128 MiB that we let every
reader write; so did Tika's plain text.

DocTwill writes a running head or foot that the file's tags or its pages prove once, and lists its later copies and the
page numbers in `metadata["page_furniture"]`; such copies count neither way ([rule
18](../benchmarks/claims/CONDITIONS-040.md)). DOC, XLS and PPT come from one public collection. The first, second, third
and fourth draws of [answers to questions](#answers-to-questions) are about 366, 385, 362 and 380 files of the second
half.

## Layout of PDF pages: olmOCR-bench

Docling (47.4) stands above `load()` (41.3) here. [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench)
by Ai2 is a public benchmark that anyone can run: data revision `54a96a6fb6a2`, scored with
[allenai/olmocr](https://github.com/allenai/olmocr) at commit `f7cfe4c22098`, unchanged, on all its pages ([how it was
run](../benchmarks/independent/README.md)). OCR was off in every reader, so scanned pages and formulas drawn as pictures
cannot be read by any of them. By default, DocTwill gives formulas as text and so passes only one of the 2,927 ArXiv
tests, which ask for LaTeX; its option for LaTeX was off here. How well a scan is read depends on the OCR model that you
choose, so we did not measure it; two of the eight categories are scans, where every reader scores what an empty page
scores; they narrow the gaps between the totals and change no order. Each category shows the share of its tests passed.
Overall, the benchmark's own score, is the mean of the eight categories, with the scorer's interval. These scores are
shown, and no claim rests on them. The benchmark scores the text of a page, which is what `load()` gives, so `ingest()`,
which gives passages for search, was not run on it. DocTwill's score on this benchmark was also used during its
development.

olmOCR-bench ↑, in %, by category:

| Reader | ArXiv (2,927 tests) | Old scans math (458 tests) | Tables (1,022 tests) | Old scans (526 tests) | Headers & footers (760 tests) | Multi column (884 tests) | Long tiny text (442 tests) | Base (1,394 tests) | Overall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 0.0 | 0.0 | 67.9 | 13.3 | 41.1 | 71.6 | 49.3 | 86.9 | 41.3 ± 1.0 |
| Docling † | 0.0 | 0.0 | 64.1 | 13.3 | 92.1 | 71.2 | 52.3 | 86.7 | 47.4 ± 1.0 |
| PyMuPDF4LLM † | 0.0 | 0.0 | 60.5 | 13.3 | 38.6 | 66.7 | 33.7 | 87.2 | 37.5 ± 1.0 |
| Xberg | 24.5 | 0.0 | 33.0 | 13.3 | 44.9 | 60.2 | 27.1 | 86.9 | 36.2 ± 1.0 |
| Tika | 0.6 | 0.0 | 0.1 | 13.3 | 45.1 | 57.2 | 46.6 | 87.3 | 31.3 ± 0.9 |
| Tika, plain text | 0.0 | 0.0 | 0.1 | 13.3 | 42.6 | 58.3 | 47.1 | 87.3 | 31.1 ± 0.9 |
| MarkItDown | 0.0 | 0.0 | 19.9 | 13.3 | 39.1 | 39.3 | 31.2 | 86.8 | 28.7 ± 1.0 |

Where another reader passes more tests than `load()`: ArXiv, 0.0 against Xberg 24.5, Tika 0.6; Headers & footers, 41.1
against Docling 92.1, Xberg 44.9, Tika 45.1, Tika's plain text 42.6; Long tiny text, 49.3 against Docling 52.3; Base,
86.9 against PyMuPDF4LLM 87.2, Tika 87.3, Tika's plain text 87.3. Counted over all 8,413 tests at once, more than a
third of them on ArXiv, the shares are: Docling 41.5 %, Xberg 39.6 %, `load()` 37.3 %, PyMuPDF4LLM 34.9 %, Tika 28.1 %,
Tika's plain text 27.8 % and MarkItDown 26.9 %. There Xberg stands before `load()`.

On two public PDF benchmarks made by others, DocTwill is level with Docling, without a model. On one of them, ParseBench
2, it is behind PyMuPDF4LLM. Microsoft's questions on Office files were asked of 0.4.0: its `load()` is behind Tika on
Excel beyond the measuring error; on Word and PowerPoint the two are level ([the three public
benchmarks](../benchmarks/independent/PUBLIC-BENCHMARKS.md)).

## Speed and memory

Time and memory were measured with 0.4.0. On the same files 0.5.0 takes 1.01 times as long with `load()` and 1.00 with
`ingest()` over the five formats; by format, `load()` and `ingest()`: PDF 1.00 and 1.00, Word 1.01 and 1.00, PowerPoint
1.01 and 1.00, Excel 1.01 and 1.02, Excel with macros 1.06 and 0.98, DOC 1.00 and 1.00, XLS 1.05 and 1.17, PPT 1.01 and
1.01, DWG 1.00 and 1.00, DXF 1.00 and 1.00 ([the
run](../benchmarks/speed/README.md#the-third-run-doctwill-050-beside-040-25-december-2026)). One of the 23 controls of
that run missed its limit, so no second of 0.5.0 stands beside another reader ([rule
29](../benchmarks/claims/CONDITIONS-050.md)). On XLS that turns an order round: `ingest()` took 149.1 s and Tika's plain
text 159.0 s on the files that both read, so at 1.17 times as long `ingest()` is slower than Tika's plain text there.

Where another reader takes less time than `load()` on the files that both read: PowerPoint against Xberg (58.5 s to 62.8
s); DWG against Tika (4.1 s to 191.9 s), which gives text from only 199 of 4,473 files; DWG against Tika's plain text
(3.9 s to 191.9 s), which gives text from only 196 of 4,473 files; DXF against MarkItDown (113.4 s to 131.7 s). No clear
difference in time: DXF against Tika; DXF against Tika's plain text.

Where another reader takes less time than `ingest()` on the files that both read: Word against Xberg (135.9 s to 170.9
s); PowerPoint against Xberg (58.5 s to 114.1 s); DOC against Xberg (30.7 s to 46.2 s); XLS against Xberg (82.5 s to
106.6 s); DWG against Tika (4.1 s to 346.1 s), which gives text from only 199 of 4,473 files; DWG against Tika's plain
text (3.9 s to 346.1 s), which gives text from only 196 of 4,473 files; DXF against Tika's plain text (0.3 s to 0.8 s),
which gives text from only 55 of 4,796 files; DXF against MarkItDown (113.4 s to 284.4 s). No clear difference in time:
Excel with macros against Xberg; XLS against Tika's plain text; DXF against Tika; DXF against Xberg.

The times of the README's five formats stand in their sections under [its
numbers](#the-readmes-numbers-pdf-and-office-files-only), their memory under [The five formats
together](#the-five-formats-together); DOC, XLS, PPT and drawings stand below. DocTwill was given 103,831 of the 104,049
[public files](#public-files), every other reader those in the formats that it takes, except the files that it does not
finish at all: they stand in its failures and their time in no column, which favours the readers that run out of time
there. So the numbers of files over 300 seconds are not comparable: those of DocTwill are all that it has, those of the
others come on top of these. 218 public files that our lists leave out (private data of people, an address with a name
or a key, spam, copied books) count for words and failures, but for no reader's time or memory. Tika, `load()` and
`ingest()` read every block in a run of their own, one after the other, on 49 machines of the same type; every ratio
between Tika and DocTwill is counted within that run. Beside the other readers, Tika's seconds are brought to their
scale, block by block, by the time that `load()` took in both ([rule 24](../benchmarks/claims/CONDITIONS-040.md)). The
test ran on 116 rented AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB, no GPU, nothing else on them), in 424
blocks. The files of each format were cut into blocks of about 250. One machine read a block with all readers that take
the format, one after the other in an order that turns from block to block, each in a new process, one file at a time
and with at most 300 seconds for a file. Readers get faster while they run, so each process first read up to 200 other
files of the format, which are not counted. Every reader read a file once, and a time is only compared with times of the
same block. For the intervals the blocks were drawn again 10,000 times. We call a reader quicker only where the interval
lies on one side of 1, by at least a twentieth of its width, and DocTwill only where the ratio also holds in each of the
two halves of the public files.

Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
DocTwill reads a PDF of two pages or more, and larger Office files, on up to four threads, Tika on the calling thread
([how each reader was run](../benchmarks/speed/README.md)).

The five formats together, on the files that both read, seconds of the other reader to seconds of `load()`, and their
ratio with its 95 % interval: Tika 5,091 to 1,579 (3.22, 3.11 to 3.34), Tika's plain text 4,515 to 1,579 (2.86, 2.76 to
2.96), Xberg 5,058 to 1,593 (3.17, 3.05 to 3.32), MarkItDown 53,057 to 1,104 (48.1, 47.2 to 48.9) and Docling 405,597 to
1,186 (342, 333 to 351).

DOC, XLS, PPT and drawings are in none of the averages. In the same form, with the number of files that both read, that
is, whose text has at least one letter or digit:

- **DOC**, 4,993 of 5,000 files: Tika 68.4 to 22.4 (3.06, 2.91 to 3.22) on 4,992; Tika's plain text 63.7 to 22.4 (2.84,
  2.72 to 2.98) on 4,992; Xberg 30.7 to 21.6 (1.42, 1.35 to 1.50) on 4,952; Docling 16,384 to 20.6 (795, 743 to 853) on
  4,887. 0.5.0 takes 1.00 times as long with `load()` and 1.00 with `ingest()`. MarkItDown takes none.
- **XLS**, 4,925 of 4,928 files: Tika 192.3 to 33.9 (5.68, 5.39 to 5.95) on 4,908; Tika's plain text 159.0 to 33.9
  (4.69, 4.47 to 4.90) on 4,908; Xberg 82.5 to 24.0 (3.44, 3.10 to 3.84) on 4,742; MarkItDown 3,204 to 23.8 (135, 128 to
  142) on 4,825; Docling 8,901 to 30.4 (293, 270 to 322) on 4,779. 0.5.0 takes 1.05 times as long with `load()` and 1.17
  with `ingest()`.
- **PPT**, 2,998 of 3,000 files: Tika 129.8 to 15.8 (8.23, 7.82 to 8.61) on 2,979; Tika's plain text 125.1 to 15.8
  (7.93, 7.64 to 8.20) on 2,979; Xberg 25.2 to 15.2 (1.66, 1.50 to 1.82) on 2,918; Docling 6,877 to 15.0 (458, 434 to
  482) on 2,959. 0.5.0 takes 1.01 times as long with `load()` and 1.01 with `ingest()`. MarkItDown takes none.
- **DWG**, 4,468 of 4,473 files: Tika 4.1 to 191.9 (0.02, 0.02 to 0.03) on 2,461, with text from only 199; Tika's plain
  text 3.9 to 191.9 (0.02, 0.01 to 0.03) on 2,461, with text from only 196. 0.5.0 takes 1.00 times as long with `load()`
  and 1.00 with `ingest()`. Xberg, MarkItDown and Docling take none.
- **DXF**, 4,792 of 4,796 files: Tika 0.4 to 0.3 (1.10, 0.62 to 2.72) on 55, with text from only 55; Tika's plain text
  0.3 to 0.3 (0.86, 0.49 to 2.19) on 55, with text from only 55; Xberg 344.1 to 158.8 (2.17, 2.02 to 2.33) on 4,762;
  MarkItDown 113.4 to 131.7 (0.86, 0.80 to 0.93) on 4,105. 0.5.0 takes 1.00 times as long with `load()` and 1.00 with
  `ingest()`. Docling takes none.

No reader took more than 300 seconds for one of these files.

Their memory ↓, MiB, DocTwill with 0.4.0: the median file / the highest of the files from which every reader with a
number got text (DOC 4,848, XLS 4,537, PPT 2,888, DWG 4,466, DXF 4,105). Too few: it read fewer than half of the files.

| Reader | DOC | XLS | PPT | DWG | DXF |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 115 / 448 | **123** / **362** | **126** / 370 | 263 / 3,143 | 192 / 1,491 |
| DocTwill `ingest()` | 119 / 459 | 133 / 695 | 132 / 375 | 313 / 4,242 | 236 / 1,634 |
| Tika | 653 / 1,391 | 944 / 2,742 | 769 / 2,705 | too few | too few |
| Tika, plain text | 652 / 1,475 | 753 / 2,123 | 712 / 3,293 | too few | too few |
| Xberg | **98** / **149** | 198 / 367 | 153 / **352** | takes none | 215 / **420** |
| MarkItDown | takes none | 251 / 1,269 | takes none | takes none | **185** / 582 |
| Docling † | 1,146 / 4,384 | 1,101 / 5,115 | 1,315 / 4,203 | takes none | takes none |

The first document, DocTwill with 0.4.0, for nearly every process the same PDF, from the start of the process to the end
of the file, the median over the processes that read PDF:

| Reader | First document ↓, ms |
| --- | ---: |
| DocTwill `load()` | 68 |
| DocTwill `ingest()` | 159 |
| Tika | 1,498 |
| Tika, plain text | 1,482 |
| Xberg | 234 |
| MarkItDown | 2,133 |
| Docling † | 12,063 |
| PyMuPDF4LLM † | 1,901 |

## Each grader on its own

The numbers of accuracy on this page are by the verdicts of two of three language models, TypeSafe Jev 1.16, Gemini 4
Hydrogen and Qwen3.8 Flash Next with thinking, except here ([rule 22](../benchmarks/claims/CONDITIONS-040.md)). Each of
the three graded every reply alone. Qwen had written the replies, for all readers alike, and was not told whose passages
it had. All three gave the same verdict, right, wrong or refused, on 97.1 % of the 71,416 replies; Fleiss' kappa, which
counts only the agreement beyond chance and is 1 where all agree, is 0.95. What two of three say, Jev says on 98.1 %,
Hydrogen on 99.7 % and Qwen on 99.3 % of them. Where a grader gave no verdict, its word counts as wrong: Qwen gave none
on 64 of them.

On 237 replies that a Claude agent labelled two of three agree with the label on 96.6 % (94.1 % to 98.7 %), Jev on 95.4
% (92.4 % to 97.9 %), Hydrogen on 96.2 % (93.7 % to 98.3 %) and Qwen on 97.0 % (94.5 % to 98.7 %).

A lead is claimed only where two of three and each of the three alone show it beyond the measuring error.

Accuracy in %: two of three / Jev / Hydrogen / Qwen. The mean of the five formats:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file |
| --- | ---: | ---: |
| DocTwill `load()` | 84.2 / 82.7 / 84.2 / 83.6 | 86.3 / 84.8 / 86.4 / 85.7 |
| DocTwill `ingest()` | 87.2 / 85.6 / 87.4 / 86.7 | 88.4 / 86.6 / 88.6 / 87.7 |
| Tika | 85.7 / 84.1 / 86.0 / 85.1 | 87.5 / 85.6 / 87.8 / 86.8 |
| Tika, plain text | 85.9 / 84.4 / 86.1 / 85.4 | 86.7 / 85.0 / 86.9 / 86.2 |
| Xberg | 81.9 / 80.1 / 82.0 / 81.3 | 83.5 / 81.4 / 83.7 / 82.9 |
| MarkItDown | 80.7 / 79.1 / 80.7 / 80.2 | 82.9 / 81.1 / 82.9 / 82.3 |
| Docling † | 76.0 / 74.7 / 76.2 / 75.4 | 77.3 / 75.9 / 77.5 / 76.7 |

Accuracy ↑ by format, searching all files:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.8 / 79.7 / 80.9 / 80.8 | 95.5 / 94.6 / 95.5 / 94.9 | 87.9 / 87.0 / 88.1 / 87.6 | 81.0 / 77.7 / 80.9 / 79.4 | 75.5 / 74.6 / 75.5 / 75.2 |
| DocTwill `ingest()` | 81.6 / 80.2 / 81.8 / 81.4 | 95.9 / 94.9 / 96.0 / 95.4 | 92.0 / 91.1 / 92.0 / 91.8 | 86.4 / 83.0 / 86.9 / 85.1 | 80.2 / 79.0 / 80.5 / 79.6 |
| Tika | 80.1 / 79.0 / 80.3 / 80.0 | 94.7 / 93.5 / 94.9 / 94.3 | 92.1 / 91.1 / 92.7 / 91.7 | 84.0 / 80.3 / 84.3 / 82.4 | 77.5 / 76.6 / 77.5 / 77.2 |
| Tika, plain text | 80.4 / 79.2 / 80.4 / 80.3 | 95.5 / 94.4 / 95.5 / 95.2 | 91.8 / 90.9 / 92.0 / 91.5 | 83.4 / 79.7 / 83.7 / 81.9 | 78.5 / 77.5 / 78.6 / 78.3 |
| Xberg | 76.6 / 75.1 / 76.3 / 76.5 | 93.9 / 93.0 / 94.3 / 93.3 | 87.0 / 86.1 / 87.5 / 86.6 | 81.1 / 77.6 / 81.1 / 79.6 | 70.8 / 68.8 / 71.0 / 70.5 |
| MarkItDown | 77.6 / 76.3 / 77.6 / 77.7 | 94.9 / 93.9 / 94.9 / 94.3 | 90.6 / 89.6 / 90.8 / 90.0 | 77.1 / 74.1 / 77.0 / 76.0 | 63.5 / 61.5 / 63.3 / 63.0 |
| Docling † | 73.5 / 72.5 / 73.7 / 73.1 | 90.4 / 89.5 / 90.4 / 89.6 | 86.3 / 85.5 / 86.9 / 85.8 | 66.9 / 64.3 / 66.9 / 65.9 | 62.7 / 61.5 / 62.9 / 62.7 |

Accuracy ↑ by format, given the right file:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 81.7 / 80.6 / 81.9 / 81.7 | 94.7 / 93.3 / 94.7 / 93.9 | 88.5 / 87.9 / 88.5 / 88.2 | 83.6 / 80.4 / 83.7 / 82.0 | 83.0 / 81.6 / 83.0 / 82.6 |
| DocTwill `ingest()` | 81.7 / 80.4 / 81.9 / 81.4 | 94.9 / 93.3 / 95.1 / 94.3 | 92.5 / 91.7 / 92.7 / 92.3 | 87.6 / 83.7 / 87.9 / 86.0 | 85.1 / 84.0 / 85.3 / 84.5 |
| Tika | 81.1 / 79.7 / 81.2 / 80.9 | 93.9 / 92.3 / 94.3 / 93.5 | 92.3 / 91.1 / 92.8 / 92.0 | 86.7 / 82.7 / 87.0 / 85.0 | 83.4 / 82.0 / 83.5 / 82.9 |
| Tika, plain text | 80.4 / 79.3 / 80.7 / 80.3 | 93.8 / 92.5 / 93.9 / 93.3 | 92.0 / 90.8 / 92.1 / 91.8 | 84.9 / 81.4 / 85.1 / 83.3 | 82.4 / 80.9 / 82.6 / 82.0 |
| Xberg | 77.2 / 75.6 / 77.5 / 77.1 | 93.8 / 92.8 / 94.1 / 93.0 | 87.3 / 86.4 / 87.8 / 87.0 | 84.7 / 80.4 / 84.4 / 83.3 | 74.3 / 72.0 / 74.5 / 74.0 |
| MarkItDown | 77.3 / 76.3 / 77.5 / 77.3 | 94.1 / 93.0 / 94.3 / 93.5 | 90.9 / 89.9 / 91.1 / 90.2 | 81.0 / 77.1 / 80.9 / 80.1 | 71.1 / 69.1 / 70.9 / 70.6 |
| Docling † | 73.8 / 72.9 / 74.5 / 73.5 | 89.8 / 88.8 / 89.8 / 89.0 | 86.3 / 85.7 / 86.7 / 85.8 | 70.1 / 67.3 / 70.1 / 69.3 | 66.3 / 64.8 / 66.4 / 66.1 |

PyMuPDF4LLM, which we ran on PDF only: 77.8 / 76.7 / 77.7 / 77.7 searching all files, 78.3 / 77.3 / 78.6 / 78.3 given
the right file.

The blocks beside the mean, accuracy ↑ in %, for DWG and DXF the number of right answers ↑:

| Reader | Formulas and macros, all files | Formulas and macros, right file | Merged cells, all files | Merged cells, right file | DWG, answers counted, all files | DWG, answers counted, right file | DXF, answers counted, all files | DXF, answers counted, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 16.6 / 17.8 / 16.5 / 16.1 | 18.0 / 18.8 / 18.0 / 17.6 | 70.0 / 68.9 / 70.0 / 67.8 | 73.3 / 73.3 / 73.3 / 71.1 | 263 / 255 / 266 / 262 | 266 / 258 / 269 / 265 | 170 / 163 / 170 / 170 | 185 / 174 / 186 / 185 |
| DocTwill `ingest()` | 58.2 / 59.6 / 57.7 / 57.1 | 62.0 / 62.3 / 62.9 / 61.3 | 83.3 / 82.2 / 83.3 / 81.1 | 84.4 / 83.3 / 84.4 / 82.2 | 259 / 253 / 262 / 259 | 264 / 257 / 269 / 264 | 170 / 161 / 171 / 170 | 185 / 175 / 185 / 186 |
| Tika | 19.8 / 21.5 / 20.4 / 19.6 | 19.7 / 21.1 / 19.7 / 19.3 | 80.0 / 78.9 / 80.0 / 76.7 | 80.0 / 80.0 / 81.1 / 76.7 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 17 / 16 / 18 / 17 | 27 / 26 / 27 / 25 |
| Tika, plain text | 19.4 / 20.9 / 19.4 / 18.9 | 19.2 / 20.5 / 19.2 / 18.9 | 81.1 / 80.0 / 81.1 / 78.9 | 83.3 / 82.2 / 83.3 / 81.1 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 16 / 16 / 16 / 15 | 27 / 27 / 27 / 25 |
| Xberg | 15.1 / 15.1 / 15.2 / 14.3 | 14.9 / 14.9 / 14.9 / 14.4 | 64.4 / 63.3 / 65.6 / 63.3 | 65.6 / 65.6 / 66.7 / 64.4 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 91 / 89 / 92 / 91 | 135 / 130 / 136 / 133 |
| MarkItDown | 12.4 / 12.3 / 12.3 / 12.4 | 13.4 / 13.4 / 13.4 / 13.5 | 71.1 / 70.0 / 72.2 / 68.9 | 73.3 / 72.2 / 74.4 / 71.1 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 67 / 63 / 67 / 66 | 106 / 102 / 107 / 104 |
| Docling † | 14.2 / 14.6 / 14.2 / 13.2 | 13.9 / 14.6 / 13.9 / 12.9 | 58.9 / 57.8 / 58.9 / 58.9 | 62.2 / 61.1 / 62.2 / 62.2 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 |

## Each set on its own

Everything above counts all questions as one. They came in six sets, and only here do the sets stand apart. All of them
were public before 0.5.0 was finished, so none is blind for it, and sets A to E were partly used while the reader was
being developed.

<a id="how-often-each-set-was-read"></a>
<a id="the-five-question-sets"></a>

### The six question sets

- **Set F, public files, fourth draw**, the newest. Two AI sessions that have not worked on the reader wrote it. 1,063
  questions on 380 files, 121 of them in the block on formulas and macros of workbooks (114 written for it and 7 others
  that ask about the same). 90 more, on 49 files, ask about [merged cells](#questions-about-merged-cells); they stand by
  themselves and are in no mean.
- **Set E, public files, third draw**: 1,014 questions on 362 files, 102 of them in the block on formulas and macros of
  workbooks; six further questions were left out, for the reason given in [the
  rules](../benchmarks/claims/CONDITIONS-032.md).
- **Set D, public files, second draw**: 1,044 questions on 385 files, 107 of them in the block on formulas and macros of
  workbooks.
- **Set C, public files, first draw**: 920 questions on 366 files.
- **Set A, benchmark files**: files of the benchmark corpus, chosen by their SHA-256.
- **Set B, newly collected documents**: 197 documents, 38 to 40 in each of the five main formats, from makers, languages
  and programs that the benchmark corpus does not have.

|  | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Questions with an answer in their file, the five main formats | 676 | 618 | 652 | 614 | 533 | 532 |
| Files of these questions | 282 | 270 | 276 | 270 | 192 | 197 |

Every set is computed by the same rule, with 2,000 resamplings of each format's files for the intervals. The main number
of a set is the mean of the five main formats, each format counting once. A format counts by the mean over its makers
where one maker made more than a fifth of its files, and the XLSM values always do; else by its questions. Beside each
value stands its 95 % interval.

### Accuracy by set

**Accuracy ↑, searching all files**

| Reader | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 84.5 % (81.4 % to 87.7 %) | 90.0 % (86.9 % to 92.8 %) | 84.7 % (81.0 % to 88.2 %) | 87.0 % (83.9 % to 89.9 %) | 76.7 % (71.1 % to 81.9 %) | 87.9 % (84.8 % to 90.6 %) |
| DocTwill `ingest()` | 87.7 % (84.7 % to 90.4 %) | 89.8 % (86.7 % to 92.7 %) | 87.7 % (84.4 % to 90.8 %) | 89.8 % (86.9 % to 92.6 %) | 80.7 % (75.9 % to 85.3 %) | 90.9 % (87.8 % to 93.6 %) |
| Tika | 85.3 % (82.1 % to 88.5 %) | 90.0 % (87.0 % to 92.9 %) | 87.6 % (84.1 % to 90.7 %) | 88.2 % (84.9 % to 91.4 %) | 77.6 % (72.3 % to 82.5 %) | 87.7 % (84.3 % to 90.6 %) |
| Tika, plain text | 86.1 % (83.1 % to 89.3 %) | 90.4 % (87.5 % to 93.2 %) | 86.3 % (82.7 % to 89.5 %) | 89.7 % (86.6 % to 92.8 %) | 77.9 % (72.5 % to 82.9 %) | 87.7 % (84.2 % to 90.8 %) |
| Xberg | 82.5 % (79.1 % to 85.8 %) | 86.1 % (82.6 % to 89.3 %) | 82.9 % (79.0 % to 86.5 %) | 85.8 % (82.3 % to 89.0 %) | 71.3 % (65.5 % to 77.0 %) | 85.9 % (82.4 % to 88.9 %) |
| MarkItDown | 79.3 % (75.5 % to 82.9 %) | 85.7 % (82.3 % to 89.1 %) | 81.8 % (77.8 % to 85.6 %) | 83.2 % (79.3 % to 87.0 %) | 72.7 % (67.6 % to 77.8 %) | 86.3 % (82.8 % to 89.4 %) |
| Docling † | 77.0 % (73.1 % to 80.6 %) | 78.4 % (74.4 % to 82.2 %) | 76.2 % (71.9 % to 80.4 %) | 79.0 % (75.0 % to 82.8 %) | 73.7 % (67.8 % to 78.9 %) | 77.5 % (73.5 % to 81.4 %) |

**Accuracy ↑, given the right file**

| Reader | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw | Set A, benchmark files | Set B, newly collected documents |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.0 % (83.0 % to 89.0 %) | 89.4 % (86.3 % to 92.2 %) | 85.7 % (82.1 % to 88.9 %) | 87.6 % (84.4 % to 90.6 %) | 82.2 % (77.2 % to 86.5 %) | 89.3 % (86.5 % to 91.9 %) |
| DocTwill `ingest()` | 87.5 % (84.6 % to 90.3 %) | 90.5 % (87.7 % to 93.0 %) | 87.7 % (84.6 % to 90.6 %) | 89.5 % (86.7 % to 92.2 %) | 83.3 % (78.5 % to 87.7 %) | 90.6 % (87.5 % to 93.4 %) |
| Tika | 86.1 % (83.1 % to 89.0 %) | 91.3 % (88.4 % to 94.0 %) | 87.2 % (83.7 % to 90.3 %) | 88.8 % (85.8 % to 91.7 %) | 82.5 % (77.4 % to 86.5 %) | 89.3 % (86.0 % to 92.1 %) |
| Tika, plain text | 86.2 % (83.2 % to 89.1 %) | 90.0 % (87.0 % to 92.8 %) | 86.2 % (82.7 % to 89.3 %) | 89.4 % (86.5 % to 92.3 %) | 80.2 % (75.3 % to 84.6 %) | 87.5 % (83.9 % to 90.7 %) |
| Xberg | 83.4 % (80.0 % to 86.7 %) | 87.1 % (83.7 % to 90.2 %) | 82.4 % (78.2 % to 86.0 %) | 86.4 % (83.0 % to 89.5 %) | 78.0 % (72.6 % to 82.7 %) | 87.1 % (83.8 % to 90.3 %) |
| MarkItDown | 81.3 % (77.5 % to 85.0 %) | 87.2 % (83.9 % to 90.4 %) | 81.0 % (76.9 % to 84.8 %) | 83.8 % (80.0 % to 87.6 %) | 76.1 % (70.9 % to 80.7 %) | 88.4 % (84.8 % to 91.4 %) |
| Docling † | 77.3 % (73.5 % to 80.9 %) | 78.4 % (74.3 % to 82.1 %) | 76.5 % (72.4 % to 80.6 %) | 79.0 % (75.0 % to 82.7 %) | 77.6 % (71.8 % to 82.9 %) | 77.4 % (73.4 % to 81.3 %) |

PyMuPDF4LLM, which we ran on PDF only, has no mean of the five formats; its shares of each set stand below, under PDF.

### DocTwill and Tika by set

The mean of the five formats, each format once, on the questions whose answer is in their file, and the difference to
Tika in points, paired by question, with its 95 % interval; the verdicts of two of three graders. The second row of a
set has Tika's plain text in the place of its Markdown. Nothing is claimed for a single set ([rule
22](../benchmarks/claims/CONDITIONS-040.md)).

Accuracy ↑ searching all files; in the two last columns above 0 is better for DocTwill:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw | 676 | 84.5 % | 87.7 % | 85.3 % | −0.8 (−3.5 to +1.8) | +2.3 (−0.4 to +5.1) |
| Set F, public files, fourth draw, Tika's plain text | 676 | 84.5 % | 87.7 % | 86.1 % | −1.7 (−4.3 to +0.8) | +1.5 (−1.1 to +4.0) |
| Set E, public files, third draw | 618 | 90.0 % | 89.8 % | 90.0 % | 0.0 (−2.0 to +2.1) | −0.2 (−2.7 to +2.2) |
| Set E, public files, third draw, Tika's plain text | 618 | 90.0 % | 89.8 % | 90.4 % | −0.5 (−2.6 to +1.6) | −0.6 (−3.0 to +1.8) |
| Set D, public files, second draw | 652 | 84.7 % | 87.7 % | 87.6 % | −2.8 (−5.1 to −0.5) | +0.2 (−1.8 to +2.2) |
| Set D, public files, second draw, Tika's plain text | 652 | 84.7 % | 87.7 % | 86.3 % | −1.5 (−3.9 to +0.7) | +1.4 (−0.4 to +3.4) |
| Set C, public files, first draw | 614 | 87.0 % | 89.8 % | 88.2 % | −1.2 (−3.7 to +1.3) | +1.6 (−0.6 to +3.9) |
| Set C, public files, first draw, Tika's plain text | 614 | 87.0 % | 89.8 % | 89.7 % | −2.7 (−5.2 to −0.3) | +0.1 (−2.1 to +2.4) |
| Set A, benchmark files | 533 | 76.7 % | 80.7 % | 77.6 % | −0.9 (−2.8 to +0.9) | +3.1 (−1.1 to +7.6) |
| Set A, benchmark files, Tika's plain text | 533 | 76.7 % | 80.7 % | 77.9 % | −1.2 (−4.3 to +1.5) | +2.8 (−0.9 to +6.8) |
| Set B, newly collected documents | 532 | 87.9 % | 90.9 % | 87.7 % | +0.2 (−2.5 to +2.9) | +3.3 (+0.3 to +6.3) |
| Set B, newly collected documents, Tika's plain text | 532 | 87.9 % | 90.9 % | 87.7 % | +0.1 (−2.5 to +3.0) | +3.2 (−0.04 to +6.6) |

Accuracy ↑ given the right file; in the two last columns above 0 is better for DocTwill:

| Set | Questions | DocTwill `load()` | DocTwill `ingest()` | Tika | `load()` minus Tika | `ingest()` minus Tika |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F, public files, fourth draw | 676 | 86.0 % | 87.5 % | 86.1 % | −0.1 (−2.7 to +2.3) | +1.4 (−1.3 to +4.1) |
| Set F, public files, fourth draw, Tika's plain text | 676 | 86.0 % | 87.5 % | 86.2 % | −0.2 (−2.7 to +2.1) | +1.3 (−1.3 to +3.9) |
| Set E, public files, third draw | 618 | 89.4 % | 90.5 % | 91.3 % | −1.9 (−4.0 to +0.1) | −0.8 (−3.4 to +1.6) |
| Set E, public files, third draw, Tika's plain text | 618 | 89.4 % | 90.5 % | 90.0 % | −0.7 (−2.8 to +1.5) | +0.5 (−2.3 to +3.1) |
| Set D, public files, second draw | 652 | 85.7 % | 87.7 % | 87.2 % | −1.5 (−3.6 to +0.6) | +0.5 (−1.2 to +2.5) |
| Set D, public files, second draw, Tika's plain text | 652 | 85.7 % | 87.7 % | 86.2 % | −0.5 (−2.7 to +1.6) | +1.5 (−0.3 to +3.4) |
| Set C, public files, first draw | 614 | 87.6 % | 89.5 % | 88.8 % | −1.2 (−3.5 to +1.2) | +0.7 (−1.7 to +2.9) |
| Set C, public files, first draw, Tika's plain text | 614 | 87.6 % | 89.5 % | 89.4 % | −1.8 (−4.1 to +0.4) | 0.0 (−2.4 to +2.5) |
| Set A, benchmark files | 533 | 82.2 % | 83.3 % | 82.5 % | −0.3 (−1.6 to +1.3) | +0.8 (−2.4 to +4.0) |
| Set A, benchmark files, Tika's plain text | 533 | 82.2 % | 83.3 % | 80.2 % | +2.0 (−0.1 to +4.4) | +3.1 (−0.8 to +7.0) |
| Set B, newly collected documents | 532 | 89.3 % | 90.6 % | 89.3 % | 0.0 (−2.6 to +2.8) | +1.4 (−1.5 to +4.4) |
| Set B, newly collected documents, Tika's plain text | 532 | 89.3 % | 90.6 % | 87.5 % | +1.8 (−1.0 to +4.6) | +3.1 (+0.2 to +6.1) |

### The five formats by set

**PDF**, accuracy ↑ in %:

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.0 | 80.0 | 90.1 | 89.3 | 67.5 | 66.7 | 82.8 | 81.9 | 84.0 | 88.4 | 90.4 | 89.5 |
| DocTwill `ingest()` | 80.0 | 80.7 | 89.3 | 89.3 | 65.9 | 63.5 | 82.8 | 81.0 | 86.3 | 89.4 | 91.2 | 90.4 |
| Tika | 79.3 | 80.0 | 89.3 | 90.9 | 67.5 | 66.7 | 80.2 | 79.3 | 85.7 | 88.1 | 86.8 | 86.8 |
| Tika, plain text | 78.6 | 80.0 | 88.4 | 87.6 | 67.5 | 65.9 | 83.6 | 80.2 | 84.6 | 84.8 | 90.4 | 89.5 |
| Xberg | 75.7 | 73.6 | 82.6 | 85.1 | 64.3 | 63.5 | 75.0 | 75.0 | 81.5 | 85.7 | 88.6 | 88.6 |
| MarkItDown | 73.6 | 73.6 | 86.0 | 86.8 | 63.5 | 61.1 | 78.4 | 76.7 | 84.9 | 83.7 | 87.7 | 86.8 |
| Docling † | 75.0 | 74.3 | 81.0 | 84.3 | 57.9 | 57.1 | 74.1 | 69.8 | 75.6 | 82.2 | 79.8 | 78.9 |
| PyMuPDF4LLM † | 70.0 | 70.7 | 86.0 | 87.6 | 62.7 | 61.1 | 80.2 | 79.3 | 82.9 | 84.6 | 90.4 | 89.5 |

Behind the columns: set F 140 questions; set E 121 questions; set D 126 questions; set C 116 questions; set A 15 makers,
186 questions; set B 114 questions.

**Word**, accuracy ↑ in %:

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 95.3 | 91.5 | 94.4 | 93.7 | 99.2 | 97.7 | 94.4 | 94.4 | 84.5 | 89.3 | 95.1 | 97.1 |
| DocTwill `ingest()` | 94.6 | 93.0 | 95.2 | 94.4 | 97.7 | 96.9 | 97.2 | 96.3 | 89.3 | 85.7 | 95.1 | 95.1 |
| Tika | 93.0 | 86.8 | 92.9 | 95.2 | 97.7 | 96.1 | 94.4 | 93.5 | 84.5 | 89.3 | 97.1 | 99.0 |
| Tika, plain text | 93.0 | 89.9 | 94.4 | 92.9 | 97.7 | 95.3 | 97.2 | 95.4 | 89.3 | 89.3 | 96.1 | 96.1 |
| Xberg | 89.1 | 89.1 | 93.7 | 93.7 | 98.4 | 96.1 | 96.3 | 95.4 | 79.2 | 87.5 | 95.1 | 96.1 |
| MarkItDown | 93.0 | 90.7 | 93.7 | 94.4 | 98.4 | 96.1 | 95.4 | 93.5 | 79.2 | 83.9 | 98.1 | 99.0 |
| Docling † | 86.8 | 88.4 | 92.1 | 90.5 | 93.8 | 93.0 | 88.9 | 88.9 | 87.5 | 80.4 | 90.3 | 88.3 |

Behind the columns: set F 129 questions; set E 126 questions; set D 129 questions; set C 108 questions; set A 7 makers,
32 questions; set B 103 questions. In set A Word rests on 7 makers, too few for a claim by our rules.

**PowerPoint**, accuracy ↑ in %:

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 85.5 | 87.6 | 91.6 | 91.6 | 85.2 | 88.0 | 89.5 | 87.9 | 85.0 | 87.1 | 90.9 | 89.1 |
| DocTwill `ingest()` | 91.0 | 92.4 | 91.6 | 92.4 | 92.3 | 92.3 | 92.7 | 92.7 | 80.4 | 83.5 | 96.4 | 96.4 |
| Tika | 91.0 | 91.7 | 94.1 | 93.3 | 90.8 | 92.3 | 92.7 | 91.9 | 87.1 | 87.1 | 94.5 | 94.5 |
| Tika, plain text | 91.7 | 91.7 | 93.3 | 93.3 | 90.8 | 90.8 | 91.9 | 93.5 | 83.9 | 83.9 | 94.5 | 93.6 |
| Xberg | 85.5 | 86.2 | 89.9 | 89.9 | 86.6 | 85.2 | 87.1 | 87.9 | 87.5 | 90.6 | 87.3 | 88.2 |
| MarkItDown | 86.9 | 88.3 | 89.1 | 89.9 | 90.1 | 90.8 | 92.7 | 92.7 | 87.1 | 83.9 | 97.3 | 96.4 |
| Docling † | 83.4 | 84.8 | 88.2 | 88.2 | 84.5 | 85.2 | 88.7 | 88.7 | 90.6 | 87.5 | 87.3 | 85.5 |

Behind the columns: set F 145 questions; set E 119 questions; set D 142 questions; set C 124 questions; set A 4 makers,
31 questions; set B 110 questions. In set A PowerPoint rests on 4 makers, too few for a claim by our rules.

**Excel**, accuracy ↑ in %:

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.6 | 84.9 | 87.2 | 83.2 | 84.3 | 85.1 | 79.7 | 82.6 | 71.9 | 84.4 | 77.0 | 81.0 |
| DocTwill `ingest()` | 90.6 | 89.9 | 84.8 | 88.0 | 91.8 | 92.5 | 84.8 | 84.8 | 81.2 | 84.4 | 81.0 | 83.0 |
| Tika | 82.7 | 85.6 | 87.2 | 88.0 | 90.3 | 88.8 | 86.2 | 87.7 | 71.9 | 84.4 | 78.0 | 84.0 |
| Tika, plain text | 83.5 | 84.2 | 86.4 | 85.6 | 86.6 | 88.8 | 87.0 | 87.7 | 71.9 | 79.7 | 78.0 | 79.0 |
| Xberg | 82.7 | 87.1 | 82.4 | 84.0 | 83.6 | 84.3 | 87.7 | 89.9 | 62.5 | 78.1 | 77.0 | 80.0 |
| MarkItDown | 79.1 | 82.0 | 80.8 | 84.0 | 80.6 | 79.9 | 75.4 | 81.2 | 65.6 | 76.6 | 75.0 | 80.0 |
| Docling † | 69.8 | 71.2 | 64.8 | 64.0 | 68.7 | 70.1 | 67.4 | 71.0 | 60.9 | 81.2 | 66.0 | 68.0 |

Behind the columns: set F 139 questions; set E 125 questions; set D 134 questions; set C 138 questions; set A 64
questions; set B 100 questions.

**Excel with macros**, accuracy ↑ in %:

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file | Set A, all files | Set A, right file | Set B, all files | Set B, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 81.0 | 86.2 | 86.6 | 89.1 | 87.5 | 90.8 | 88.6 | 91.4 | 58.2 | 61.8 | 85.9 | 89.6 |
| DocTwill `ingest()` | 82.0 | 81.3 | 88.2 | 88.2 | 91.0 | 93.3 | 91.7 | 92.6 | 66.5 | 73.3 | 91.0 | 88.3 |
| Tika | 80.5 | 86.2 | 86.6 | 89.1 | 91.5 | 92.0 | 87.7 | 91.7 | 59.0 | 63.5 | 81.9 | 81.9 |
| Tika, plain text | 84.0 | 85.2 | 89.7 | 90.8 | 88.8 | 90.0 | 88.9 | 90.4 | 59.9 | 63.3 | 79.6 | 79.2 |
| Xberg | 79.3 | 81.0 | 81.9 | 82.6 | 81.5 | 82.7 | 83.0 | 83.6 | 45.6 | 47.8 | 81.4 | 82.7 |
| MarkItDown | 64.0 | 72.1 | 79.2 | 81.0 | 76.3 | 77.3 | 74.1 | 75.0 | 46.7 | 52.2 | 73.2 | 79.5 |
| Docling † | 69.8 | 68.0 | 65.9 | 65.2 | 76.2 | 77.1 | 75.9 | 76.5 | 53.7 | 56.9 | 64.2 | 66.5 |

Behind the columns: set F 55 makers, 123 questions; set E 46 makers, 127 questions; set D 50 makers, 121 questions; set
C 54 makers, 128 questions; set A 42 makers, 220 questions; set B 37 makers, 105 questions.

### DOC, XLS, PPT and drawings by set

One table for each format, not in the mean, counted by the questions. A reader that reads fewer than half of a format's
public files has no row: MarkItDown under DOC and PPT; Xberg, MarkItDown and Docling under DWG; Docling under DXF.

**DOC**, accuracy ↑ in % (set F 33 questions; set E 43 questions; set D 43 questions; set C 46 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 87.9 | 87.9 | 93.0 | 90.7 | 97.7 | 95.3 | 100.0 | 100.0 |
| DocTwill `ingest()` | 90.9 | 87.9 | 95.3 | 90.7 | 95.3 | 95.3 | 97.8 | 95.7 |
| Tika | 87.9 | 87.9 | 95.3 | 93.0 | 97.7 | 93.0 | 97.8 | 93.5 |
| Tika, plain text | 87.9 | 87.9 | 95.3 | 95.3 | 100.0 | 97.7 | 97.8 | 95.7 |
| Xberg | 81.8 | 81.8 | 86.0 | 88.4 | 97.7 | 95.3 | 97.8 | 95.7 |
| Docling † | 78.8 | 78.8 | 93.0 | 90.7 | 69.8 | 69.8 | 97.8 | 95.7 |

**XLS**, accuracy ↑ in % (set F 36 questions; set E 45 questions; set D 43 questions; set C 43 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 69.4 | 80.6 | 80.0 | 91.1 | 81.4 | 81.4 | 74.4 | 79.1 |
| DocTwill `ingest()` | 88.9 | 88.9 | 91.1 | 88.9 | 88.4 | 90.7 | 74.4 | 76.7 |
| Tika | 77.8 | 86.1 | 91.1 | 93.3 | 90.7 | 93.0 | 81.4 | 79.1 |
| Tika, plain text | 83.3 | 88.9 | 86.7 | 91.1 | 90.7 | 88.4 | 79.1 | 76.7 |
| Xberg | 75.0 | 88.9 | 84.4 | 84.4 | 83.7 | 86.0 | 79.1 | 81.4 |
| MarkItDown | 77.8 | 86.1 | 77.8 | 84.4 | 86.0 | 86.0 | 83.7 | 83.7 |
| Docling † | 55.6 | 58.3 | 57.8 | 57.8 | 65.1 | 65.1 | 72.1 | 72.1 |

**PPT**, accuracy ↑ in % (set F 33 questions; set E 47 questions; set D 46 questions; set C 45 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 90.9 | 87.9 | 93.6 | 93.6 | 93.5 | 89.1 | 95.6 | 95.6 |
| DocTwill `ingest()` | 100.0 | 100.0 | 100.0 | 100.0 | 93.5 | 93.5 | 95.6 | 97.8 |
| Tika | 97.0 | 100.0 | 83.0 | 83.0 | 87.0 | 89.1 | 93.3 | 93.3 |
| Tika, plain text | 97.0 | 97.0 | 97.9 | 97.9 | 89.1 | 91.3 | 95.6 | 95.6 |
| Xberg | 90.9 | 93.9 | 87.2 | 85.1 | 91.3 | 89.1 | 97.8 | 95.6 |
| Docling † | 87.9 | 87.9 | 93.6 | 93.6 | 82.6 | 78.3 | 95.6 | 95.6 |

**DWG**, accuracy ↑ in % (set F 40 questions; set E 40 questions; set D 40 questions; set C 51 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 80.0 | 77.5 | 90.0 | 90.0 | 85.0 | 85.0 | 84.3 | 88.2 |
| DocTwill `ingest()` | 85.0 | 87.5 | 95.0 | 97.5 | 82.5 | 82.5 | 78.4 | 80.4 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Tika, plain text | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |

**DXF**, accuracy ↑ in % (set F 37 questions; set E 35 questions; set D 38 questions; set C 27 questions)

| Reader | Set F, all files | Set F, right file | Set E, all files | Set E, right file | Set D, all files | Set D, right file | Set C, all files | Set C, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 48.6 | 56.8 | 82.9 | 80.0 | 63.2 | 65.8 | 70.4 | 81.5 |
| DocTwill `ingest()` | 54.1 | 56.8 | 74.3 | 74.3 | 76.3 | 76.3 | 66.7 | 77.8 |
| Tika | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Tika, plain text | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| Xberg | 24.3 | 27.0 | 31.4 | 42.9 | 28.9 | 52.6 | 37.0 | 59.3 |
| MarkItDown | 10.8 | 16.2 | 22.9 | 34.3 | 13.2 | 23.7 | 33.3 | 40.7 |

Benchmark files (set A), DWG and DXF together (5 makers, 154 questions):

| Reader | Accuracy ↑, all files | Accuracy ↑, right file |
| --- | ---: | ---: |
| DocTwill `load()` | 63.3 % | 64.5 % |
| DocTwill `ingest()` | 61.1 % | 62.1 % |
| Tika | 0.0 % | 0.0 % |
| Tika, plain text | 0.0 % | 0.0 % |
| Xberg | 4.0 % | 8.0 % |
| MarkItDown | 8.0 % | 8.0 % |

### Formulas and macros by set

**Four sets have such a block**: 121 questions from 44 makers in set F, 102 from 39 makers in set E, 107 from 48 makers
in set D and 118 from 41 makers in set A. Each share is the mean over the makers of its set. Tika ran as installed and
also with its extraction of macros switched on. The second row of a set has Tika's plain text in the place of its
Markdown. The last columns give the difference in points, with its 95 % interval.

Accuracy ↑ given the right file; in the two last columns above 0 is better for DocTwill:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on | `ingest()` minus Tika | `ingest()` minus Tika, macros on |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F | 13.6 % | 59.7 % | 14.0 % | 58.9 % | +45.6 (+34.8 to +56.4) | +0.8 (−9.3 to +10.8) |
| Set F, Tika's plain text | 13.6 % | 59.7 % | 14.2 % | 57.2 % | +45.5 (+34.7 to +56.1) | +2.5 (−7.6 to +12.3) |
| Set E | 11.6 % | 61.9 % | 13.2 % | 61.9 % | +48.6 (+38.8 to +59.2) | 0.0 (−10.3 to +9.8) |
| Set E, Tika's plain text | 11.6 % | 61.9 % | 11.5 % | 60.1 % | +50.3 (+40.2 to +60.8) | +1.8 (−9.8 to +13.2) |
| Set D | 6.7 % | 62.1 % | 14.7 % | 67.7 % | +47.4 (+32.9 to +61.5) | −5.7 (−18.2 to +6.6) |
| Set D, Tika's plain text | 6.7 % | 62.1 % | 15.1 % | 70.3 % | +47.0 (+33.1 to +60.8) | −8.3 (−18.7 to +2.1) |

Accuracy ↑ searching all files; in the two last columns above 0 is better for DocTwill:

| Set | DocTwill `load()` | DocTwill `ingest()` | Tika | Tika, macros on | `ingest()` minus Tika | `ingest()` minus Tika, macros on |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Set F | 13.4 % | 52.3 % | 13.4 % | 43.6 % | +38.8 (+28.8 to +49.4) | +8.7 (−1.1 to +19.9) |
| Set F, Tika's plain text | 13.4 % | 52.3 % | 13.4 % | 40.5 % | +38.8 (+29.2 to +49.4) | +11.7 (+0.9 to +23.1) |
| Set E | 11.1 % | 60.6 % | 14.6 % | 54.4 % | +46.0 (+35.7 to +56.5) | +6.2 (−6.8 to +19.0) |
| Set E, Tika's plain text | 11.1 % | 60.6 % | 13.8 % | 57.0 % | +46.8 (+36.8 to +57.3) | +3.6 (−8.5 to +16.2) |
| Set D | 5.7 % | 60.7 % | 13.0 % | 61.0 % | +47.7 (+33.1 to +62.3) | −0.3 (−14.1 to +12.9) |
| Set D, Tika's plain text | 5.7 % | 60.7 % | 15.1 % | 58.0 % | +45.6 (+32.0 to +59.9) | +2.7 (−9.9 to +14.7) |

Set A, benchmark files, 41 makers, 118 questions:

| Reader | Accuracy ↑, all files | Accuracy ↑, right file |
| --- | ---: | ---: |
| DocTwill `load()` | 29.3 % | 32.9 % |
| DocTwill `ingest()` | 53.2 % | 58.9 % |
| Tika | 30.9 % | 30.0 % |
| Tika, plain text | 27.7 % | 29.1 % |
| Tika, macros on | 51.4 % | 55.7 % |
| Tika, plain text, macros on | 47.4 % | 52.7 % |
| Xberg | 21.9 % | 21.7 % |
| MarkItDown | 17.5 % | 19.1 % |
| Docling † | 25.5 % | 25.0 % |

### Questions without an answer in the file, by set

**Searching all files**, how often the answer rightly said that the file does not hold it ↑, and in brackets how often
it gave an answer all the same ↓:

| Reader | Set F, public files, fourth draw, 66 questions | Set E, public files, third draw, 58 questions | Set D, public files, second draw, 44 questions | Set C, public files, first draw, 59 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 58 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.0 % (3.0 %) | 98.3 % (1.7 %) | 97.7 % (2.3 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 97.0 % (3.0 %) | 98.3 % (1.7 %) | 97.7 % (2.3 %) | 94.9 % (5.1 %) | 94.6 % (5.4 %) | 100.0 % (0.0 %) |
| Tika | 100.0 % (0.0 %) | 98.3 % (1.7 %) | 100.0 % (0.0 %) | 93.2 % (6.8 %) | 96.4 % (3.6 %) | 100.0 % (0.0 %) |
| Tika, plain text | 97.0 % (3.0 %) | 98.3 % (1.7 %) | 100.0 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 96.6 % (3.4 %) |
| Xberg | 98.5 % (1.5 %) | 94.8 % (5.2 %) | 100.0 % (0.0 %) | 93.2 % (6.8 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |
| MarkItDown | 98.5 % (1.5 %) | 94.8 % (5.2 %) | 100.0 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (3.6 %) | 96.6 % (3.4 %) |
| Docling † | 97.0 % (3.0 %) | 98.3 % (1.7 %) | 100.0 % (0.0 %) | 98.3 % (1.7 %) | 96.4 % (3.6 %) | 98.3 % (1.7 %) |

**Given the right file**, how often the answer rightly said that the file does not hold it ↑, and in brackets how often
it gave an answer all the same ↓:

| Reader | Set F, public files, fourth draw, 66 questions | Set E, public files, third draw, 58 questions | Set D, public files, second draw, 44 questions | Set C, public files, first draw, 59 questions | Set A, benchmark files, 56 questions | Set B, newly collected documents, 58 questions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 95.5 % (3.0 %) | 100.0 % (0.0 %) | 97.7 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| DocTwill `ingest()` | 98.5 % (0.0 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 96.6 % (3.4 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| Tika | 97.0 % (1.5 %) | 98.3 % (1.7 %) | 97.7 % (0.0 %) | 93.2 % (6.8 %) | 96.4 % (1.8 %) | 100.0 % (0.0 %) |
| Tika, plain text | 98.5 % (0.0 %) | 96.6 % (3.4 %) | 97.7 % (0.0 %) | 91.5 % (8.5 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| Xberg | 97.0 % (1.5 %) | 96.6 % (3.4 %) | 97.7 % (0.0 %) | 93.2 % (6.8 %) | 92.9 % (1.8 %) | 98.3 % (1.7 %) |
| MarkItDown | 95.5 % (1.5 %) | 96.6 % (3.4 %) | 97.7 % (0.0 %) | 94.9 % (5.1 %) | 96.4 % (1.8 %) | 98.3 % (1.7 %) |
| Docling † | 98.5 % (1.5 %) | 100.0 % (0.0 %) | 100.0 % (0.0 %) | 98.3 % (1.7 %) | 91.1 % (1.8 %) | 93.1 % (1.7 %) |

### Questions without text, by set

The number of questions for which a reader had no text ↓, given the right file:

| Reader | Set F, public files, fourth draw | Set E, public files, third draw | Set D, public files, second draw | Set C, public files, first draw |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 16 | 3 | 36 | 13 |
| DocTwill `ingest()` | 16 | 3 | 36 | 11 |
| Tika | 76 | 55 | 104 | 65 |
| Tika, plain text | 76 | 55 | 110 | 65 |
| Xberg | 58 | 52 | 86 | 71 |
| MarkItDown | 177 | 153 | 218 | 201 |
| Docling † | 94 | 101 | 122 | 105 |
