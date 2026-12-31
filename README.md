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
| `doctwill.convert(path)` | Markdown, JSON, XML, HTML or text. Use `to="chunks"` for search passages with citations and embedding text. | Reading or indexing one file |
| `doctwill.load(path)` | A `Document` with text, blocks, tables, metadata and warnings. Its `chunks()` splits individual blocks by character count. For search, use [`load(path, retain_input=True).search_chunks()`](docs/loaders.md#search-chunks-from-a-document). | Inspecting the document and its text offsets |
| `doctwill.ingest(source)` | Each file has a status, warnings and `doc.chunks` containing search passages, units and citations. | Indexing a file, folder, ZIP, TAR or list |

[Website](https://www.doctwill.com) · [Guides and FAQ](https://www.doctwill.com/docs) · [Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.7.1) · [Changes](docs/migration.md)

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

doctwill.convert("plant.xlsm")                 # Markdown, a str: the cells, without formulas and macros
doctwill.convert("plant.xlsm", to="json")      # also "xml", "html", "text"
doctwill.convert("plant.xlsm", to="chunks")    # passages of at most 4,096 tokens, formulas and macros in words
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

The passages of an XLSX, XLSM or XLS file hold its cells, and also its formulas and its macros in words, without running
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

In the measurement, 454 questions ask about the formulas and macros of workbooks, from 168 makers; each share is the
mean over these makers. Accuracy, first given the right file, then searching all files: `load()`, which leaves formulas
and macros out, 18.0 % and 16.6 %; `ingest()` 62.0 % and 58.2 %; Tika with its extraction of macros switched on 61.9 %
and 53.3 %, as plain text 60.6 % and 50.6 %; Tika as installed 19.7 % and 19.8 %, as plain text 19.2 % and 19.4 %. The
gap between `ingest()` and Tika with macros on may be chance both times. `ingest()` is ahead of Tika as installed beyond
the measuring error with each of the [three models that graded the answers](docs/results.md#each-grader-on-its-own),
given the right file and searching all files. In every other measurement Tika ran as installed, with its extraction of
macros off.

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

The [0.7.0 benchmark report (PDF)](benchmarks/doctwill-report.pdf) covers the full RAG rerun and a separate check of the fixes merged after release. On the 3,625 main questions, `ingest()` scored 87.3% across all files and 88.4% with the file known. [Recount the results](benchmarks/questions/graded-0.7.0/README.md).

The detailed tables below retain the 0.5.0 comparison and earlier measurements. See the [0.7.1 changelog](CHANGELOG.md#071-31-december-2026) for the latest reader fixes.

Six readers, the same files. `load()` gives a file's text, `ingest()` passages for search. PyMuPDF4LLM is made for PDF. † reads the layout
of PDF pages with a trained model.

### Application benchmark

File → reader → its text as it comes, in chunks → [search](docs/results.md#answers-to-questions) → the first chunks, up to 8,000 characters
→ Qwen3.8 Flash Next answers → three models grade, two of three decide. [A program](benchmarks/questions/untouched.py) proves that every
chunk is the reader's own text, letter for letter.

**Accuracy:** the share of the questions that the model answers right, with its 95 % interval. 3,625 questions, 627 to 824 for each format,
and the mean of the five formats. The search runs in *all files*, or only in the *right file*. *Recall of the right file:* for how many
questions the search over all files hands the model text of the right file. *Clear* is a lead beyond the measuring error with [each of the
three graders](docs/results.md#each-grader-on-its-own); a lead of ours must show on set F, the newest, alone as well, and one over Tika
against its plain text, too. ↑ higher is better, ↓ lower is better.

| Reader | Accuracy ↑, all files | Accuracy ↑, right file | Recall of the right file ↑ |
| --- | ---: | ---: | ---: |
| DocTwill `load()` | 84.2 % (82.7 % to 85.6 %) | 86.3 % (85.0 % to 87.6 %) | 96.6 % |
| DocTwill `ingest()` | 87.2 % (85.8 % to 88.5 %) | 88.4 % (87.1 % to 89.6 %) | 97.1 % |
| Tika | 85.7 % (84.3 % to 87.0 %) | 87.5 % (86.2 % to 88.7 %) | 97.2 % |
| Tika, plain text | 85.9 % (84.6 % to 87.3 %) | 86.7 % (85.5 % to 88.0 %) | 96.9 % |
| Xberg | 81.9 % (80.4 % to 83.4 %) | 83.5 % (82.0 % to 84.9 %) | 95.9 % |
| MarkItDown | 80.7 % (79.2 % to 82.3 %) | 82.9 % (81.3 % to 84.4 %) | 94.5 % |
| Docling † | 76.0 % (74.2 % to 77.5 %) | 77.3 % (75.7 % to 78.8 %) | 93.8 % |

On accuracy `load()` is clearly behind Tika, 84.2 % against 85.7 % over all files. `ingest()` has the highest accuracy: over all files 1.5
points above Tika's Markdown and 1.3 above its plain text, in the right file 0.9 and 1.7. We do not call that a lead: over all files a few
questions decide it, and in the right file the 0.9 points may be chance. Both calls are clearly ahead of Xberg, MarkItDown and Docling,
both ways. Of the 8,000 characters that the model gets, 12.9 % of `load()`'s are marks of HTML, nearly all of tables, and 40.7 % of
Docling's are blanks and dashes that draw its tables: their numbers may say less about how well they read than about that.

### Component metrics

- **Recall:** the share of the words on the page that the reader gives. **Precision:** the share of its words that stand on the page.
  **F1:** one number for both; it is low when either is low. What counts as a word follows our own rules, which are the same for every
  reader; three of the five help DocTwill most, and the [results page](docs/results.md) gives the numbers without these three.
- **[Merged cells](docs/results.md#merged-cells):** whether the output still ties a value to the heading merged across columns above it, or
  to the label merged down rows beside it, as F1. A heading followed by empty cells does not count; the arrow signs that `ingest()` writes
  into the cell (← ↑) count as the text they point to. This test is not blind. These four are averages over the files.
- **Accuracy** is that of the application benchmark, for the questions on one format: a first look, in which none of our leads is clear.
  **Failed:** error, time-out or crash; a file of which a reader gave only a part counts as read, for every reader.
- OCR was off. Bold is the best value of a column, not a proven lead; accuracy has none. Shares have one decimal; from 99.85 % on and below
  0.05 % they have two, so that none reads as 100.0 or 0.0 that is not.

**Where another reader is ahead of DocTwill in these formats, beyond the measuring error:**
- **Page layout:** Docling is ahead, 47.4 against 41.3 on [olmOCR-bench](docs/results.md#layout-of-pdf-pages-olmocr-bench). On two [public
  PDF benchmarks made by others](benchmarks/independent/PUBLIC-BENCHMARKS.md) DocTwill is level with Docling, without a model, and on one
  of them behind PyMuPDF4LLM.
- **Recall:** Tika is ahead of both calls on PDF and of `ingest()` on PowerPoint; Tika's plain text of `load()` on PowerPoint and of
  `ingest()` on Word. On PDF Tika gives more of the words on 12,211 files, `load()` on 3,649. The plain text, which the tables below leave
  out, has the highest recall on Word (99.97 %) and PowerPoint (99.86 %).
- **Precision:** Xberg is ahead of `ingest()` on Word; MarkItDown of both calls on PowerPoint and of `ingest()` on Word; Docling of
  `ingest()` on PowerPoint.
- **Accuracy in one format:** Tika is ahead of `load()` on PowerPoint, over all files and in the right file; there Tika also has the
  highest accuracy over all files, 92.1 % against 92.0 % with `ingest()`, which may be chance.
- **Merged cells:** Docling is ahead of `ingest()` on Excel and Excel with macros; on PDF Docling is first, but not surely ahead. On the 90
  [questions about them](docs/results.md#questions-about-merged-cells) Tika's plain text is ahead of `load()`, 73 right against 63 over all
  files.
- **Failures,** counted: the fewest has Xberg on PowerPoint, 5 against 7.
- **[Beside the pages](docs/results.md#beside-the-pages-and-markup),** such as addresses of links, names of pictures and bookmarks: the
  text of Tika gives 96.5 % of them and that of Xberg 52.7 %, that of `load()` 45.0 % and that of `ingest()` 42.2 %.
- **[Time](#time-and-memory):** Xberg is quicker than both calls on PowerPoint and than `ingest()` on Word.

**Where DocTwill is ahead of every other reader:**
- **Merged cells:** `load()` leads on Word, PowerPoint, Excel and Excel with macros; on Word Docling's tables as data come close (99.2 %).
  Where the arrow signs do not count, the F1 of `ingest()` is 84.0 % on PDF, 77.8 % on Word, 90.8 % on PowerPoint, 76.2 % on Excel and
  70.1 % on Excel with macros.
- **F1 of the text:** `load()` is ahead of every other reader beyond the measuring error on Excel and Excel with macros; on PDF `load()`
  has the highest mean, but Tika, Tika's plain text and MarkItDown are better on more files. On Word and PowerPoint we claim no lead of
  ours on words: their reference was repaired when results were known.
- **Failures:** of all 81,852 files DocTwill fails on 39, Tika on 57, Xberg on 191, Docling on 724 and MarkItDown on 1,080.

### PDF

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑, 552 tables | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 30,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.7 % | **98.1 %** | **97.5 %** | 86.9 % | 80.8 % | 81.7 % | **30** |
| DocTwill `ingest()` | 97.6 % | 97.3 % | 97.1 % | 87.0 % | 81.6 % | 81.7 % | **30** |
| Tika | **98.1 %** | 95.5 % | 96.0 % | 0.0 % | 80.1 % | 81.1 % | 43 |
| Xberg | 97.2 % | 96.7 % | 96.3 % | 15.6 % | 76.6 % | 77.2 % | 41 |
| MarkItDown | 95.3 % | 93.9 % | 93.4 % | 12.1 % | 77.6 % | 77.3 % | 240 |
| Docling † | 92.5 % | 96.7 % | 92.9 % | **87.7 %** | 73.5 % | 73.8 % | 130 |
| PyMuPDF4LLM † | 95.5 % | 97.1 % | 94.6 % | 6.2 % | 77.8 % | 78.3 % | 645 |

Without our three rules that help DocTwill most, recall is 98.1 % with Tika, 96.2 % with Xberg and 96.1 % with `load()`, and F1 is 96.6 %
with `load()` and 96.3 % with Tika's plain text. Words are counted on 26,351 PDFs (almost all others are scans or have no words), merged
cells on tables cut out of scientific papers; in these PDFs Tika writes no table. PyMuPDF4LLM and Xberg mark merged cells of a PDF only
when asked for tables as HTML or as data; then their F1 is 53.5 % and 34.8 %.

### Word

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑, 2,417 files | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 20,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.96 %** | 99.7 % | **99.8 %** | **99.6 %** | 95.5 % | 94.7 % | **0** |
| DocTwill `ingest()` | 99.93 % | 98.6 % | 99.2 % | 97.9 % | 95.9 % | 94.9 % | **0** |
| Tika | 99.94 % | 98.3 % | 98.9 % | 0.7 % | 94.7 % | 93.9 % | **0** |
| Xberg | 98.0 % | **99.8 %** | 98.7 % | 0.1 % | 93.9 % | 93.8 % | 76 |
| MarkItDown | 98.2 % | 99.6 % | 98.7 % | 1.0 % | 94.9 % | 94.1 % | 51 |
| Docling † | 97.8 % | 93.2 % | 94.0 % | 97.7 % | 90.4 % | 89.8 % | 79 |

### PowerPoint

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑, 505 files | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 9,452 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 99.7 % | 98.4 % | **98.8 %** | **99.99 %** | 87.9 % | 88.5 % | 7 |
| DocTwill `ingest()` | 99.0 % | 98.0 % | 98.3 % | 99.2 % | 92.0 % | 92.5 % | 7 |
| Tika | **99.8 %** | 95.1 % | 96.7 % | 0.8 % | 92.1 % | 92.3 % | 7 |
| Xberg | 99.1 % | 98.6 % | 98.6 % | 0.5 % | 87.0 % | 87.3 % | **5** |
| MarkItDown | 97.1 % | **98.9 %** | 97.4 % | 0.5 % | 90.6 % | 90.9 % | 34 |
| Docling † | 96.0 % | 98.8 % | 96.7 % | 98.7 % | 86.3 % | 86.3 % | 35 |

### Excel

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑, 4,577 files | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 15,000 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **99.5 %** | **98.5 %** | **98.8 %** | **99.2 %** | 81.0 % | 83.6 % | **2** |
| DocTwill `ingest()` | **99.5 %** | 93.7 % | 95.9 % | 82.6 % | 86.4 % | 87.6 % | **2** |
| Tika | 99.3 % | 93.3 % | 94.8 % | 2.3 % | 84.0 % | 86.7 % | 5 |
| Xberg | 92.6 % | 91.5 % | 90.0 % | 2.1 % | 81.1 % | 84.7 % | 29 |
| MarkItDown | 92.6 % | 69.6 % | 75.2 % | 2.1 % | 77.1 % | 81.0 % | 349 |
| Docling † | 94.3 % | 75.4 % | 79.0 % | 94.7 % | 66.9 % | 70.1 % | 295 |

### Excel with macros

| Reader | Recall ↑ | Precision ↑ | F1 ↑ | Merged cells, F1 ↑, 3,345 files | Accuracy ↑, all files | Accuracy ↑, right file | Failed ↓, of 7,400 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **98.5 %** | **95.6 %** | **96.5 %** | **99.3 %** | 75.5 % | 83.0 % | **0** |
| DocTwill `ingest()` | **98.5 %** | 85.1 % | 90.1 % | 77.9 % | 80.2 % | 85.1 % | **0** |
| Tika | 98.2 % | 66.3 % | 72.1 % | 0.7 % | 77.5 % | 83.4 % | 2 |
| Xberg | 89.7 % | 66.7 % | 68.6 % | 0.2 % | 70.8 % | 74.3 % | 40 |
| MarkItDown | 88.7 % | 35.6 % | 43.2 % | 0.2 % | 63.5 % | 71.1 % | 406 |
| Docling † | 93.2 % | 55.7 % | 62.3 % | 93.9 % | 62.7 % | 66.3 % | 185 |

### Time and memory

Time and memory were measured with 0.4.0. On the same files 0.5.0 takes 1.01 times as long with `load()` and 1.00 with `ingest()`: PDF 1.00
and 1.00, Word 1.01 and 1.00, PowerPoint 1.01 and 1.00, Excel 1.01 and 1.02, Excel with macros 1.06 and 0.98. Time ↓ as a multiple of
`load()`'s, added up over the 75,336 of 81,655 files that gave every reader text within 300 s, read one after the other, without a GPU;
[memory](docs/results.md#the-five-formats-together) ↓ in MiB, the median file / the highest:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros | All five | Memory ↓ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **1.0×** | **1.0×** | 1.0× | **1.0×** | **1.0×** | **1.0×** | **148** / **947** |
| DocTwill `ingest()` | 1.3× | 1.6× | 1.8× | 2.4× | 4.8× | 1.9× | 200 / 1,985 |
| Tika | 1.8× | 2.9× | 6.9× | 4.9× | 5.4× | 3.1× | 692 / 8,010 |
| Xberg | 3.1× | 1.3× | **0.9×** | 4.8× | 5.5× | 3.2× | 224 / 4,000 |
| MarkItDown | 37× | 54× | 12× | 76× | 98× | 49× | 263 / 2,665 |
| Docling † | 534× | 206× | 322× | 79× | 92× | 373× | 1,180 / 5,915 |

On the files that both read `load()` takes a third of Tika's time and `ingest()` 57 % of it. On Excel with macros the order is open: there
Tika's plain text stands at 4.5× and `ingest()` at 4.8×. For the median file `load()` needs 21 % of Tika's memory. Tika's plain text takes
2.8 times as long as `load()`, PyMuPDF4LLM 80 times on PDF.

### Drawings (DWG and DXF)

| Reader | DWG: files with text ↑, of 4,473 | DWG: right answers ↑, right file, of 320 | DXF: files with text ↑, of 4,796 | DXF: right answers ↑, right file, of 281 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | **4,454** | 266 | **4,793** | 185 |
| DocTwill `ingest()` | **4,454** | 264 | **4,793** | 185 |
| Tika | 199 | 0 | 55 | 27 |
| Xberg | 1 | 0 | 4,768 | 135 |
| MarkItDown | 7 | 0 | 4,110 | 106 |
| Docling † | 1 | 0 | 0 | 0 |

Of the six readers, only DocTwill reads DWG files: it gives text from 4,454 of 4,473. Tika gives a few words from 199 (as plain text from
196). Of 320 questions about them, `ingest()` answers 264 with the right file, the other readers none. Xberg and MarkItDown hand out a DXF
file as it stands, as raw text. Files with text: the reader did not fail and gave at least 20 characters. [All
counts](docs/results.md#drawings-dwg-and-dxf).

### Before you trust these numbers

- We made this benchmark ourselves. AI agents (Claude), not people, wrote and checked the questions; one open model (Qwen3.8 Flash Next)
  answered them and is one of the three that graded the answers. All questions are [published](benchmarks/questions), and recall, precision
  and accuracy can be counted again from one row for each [file](benchmarks/words) and each [question](benchmarks/questions/graded-0.5.0).
- No set of questions is blind for 0.5.0: all six were public before it was finished. [Sets A to E](docs/results.md#each-set-on-its-own),
  about half of the public files and the score on olmOCR-bench were also used during development, and some of the
  [rules](benchmarks/claims/CONDITIONS-040.md) were settled when results were known; every change is dated there. Our reference for slides
  lacks tables and charts pasted in as vector pictures ([what they change](docs/results.md#the-readmes-numbers-pdf-and-office-files-only)).
- Measured: DocTwill 0.5.0, Apache Tika 4.3.0, Xberg 1.5.5, MarkItDown 0.1.10, PyMuPDF4LLM 2.2 and Docling 2.159.0 (made for a GPU, run
  without one). Newer versions were out and not measured: PyMuPDF4LLM 2.3 and Docling 2.159.2. [All settings and counts](docs/results.md).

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
| XLSX, XLSM, XLS, ODS, Gnumeric, SLK, DIF | Visible sheets, table regions, shown number formats, text boxes, diagrams; charts of XLSX, XLSM and XLS as tables of the values that the file stores for them, of ODS not at all ([Charts](docs/tables.md#charts)); formulas and macros of XLSX, XLSM and XLS; conditional formatting and Power Query of XLSX and XLSM |
| PBIX, PBIT, PBIP, PBIR, BIM, TMDL | Power BI: report pages with the title, kind and fields of each visual; tables, columns, measures with formulas, relationships, queries; the stored rows of the visible columns of a PBIX ([guide](docs/powerbi.md)) |
| DWG, DXF | Sheets, views, texts, tables, blocks, attributes, dimensions, layers, objects |
| CSV, TSV, JSON, JSONL | Records with their line or row |
| HTML, XML, EML | Sections, tables, lists, links; mail with a list of its attachments |
| TXT, Markdown | Lines, headings, code |
| PNG, JPEG, TIFF, GIF, BMP, WebP, HEIC, AVIF and more | Text through OCR, on request |

A document that lies inside a PDF or an Office file, such as a workbook in a slide deck, is not read; Tika reads such documents
by default. For a PDF the result lists their names, and for DOCX, DOC, ODT, ODP and ODS it says that something was left out
([metadata](docs/ingestion.md)).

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
doctwill report.pdf                                 # Markdown
doctwill plant.xlsm --explain                       # cited text, with formulas and macros in words
doctwill report.pdf -t json -o report.json          # also text, html and xml
doctwill inbox -o converted/                        # a Markdown file for each document of a folder or archive
doctwill inbox -t passages -o passages.jsonl        # passages with their sources, for a search index
doctwill scan.pdf --ocr openai                      # a model reads the pictures; the key is in OPENAI_API_KEY
~~~

For one file, `--explain` prints each passage with its source. The Python equivalent is
`doctwill.convert(path, to="explain")`. Neither runs macros. When a view omits formulas, macros or queries, a note on
standard error tells you how to read them. Use `--quiet` to silence it.

It can do what the Python calls can do: [all options](docs/convert.md#command-line). Nothing leaves your machine without
the name of a service behind `--ocr` or `--video`, and one line says before the first request how many pictures go where.

The same command exists as a program of its own that needs no Python. The
[0.7.1 release](https://github.com/DocTwill/doctwill/releases/tag/v0.7.1) includes it for Linux (x86-64 and ARM64), macOS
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
