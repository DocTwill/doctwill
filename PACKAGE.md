# DocTwill

[Website](https://www.doctwill.com) · [Benchmark](https://www.doctwill.com/benchmark) · [Source](https://github.com/DocTwill/doctwill)

Convert PDFs, Office documents and archives into Markdown, structured tables and source-aware chunks. DocTwill runs locally and exposes the same Rust engine through a Python extension and a CLI. OCR is optional.

## Python

Install the Python package with `python -m pip install doctwill` on CPython 3.10 or newer. [PyPI package](https://pypi.org/project/doctwill/) · [Build from source](https://github.com/DocTwill/doctwill/blob/v0.6.0/README.md#build-from-source)

~~~python
import doctwill

doctwill.convert("plant.xlsm")                 # Markdown, a str
doctwill.convert("plant.xlsm", to="json")      # also "xml", "html", "text"
doctwill.convert("plant.xlsm", to="chunks")    # passages of at most 4,096 tokens

for item in doctwill.convert_all("inbox"):     # folder, ZIP, TAR or a list of files
    print(item.path, item.status, item.output)
~~~

The passages of an XLSM workbook hold its cells, its formulas and its macros in words, without running anything. A Power BI report (PBIX) gives its pages, the fields of its visuals, its measures with their formulas and the stored rows of its visible columns; the numbers that its charts show are not in the file. DWG and DXF drawings give their title block, texts, tables, dimensions and block attributes with layers and handles, without CAD software. [Workbooks](https://github.com/DocTwill/doctwill/blob/v0.6.0/docs/industry.md#excel-and-erp) · [Drawings](https://github.com/DocTwill/doctwill/blob/v0.6.0/docs/industry.md#cad)

A recognized file signature usually determines the reader. For text without a signature, a recognized text extension can select the reader. Give a chunk's `text` to the model and its `embed` texts to your encoder. Use `load`, `Loader` and `ingest` for the full document model, streaming and evidence packets.

The typed `read_workbook` API reads old XLS files itself, from Excel 2 to 2003, with their formulas, notes, links, pictures and charts. It starts no other program unless you ask for LibreOffice by name.

See the [migration notes](https://github.com/DocTwill/doctwill/blob/v0.6.0/docs/migration.md) before rebuilding an existing index.

## Rust

Add the published crate with `cargo add doctwill`. To try the repository version in your own project, add the local checkout with `cargo add doctwill --path /path/to/doctwill`.

~~~rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let doc = doctwill::load("report.pdf")?;
    println!("{}", doc.content);
    Ok(())
}
~~~

## Command line

The Python package brings the command `doctwill`. `uvx doctwill report.pdf` runs it without an installation.

~~~sh
doctwill report.pdf                                 # Markdown
doctwill plant.xlsm -t json -o plant.json           # also text, html and xml
doctwill reports/ -t passages -o passages.jsonl     # a folder or ZIP, for search
doctwill scan.pdf --ocr openai                      # a model reads the pictures
~~~

The same command exists as a Rust program that needs no Python: `cargo install doctwill-cli --locked`. Ready-made programs for Linux, macOS and Windows are on the [0.6.0 release page](https://github.com/DocTwill/doctwill/releases/tag/v0.6.0). Native builds require Rust 1.92 or later, CMake and a C/C++ compiler. Install NASM 2.16.03 or later on x86. The native converter needs no Python extras. Local OCR uses Tesseract and language data. Hosted OCR sends the selected images to the provider that you name and needs its key. [OCR setup](https://github.com/DocTwill/doctwill/blob/v0.6.0/docs/ocr.md)

[Outputs and formats](https://github.com/DocTwill/doctwill/tree/v0.6.0/docs) · [Results against five other readers](https://github.com/DocTwill/doctwill/blob/main/docs/results.md) · [OCR](https://github.com/DocTwill/doctwill/blob/v0.6.0/docs/ocr.md) · [Issues](https://github.com/DocTwill/doctwill/issues)

DocTwill is distributed under MIT OR Apache-2.0, at your option. The Python utilities adapted from doc2mark retain their [MIT notice](https://github.com/DocTwill/doctwill/blob/v0.6.0/bindings/python/python/doctwill/DOC2MARK-LICENSE.txt).
