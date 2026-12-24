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

[Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.4.1) · [Changes](docs/migration.md)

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

In the measurement, 117 questions of the blind set ask about the formulas and macros of workbooks, from 43 makers. Given
the right file, `ingest()` answered 24.0 % of them right, Tika with its extraction of macros switched on 18.6 % and Tika
as installed 5.2 %; searching all files, `ingest()` answered 12.1 % and Tika as installed 1.6 %. The gap between
`ingest()` and Tika with macros on may be chance; `ingest()` is ahead of Tika as installed beyond the measuring error,
given the right file and searching all files. No second judge has graded these answers, so under our own rules we claim
no advantage from these leads. In every other measurement Tika ran as installed, with its extraction of macros off;
switched on, it prints their source and names 261 of the 267 procedures in the workbooks checked, and `ingest()` names
260.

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

Six readers, the same files. `load()` gives a file's text, `ingest()` passages for search. PyMuPDF4LLM is made for PDF.

- **Words found:** of the words that a person sees, how many the reader gives. **Words really there:** of the words that it gives, how many
  a person sees. **[Merged cells](docs/results.md#merged-cells):** of the values under a heading merged across columns, or beside a label
  merged down rows, how many the output (Tika: XHTML) still ties to it. A heading followed by empty cells does not count. This test is not
  blind; it rests on 2,417 Word, 505 PowerPoint, 4,577 Excel and 3,345 macro files. All are averages over files; OCR was off.
- **Right answers:** to 3,138 questions in [five sets](docs/results.md#the-five-question-sets), 528 to 737 for each format, from the
  reader's text: the search looks in *all files*, or only in the *right file*. *Clear* is a lead beyond the measuring error.
- **Time:** `load()` = 1, on the 75,510 of 81,828 files that gave every reader text within 300 s. **Failed:** error, time-out or crash.
- Bold is the best value of a column, not a proven lead; right answers have none. † reads the layout of PDF pages with a trained model.

### PDF

| Reader | Words found | Words really there | Merged cells | Right answers, all files | Right answers, right file | Time | Failed, of 30,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.5 % | **98.0 %** | 57.2 % | 35.8 % | 49.5 % | **1.0×** | **30** |
| DocTwill `ingest()` | 96.4 % | 97.1 % | 57.2 % | 34.4 % | 45.2 % | 1.2× | **30** |
| Tika | **98.0 %** | 93.2 % | 0.0 % | 36.0 % | 50.6 % | **1.0×** | 43 |
| Xberg | 96.2 % | 96.4 % | 14.3 % | 35.0 % | 48.4 % | 1.9× | 41 |
| MarkItDown | 95.3 % | 93.9 % | 10.5 % | 34.9 % | 46.6 % | 23× | 240 |
| Docling † | 91.1 % | 96.4 % | **86.5 %** | 33.3 % | 44.4 % | 335× | 130 |
| PyMuPDF4LLM † | 95.1 % | 96.0 % | 5.4 % | 37.1 % | 50.1 % | 50× | 645 |

Words are counted on 26,351 PDFs (almost all others are scans or have no words), merged cells on 552 tables of the public collection
SciTSR, each cut out of a scientific paper; Tika writes no tables for a PDF. PyMuPDF4LLM and Xberg mark merged cells of a PDF only when
asked for tables as HTML or as data; then they keep 50.6 % and 33.4 %. Docling leads on merged cells, also when empty cells are read as
part of the heading before them. Docling's tables as data keep 85.2 %, more than DocTwill. Most right answers: PyMuPDF4LLM over all files,
Tika in the right file; blind set (142 questions): PyMuPDF4LLM (50.0 %), `load()` (68.3 %). No lead is clear. Docling took more than 300
seconds on 238 PDFs; they are not in the times. DocTwill is behind Docling on page layout (40.6 against 47.4 on
[olmOCR-bench](docs/results.md#layout-of-pdf-pages-olmocr-bench)) and behind Tika on the words of a PDF: Tika gives more on 14,779 files,
`load()` on 2,712, in part because page numbers and repeated headers are left out on purpose.

### Word

| Reader | Words found | Words really there | Merged cells | Right answers, all files | Right answers, right file | Time | Failed, of 20,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | **99.6 %** | **99.6 %** | 50.0 % | 68.2 % | **1.0×** | **1** |
| DocTwill `ingest()` | 99.92 % | 98.3 % | 99.0 % | 47.7 % | 64.2 % | 1.5× | **1** |
| Tika | 99.88 % | 97.4 % | 0.6 % | 50.9 % | 68.6 % | 4.1× | 40 |
| Xberg | 98.0 % | 97.8 % | 0.1 % | 49.6 % | 67.8 % | 1.2× | 76 |
| MarkItDown | 98.2 % | 97.5 % | 1.0 % | 47.2 % | 69.3 % | 50× | 51 |
| Docling † | 97.8 % | 93.2 % | 97.6 % | 44.1 % | 59.5 % | 189× | 79 |

`load()` leads on merged cells; Docling's tables as data come close (99.1 %). Most right answers: Tika over all files, MarkItDown in the
right file; blind set (133 questions): `load()` (52.6 %), MarkItDown (77.4 %). No lead is clear.

### PowerPoint

| Reader | Words found | Words really there | Merged cells | Right answers, all files | Right answers, right file | Time | Failed, of 9,452 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.7 %** | 97.3 % | **99.99 %** | 41.5 % | 66.6 % | 1.0× | 8 |
| DocTwill `ingest()` | 99.2 % | 96.5 % | 86.0 % | 52.7 % | 67.0 % | 1.7× | 10 |
| Tika | 99.6 % | 84.7 % | 0.7 % | 46.8 % | 70.9 % | 6.3× | 9 |
| Xberg | 99.1 % | 87.1 % | 0.4 % | 34.3 % | 64.1 % | **0.5×** | **5** |
| MarkItDown | 97.2 % | 86.5 % | 0.4 % | 38.6 % | 66.1 % | 6.2× | 34 |
| Docling † | 96.0 % | **98.6 %** | 98.6 % | 43.1 % | 62.8 % | 163× | 35 |

`load()` leads on merged cells, `ingest()` is behind Docling. Most right answers: `ingest()` over all files, Tika in the right file; blind
set (134 questions): `ingest()` (65.7 %), Tika (82.1 %). Clear: over all files on all five sets together. Xberg is quicker and fails least;
Docling leads on words really there.

### Excel

| Reader | Words found | Words really there | Merged cells | Right answers, all files | Right answers, right file | Time | Failed, of 15,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **97.2 %** | **98.4 %** | 26.2 % | 57.5 % | **1.0×** | 4 |
| DocTwill `ingest()` | **99.5 %** | 92.7 % | 69.4 % | 30.7 % | 56.0 % | 2.0× | **3** |
| Tika | 99.2 % | 90.3 % | 2.0 % | 23.8 % | 57.5 % | 2.6× | 5 |
| Xberg | 92.6 % | 90.3 % | 1.9 % | 25.2 % | 54.5 % | 2.5× | 29 |
| MarkItDown | 92.6 % | 68.7 % | 1.9 % | 12.5 % | 50.0 % | 41× | 349 |
| Docling † | 94.3 % | 75.3 % | 94.4 % | 15.1 % | 33.9 % | 42× | 295 |

On merged cells, `ingest()` is behind Docling. Most right answers: `ingest()` over all files, `load()` and Tika in the right file; blind
set (134 questions): `ingest()` (37.3 %), `load()` (70.9 %). Clear: over all files on all five sets together.

### Excel with macros

| Reader | Words found | Words really there | Merged cells | Right answers, all files | Right answers, right file | Time | Failed, of 7,400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **94.3 %** | **98.1 %** | 19.1 % | 47.6 % | **1.0×** | **6** |
| DocTwill `ingest()` | **98.5 %** | 84.2 % | 58.5 % | 24.8 % | 43.8 % | 3.1× | 12 |
| Tika | 98.2 % | 63.4 % | 0.4 % | 17.9 % | 43.6 % | 2.9× | 9 |
| Xberg | 89.7 % | 65.7 % | 0.1 % | 17.1 % | 39.2 % | 2.8× | 40 |
| MarkItDown | 88.7 % | 35.2 % | 0.1 % | 2.6 % | 22.8 % | 51× | 406 |
| Docling † | 93.2 % | 55.4 % | 93.0 % | 11.4 % | 23.3 % | 48× | 185 |

`load()` leads on merged cells, `ingest()` is behind Docling. Most right answers: `ingest()` over all files, `load()` in the right file;
blind set (140 questions, 51 makers): `ingest()` (32.5 %), `load()` (58.7 %). Clear: over all files on all five sets together and on the
blind one, in the right file on all five sets together. Questions on formulas and macros: [below](#excel-workbooks-with-what-they-do).

### The five formats together

| Reader | Right answers, all files | Right answers, right file | Time | [Memory, MiB: median / highest](docs/results.md#the-five-formats-together) | Failed, per 10,000 files | No visible word, per 10,000 files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 34.5 % | 57.9 % | **1.0×** | **170** / **1,327** | **6** | 15 |
| DocTwill `ingest()` | 38.1 % | 55.2 % | 1.6× | 230 / 1,929 | 7 | 15 |
| Tika | 35.1 % | 58.2 % | 2.2× | 729 / 4,211 | 13 | **12** |
| Xberg | 32.3 % | 54.8 % | 1.9× | 223 / 4,057 | 23 | 24 |
| MarkItDown | 27.1 % | 51.0 % | 30× | 263 / 2,665 | 132 | 131 |
| Docling † | 29.4 % | 44.8 % | 228× | 1,180 / 5,780 | 88 | 120 |

- `load()` is the quick call: half Tika's time (about the same on PDF), a quarter of its memory (median) and fewer failures, but more files
  without a visible word. For the median PDF it needs 238 MiB, Tika 694. `ingest()` is quicker than Tika too, but not on PDF and not
  clearly on Excel with macros. On the files that both read, Xberg is quicker than `ingest()` in all four Office formats.
- Right answers are the mean of the five formats. On the blind set `ingest()` gives 5.3 points more than Tika over all files, beyond the
  measuring error, and 3.6 fewer in the right file, which may be chance.
- On the other four sets, beyond the error: ahead on one over all files, behind on two in the right file. Leads in single formats are a
  first look. No second judge has graded these answers, so under our own rules we claim no advantage from these leads.

### Before you trust these numbers

- We made this benchmark ourselves. AI agents (Claude), not people, wrote and checked the questions; one open model (Qwen3.8 Flash Next)
  answered from the first three search hits. All questions but a few on private people are [published](benchmarks/questions).
- Only set E is blind. The other four were known, and partly used, while the reader was being developed. [The rules for this
  version](benchmarks/claims/CONDITIONS-032.md) were written before its first score; every change to them and every exception is dated
  there. About half of the public files, and the score on olmOCR-bench, were also used during development.
- Measured: DocTwill 0.3.2, Apache Tika 3.3.1, Xberg 1.5.5, MarkItDown 0.1.10, PyMuPDF4LLM 2.2 and Docling 2.159.0 (made for a GPU,
  run without one). [All settings and counts](docs/results.md). The measurement of 0.4.0 is
  on [the page of the main branch](https://github.com/DocTwill/doctwill/blob/main/docs/results.md).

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
| PDF | Text in reading order, headings, lists, tables with and without lines, forms with their boxes and values, captions, page places; running heads, running feet and page numbers that the file proves leave the text and are listed in `metadata["page_furniture"]`; text inside a placed graphic is a block of its own; OCR on request |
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
[0.4.0 release](https://github.com/DocTwill/doctwill/releases/tag/v0.4.0) includes it for Linux (x86-64 and ARM64), macOS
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
