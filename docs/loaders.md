# Document and data loaders

The dev7 audit compared DocTwill with doc2mark 0.10.0 at `498a95c5`. The two Python entry points serve different needs. `load` produces a document for reading and retrieval. `read_workbook` discovers tables and provides typed rows for data import. Benchmark both when an application uses both.

## Source audit

| doc2mark implementation | DocTwill implementation |
|---|---|
| `core/loader.py` dispatch, directory walking, file batches, thread pool | The Rust loader in `src/lib.rs` and `src/batch.rs` owns conversion, concurrent batches, archive handling and recursive discovery. `UnifiedDocumentLoader.load_directory` now uses the batch engine. The compatibility layer handles Python glob syntax, progress callbacks, output naming and file writes. |
| `formats/text.py` for text, CSV, TSV, JSON and JSON Lines | Rust dispatch, delimited tables and streaming iterators in `crates/parsers/src/{lib,data}.rs`. |
| `pipelines/pymupdf_advanced_pipeline.py` with PyMuPDF and PDF layout helpers | Rust positioned spans, ruled grids, layout recovery and routing in `crates/parsers/src/pdf*.rs` and `ruled.rs`. |
| `pipelines/office_advanced_pipeline.py` with python-docx, python-pptx and openpyxl | Rust document reads through office_oxide, calamine and quick-xml. The separate opt-in presentation graph still uses python-pptx for shape relationships. |
| `formats/legacy.py` via LibreOffice | Rust for the ordinary DOC, XLS, PPT, PPS and RTF document paths. The typed XLS route is described below. |
| `formats/markup.py`, `formats/email.py` and `formats/image.py` | Rust markup, mail and image readers with optional OCR. External model requests, credentials and TypeSafe hooks stay in adapters. |
| `workbook/delimited.py` and `workbook/reader.py` CSV and TSV | A Rust streaming state machine handles quoting, multiline fields, sparse positions, limits and initial type inference. Python chooses the source codec and dialect, handles stream ownership, and casts the final values under the inferred column types. |
| `workbook/sheetxml.py` and XLSX cell interpretation | The Rust XML stream now classifies common cell kinds and decodes ordinary values before they cross the binding. Shared strings stay in the bounded workbook pool. The Python adapter resolves style-specific dates, formulas, errors, links, drawings and higher-level table inference. |
| `workbook/reader.py::_from_xls` converts every old workbook to XLSX | The dev7 reader in `crates/parsers/src/biff.rs` inspects compound files and accepts supported BIFF8 tables directly. It retains sheet order, date epoch, number formats, explicit merges, hidden rows and columns and the alignment behind a centered header. |

## Selecting the XLS reader

~~~python
from doctwill import read_workbook

with read_workbook("historical.xls", xls_engine="auto") as book:
    for sheet in book.sheets:
        for table in sheet.tables:
            for row in table.iter_rows():
                print(sheet.name, row.number, row.values)
~~~

- `auto` selects the direct BIFF8 reader for supported tables. Older or unrecognized containers and workbooks with formulas, embedded objects, drawings, notes or hyperlinks use the existing LibreOffice compatibility path. The rich route requires LibreOffice. Limits, encryption and corrupt data detected inside a claimed BIFF8 workbook raise errors.
- `native` prevents conversion. An unsupported legacy workbook raises `UnsupportedFormatError`. This option is appropriate for workers without LibreOffice or callers that forbid subprocesses.
- `libreoffice` explicitly requests the former conversion path. Use this to replay imports dependent on converted display hints, inferred merges or rounded numbers.

The switch applies to BIFF input, including an XLS workbook named with an XLSX suffix. Native BIFF8 reads hold the decoded workbook in memory and serve bounded batches from it. The reader enforces a cell budget on the expanded grid. A very sparse range can reach that limit even with fewer populated cells. The CSV and XLSX row paths remain incremental.

The native path preserves the number represented in the source. Converting through LibreOffice can round that number or localize format strings. A centered label spanning blank cells supplies header context without creating a new merged range or filling blank data cells. Check these differences before replacing stored typed results. Use the same loader version and options for replay.

## Verification

See [the real-world benchmark](../benchmarks/realworld/README.md) for timing commands. The automatic XLS path is checked against independent BIFF cells and merge declarations. The compatibility path is checked separately against doc2mark fingerprints. Changes in elapsed time never waive data validation.
