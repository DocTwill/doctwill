<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

Convert a file, a directory or an archive to Markdown and structured JSON. The Rust loader performs discovery, batch scheduling, parsing, layout extraction, OCR routing and caching. A standalone CLI and a PyO3 extension use the same implementation.

[Python package](https://pypi.org/project/doctwill/) · [Rust crate](https://crates.io/crates/doctwill) · [API reference](https://docs.rs/doctwill/) · [CLI crate](https://crates.io/crates/doctwill-cli) · [CLI downloads](https://github.com/DocTwill/doctwill/releases/tag/v0.1.1) · [Migration from doc2mark](docs/migration.md)

Install the Python package on CPython 3.10 or newer.

~~~sh
python -m pip install doctwill
~~~

## DocTwill 0.1.1

[Read the cross-engine study](benchmarks/chunking/rag/README.md) · [Interactive report](benchmarks/chunking/rag/report.html) · [Per-format measurements](benchmarks/chunking/rag/results/matrix.csv)

On 849 publisher PDFs, the new reading order retained 25,467 of 33,140 reference table rows in visible text, up from 16,291. On public XLSM files, 1,011 of 1,292 saved values stayed with their sheet and row labels, up from 935. Across 98,705 questions, the fixed vector index recovered five more answers with dev7 than with dev8 when given only the file type. See the [paired breakdown](benchmarks/chunking/rag/results/paired.csv) for gains, losses and uncertainty by search scope.

The study uses the development build labelled dev8. Version 0.1.1 ships the same reader code. [Migration notes](docs/migration.md#changes-in-011) cover the removal of the optional classifier and TypeSafe extra. Only OCR can call a model.

### One call for RAG ingestion

Install `python -m pip install "doctwill[utilities]>=0.1.1"` once to include spreadsheet and presentation layout. Give `ingest` one file, a directory or a ZIP, TAR, TGZ or TAR.GZ archive. A damaged member gets a separate outcome.

~~~python
import doctwill

for item in doctwill.ingest("incoming"):
    if item.status != "ok":
        print(item.path, item.status, item.warnings)
    for passage, packet in item.records():
        # Index the passage. Keep the full packet and source path with the hit.
        print(item.path, packet["category"], packet["id"], passage[:80])
~~~

The default ceiling is **4,096 ordinary o200k tokens per passage**. A row, title, caption, figure or section can finish earlier. When a downstream index requires a smaller bound, set `chunk_size=2048` once for the pipeline. The source packet has a separate metadata allowance. Only the optional `ocr` argument can enable transcription. Neither a model nor an embedding service is required.

[Default behavior and status handling](docs/ingestion.md) · [Paired 2,048 vs 4,096 tests and all 32 formats](benchmarks/extraction/README.md)

### Multiple vectors for the same evidence

~~~python
for document in doctwill.ingest("incoming"):
    for hit in document.layered_records():
        for layer in hit["layers"]:
            print(hit["chunk_id"], layer["id"], layer["kind"], layer["text"][:80])
~~~

Each result carries one original packet and the available content, scope, detail and relation texts. Use your own encoder and group hits by source and parent before taking top k. See the [layer schema](docs/ingestion.md#multiple-vector-inputs-per-chunk) and [retrieval ablation](benchmarks/chunking/multivector/README.md).

[Research report](benchmarks/STUDY.md) · [Interactive dashboard](benchmarks/report.html) · [6,605 inputs and five alternatives](benchmarks/comparison/README.md) · [Raw-source QA](benchmarks/qa/README.md)

### Advanced interfaces

[Run the offline benchmark](benchmarks/rules/README.md) with `python -I benchmarks/run.py` after building the checkout. It checks 24 non-image formats, six domains, citation integrity, exact joins, formula dependencies and retrieval. [OCR provider scores](benchmarks/rules/results/ocr.csv) are separate.

[Graph-aided chunks](docs/graph-chunking.md) use local rules for layout, table headers, formula references and explicitly declared keys. Only OCR can use a language model. DocTwill does not run a retriever. Callers choose their own index and size budget.

On [14 public workbooks](benchmarks/rules/README.md#optional-public-replication), four supplied 484 eligible direct references. DocTwill linked all 256 same-sheet and 228 cross-sheet references. The first five BM25 results recovered a complete sheet, label and value for 118 of 125 public questions when indexing data packets. See [per-file outcomes](benchmarks/rules/results/lookups.csv) and the [larger source audit](benchmarks/cross_format/README.md).

[Structured agent output](docs/agent-output.md) separates document data, static formulas and workflows, CAD drawings, media and source references. For a single-hit answer, give the model the complete packet. See the [industry guide](docs/industry.md) for workbook and CAD conventions.

~~~python
from doctwill import read_agent

drawing = read_agent("assembly.dwg")
packet = next(drawing.chunks(category="drawing"))
print(packet["evidence"], packet["text"])
~~~

## Benchmarks

**[Complete benchmark and failure analysis](benchmarks/complete/README.md)** · [Offline report](benchmarks/complete/report.html) · [CSV by format](benchmarks/complete/summary.csv)

The field replay covers 2,736 distinct public files, including 491 CAD drawings. Across new and earlier Office inputs, 757 of 794 populated DOCX tables and 283 of 283 PPTX tables matched every reference anchor. All 59,623 reference XLSX cache points were found. The graph identified 776 of 1,076 annotated positive PDF page pairs and linked 3 of 742 negative pairs. Only 326 true links joined two native grids. The remaining links involve text fragments. See the [field report](benchmarks/complete/README.md) for exact denominators and unverified content.

Run `python -I benchmarks/run.py --complete` after installing the [additional local dependencies](benchmarks/complete/requirements.txt). The [field replay](benchmarks/complete/README.md#run-it) uses separately downloaded public documents. Check the results for each signal before adopting a reader.

### Earlier conversion comparisons

**100 public files in 0.545 seconds, with 89 MiB peak RSS.** DocTwill returned Markdown for every file and retained 99.93% of the reference text tokens. The mix was 40 PDFs, 20 Word documents, 20 slide decks and 20 Excel workbooks.

[![DocTwill converted 183.4 files per second, Xberg 135.2, MarkItDown 11.7, doc2mark 11.2 and Docling 2.0. See the full results table.](benchmarks/engines/results/comparison.svg)](benchmarks/engines/README.md)

On the [98 files all five engines converted](benchmarks/engines/results/shared.csv), DocTwill took 0.535 s, compared with 0.723 s for Xberg, 8.063 s for Microsoft MarkItDown, 8.823 s for doc2mark and 50.052 s for Docling. **Xberg had the lowest median file latency** and was fastest on PPTX. MarkItDown had the highest token F1 on the 40 PDFs.

**Do the numbers stay with the right row?** On 32 generated borderless financial tables, DocTwill and Xberg kept all 245 data rows intact, including all 1,438 values in order. doc2mark and PyMuPDF4LLM kept 224 rows intact, Docling 219 and MarkItDown 140.

These are local results from three warm CPU passes on an Apple M4 Max, with OCR off. Docling retained its layout and table models. The table check is a separate generated test. Token recall measures text retention. It cannot establish whether a model will answer a question correctly.

**What about merged cells?** On [144 generated tables in five formats](benchmarks/engines/merged/README.md), DocTwill 0.1.0 exported 120 exact grids to Markdown in 95 ms. doc2mark exported 112 in 1,149 ms. The eight additional matches were [Excel sheets with fully covered rows and columns](benchmarks/engines/merged/example.svg). Times are median warm batch totals with OCR off.

DocTwill and Docling each reproduced 120 grids through their native table APIs. Both matched all 96 Office inputs. DocTwill matched all 24 ruled PDFs and flattened all 24 HTML tables. Docling matched all 24 HTML tables and had partial success on the PDFs. See the [native API comparison and separate audit of 2,513 public Office merges](benchmarks/engines/merged/README.md#what-survives-in-the-native-table-apis).

[Results by engine and format](benchmarks/engines/README.md) · [Public files and hashes](benchmarks/engines/public.jsonl) · [1,250-file validation](benchmarks/realworld/README.md) · [Live OCR tests](benchmarks/realworld/providers.md)

## Quick start

Install the Python package with **pip install doctwill**. For a first read, pass a file or in-memory data.

~~~python
from doctwill import load_bytes

document = load_bytes("inventory.csv", b"sku,stock\nA1,7\n")
print(document.content)
print(document.metadata["sha256"])
print(document.tables[0]["headers"])
print(load_bytes("note.md", "# Report\n\nStock checked.".encode()).passages())
~~~

The basic wheel has no runtime dependency on doc2mark or a model provider. The optional `utilities` extra supplies type helpers and presentation geometry for the advanced Python APIs. For a development environment, install `openpyxl chardet python-pptx` alongside the editable build.

To retain page, slide or sheet boundaries in Markdown, use `doctwill.load(path, location_markers=True)`. The default keeps source locations in structured fields. See [replaying saved text](docs/migration.md#replaying-saved-text).

For merged cells, `doctwill.load(path, include_table_cells=True)` keeps each displayed value with its row, column and spans in `doc.tables`. See [structured tables and layout-aware chunking](docs/tables.md).

PDF reads can report `metadata["numeric_review"]` with the one-based page and number of unmatched fields. Where accuracy matters, inspect those pages against the source. For certain placed vector charts, `metadata["figure_text"]` includes the page, block index and positioned label runs. These are individual labels and values. Confirm category associations against the chart. The [PDF quality checks](benchmarks/realworld/README.md#pdf-field-checks) include full dates, document numbers, percentages and form labels.

## Data loading

See [the loader audit](docs/loaders.md) for native processing boundaries, the three typed XLS modes and migration considerations.

- `load(path)` and `load_bytes(filename, data)` produce one document. The extension selects the parser. Pass `encoding="big5"` or another supported encoding for non-UTF-8 text.
- `loader.rows("sales.csv")` streams UTF-8 CSV or TSV records as lists of strings, including the header. CSV detects comma, semicolon, tab or pipe. `delimiter` overrides CSV detection. TSV preserves literal quotes.
- `loader.records("events.jsonl")` streams UTF-8 records as pairs of physical line number and decoded value. An invalid record raises `DocumentError`. The next call continues with the following record. `load` skips malformed JSONL lines with a warning unless `strict_jsonl=True`.
- `loader.batch_files(paths, workers=4)` preserves the supplied order. `loader.batch(path, workers=4)` takes a file, directory tree, ZIP, TAR, TGZ or TAR.GZ. Both return iterators. Call `close()` to stop consuming early.

~~~python
from doctwill import Loader

for item in Loader(max_entries=5000).batch("reports.tar.gz", workers=4):
    if item.error:
        print(item.path, item.error)
        continue
    print(item.path, item.document.metadata["format"], len(item.document.content))
~~~

Batches process bounded groups of 1–64 documents. Results retain relative paths and archive order or sorted depth-first directory order. Directory walks skip symlinks and unrecognized extensions. Archive contents stay in memory. Unsupported nested archives, links, invalid member names and file-level parse failures produce member errors. A corrupt container or exhausted archive budget can terminate iteration after earlier results.

## Formats

| Input | Behavior |
| --- | --- |
| PDF | Native text, column reading order, paragraph boxes where matched, repeated page-edge filtering, ruled and aligned numeric tables and optional per-page or per-picture OCR |
| DOCX, DOC | Ordered elements, paragraphs, captions, headings and tables. Word page locations require optional rendering. |
| PPTX, PPT, PPS | Physical slide numbers and content without hidden slides or speaker notes. The layout utility can include notes separately. |
| XLSX, XLSM | Visible sheets and rows, table regions, merged spans, formatted numbers, dates, cached values and optional `include_formulas=True`. Formulas and macros are never executed. |
| XLS, ODS | Legacy worksheet content and OpenDocument grids. Typed BIFF8 tables use Rust. Rich or older XLS files use the LibreOffice compatibility path. |
| ODT, ODP, RTF | Text with available headings or slide numbers |
| CSV, TSV, JSON, JSONL, NDJSON | Rectangular tables, JSON with individual record spans for top-level arrays of objects, and individually citable JSON Lines records |
| TXT, TEXT, LOG, MD, MARKDOWN | Line locations and heading detection. Markdown front matter remains in the input text. |
| HTML, HTM, XHTML, XML, EML | Development builds include span-aware HTML, CALS tables, scientific notation, XML section labels and layout graphs. Email attachments are counted. |
| DXF, binary DXF and DWG | Development builds read drawing definitions, object data, layers, model and paper space, nested block placements, dimensions, attributes and geometry. See [coverage and limits](docs/industry.md#cad). |
| PNG, JPEG, JPG, BMP, GIF, WebP, TIFF, TIF, HEIC, HEIF, AVIF | Decoded still image, dimensions, optional PNG export and OCR |

Complex tables retain row and column spans in HTML by default. `table_style="markdown_grid"` emits merge annotations and direction markers, and `"styled_html"` adds inline styling. `extract_images=True` includes PNG data in `document.images`. Each entry carries a source, dimensions, digest and base64 data.

## OCR and quality checks

OCR is off by default. For local OCR, put Tesseract and the required language data on the host and set `ocr="tesseract"`. A single optional [LangChain OCR agent](docs/ocr.md) handles OpenAI, OpenAI-compatible servers, Gemini, Anthropic, Vertex Gemini and Vertex Anthropic. Enabling a hosted provider sends document data to that provider.

~~~python
from doctwill import Loader

loader = Loader(ocr="tesseract", languages="eng", cache_dir=".cache/doctwill")
document = loader.load("scan.pdf")
print(document.metadata["page_routes"], document.warnings)
~~~

## Output and limits

`Document.content` is Markdown. `metadata` includes the filename, SHA-256 of the original bytes, size and format. `blocks` contain one-based locations and half-open UTF-8 byte offsets. Read a span in Python with `document.content.encode()[start:end].decode()`. `chunks(max_chars=1200)` gives exact block slices. `passages(max_chars=1200, context_chars=2400, window=1)` packs related blocks, carries heading paths and repeats short headers within the character budget. `to_dict()` exports the structured document.

`load` holds the input and converted output in memory. The defaults per file are 64 MiB input, 128 MiB Markdown, 64 MiB normalized image bytes and 32 million pixels per image. `max_input_bytes` applies to compressed archive files too. The expanded archive or Office package budget defaults to 256 MiB. `max_entries` defaults to 4,096, `max_blocks` to 1,000,000 and `max_cells` to 10,000,000 for delimited tables and modern worksheet grids. Worker budgets are independent. These limits do not cap total process memory, serialized output, all decoder allocations or elapsed time. Run untrusted files in isolated workers.

## Rust and CLI

The [0.1.1 release](https://github.com/DocTwill/doctwill/releases/tag/v0.1.1) includes CLI binaries for Apple Silicon and Linux ARM64. For source builds, see the [toolchain requirements](#build-from-source).

Choose the first command to add the library to your Cargo project or the second to install the `doctwill` command.

~~~sh
cargo add doctwill
cargo install doctwill-cli --locked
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

Run these examples from a local checkout.

~~~sh
cargo build --release --locked -p doctwill-cli
target/release/doctwill report.pdf -f json
target/release/doctwill scan.pdf --ocr --languages eng
target/release/doctwill ledger.xlsx --include-formulas --extract-images -f json
target/release/doctwill examples/inventory.csv -f rows
target/release/doctwill events.jsonl -f records
target/release/doctwill reports.zip -f batch -w 4 > reports.jsonl
~~~

Markdown is the default output. Rows, records and batches use JSON Lines. Exit codes are 0 for completed conversion, 1 for batch member failures and 2 for command or container errors. Inspect `warnings` and `metadata.incomplete` for degraded OCR.

See [rule-based extraction](docs/rule-based-extraction.md), the [1,250-file validation](benchmarks/realworld/README.md), [benchmarks and validation](benchmarks/README.md), [migration](docs/migration.md), [OCR](docs/ocr.md) and the [roadmap](docs/roadmap.md).

## Build from source

Install Rust 1.92 or newer, CMake and a C/C++ toolchain. Install NASM 2.16.03 on x86 for the AV1 decoder. Use CPython 3.10 or newer for the extension.

~~~sh
cargo build --release --locked -p doctwill-cli
uv venv --python 3.12
source .venv/bin/activate
uv pip install "maturin>=1.16,<2"
maturin develop --release --locked
python examples/load.py
~~~

## License

DocTwill is available under either the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option. Adapted doc2mark utilities retain their [original MIT notice](bindings/python/python/doctwill/DOC2MARK-LICENSE.txt).
