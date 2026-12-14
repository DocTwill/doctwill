<img src="assets/doctwill.png" width="88" alt="DocTwill">

# DocTwill

Read local documents, stream data rows, or convert a folder or archive to Markdown and JSON. A Rust loader handles file I/O, parsing and batch scheduling. Both the CLI and the Python extension use that loader.

**Local development build.** License undecided. No packages have been published. The Python API is independent of doc2mark. The CLI runs without Python. Conversion works offline without model credentials or an office suite.

## Python

Use CPython 3.10+ and a recent stable Rust toolchain. Build a release extension from the repository root.

~~~sh
uv venv --python 3.12
source .venv/bin/activate
uv pip install maturin
maturin develop --release --locked
python examples/load.py
~~~

~~~python
from doctwill import Loader, load_bytes

loader = Loader()
document = loader.load("examples/inventory.csv")
print(document.content)
print(document.metadata["sha256"])
print(document.blocks[0]["source"])

inline = load_bytes("note.md", "# Report\n\nStock checked.".encode())
print(inline.chunks(max_chars=1000))
~~~

Use `loader.rows("sales.csv")` for a forward-only iterator of string lists, including the header. The TSV reader keeps quotes literally. Use `loader.records("events.jsonl")` for pairs of physical line number and decoded value. These readers keep only the current record and input buffers. A stream can be closed early with `.close()`. A malformed JSONL record raises `DocumentError` at that line. Continuing the iterator reads the next record.

~~~python
for item in Loader(max_entries=5000).batch("reports.tar.gz", workers=4):
    if item.error is not None:
        print(item.path, item.error)
        continue
    print(item.path, item.document.metadata["format"], len(item.document.content))
~~~

`batch` accepts a file, directory, ZIP, TAR, TAR.GZ or TGZ. It yields results in archive order or sorted depth-first directory order. Batches process up to `workers` files at a time, from 1 through 64. Finish each result before requesting another to limit memory. Relative paths distinguish duplicate basenames. Directory discovery ignores unrecognized files and symlinks. Archive members with unsupported formats, bad paths, links or parse errors have per-member errors. Archives inside archives are skipped with an unsupported-format error. No archive contents are written to disk. A broken container or exhausted archive budget can stop iteration after earlier results.

## Rust and CLI

~~~sh
cargo build --release --locked -p doctwill-cli
target/release/doctwill examples/inventory.csv
target/release/doctwill report.pdf -f json
target/release/doctwill examples/inventory.csv -f rows
target/release/doctwill events.jsonl -f records
target/release/doctwill reports.zip -f batch -w 4 > reports.jsonl
~~~

`markdown` is the default. `json` exports one document. `rows`, `records` and `batch` write JSON Lines. The exit status is 0 on success, 1 for member failures and 2 for command or container errors.

~~~rust
fn main() -> doctwill::Result<()> {
    let loader = doctwill::Loader::default();
    let doc = loader.load("examples/inventory.csv")?;
    for block in &doc.blocks {
        println!("{:?} {:?}", block.source, doc.block_text(block));
    }
    Ok(())
}
~~~

## Formats

| Input | Output and current limits |
| --- | --- |
| PDF | Per-page Markdown with table detection. Pages without text produce warnings. No OCR. |
| DOCX, DOC | Ordered document elements, headings and tables. Word page numbers are not inferred. |
| PPTX, PPT, PPS | Slide text with physical slide numbers. Hidden slides and speaker notes are excluded. |
| XLSX, XLSM | Visible sheet names, rows with original row numbers, cached cell values. Hidden rows and columns are omitted. No macro execution, formula evaluation, chart rendering or merged-cell reconstruction. |
| XLS, ODS | Sheet content. XLS citations are sheet-level. ODS handles repeated rows and cells. |
| ODT, ODP, RTF | Basic text extraction. OpenDocument headings and slide locations where available. |
| CSV, TSV | Rectangular Markdown tables and streaming raw fields. CSV considers comma, semicolon, tab and pipe. Set `delimiter` to override. Blank physical lines outside quotes are skipped. |
| JSON, JSONL, NDJSON | JSON rendered as a fenced block. JSONL preserves valid lines, records line-number warnings and accepts `strict_jsonl=True` to stop on errors. |
| TXT, TEXT, LOG, MD, MARKDOWN | UTF-8 text and line locations. Short uppercase lines in plain text become headings. Markdown front matter stays in the source. |
| HTML, HTM, XML, EML | HTML to Markdown, XML text with parent tags, or email subject and decoded body. Email attachments are counted and left unopened. |

## Output and resource boundaries

`Document.content` is Markdown. `metadata` includes the source filename, SHA-256 of the original bytes, input size and detected extension format. The extension selects the parser. `blocks` refer to half-open **UTF-8 byte offsets** in the rendered content. Use `document.content.encode()[start:end].decode()` in Python. Source locations are one-based. `chunks(max_chars=1200)` splits individual blocks by Unicode scalar count and includes source references. `to_dict()` returns the entire versioned document.

`load` holds the input bytes and converted result in memory. The input and Markdown output defaults are 64 MiB and 128 MiB per file. `max_input_bytes` also applies to a compressed batch file. `max_archive_bytes` defaults to 256 MiB per archive or Office package. `max_entries` defaults to 4,096, `max_blocks` to 1,000,000 and `max_cells` to 10,000,000 for delimited tables and modern worksheet grids. Each worker has its own per-document budgets. These limits do not bound total process memory, parser-internal allocations, serialized output size or wall time. Use isolated workers for untrusted files.

## Development

~~~sh
uv pip install pytest xlsxwriter xlwt ruff
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all --check
python -m pytest -q
ruff check bindings/python benchmarks examples
maturin build --release --locked --out dist
~~~

See the [benchmark report](benchmarks/README.md) and [roadmap](docs/roadmap.md).
