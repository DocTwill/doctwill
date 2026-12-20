<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

DocTwill turns PDF, Office, CAD and Power BI files into Markdown, and into chunks for search and RAG that each cite
where they stand in the file (`plant.xlsm, Stock, A4:F7`). It explains Excel formulas and VBA macros in words, reads DWG
and DXF drawings without CAD software, and reads Power BI reports with their model and stored rows without Power BI.
Rust core, one `pip install`, no Java, PyTorch or model; nothing leaves your machine unless you ask for it.

It reads many more formats, from web pages and mail to images through OCR ([all formats](docs/convert.md#what-goes-in)),
and no format needs settings. A command line program and a Rust crate come with it.

Python 3.10 or newer, in a virtual environment:

~~~sh
python -m pip install doctwill
~~~

| Call | What you get | Use it for |
| --- | --- | --- |
| `doctwill.convert(path)` | Markdown, or with `to=` JSON, XML, HTML or text; `to="chunks"` gives the passages of `ingest()` for one file | Reading or showing one file |
| `doctwill.load(path)` | A `Document`: text, blocks, tables, metadata and warnings | The whole document model; the quick call |
| `doctwill.ingest(source)` | For each file of a path, folder, ZIP, TAR or list: its status, its warnings and its passages with search units and citations | Putting documents into a search index |

[Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.3.0) · [Changes](docs/migration.md)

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

A passage follows the document: a section, a table with its column names, a slide, a sheet region, a macro. Small neighbours can share
a passage, and one that is too long is split between rows, between columns or within its text. For folders with a status per file, use
`doctwill.ingest("inbox")`.
[How to index](docs/ingestion.md)

## Excel workbooks, with what they do

The passages of an XLSX or XLSM file hold its cells, and also its formulas and its macros in words, without running
anything. They stand in the passages, from `ingest()` or `convert(path, to="chunks")`, and not in the default Markdown of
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
• for each iteration, reads column F of sheet Stock, in a row found at run time (line 5)
• if the condition holds during the loop, calls AddLine (line 5)
…
• writes to Order!B2 (line 7)
• shows a message “The order is ready. Check it before you send it.” (line 8)
~~~

A macro's description says what the macro reads, writes and starts, and which button starts it; it does not yet say
under which conditions or with which values. A formula's result is the one that Excel stored. Hidden sheets, rows,
columns and values stay out of the text; the document counts the hidden sheets, and the hidden rows and columns that
hold something. [Workbooks](docs/industry.md#excel-and-erp)

In the measurement this gives DocTwill no clear advantage: on 122 questions about the formulas and macros of workbooks,
from 41 makers, `ingest()` answered 11.9 % given the right file and Tika 12.7 %; searching all files 8.5 % and 7.1 %.
Tika ran as installed, with its extraction of macros off; switched on, it prints their source and names 261 of the 267
procedures of the held-out workbooks, and `ingest()` names 253.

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
| VALVE | SIZE | SERVES |
| --- | --- | --- |
| V-101 | DN80 | PUMP 1 SUCTION |
…
~~~

Placed objects and tables carry their layout, layer and handles, so a person can find them in the drawing. [Drawings](docs/industry.md#cad)

## How does it compare?

Six document readers, the same public files: PDF, Word, PowerPoint and Excel. DocTwill has two columns, one for each
call: `load()` gives the text of a file, and `ingest()` also cuts it into passages for search. Every table has the same
columns, and a dash stands where something was not measured. In each row, bold marks the reader that leads; rows of
right answers have no bold, because no second judge graded the answers and the rules allow no claim on them. PyMuPDF4LLM
reads PDF only: its numbers are those of PDF files. DocTwill's numbers were measured with the frozen build of 0.2.0;
what changed since stands under [Before you trust these numbers](#before-you-trust-these-numbers).

The other readers: [Apache Tika](https://tika.apache.org/) 3.3.1, the Java toolkit that extracts text and metadata from
many file types; [Xberg](https://github.com/xberg-io/xberg) 1.5.5, formerly Kreuzberg, one Rust core with bindings for
Python and other languages; [MarkItDown](https://github.com/microsoft/markitdown) 0.1.10, Microsoft's Python tool that
converts files to Markdown; [Docling](https://github.com/docling-project/docling) 2.159.0, which reads the layout of PDF
pages with trained models; [PyMuPDF4LLM](https://github.com/pymupdf/pymupdf4llm) 2.2, PyMuPDF's converter of PDF to
Markdown, here with its layout model.

### At a glance

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Time, same files | **1.0×** | 2.0× | 2.0× | 1.5× | 30× | 189× | 51× |
| Memory, median MiB | **298** | 429 | 881 | 1,040 | 600 | 2,860 | 803 |
| No text, per 10,000 files | **7** | – | 13 | 24 | 131 | 89 | 215 |
| Right answers, all files | 33 % | 40 % | 38 % | 29 % | 29 % | 28 % | – |
| Right answers, right file | 54 % | 55 % | 56 % | 50 % | 49 % | 43 % | – |
| PDF layout, olmOCR-bench | 39.5 | – | 31.1 | 36.2 | 28.7 | **47.4** | 37.5 |
| Reads DWG and DXF | yes | yes | no | DXF as text | DXF as text | no | no |
| Trained model | no | no | no | no | no | yes | yes |

`load()` is the quick call: on the same PDF and Office files it takes half the time of Tika and a third of its memory,
and of every 10,000 files it gives no text for 7, Tika for 13. Searching all files, its text gives fewer right answers
than Tika's (33 % against 38 %). `ingest()`, which also cuts the text into passages for search, is level with Tika in
right answers and in time (both take 2.0× the time of `load()`). DocTwill is behind Docling on page layout and behind
Tika on the words of a PDF. It is one package, without Java, PyTorch or a model.
Each number of these tables, with its counts: [the README's numbers](docs/results.md#the-readmes-numbers-pdf-and-office-files-only).

### Right answers when used for search (RAG)

A language model got 1,934 questions about 692 files and had to answer them from the text that each reader gives.
**Searching all files** is the usual case: the search first has to find the right passage among thousands of files.

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (479 questions) | 36 % | 37 % | 38 % | 36 % | 35 % | 35 % | 37 % |
| Word (291 questions) | 54 % | 51 % | 55 % | 51 % | 49 % | 45 % | – |
| PowerPoint (300 questions) | 38 % | 51 % | 47 % | 34 % | 38 % | 39 % | – |
| Excel (352 questions) | 19 % | 31 % | 24 % | 12 % | 12 % | 11 % | – |
| Excel with macros (512 questions) | 20 % | 29 % | 23 % | 12 % | 11 % | 12 % | – |
| **Average** | 33 % | 40 % | 38 % | 29 % | 29 % | 28 % | – |

**Given the right file**, the search only looks inside the file that holds the answer:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (479 questions) | 47 % | 45 % | 49 % | 46 % | 45 % | 44 % | 49 % |
| Word (291 questions) | 67 % | 63 % | 66 % | 67 % | 66 % | 58 % | – |
| PowerPoint (300 questions) | 63 % | 66 % | 69 % | 60 % | 63 % | 61 % | – |
| Excel (352 questions) | 52 % | 56 % | 55 % | 48 % | 48 % | 33 % | – |
| Excel with macros (512 questions) | 43 % | 45 % | 42 % | 29 % | 25 % | 21 % | – |
| **Average** | 54 % | 55 % | 56 % | 50 % | 49 % | 43 % | – |

The average counts each format once. The questions of all three question sets stand together here; each set on its own,
with error ranges, is on the [results page](docs/results.md#answers-to-questions). `load()`'s text is cut into the same
fixed windows as the other readers' text, and `ingest()` cuts it into DocTwill's own passages; that is the only
difference between the two DocTwill columns. With the same windows as the others, DocTwill's text gives fewer right
answers than Tika's when searching all files, and the passages bring it level.

### Text

**Words found:** of the words that a person sees in the file, how many does the reader give?

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 95 % | – | **98 %** | 96 % | 78 % | 84 % | 62 % |
| Word | **100 %** | – | **100 %** | 99 % | 98 % | 98 % | – |
| PowerPoint | **100 %** | – | **100 %** | 99 % | 98 % | 96 % | – |
| Excel | **100 %** | – | 99 % | 22 % | 29 % | 51 % | – |
| Excel with macros | **97 %** | – | 81 % | 29 % | 34 % | 55 % | – |

**Words that are really there:** of the words that the reader gives, how many does a person see in the file?

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **95 %** | – | 89 % | 94 % | 83 % | 94 % | **95 %** |
| Word | **100 %** | – | 98 % | 97 % | 98 % | 82 % | – |
| PowerPoint | **97 %** | – | 29 % | 90 % | 91 % | **97 %** | – |
| Excel | **99 %** | – | 90 % | 89 % | 73 % | 87 % | – |
| Excel with macros | **87 %** | – | 50 % | 52 % | 27 % | 44 % | – |

Counted on 73,056 PDF and Office files of the 104,049 new public files. `ingest()` gives the text of `load()` in
passages and was not counted on its own. Excel counts values the way the sheet shows them, so 12.5 % and not 0.125. In
PDF, DocTwill leaves out page numbers and repeated page headers on purpose and lists them in
`metadata["page_furniture"]`; that is part of its gap to Tika.

### Speed

Time of each reader as a multiple of DocTwill's `load()`, on the files that every reader read:

|  | DocTwill `load()` | DocTwill `ingest()` | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (478 files) | **1.0×** | 1.2× | **1.0×** | 1.5× | 21× | 303× | 51× |
| Word (381 files) | **1.0×** | 1.8× | 3.3× | **1.0×** | 42× | 130× | – |
| PowerPoint (177 files) | 1.0× | 2.1× | 4.4× | **0.3×** | 3.9× | 164× | – |
| Excel (284 files) | **1.0×** | 2.2× | 2.1× | 1.6× | 31× | 28× | – |
| Excel with macros (133 files) | **1.0×** | 4.2× | 3.2× | 2.2× | 65× | 80× | – |
| PDF and Office (1,454 files) | **1.0×** | 2.0× | 2.0× | 1.5× | 30× | 189× | – |

Measured on AWS m7i.2xlarge machines, one file at a time, without a GPU. Docling and PyMuPDF4LLM run a layout model, and
Docling would be quicker with a GPU. Seconds, the median time of a file and the memory of each reader and format are in
[the README's numbers](docs/results.md#the-readmes-numbers-pdf-and-office-files-only).

### Before you trust these numbers

- We made this benchmark ourselves. The questions were written and checked by AI agents (Claude), not by people, and
  answered by one open model (Qwen3.8 Flash Next) from the first three search hits.
- Not all files were new to us. Some were used to find faults, and earlier scores chose part of the last work. [How
  often each set was read](docs/results.md#how-often-each-set-was-read)
- Of the three question sets, one is blind for these numbers: its 744 questions on 298 PDF and Office files of the new
  public files were written after the build was frozen and read once. There `ingest()` answers 49.3 % searching all
  files and 64.7 % given the right file, Tika 46.6 % and 68.2 %; both differences lie within the measuring error.
- The search used a small local encoder. With Gemini Embedding 2 every reader gives far more right answers, so the
  choice of the encoder matters more than the choice of the reader.
- The numbers were measured with the frozen build of 0.2.0. 0.2.1 gives the same text and takes 1.4 % to 2.4 % more
  processor time on PDF. 0.2.2 gives other text for 353 of the benchmark's 2,016 PDFs and for 437 of 6,000 other public
  PDFs, and more table rows get search units ([changelog](CHANGELOG.md)). It was not measured again. 0.3.0 adds Power BI
  and leaves the other formats as they are.

## What happens with broken files?

From some damaged Office files the reader still recovers the parts that are whole. The result then has the status `partial`, with a
warning that says what can be missing. The options of `Loader` limit the input, the output, the contents of archives, images and cells
of one file. The unpacked contents of an archive or an Office package may take 512 MiB by default; set
`max_archive_bytes=256 * 1024 * 1024` or lower for uploads from strangers. `max_entries` (4,096) counts the members of an archive,
media placements and OCR readings, not the files of a folder: a folder or a list of any size is read. The limits are no hard cap
on the time or the memory of the process, so read files from strangers in a process of its own, as with every reader.

## Formats

Typical examples. The [full list](docs/convert.md#what-goes-in) has every name, and the pages below say what each format can carry.

| Input | What is read |
| --- | --- |
| PDF | Text in reading order, headings, tables with and without lines, captions, page places; running heads, running feet and page numbers that the file proves leave the text and are listed in `metadata["page_furniture"]`; text inside a placed graphic is a block of its own; OCR on request |
| DOCX, DOC, ODT, RTF | Headings, lists, tables with merged cells, text boxes, footnotes, comments |
| PPTX, PPT, PPS, ODP | Slides in order, tables, charts, grouped shapes; hidden slides are counted, not read. `ingest()` and `convert(..., to="chunks")` give the speaker notes of each shown PPTX, PPT and PPS slide after its text, as passages labelled `Notes`; `load()` counts them, and the notes of ODP are only counted |
| XLSX, XLSM, XLS, ODS | Visible sheets, table regions, shown number formats, charts, text boxes; formulas and macros of XLSX and XLSM |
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
image or a PDF on your machine and returns a list of PNG byte strings, one for each page, without running OCR. [OCR](docs/ocr.md)

Video and audio in a document are listed. What is said, shown and done in them is written down only on request, with times, by a model
that you choose or by a function of your own. [Video and audio](docs/video.md)

## Command line and Rust

The command is a program of its own and no part of the Python package. The
[0.3.0 release](https://github.com/DocTwill/doctwill/releases/tag/v0.3.0) includes it for Linux (x86-64 and ARM64), macOS
(Apple silicon and Intel) and Windows x64. The macOS programs are signed ad hoc, not notarized: if macOS blocks a downloaded
copy, run `xattr -d com.apple.quarantine doctwill` once. `cargo install doctwill-cli --locked` builds it from crates.io,
with the same tools as a [build from source](#build-from-source). Put your own scan and ZIP in the place of the two names;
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

## Who maintains it, and what is stable

<!-- For the owner: who maintains DocTwill, and what you promise about stability, is yours to say. Confirm or replace the
two sentences below; each is shown by the repository (.github/workflows/release.yml, pyproject.toml, docs/migration.md). -->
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
