<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

DocTwill turns PDF, Office, CAD and Power BI files into Markdown, and into chunks for search and RAG that cite the file
they come from and, in most formats, the page, slide, cells, rows or items (`plant.xlsm, Stock, A4:F7`). It explains
Excel formulas and VBA macros in words, reads DWG and DXF drawings without CAD software, and reads Power BI reports with
their model and stored rows without Power BI. Rust core, one `pip install`, no Java, PyTorch or model; nothing leaves
your machine unless you ask for it.

It reads many more formats, from web pages and mail to images ([all formats](docs/convert.md#what-goes-in)). Images and
scans need OCR, which you switch on with `ocr=`; the other formats need no settings. A command line program and a Rust
crate come with it.

Python 3.10 or newer, in a virtual environment:

~~~sh
python -m pip install doctwill
~~~

| Call | What you get | Use it for |
| --- | --- | --- |
| `doctwill.convert(path)` | Markdown, or with `to=` JSON, XML, HTML or text; `to="chunks"` gives the passages of `ingest()` for one file | Reading or showing one file |
| `doctwill.load(path)` | A `Document`: text, blocks, tables, metadata and warnings | The whole document model; the quick call |
| `doctwill.ingest(source)` | For each file of a path, folder, ZIP, TAR or list: its status, its warnings and its passages with search units and citations | Putting documents into a search index |

[Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.3.2) · [Changes](docs/migration.md)

## Convert any document

The examples of this page read two made-up files, `plant.xlsm` and `pump-room.dxf`. A script of the repository writes
them, with the Python standard library alone:

~~~sh
git clone --depth 1 https://github.com/DocTwill/doctwill && cd doctwill
python examples/make_examples.py           # writes plant.xlsm and pump-room.dxf
python examples/make_examples.py inbox     # writes the same two files into the folder inbox
~~~

~~~python
import doctwill

doctwill.convert("plant.xlsm")                 # Markdown, a str
doctwill.convert("plant.xlsm", to="json")      # also "xml", "html", "text"
doctwill.convert("plant.xlsm", to="chunks")    # passages of at most 4,096 tokens
doctwill.convert("plant.xlsm", to="chunks", size=1024, layers=["content", "scope"])

for item in doctwill.convert_all("inbox"):     # folder, ZIP, TAR or a list of files
    print(item.path, item.status, item.output)
~~~

The content of a file usually decides how it is read, so a PDF named `report.doc` is read as a PDF. Where the content has no mark of
its own, as in plain text, the name can decide. A damaged file does not stop a folder: `item.status` and `item.warnings` say what
happened to it.

## Put documents into a search index

~~~python
import doctwill

def add(path, encoder, index):                 # your encoder, your index
    for chunk in doctwill.convert(path, to="chunks"):
        for part in chunk["embed"]:
            index.add(encoder(part["text"]), {**part, "cite": chunk["cite"]})
~~~

When a search finds a part, give the model its `excerpt` and cite `cite`, such as "plant.xlsm, Stock, A4:F7". The excerpt is the
stretch around the hit with the headings and column names that it needs, and `excerpt_source_ids` names the rows or blocks it was taken
from.

A passage follows the document: a section, a table with its column names and the lines beside it, a slide, a sheet region, a macro. Small
neighbours can share a passage, and one that is too long is split between rows, between columns or within its text. For folders with a status
per file, use `doctwill.ingest("inbox")`.
[How to index](docs/ingestion.md)

## Excel workbooks, with what they do

The passages of an XLSX or XLSM file hold its cells, and also its formulas and its macros in words, without running
anything. They are in the passages, from `ingest()` or `convert(path, to="chunks")`, and not in the default Markdown of
`convert()`, which shows the cells. Of the [example workbook](examples/make_examples.py),
`for chunk in doctwill.convert("plant.xlsm", to="chunks"): print(chunk["text"])` prints, among its passages:

~~~text
Stock!A4:F7 › Spare parts, pump station 3
Part | Description | Shelf | On hand | Minimum | To order
P-100 | Shaft seal 40 mm | A2 | 12 | 20 | 8
…

Stock › Spare parts, pump station 3 › Formulas
To order (F4:F7: P-100, P-200, P-300, P-400) = largest of 0 and (Minimum (column E) − On hand (column D))
F4: =MAX(0,E4-D4) → 8, from E4 = 20, D4 = 12
F7: =MAX(0,E7-D7) → 4

Macro Purchasing.CreateOrder (lines 1–9) · sub
Starts when you click the button “Create order” at H3 on sheet Stock
• for each r from 4 to 7 (line 4):
  • if To order (column F of sheet Stock, row r) is more than 0, calls AddLine with r (line 5)
    Purchasing.AddLine (lines 11–16). This procedure writes Part (column A of sheet Stock, row r) to column A of sheet Order, row n.
• writes today's date to Date (Order!B2) (line 7)
• shows a message “The order is ready. Check it before you send it.” (line 8)
The names of columns stand in row 3 of sheet Stock.
~~~

A macro's description says what the macro tests, repeats, reads, writes and starts, names columns by their headings
where the sheet makes that certain, and says what starts it: a button on a sheet, a Ribbon control, or an event of the
workbook, a sheet or a form, with the captions of the form's controls. `include_macro_source=True` adds the source
code with its line numbers; it is off by default, because code can hold passwords and paths. The passages also hold
conditional formatting, input rules, linked controls, named values and formulas, and Power Query queries and data
connections. Recognized passwords and the data written into a query are left out, and so are the folders of local
paths, which often hold a person's name: the words about a macro, a query, a connection or a formula say
`[folder]\prices.xlsx`. What the cells, notes and text boxes of a sheet show stays as written. A formula's result is
the one that Excel stored. Hidden sheets, rows, columns and values stay out of the text; the document counts the
hidden sheets, and the hidden rows and columns that hold something. [Workbooks](docs/industry.md#excel-and-erp)

In the measurement, on 120 questions of the blind set about the formulas and macros of workbooks, from 53 makers, Tika
with its extraction of macros switched on answers more of them, within the measuring error, and `ingest()` is ahead of
Tika as installed beyond it: given the right file Tika with macros on answered 19.3 %, `ingest()` 12.1 % and Tika as
installed 0.9 %; searching all files `ingest()` answered 7.2 % and Tika as installed 0.9 %. No second judge graded these
answers, so we claim no advantage from that lead. In every other measurement Tika ran as installed, with its extraction
of macros off; switched on, it prints their source and names 261 of the 267 procedures of the held-out workbooks, and
`ingest()` names 253.

## CAD drawings, without CAD software

DWG and DXF files become readable text: title block, sheets and views, texts by area, tables drawn with lines, blocks with their
attributes, dimensions with measured values, and each object with its layer and handle. From the passages of the
[example drawing](examples/make_examples.py):

~~~text
Layout Model block placements: GATE_VALVE: 3.
…
Block GATE_VALVE
TAG = V-101
SIZE = DN80
…
Table drawn with lines: 4 rows, 3 columns.
…
| VALVE | SIZE | SERVES |
| --- | --- | --- |
| V-101 | DN80 | PUMP 1 SUCTION |
…
~~~

Placed objects and tables carry their layout, layer and handles, so a person can find them in the drawing. [Drawings](docs/industry.md#cad)

## How does it compare?

Six document readers, the same public files: PDF, Word, PowerPoint and Excel. DocTwill has two columns: `load()`, whose
text is also what `convert()` gives, and `ingest()`, whose passages are also what `convert(path, to="chunks")` gives.
Every table has the same columns, and a dash means not measured. `ingest()` has a dash on page layout: olmOCR-bench
scores the text of a PDF page, which is what `load()` gives, while `ingest()` gives passages for search. In each row,
bold marks the highest share or the lowest time, memory or count as shown here, and equal values are all bold; rows of
right answers have no bold, because no second judge graded the answers and the rules allow no claim on them. We ran
PyMuPDF4LLM on PDF, the format it is made for: its numbers are those of PDF files. DocTwill's numbers were measured with
0.3.1; `pip install doctwill` gives 0.3.2, which is being measured in the same way, and its numbers will replace these;
see [Before you trust these numbers](#before-you-trust-these-numbers).

The other readers: [Apache Tika](https://tika.apache.org/) 3.3.1, the Java toolkit that extracts text and metadata from
many file types, here with its default settings and OCR off; [Xberg](https://github.com/xberg-io/xberg) 1.5.5, formerly
Kreuzberg, one Rust core with bindings for Python and other languages, here with its default settings, OCR off;
[MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, Microsoft's Python tool that converts files to Markdown;
[Docling](https://github.com/docling-project/docling) 2.159.0, which reads the layout of PDF pages with trained models,
here with OCR off; [PyMuPDF4LLM](https://pymupdf.readthedocs.io/en/latest/pymupdf4llm/) 2.2, PyMuPDF's converter of PDF
to Markdown, here with its layout model.

### At a glance

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Time, same files, without a GPU | **1.0×** | 1.9× | 1.9× | 1.5× | 29× | 198× | 48× |
| Memory, median MiB | **294** | 423 | 951 | 1,053 | 565 | 3,201 | 777 |
| Failed, per 10,000 files | **6** | 7 | 13 | 23 | 132 | 88 | 215 |
| Gave none of the visible words, per 10,000 files | 15 | 15 | **12** | 25 | 115 | 119 | 245 |
| Right answers, all files | 33 % | 36 % | 34 % | 30 % | 26 % | 28 % | – |
| Right answers, right file | 54 % | 53 % | 55 % | 52 % | 48 % | 43 % | – |
| PDF layout, olmOCR-bench | 39.7 | – | 31.1 | 36.2 | 28.7 | **47.4** | 37.5 |
| Reads DWG and DXF | yes | yes | no | DXF as text | DXF as text | no | no |
| Layout model, as run here | no | no | no | no | no | yes | yes |

`load()` is the quick call: on the same PDF and Office files it takes half the time of Tika and a third of its memory.
Of every 10,000 PDF and Office files of the new public files it fails on 6, Tika on 13 (an error, a time-out, a crash or
a memory stop). But it gives none of a file's visible words more often than Tika: in 15 of every 10,000 PDF and Office
files in which a person sees words, Tika in 12. Searching all files, its text gives slightly fewer right answers than
Tika's (33 % against 34 %); in every question set the difference lies within the measuring error. `ingest()`, which also
cuts the text into passages for search, takes as long as Tika (both take 1.9× the time of `load()`). Given the right
file, Tika answers more questions right than `ingest()`: on the blind set by 5.2 points and on the other set from the
new public files by 4.1, beyond the measuring error, and by less in the other two sets, within it; searching all files,
`ingest()` is level with Tika. DocTwill is behind Docling on page layout and behind Tika on the words of a PDF: per file
`load()` gives 1.44 points fewer of the words that a person sees (1.34 to 1.54), and Tika gives more of them on 14,505
of the 26,351 PDFs, `load()` on 2,730. OCR was off in every reader, so a scan gives no text in any of them. How well a
scan is read depends on the OCR model that you choose, so we did not measure it; two of the eight categories of
olmOCR-bench are scans, where every reader scores what an empty page scores; they narrow the gaps between the totals and
change no order.
Each number of these tables, with its counts: [the README's numbers](docs/results.md#the-readmes-numbers-pdf-and-office-files-only).

### Right answers when used for search (RAG)

A language model got 2,455 questions whose answer is in the file, about 991 files, and had to answer them from the text
that each reader gives; the shares below are of these questions. **Searching all files** is the usual case: the search
first has to find the right passage among thousands of files.

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (575 questions) | 32 % | 32 % | 34 % | 31 % | 32 % | 31 % | 34 % |
| Word (395 questions) | 50 % | 46 % | 51 % | 49 % | 47 % | 44 % | – |
| PowerPoint (420 questions) | 39 % | 48 % | 43 % | 32 % | 37 % | 38 % | – |
| Excel (468 questions) | 24 % | 29 % | 22 % | 23 % | 12 % | 16 % | – |
| Excel with macros (597 questions) | 19 % | 23 % | 18 % | 17 % | 3 % | 11 % | – |
| **Average** | 33 % | 36 % | 34 % | 30 % | 26 % | 28 % | – |

**Given the right file**, the search only looks inside the file that holds the answer:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (575 questions) | 43 % | 41 % | 47 % | 44 % | 43 % | 41 % | 47 % |
| Word (395 questions) | 66 % | 61 % | 66 % | 66 % | 67 % | 58 % | – |
| PowerPoint (420 questions) | 63 % | 62 % | 67 % | 61 % | 63 % | 60 % | – |
| Excel (468 questions) | 54 % | 56 % | 55 % | 53 % | 48 % | 34 % | – |
| Excel with macros (597 questions) | 45 % | 43 % | 41 % | 37 % | 22 % | 22 % | – |
| **Average** | 54 % | 53 % | 55 % | 52 % | 48 % | 43 % | – |

The average counts each format once. The questions of all four question sets are together here; each set on its own,
with error ranges, is on the [results page](docs/results.md#each-set-on-its-own). 236 more questions have no answer in
their file; how often each reader's answer rightly says so is on the [results
page](docs/results.md#questions-without-an-answer-in-the-file). `load()`'s text is cut into the same fixed windows as
the other readers' text, and the search finds each window by its words alone: the marks that are not words, such as
table rules, the bars between cells and brackets, are left out of what the search sees, for every reader cut into
windows, while the answering model gets the window as the reader wrote it. `ingest()` cuts the text into DocTwill's own
passages and adds what the text of `load()` does not hold: formulas and macros in words, an overview of a workbook,
speaker notes, and the headings and column names around a hit. Searching all files with the same windows as the others,
the text of `load()` gives slightly fewer right answers than Tika's, within the measuring error, and `ingest()` is level
with Tika.

### Text

**Words found:** of the words that a person sees in a file, how many does the reader give? Average over the files.

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 96.6 % | 96.5 % | **98.0 %** | 96.2 % | 95.3 % | 91.1 % | 95.1 % |
| Word | **100.0 %** | 99.9 % | 99.9 % | 98.0 % | 98.2 % | 97.8 % | – |
| PowerPoint | **99.8 %** | 99.3 % | 99.6 % | 99.1 % | 97.2 % | 96.0 % | – |
| Excel | **99.5 %** | 99.2 % | 99.2 % | 92.6 % | 92.4 % | 94.1 % | – |
| Excel with macros | **98.5 %** | 97.6 % | 98.2 % | 90.4 % | 89.7 % | 93.1 % | – |

**Words that are really there:** of the words that the reader gives, how many does a person see in the file? Average
over the files for which the reader gave words.

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **96.8 %** | 96.1 % | 93.2 % | 96.4 % | 93.9 % | 96.4 % | 96.0 % |
| Word | **99.7 %** | 99.0 % | 97.4 % | 97.8 % | 97.5 % | 93.2 % | – |
| PowerPoint | 98.4 % | 97.8 % | 84.7 % | 87.1 % | 86.5 % | **98.6 %** | – |
| Excel | **93.8 %** | 88.7 % | 87.7 % | 87.2 % | 66.8 % | 75.1 % | – |
| Excel with macros | **89.5 %** | 80.9 % | 62.0 % | 62.9 % | 33.9 % | 53.9 % | – |

Counted over all words together, a few very large files decide the result. Xberg, MarkItDown and Docling cut the largest
workbooks short or do not read them, and give 22 %, 29 % and 51 % of all Excel words, DocTwill 100 % and Tika 99 %;
these sums are on [the README's numbers](docs/results.md#the-readmes-numbers-pdf-and-office-files-only). Tika ran with
its default settings, which also print slide masters. Counted on the 73,056 PDF and Office files, among the 104,049 new
public files, in which a person sees words. `ingest()` is scored on the text it reads from the file: each passage's own
content once, without the headings and column names that it repeats around a hit, the cell addresses it writes before
table cells, the formulas, macros and input rules it writes in words, or the overview of a workbook. Excel counts values
the way the sheet shows them, so 12.5 % and not 0.125. In PDF, DocTwill leaves out page numbers and repeated page
headers on purpose and lists them in `metadata["page_furniture"]`; that is part of its gap to Tika.

### Speed

Time of each reader as a multiple of DocTwill's `load()`, on the files that every reader read:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (481 files) | **1.0×** | 1.2× | **1.0×** | 1.4× | 20× | 300× | 48× |
| Word (381 files) | **1.0×** | 1.8× | 3.4× | **1.0×** | 41× | 133× | – |
| PowerPoint (177 files) | 1.0× | 2.1× | 4.3× | **0.3×** | 3.8× | 166× | – |
| Excel (284 files) | **1.0×** | 2.2× | 2.2× | 1.7× | 33× | 30× | – |
| Excel with macros (133 files) | **1.0×** | 4.4× | 3.5× | 2.4× | 70× | 85× | – |
| PDF and Office (1,456 files) | **1.0×** | 1.9× | 1.9× | 1.5× | 29× | 198× | – |

Measured on AWS m7i.2xlarge machines, one file at a time, without a GPU. Docling and PyMuPDF4LLM run a layout model.
Docling is made for a GPU: in our own trial on 20 PDFs, on another machine, a GPU took 67 s and the processor 1,978 s.
`load()` reads a PDF of four or more pages on up to four threads, Tika on the calling thread ([how each reader was
run](benchmarks/speed/README.md)). Seconds, the median time of a file and the memory of each reader and format are in
[the README's numbers](docs/results.md#the-readmes-numbers-pdf-and-office-files-only).

### Before you trust these numbers

- We made this benchmark ourselves. The questions were written and checked by AI agents (Claude), not by people, and
  answered by one open model (Qwen3.8 Flash Next) from the first three search hits. The rules were fixed before the
  first held-out score ([CONDITIONS.md](benchmarks/claims/CONDITIONS.md)) and, for the fourth question set and its block
  on macros, before any score of that set ([CONDITIONS-030.md](benchmarks/claims/CONDITIONS-030.md)); every later change
  is dated there. We broke two rules. The newly collected documents were to be graded once; files of them were opened
  after the first time, and they have been graded 7 times. And on 21 December, after this version had been scored, we
  changed three things together, for every reader alike: the search no longer sees marks that are not words, the grader
  recognises refusals in more languages, and the main number counts only questions that the file answers. These changes
  turned two results: searching all files, the text of `load()` moved from behind Tika beyond the measuring error to
  within it; given the right file, Tika's lead over `ingest()` on the first draw of the new public files moved from
  within the error to beyond it.
- Not all files were new to us: 54,133 of the 104,049 public files were also used to find and repair faults during
  development, the files of the speed test come from that half, and the scores of three of the four question sets were
  known while the work went on. [How often each set was read](docs/results.md#how-often-each-set-was-read)
- Of the four question sets, one is blind for these numbers: its 705 questions with an answer in their file, on 300 PDF
  and Office files of the new public files, were written by two AI sessions that have not worked on the reader, every
  repair of 0.3.1 was written before any answer to them was graded, and they were graded twice with 0.3.1, the second
  time after the change of method above. There `ingest()` answers 40.4 % searching all files and 58.8 % given the right
  file, Tika 38.9 % and 64.0 %; given the right file Tika is ahead beyond the measuring error, searching all files the
  difference lies within it.

## What happens with broken files?

From some damaged Office files the reader still recovers the parts that are whole. The result then has the status `partial`, with a
warning that says what can be missing. The options of `Loader` limit the input, the output, the contents of archives, images and cells
of one file. A worksheet, CSV file or text with more rows than they allow is read up to there, and the warning names the first missing
one. The unpacked contents of an archive or an Office package may take 512 MiB by default; set `max_archive_bytes=256 * 1024 * 1024` or
lower for uploads from strangers. `max_entries` (4,096) counts the members of an archive, media placements and OCR readings, not the
files of a folder: a folder or a list of any size is read. The limits are no hard cap on the time or the memory of the process, so read
files from strangers in a process of its own, as with every reader.

## Formats

Typical examples. The [full list](docs/convert.md#what-goes-in) has every name, and the pages below say what each format can carry.

| Input | What is read |
| --- | --- |
| PDF | Text in reading order, headings, tables with and without lines, captions, page places; running heads, running feet and page numbers that the file proves leave the text and are listed in `metadata["page_furniture"]`; text inside a placed graphic is a block of its own; OCR on request |
| DOCX, DOC, ODT, RTF | Headings, lists, tables with merged cells, text boxes, footnotes, comments |
| PPTX, PPT, PPS, ODP | Slides in order, tables, grouped shapes; charts of PPTX as tables of the values that the file stores for them, while a chart in PPT and PPS stays an embedded object and one in ODP is left out ([Charts](docs/tables.md#charts)); hidden slides are counted, not read. `ingest()` and `convert(..., to="chunks")` give the speaker notes of each shown PPTX, PPT and PPS slide after its text, as passages labelled `Notes`; `load()` counts them, and the notes of ODP are only counted |
| XLSX, XLSM, XLS, ODS | Visible sheets, table regions, shown number formats, text boxes; charts of XLSX and XLSM as tables of the values that the file stores for them, of XLS only by their title, of ODS not at all ([Charts](docs/tables.md#charts)); formulas, conditional formatting, Power Query and macros of XLSX and XLSM, and VBA macros of XLS |
| PBIX, PBIT, PBIP, PBIR, BIM, TMDL | Power BI: report pages with the title, kind and fields of each visual; tables, columns, measures with formulas, relationships, queries; the stored rows of the visible columns of a PBIX ([guide](docs/powerbi.md)) |
| DWG, DXF | Sheets, views, texts, tables, blocks, attributes, dimensions, layers, objects |
| CSV, TSV, JSON, JSONL | Records with their line or row |
| HTML, XML, EML | Sections, tables, lists, links; mail with a list of its attachments |
| TXT, Markdown | Lines, headings, code |
| PNG, JPEG, TIFF, GIF, BMP, WebP, HEIC, AVIF and more | Text through OCR, on request |

## Images, scans, video and audio

Nothing leaves your machine unless you ask for it. `ocr="tesseract"` reads scans with a local Tesseract and its language data. A hosted
model can be chosen instead: OpenAI, Anthropic, Gemini, Vertex AI, or any server that speaks the OpenAI protocol. When OCR reads an
image, as a file or inside a PDF, a document or a slide, it is turned upright and sent as PNG, or as JPEG when a provider's size limit
requires it. Small icons and images without detail are skipped. [`doctwill.to_png(source)`](docs/ocr.md#any-image-as-png) renders an
image or a PDF on your machine and returns a list of PNG byte strings, one for each page, without running OCR. For scans, switch on
OCR and choose the model. We did not measure OCR, because the result would be that model's; in the comparison above
it was off in every reader. [OCR](docs/ocr.md)

Video and audio in a document are listed. What is said, shown and done in them is written down only on request, with times, by a model
that you choose or by a function of your own. [Video and audio](docs/video.md)

## Command line and Rust

The command is a program of its own and no part of the Python package. The
[0.3.2 release](https://github.com/DocTwill/doctwill/releases/tag/v0.3.2) includes it for Linux (x86-64 and ARM64), macOS
(Apple silicon and Intel) and Windows x64. The macOS programs are signed ad hoc, not notarized: if macOS blocks a downloaded
copy, run `xattr -d com.apple.quarantine doctwill` once. `cargo install doctwill-cli --locked` builds it from crates.io,
with the same tools as a [build from source](#build-from-source). Use your own scan and ZIP for the two names;
`--ocr` needs Tesseract.

~~~sh
doctwill plant.xlsm --to xml
doctwill scan.pdf --ocr --languages eng
doctwill reports.zip -f batch -w 4 > reports.jsonl
~~~

`cargo add doctwill` adds the published library to a Rust project. Building it needs the same tools as a build from
source: CMake, a C and C++ compiler, and NASM on x86. This example reads `examples/inventory.csv` of the repository:

~~~rust
fn main() -> doctwill::Result<()> {
    let doc = doctwill::load("examples/inventory.csv")?;
    for block in &doc.blocks {
        println!("{:?} {:?}", block.source, doc.block_text(block));
    }
    Ok(())
}
~~~

## More

[Loading, streams and batches](docs/loaders.md) · [Tables](docs/tables.md) · [Graph of a document](docs/graph-chunking.md) ·
[Output for agents](docs/agent-output.md) · [From doc2mark or an older version](docs/migration.md) · [Roadmap](docs/roadmap.md)

## Releases and stability

Every version is published by one workflow, `.github/workflows/release.yml`: it tests and builds the tag of a published
GitHub release, uploads it to PyPI and crates.io, and then installs it from outside; if a gate, a test or a build fails,
nothing is uploaded.
The package is marked Beta, and [the migration notes](docs/migration.md) say for every version what changes in the output
and when an index must be rebuilt.

## Build from source

Rust 1.92 or newer, CMake, a C and C++ compiler, and NASM on x86 (2.16.03 is the version that the release uses). CPython 3.10 or newer
for the Python package.

~~~sh
cargo build --release --locked -p doctwill-cli
uv venv --python 3.12 && source .venv/bin/activate
uv pip install "maturin>=1.16,<2"
maturin develop --release --locked
~~~

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as you choose. Third-party parts and their notices are in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Parts adapted from doc2mark keep their
[MIT notice](bindings/python/python/doctwill/DOC2MARK-LICENSE.txt).
