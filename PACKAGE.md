# DocTwill

Convert PDFs, Office documents and archives into Markdown, structured tables and source-aware chunks. DocTwill runs locally and exposes the same Rust engine through a Python extension and a CLI. OCR is optional.

## Python

Install with **pip install doctwill** on CPython 3.10 or newer.

~~~python
from doctwill import Loader, load_bytes

document = load_bytes("inventory.csv", b"sku,stock\nA1,7\n")
print(document.content)

loader = Loader()
print(loader.load("report.pdf").content)
~~~

## Rust

Add the main crate with **cargo add doctwill**.

~~~rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let doc = doctwill::load("report.pdf")?;
    println!("{}", doc.content);
    Ok(())
}
~~~

## Command line

~~~sh
cargo install doctwill-cli --locked
doctwill report.pdf -f json
doctwill reports.zip -f batch
~~~

Native builds require Rust 1.92 or later, CMake and a C/C++ compiler. Install NASM 2.16.03 on x86. Optional local OCR uses Tesseract and the appropriate language files. Select a Python OCR extra for hosted transcription. Enabling a cloud provider sends the selected content to that provider.

[Supported formats and installation](https://github.com/DocTwill/doctwill#quick-start) · [Benchmarks](https://github.com/DocTwill/doctwill/tree/main/benchmarks/engines) · [OCR](https://github.com/DocTwill/doctwill/blob/main/docs/ocr.md) · [Issues](https://github.com/DocTwill/doctwill/issues)

DocTwill is distributed under MIT OR Apache-2.0, at your option. The Python utilities adapted from doc2mark retain their [MIT notice](https://github.com/DocTwill/doctwill/blob/main/bindings/python/python/doctwill/DOC2MARK-LICENSE.txt).
