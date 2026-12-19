<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

DocTwill turns documents into text that a search index and a language model can use, and says where each passage stands in the file.
One call reads PDF, Word, PowerPoint, Excel, CAD drawings, web pages, mail, pictures and more ([all formats](docs/convert.md#what-goes-in)).
By default everything runs on your machine, no model is called, and no format needs settings. It is written in Rust, with a Python
package and a command line tool.

~~~sh
python -m pip install doctwill
~~~

[Documentation](docs/convert.md) · [Results against five other readers](docs/results.md) · [Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [Downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.2.1) · [Changes](docs/migration.md)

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

## How good is it?

DocTwill's numbers here were measured with f017b3bd, the frozen build of 0.2.0. 0.2.1 gives the same output for all
6,605 benchmark files ([what changed since](docs/results.md#how-often-each-set-was-read)).

**New public files.** Five readers read all 104,049 public files in ten formats, PyMuPDF4LLM the 30,000 PDFs among
them. One half (54,133 files) was also used to find and repair faults before the freeze. The other half (49,916 files)
was first opened for this reading. DocTwill gave text for 99.93 % of the first half and 99.94 % of the second.
Of the PDF words that a person sees, it gave 95.6 % and 95.0 %, Tika 97.6 % and 98.3 %, and Xberg 95.6 % and 96.0 %.

On the second half DocTwill is not measurably worse against the other readers: file by file the gaps on the two halves cannot be told apart (against Tika, the PDF words per file change by -0.12 points, -0.32 to +0.09), and the larger word-weighted PDF gap on the second half comes mostly from one large PDF on which DocTwill ran out of memory. Of the four hard stops of f017b3bd, all on PDF, two read now: a file that took 300 s reads in 0.6 s since 0.2.0, with the same text, and that large PDF, a book of 24 MB, since 0.2.1.

Over all files, DocTwill gave no text for 66 and Apache Tika for 569; Xberg, Docling and
MarkItDown gave none for 4,765, 10,277 and 14,309, mostly in formats that they do not
take. In DOCX, PPTX, XLSX and XLSM, DocTwill left out the fewest words without a notice: 0.19, 0.32, 0.00072 and
0.0056 per 1,000 words, against Tika's 0.29, 0.83, 0.099 and 0.45. In PDF it is behind: of the words that a
person sees on a page, Tika gives 97.9 %, Xberg 95.8 % and DocTwill 95.4 %. DocTwill leaves out running heads,
running feet and page numbers that the file proves, and lists them in `metadata["page_furniture"]`; the reference counts
them on every page.

**Answers to questions.** One open model answered questions about the five main formats, PDF, DOCX, PPTX, XLSX and XLSM,
from the first three hits that a search finds in one reader's text, at most 1,600 characters each. This is the share of
questions answered right, as the mean of the five formats, in three sets: 744 questions on 298 of the new public files
above, drawn by a fixed rule from the second half; 591 on benchmark files held out by their hash; and 599 on newly collected
documents from makers, languages and programs that the benchmark does not have. The intervals are in
[the results](docs/results.md#answers-to-questions). Only the new public files are blind: their questions were
written after the freeze, and they were read once. The scores of the other two sets helped choose the last work on PDF and
PPTX, and files of the new documents were opened after their first reading to repair three PDF faults
([how often each set was read](docs/results.md#how-often-each-set-was-read)).

| Reader | New public files (blind), file known | Whole index | Benchmark files, file known | Whole index | New documents, file known | Whole index |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill, `ingest()` | 64.7 % | 49.3 % | 49.7 % | 29.5 % | 49.9 % | 37.0 % |
| DocTwill, `load()` | 65.6 % | 40.1 % | 53.7 % | 28.6 % | 49.2 % | 30.6 % |
| Apache Tika | 68.2 % | 46.6 % | 53.3 % | 32.1 % | 50.5 % | 34.3 % |
| Xberg | 58.8 % | 32.5 % | 49.8 % | 28.0 % | 44.2 % | 26.4 % |
| MarkItDown | 56.8 % | 33.2 % | 49.6 % | 26.6 % | 43.7 % | 27.4 % |
| Docling † | 50.3 % | 32.8 % | 41.3 % | 22.3 % | 40.4 % | 27.5 % |
| PyMuPDF4LLM †, PDF only ‡ | 65.1 % | 51.3 % | 54.4 % | 32.5 % | 43.3 % | 35.8 % |

† Reads the page layout with a model. The other readers, DocTwill among them, read by rules. ‡ PDF only, so its row gives
its share on PDF, not a mean of five: with the file known it is third on the new public files, after Tika and `load()`,
second on the benchmark PDFs after Tika's 55.9 %, and first on the new documents. *File known*: the search runs in the one file
that holds the answer. *Whole index*: in all files at once.

**DocTwill's `ingest()` and Apache Tika are level in every comparison.** With the file known, `ingest()` lies below Tika in
all three sets, by 0.6 to 3.6 points, none of them larger than its uncertainty. **`load()`, searched over the whole index,
trails Tika on the two sets of new files** (40.1 % to 46.6 % on the new public files, paired -6.5 points, interval -9.7 to -3.4;
30.6 % to 34.3 % on the new documents, -3.7 points, -6.6 to -1.2, and likewise in their first reading). `ingest()` is the call made for
search: use it for retrieval. It is weakest with the file known on PDF, where it answers the fewest of all seven on the new
public files (59.2 % against 67.1 % for Tika and `load()`) and on the benchmark files (45.7 % against Tika's 55.9 % and `load()`'s 53.1 %), and on
DOCX, where it answers fewer than `load()` in all three sets.

**Another encoder.** With Gemini Embedding 2 in place of the small local encoder, asked again of the benchmark files and
the new documents on the files with a public address, every reader answers far more: `ingest()` 14.4 to 32.8 points more and Tika 9.8 to 27.9,
the most over the whole index, while the two stay within 3.6 points of each other with either encoder. So the encoder matters more
than the reader. The questions were written and checked by Claude agents, not by people, and the answers come from one open
model, Qwen3.8 Flash Next in four bits. [Each format, each set, Gemini Embedding 2 and the rules](docs/results.md)

**Drawings.** DWG and DXF are a feature, not ranked against the others: of 4,473 new DWG files and
4,796 DXF files, DocTwill read 4,471 and 4,793. [Drawings](docs/industry.md#cad)

**Layout of PDF pages.** On the public olmOCR-bench (data revision `54a96a6`, scorer `f7cfe4c`, 1,403 pages, no OCR),
DocTwill scores 39.5, Docling † 47.4, PyMuPDF4LLM † 37.5, Xberg 36.2, Tika 31.1 and
MarkItDown 28.7. DocTwill reads no formula as LaTeX and is behind Docling in several categories, among
them headers and footers, tables and multi-column pages. These pages are not new to DocTwill: the last work on the layout
measured their total at each step ([every category and how](docs/results.md#layout-of-pdf-pages-olmocr-bench)).

**No model, one package.** DocTwill reads by rules and calls no model unless you ask for OCR or for recordings. It is one
package, without Java or PyTorch, under MIT or Apache-2.0.

## How fast is it?

Every reader read the same 2,000 public files, one at a time, on AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB,
nothing else running). The files were drawn by their hash, each format with its share, by a rule fixed before anyone
looked, from the half of the new public files that was also used to find faults; no speed work was done on them. A
file's time is the median of three machines for Tika, Xberg and MarkItDown; Docling and PyMuPDF4LLM read each file once,
on one of four and one of two machines, beside DocTwill `load()` on the same machine. On the files that both read, each
reader needed this many times the time of DocTwill `load()`:

| Reader | PDF | DOCX | PPTX | XLSX | XLSM | All files |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Apache Tika | 1.35 | 3.32 | 4.42 | 1.92 | 3.25 | 1.94 (139.6 s to 71.9 s) |
| Xberg | 1.68 | 1.01 | 0.33 | 1.14 | 2.27 | 1.51 (110.2 s to 72.9 s) |
| MarkItDown | 19 | 42 | 3.80 | 33 | 71 | 28 (1,935.7 s to 69.9 s) |
| Docling † | 299 | 126 | 161 | 28 | 80 | 192 (9,606.6 s to 49.9 s) |
| PyMuPDF4LLM †, PDF only | 48 | | | | | 48 (1,740.2 s to 36.4 s) |

Where DocTwill is slower: on PPTX Xberg needs a third of its time (1.1 s against 3.4 s); DOCX is level with Xberg (2.7 s and 2.7 s),
and so is a folder read with 8 workers (Xberg 30.1 s, DocTwill 30.6 s). Per PDF, the median is 17 ms against Tika's 18 ms, and DocTwill is quicker on only 56 % of the PDFs.
`ingest()`, which also builds the search units, takes about twice as long as `load()` (155.4 s against 79.7 s over all 2,000 files). On an ARM machine with
the 6,605 benchmark files, Tika read the PDFs in 144.7 s and `load()` in 165.4 s, so the lead on PDF depends on the
files and the processor. DocTwill's times are those of f017b3bd; 0.2.1 takes 1.4 % to 2.4 % more processor time on PDF.

A warm process held this much memory while it read a file (median): 308 MiB for DocTwill, 1,103 MiB for Tika and 1,102 MiB for Xberg; the first
document came after 63 ms with DocTwill and 1,096 ms with Tika. Docling and PyMuPDF4LLM ran on the CPU with their layout
models: Docling is made for a GPU and would be quicker with one, it needed 2,872 MiB at the median, and for its time it
gives 47.4 on olmOCR-bench against DocTwill's 39.5. [Every format and reader](docs/results.md#speed-and-memory)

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
[0.2.1 release](https://github.com/DocTwill/doctwill/releases/tag/v0.2.1) includes CLI binaries for Linux (x86-64 and ARM64),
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
