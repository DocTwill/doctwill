<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

DocTwill turns PDF, Office, CAD and Power BI files into Markdown, and into chunks for search and RAG that cite the file
they come from and, in most formats, the page, slide, cells, rows or items (`plant.xlsm, Stock, A4:F7`). It explains
Excel formulas and VBA macros in words, reads DWG and DXF drawings without CAD software, and reads Power BI reports with
their model and stored rows without Power BI. Rust core, one `pip install`, no Java, LibreOffice, PyTorch or model;
nothing leaves your machine unless you ask for it.

It reads many more formats, from web pages and mail to images ([all formats](docs/convert.md#what-goes-in)). Images and
scans need OCR, which you switch on with `ocr=`; the other formats need no settings. A command line program and a Rust
crate come with it.

**[Try it in your browser](https://www.doctwill.com/try):** drop a file and see what comes out. The same Rust code runs in the page, and
nothing is uploaded.

Python 3.10 or newer, in a virtual environment:

~~~sh
python -m pip install doctwill
doctwill report.pdf                  # the command comes with it; or without an installation: uvx doctwill report.pdf
~~~

| Call | What you get | Use it for |
| --- | --- | --- |
| `doctwill.convert(path)` | Markdown, or with `to=` JSON, XML, HTML or text; `to="chunks"` gives the passages of `ingest()` for one file | Reading or showing one file |
| `doctwill.load(path)` | A `Document`: text, blocks, tables, metadata and warnings | The whole document model; the quick call |
| `doctwill.ingest(source)` | For each file of a path, folder, ZIP, TAR or list: its status, its warnings and its passages with search units and citations | Putting documents into a search index |

[Website](https://www.doctwill.com) · [Guides and FAQ](https://www.doctwill.com/docs) · [Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.4.1) · [Changes](docs/migration.md)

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
`[folder]\prices.xlsx`. Some names can remain; [this page](docs/industry.md#paths-of-local-files) says which. What the
cells, notes and text boxes of a sheet show stays as written. A formula's result is the one that Excel stored. Hidden
sheets, rows, columns and values stay out of the text; the document counts the hidden sheets, and the hidden rows and
columns that hold something. [Workbooks](docs/industry.md#excel-and-erp)

In the measurement, 454 questions ask about the formulas and macros of workbooks, from 168 makers. Each share is the
mean over these makers, not a share of the questions. Given the right file, `ingest()` answered 61.6 % right, Tika with
its extraction of macros switched on 61.8 % and Tika as installed 17.2 %; searching all files, `ingest()` answered 58.7
% and Tika as installed 17.7 %. Tika with macros on was asked 323 of the 454 questions; the difference is counted on
these. The gap between `ingest()` and Tika with macros on may be chance; `ingest()` is ahead of Tika as installed beyond
the measuring error with each of the [three models that graded the answers](docs/results.md#each-grader-on-its-own),
given the right file and searching all files. In every other measurement Tika ran as installed, with its extraction of
macros off; switched on, it prints their source and names 261 of the 267 procedures in the workbooks checked, and
`ingest()` names 260.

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

- Six readers, the same files. `load()` gives a file's text, `ingest()` passages for search. PyMuPDF4LLM is made for PDF.
- **Words found:** of the words that a person sees, how many the reader gives. **Words really there:** of the words that it gives, how many
  a person sees. **[Merged cells](docs/results.md#merged-cells):** of the values under a heading merged across columns, or beside a label
  merged down rows, how many the output still ties to it. A heading followed by empty cells does not count; an arrow (← ↑) that `ingest()`
  writes in such a cell counts as the text it points to. This test is not blind. All are averages over files; OCR was off. Four rules on
  what counts as a word are new, and all of them help DocTwill; the [results page](docs/results.md) gives the shares by the old rules too.
- **Right answers:** to 3,625 questions, 627 to 824 for each format, from what a [search](docs/results.md#answers-to-questions) finds in
  the reader's text: in *all files*, or only in the *right file*. With all files it finds the right one for 94.5 to 97.1 % of the
  questions. *Clear* is a lead beyond the measuring error with [each of the three graders](docs/results.md#each-grader-on-its-own); a lead
  of ours must show on the one set that was not known, too.
- **Time:** added up over the 75,516 of 81,852 files that gave every reader text within 300 s, read one after the other, without a GPU;
  `load()` = 1. **Failed:** error, time-out or crash. A file of which a reader gave only a part counts as read, for every reader.
- Bold is the best value of a column, not a proven lead; right answers have none. † reads the layout of PDF pages with a trained model.

### PDF

| Reader | Words found | Words really there | Merged cells, 552 tables | Right answers, all files | Right answers, right file | Time | Failed, of 30,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.7 % | **98.1 %** | 86.0 % | 80.3 % | 81.6 % | **1.0×** | **30** |
| DocTwill `ingest()` | 97.6 % | 97.3 % | 86.2 % | 81.8 % | 81.1 % | 1.3× | **30** |
| Tika | **98.0 %** | 93.2 % | 0.0 % | 80.2 % | 80.7 % | 1.7× | 43 |
| Xberg | 97.2 % | 96.7 % | 14.3 % | 77.7 % | 78.8 % | 3.1× | 41 |
| MarkItDown | 95.3 % | 93.9 % | 10.5 % | 77.3 % | 78.0 % | 37× | 240 |
| Docling † | 92.5 % | 96.6 % | **86.5 %** | 76.3 % | 77.6 % | 533× | 130 |
| PyMuPDF4LLM † | 95.5 % | 96.2 % | 5.4 % | 77.5 % | 77.5 % | 80× | 645 |

Words are counted on 26,351 PDFs (almost all others are scans or have no words), merged cells on tables cut out of scientific papers; Tika
writes no tables for a PDF. PyMuPDF4LLM and Xberg mark merged cells of a PDF only when asked for tables as HTML or as data; then they keep
50.6 % and 33.4 %. On merged cells Docling is first, but not surely ahead of DocTwill; it is also first when empty cells are read as part
of the heading before them. By the earlier rule, which does not know the arrow, `ingest()` keeps 83.0 %. Most right answers: `ingest()`
over all files, `load()` in the right file. Neither lead is clear. DocTwill is behind Docling on page layout (41.3 against 47.4 on
[olmOCR-bench](docs/results.md#layout-of-pdf-pages-olmocr-bench)) and behind Tika on the words of a PDF: Tika gives more on 12,143 files,
`load()` on 3,809. On two [public PDF benchmarks made by others](benchmarks/independent/PUBLIC-BENCHMARKS.md), DocTwill is level with
Docling, without a model, and behind PyMuPDF4LLM on one.

### Word

| Reader | Words found | Words really there | Merged cells, 2,417 files | Right answers, all files | Right answers, right file | Time | Failed, of 20,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | **99.6 %** | **99.6 %** | 96.3 % | 95.9 % | **1.0×** | **0** |
| DocTwill `ingest()` | 99.93 % | 98.4 % | 97.6 % | 95.1 % | 93.8 % | 1.6× | **0** |
| Tika | 99.88 % | 97.4 % | 0.6 % | 95.9 % | 94.3 % | 4.4× | 40 |
| Xberg | 98.0 % | 97.8 % | 0.1 % | 94.4 % | 93.9 % | 1.3× | 76 |
| MarkItDown | 98.2 % | 97.5 % | 1.0 % | 94.6 % | 93.6 % | 54× | 51 |
| Docling † | 97.8 % | 93.2 % | 97.6 % | 93.0 % | 92.7 % | 206× | 79 |

`load()` leads on merged cells; Docling's tables as data come close (99.1 %). By the earlier rule, `ingest()` keeps 75.2 %. Most right
answers: `load()` over all files and in the right file. Clear: in the right file.

### PowerPoint

| Reader | Words found | Words really there | Merged cells, 505 files | Right answers, all files | Right answers, right file | Time | Failed, of 9,452 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.7 %** | 97.8 % | **99.99 %** | 88.2 % | 87.8 % | 1.0× | 7 |
| DocTwill `ingest()` | 99.0 % | 97.1 % | 99.1 % | 91.7 % | 90.8 % | 1.8× | 7 |
| Tika | 99.6 % | 84.7 % | 0.7 % | 91.5 % | 91.5 % | 12× | 9 |
| Xberg | 99.1 % | 87.0 % | 0.4 % | 87.5 % | 87.3 % | **0.9×** | **5** |
| MarkItDown | 97.2 % | 86.5 % | 0.4 % | 89.4 % | 90.0 % | 12× | 34 |
| Docling † | 96.0 % | **98.6 %** | 98.6 % | 87.2 % | 86.6 % | 322× | 35 |

By the earlier rules `load()` and Tika find the most words: 99.6 %. `load()` leads on merged cells. By the earlier rule, `ingest()` keeps
89.6 %. Most right answers: `ingest()` over all files, Tika in the right file. Neither lead is clear. `load()` is clearly behind Tika over
all files and in the right file. Xberg is quicker and fails least; Docling leads on words really there.

### Excel

| Reader | Words found | Words really there | Merged cells, 4,577 files | Right answers, all files | Right answers, right file | Time | Failed, of 15,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **97.2 %** | **99.0 %** | 85.1 % | 86.0 % | **1.0×** | **2** |
| DocTwill `ingest()` | **99.5 %** | 92.5 % | 80.6 % | 85.6 % | 86.1 % | 2.4× | **2** |
| Tika | 99.2 % | 90.3 % | 2.0 % | 83.3 % | 85.4 % | 5.1× | 5 |
| Xberg | 92.6 % | 90.3 % | 1.9 % | 83.1 % | 85.6 % | 4.8× | 29 |
| MarkItDown | 92.6 % | 68.7 % | 1.9 % | 78.0 % | 82.3 % | 76× | 349 |
| Docling † | 94.3 % | 75.3 % | 94.4 % | 79.7 % | 83.7 % | 79× | 295 |

`load()` leads on merged cells, `ingest()` is behind Docling. By the earlier rule, `ingest()` keeps 73.4 %. Most right answers: `ingest()`
over all files and in the right file. Neither lead is clear.

### Excel with macros

| Reader | Words found | Words really there | Merged cells, 3,345 files | Right answers, all files | Right answers, right file | Time | Failed, of 7,400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **94.3 %** | **99.0 %** | 80.9 % | 84.3 % | **1.0×** | **0** |
| DocTwill `ingest()` | **98.5 %** | 84.0 % | 74.7 % | 81.1 % | 86.9 % | 4.8× | **0** |
| Tika | 98.2 % | 63.4 % | 0.4 % | 77.1 % | 80.1 % | 5.7× | 9 |
| Xberg | 89.7 % | 65.7 % | 0.1 % | 71.8 % | 76.0 % | 5.5× | 40 |
| MarkItDown | 88.7 % | 35.2 % | 0.1 % | 64.7 % | 72.1 % | 98× | 406 |
| Docling † | 93.2 % | 55.4 % | 93.0 % | 70.4 % | 75.0 % | 92× | 185 |

`load()` leads on merged cells, `ingest()` is behind Docling. By the earlier rule, `ingest()` keeps 65.6 %. Most right answers: `ingest()`
over all files and in the right file. Neither lead is clear. `load()` is clearly ahead of every other reader over all files and in the
right file.

### The five formats together

| Reader | Right answers, all files | Right answers, right file | Time | [Memory on 75,516 files, MiB: median / highest](docs/results.md#the-five-formats-together) | Failed, per 10,000 files | No visible word, per 10,000 files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.2 % | 87.1 % | **1.0×** | **148** / **947** | **5** | **11** |
| DocTwill `ingest()` | 87.0 % | 87.7 % | 1.9× | 200 / 1,985 | **5** | **11** |
| Tika | 85.6 % | 86.4 % | 3.6× | 731 / 4,643 | 13 | 12 |
| Xberg | 82.9 % | 84.3 % | 3.2× | 224 / 4,000 | 23 | 24 |
| MarkItDown | 80.8 % | 83.2 % | 49× | 263 / 2,665 | 132 | 131 |
| Docling † | 81.3 % | 83.1 % | 373× | 1,180 / 5,915 | 88 | 120 |

- On the files that both read, `load()` takes 29 % of Tika's time and `ingest()` is quicker than Tika too; Xberg is quicker than `ingest()`
  on Word and PowerPoint. Against Tika, `load()` needs 20 % of the memory (median) and has fewer failures and fewer files without a visible
  word.
- `ingest()` gives 1.5 points more right answers than the best other reader, Tika, over all files and 1.3 more in the right file; both gaps
  are beyond the measuring error with each of the three graders. Leads in single formats are a first look.

### Drawings (DWG and DXF)

| Reader | DWG: files with text, of 4,473 | DWG: right answers, right file, of 320 | DXF: files with text, of 4,796 | DXF: right answers, right file, of 281 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **4,454** | 271 | **4,793** | 183 |
| DocTwill `ingest()` | **4,454** | 271 | **4,793** | 182 |
| Tika | 196 | 0 | 55 | 25 |
| Xberg | 1 | 0 | 4,768 | 134 |
| MarkItDown | 7 | 0 | 4,110 | 109 |
| Docling † | 1 | 0 | 0 | 0 |

Of the six readers, only DocTwill reads DWG files: it gives text from 4,454 of 4,473. Tika gives a few words from 196. Of 320 questions
about them, `ingest()` answers 271 with the right file, the other readers none. Xberg and MarkItDown hand out a DXF file as it stands, as
raw text. Files with text: the reader did not fail and gave at least 20 characters. [All counts](docs/results.md#drawings-dwg-and-dxf).

### Before you trust these numbers

- We made this benchmark ourselves. AI agents (Claude), not people, wrote and checked the questions; one open model (Qwen3.8 Flash Next)
  answered from what one and the same search found in each reader's text, and three models, this one among them, graded the answers: two of
  three decide. All questions are [published](benchmarks/questions).
- Most of the questions were known, and partly used, while DocTwill was being developed. On the one set that was not, `ingest()` gives the
  most right answers over all files (87.2 %, Tika 86.4 %, not clear) and `load()` in the right file (87.3 %, Tika 85.8 %, not clear) ([each
  set](docs/results.md#each-set-on-its-own)). [The rules for this version](benchmarks/claims/CONDITIONS-040.md) were written before its
  first score, but the search and who grades were chosen after scores with an older search were known; every change to them and every
  exception is dated there. About half of the public files, and the score on olmOCR-bench, were also used during development.
- Measured: DocTwill 0.4.0, as `pip install` gives it, Apache Tika 3.3.1, Xberg 1.5.5, MarkItDown 0.1.10, PyMuPDF4LLM 2.2 and Docling
  2.159.0 (made for a GPU, run without one). Newer versions were out and not measured: Tika 4, since August 2026 (now 4.3.0), PyMuPDF4LLM
  2.3 and Docling 2.159.2. [All settings and counts](docs/results.md).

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
`convert()`, `load()`, `ingest()` and the typed [`read_workbook()`](docs/loaders.md#selecting-the-xls-reader) read the old binary DOC,
XLS, PPT and PPS too, without LibreOffice or Microsoft Office.

| Input | What is read |
| --- | --- |
| PDF | Text in reading order, headings, lists, tables with and without lines, forms with their boxes and values, captions, page places; running heads, running feet and page numbers that the file proves leave the text and are listed in `metadata["page_furniture"]`; text inside a placed graphic is a block of its own; OCR on request; formulas as LaTeX on request ([Formulas](docs/formulas.md)) |
| DOCX, DOC, ODT, RTF | Headings, lists, tables with merged cells, text boxes, footnotes, comments |
| PPTX, PPT, PPS, ODP | Slides in the order in which one reads them, with the headings of their parts, tables, grouped shapes; charts of PPTX, PPT and PPS as tables of the values that the file stores for them, while one in ODP is left out ([Charts](docs/tables.md#charts)); hidden slides are counted, not read. `ingest()` and `convert(..., to="chunks")` give the speaker notes of each shown PPTX, PPT and PPS slide after its text, as passages labelled `Notes`; `load()` counts them, and the notes of ODP are only counted |
| XLSX, XLSM, XLS, ODS, Gnumeric, SLK, DIF | Visible sheets, table regions, shown number formats, text boxes, diagrams; charts of XLSX, XLSM and XLS as tables of the values that the file stores for them, of ODS not at all ([Charts](docs/tables.md#charts)); formulas, conditional formatting, Power Query and macros of XLSX and XLSM, and VBA macros of XLS |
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

The Python package brings the command `doctwill`. `uvx doctwill report.pdf` runs it without an installation.

~~~sh
doctwill plant.xlsm                                 # Markdown
doctwill plant.xlsm -t json -o plant.json           # also text, html and xml
doctwill inbox -o converted/                        # a Markdown file for each document of a folder or archive
doctwill inbox -t passages -o passages.jsonl        # passages with their sources, for a search index
doctwill scan.pdf --ocr openai                      # a model reads the pictures; the key is in OPENAI_API_KEY
~~~

It can do what the Python calls can do: [all options](docs/convert.md#command-line). Nothing leaves your machine without
the name of a service behind `--ocr` or `--video`, and one line says before the first request how many pictures go where.

The same command exists as a program of its own that needs no Python. The
[0.4.1 release](https://github.com/DocTwill/doctwill/releases/tag/v0.4.1) includes it for Linux (x86-64 and ARM64), macOS
(Apple silicon and Intel) and Windows x64. The macOS programs are signed ad hoc, not notarized: if macOS blocks a downloaded
copy, run `xattr -d com.apple.quarantine doctwill` once. `cargo install doctwill-cli --locked` builds it from crates.io,
with the same tools as a [build from source](#build-from-source).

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

## Contact

Errors and wishes: [open an issue](https://github.com/DocTwill/doctwill/issues). What does not belong in public, such as
a security problem, and work with your company: [luis@doctwill.com](mailto:luis@doctwill.com).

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
