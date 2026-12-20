<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

DocTwill turns documents into text that a search index and a language model can use, and says where each passage stands in the file.
One call reads PDF, Word, PowerPoint, Excel, CAD drawings, web pages, mail, pictures and more ([all formats](docs/convert.md#what-goes-in)).
By default everything runs on your machine, no model is called, and no format needs settings. It is written in Rust, with a Python
package and a command line tool.

~~~sh
python -m pip install doctwill
~~~

[Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.3.0) · [Changes](docs/migration.md)

## Convert any document

`python examples/make_examples.py` writes the two example files of this page, `plant.xlsm` and `pump-room.dxf`, and
`python examples/make_examples.py inbox` writes them into a folder.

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

The passages of an XLSX or XLSM file hold its cells, and also its formulas and its macros in words, without running anything. Of the
[example workbook](examples/make_examples.py), `for chunk in doctwill.convert("plant.xlsm", to="chunks"): print(chunk["text"])` prints:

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

A formula's result is the one that Excel stored. Hidden sheets, rows, columns and values stay out of the text. The document counts the
hidden sheets, and the hidden rows and columns that hold something. [Workbooks](docs/industry.md#excel-and-erp)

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

Six document readers, the same public files: PDF, Word, PowerPoint and Excel. All tables have the same columns, and the best value of a
row is bold, or two where they are level. PyMuPDF4LLM reads PDF only.

### At a glance

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Time to read the same files | **1×** | 1.9× | 1.5× | 28× | 187× | 48× |
| Memory while reading a file | **0.3 GB** | 0.9 GB | 1.0 GB | 0.6 GB | 2.8 GB | 0.8 GB |
| Files without any text, of 10,000 | **7** | 13 | 24 | 131 | 89 | 215 |
| Right answers, searching all files | **40 %** | **38 %** | 29 % | 29 % | 28 % | – |
| Right answers, given the right file | **55 %** | **56 %** | 50 % | 49 % | 43 % | – |
| PDF page layout (olmOCR-bench) | 39.5 | 31.1 | 36.2 | 28.7 | **47.4** | 37.5 |
| Reads CAD drawings (DWG, DXF) | **yes** | no | DXF as raw text | DXF as raw text | no | no |
| Uses a machine-learning model | no | no | no | no | yes | yes |

DocTwill is the quickest, needs the least memory and fails on the fewest files. On right answers it is level with Apache Tika. It is
behind Docling on page layout and behind Tika on the words of a PDF. It is one package, without Java, PyTorch or a model.

### Right answers when used for search (RAG)

A language model got 1,934 questions about 692 files and had to answer them from the text that each reader gives. **Searching all files** is
the usual case: the search first has to find the right passage among thousands of files.

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (479 questions) | 37 % | **38 %** | 36 % | 35 % | 35 % | 37 % |
| Word (291 questions) | 51 % | **55 %** | 51 % | 49 % | 45 % | – |
| PowerPoint (300 questions) | **51 %** | 47 % | 34 % | 38 % | 39 % | – |
| Excel (352 questions) | **31 %** | 24 % | 12 % | 12 % | 11 % | – |
| Excel with macros (512 questions) | **29 %** | 23 % | 12 % | 11 % | 12 % | – |
| **Average** | **40 %** | **38 %** | 29 % | 29 % | 28 % | – |

**Given the right file**, the search only looks inside the file that holds the answer:

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF (479 questions) | 45 % | **49 %** | 46 % | 45 % | 44 % | **49 %** |
| Word (291 questions) | 63 % | 66 % | **67 %** | 66 % | 58 % | – |
| PowerPoint (300 questions) | 66 % | **69 %** | 60 % | 63 % | 61 % | – |
| Excel (352 questions) | **56 %** | 55 % | 48 % | 48 % | 33 % | – |
| Excel with macros (512 questions) | **45 %** | 42 % | 29 % | 25 % | 21 % | – |
| **Average** | **55 %** | **56 %** | 50 % | 49 % | 43 % | – |

The average counts each format once. DocTwill and Tika are level: their averages differ by about two points, which is about as much as
the measuring error. DocTwill's numbers are those of `ingest()`, the call made for search; with `load()` the averages are 33 % and 54 %.

### Text

**Words found:** of the words that a person sees in the file, how many does the reader give?

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | 95 % | **98 %** | 96 % | 78 % | 84 % | 62 % |
| Word | **100 %** | **100 %** | 99 % | 98 % | 98 % | – |
| PowerPoint | **100 %** | **100 %** | 99 % | 98 % | 96 % | – |
| Excel | **100 %** | 99 % | 22 % | 29 % | 51 % | – |
| Excel with macros | **97 %** | 81 % | 29 % | 34 % | 55 % | – |

**Words that are really there:** of the words that the reader gives, how many does a person see in the file?

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **95 %** | 89 % | 94 % | 83 % | 94 % | **95 %** |
| Word | **100 %** | 98 % | 97 % | 98 % | 82 % | – |
| PowerPoint | **97 %** | 29 % | 90 % | 91 % | **97 %** | – |
| Excel | **99 %** | 90 % | 89 % | 73 % | 87 % | – |
| Excel with macros | **87 %** | 50 % | 52 % | 27 % | 44 % | – |

Excel counts values the way the sheet shows them, so 12.5 % and not 0.125. In PDF, DocTwill leaves out page numbers and repeated page
headers on purpose and lists them in `metadata["page_furniture"]`; that is part of its gap to Tika.

### Speed

Time of each reader as a multiple of DocTwill's `load()`, on the files that both read:

|  | DocTwill | Tika | Xberg | MarkItDown | Docling | PyMuPDF4LLM |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| PDF | **1×** | 1.3× | 1.7× | 19× | 299× | 48× |
| Word | **1×** | 3.3× | 1.0× | 42× | 126× | – |
| PowerPoint | 1× | 4.4× | **0.3×** | 3.8× | 161× | – |
| Excel | **1×** | 1.9× | 1.1× | 33× | 28× | – |
| Excel with macros | **1×** | 3.2× | 2.3× | 71× | 80× | – |

Measured on AWS m7i.2xlarge machines, one file at a time, without a GPU. Docling and PyMuPDF4LLM run a layout model, and Docling would
be quicker with a GPU. `ingest()` takes about twice as long as `load()`. Time and memory here are those of the PDF and Office files;
the results page also counts older formats and drawings.

### Before you trust these numbers

- We made this benchmark ourselves. The questions were written and checked by AI agents (Claude), not by people, and answered by one open
  model (Qwen3.8 Flash Next) from the first three search hits.
- Not all files were new to us. Some were used to find faults, and earlier scores chose part of the last work.
  [How often each set was read](docs/results.md#how-often-each-set-was-read)
- The search used a small local encoder. With Gemini Embedding 2 every reader gives far more right answers, so the choice of the encoder
  matters more than the choice of the reader.
- The numbers were measured with the frozen build of 0.2.0. 0.2.1 gives the same text and takes 1.4 % to 2.4 % more processor time on PDF.
  0.2.2 gives other text for 353 of the benchmark's 2,016 PDFs and for 437 of 6,000 other public PDFs, and more table rows
  get search units ([changelog](CHANGELOG.md)). It was not measured again. 0.3.0 adds Power BI and leaves the other formats as they are.

[All results](docs/results.md): more formats, every question set on its own, error ranges, and how everything was measured.

## What happens with broken files?

From some damaged Office files the reader still recovers the parts that are whole. The result then has the status `partial`, with a
warning that says what can be missing. The options of `Loader` limit the input, the output, the contents of archives, pictures and cells
of one file. The unpacked contents of an archive or an Office package may take 512 MiB by default, twice what 0.1 allowed; set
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

## Pictures, scans and films

Nothing leaves your machine unless you ask for it. `ocr="tesseract"` reads scans with a local Tesseract and its language data. A hosted
model can be chosen instead: OpenAI, Anthropic, Gemini, Vertex AI, or any server that speaks the OpenAI protocol. When OCR reads a
picture, as a file or inside a PDF, a document or a slide, it is turned upright and sent as PNG, or as JPEG when a provider's size limit
requires it. Small icons and pictures without detail are skipped. [`doctwill.to_png(source)`](docs/ocr.md#any-picture-as-png) renders a
picture or a PDF on your machine and returns a list of PNG byte strings, one for each page, without running OCR. [OCR](docs/ocr.md)

Films and sound in a document are listed. What is said, shown and done in them is written down only on request, with times, by a model
that you choose or by a function of your own. [Films and sound](docs/video.md)

## Command line and Rust

The command is a program of its own and no part of the Python package. The
[0.3.0 release](https://github.com/DocTwill/doctwill/releases/tag/v0.3.0) includes CLI binaries for Linux (x86-64 and ARM64),
macOS (Apple silicon and Intel) and Windows x64. For source builds, see the [toolchain requirements](#build-from-source).
`cargo install doctwill-cli --locked` builds it from crates.io. Put your own scan and ZIP in the place of the two names; `--ocr`
needs Tesseract.

~~~sh
doctwill plant.xlsm --to xml
doctwill scan.pdf --ocr --languages eng
doctwill reports.zip -f batch -w 4 > reports.jsonl
~~~

~~~rust
fn main() -> doctwill::Result<()> {
    let doc = doctwill::load("examples/inventory.csv")?;
    for block in &doc.blocks {
        println!("{:?} {:?}", block.source, doc.block_text(block));
    }
    Ok(())
}
~~~

`cargo add doctwill` adds the published library to a Rust project.

## More

[Loading, streams and batches](docs/loaders.md) · [Tables](docs/tables.md) · [Graph of a document](docs/graph-chunking.md) ·
[Output for agents](docs/agent-output.md) · [From doc2mark or an older version](docs/migration.md) · [Roadmap](docs/roadmap.md)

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
