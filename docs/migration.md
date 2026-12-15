# Migration from doc2mark

DocTwill is a standalone library. Keep existing consumers pinned until the required formats pass local comparisons. The distribution does not depend on doc2mark. The two libraries can run side by side.

## Execution boundaries

| Area | Implementation |
| --- | --- |
| Loading, archives, parallelism, parsing, page routing, table rendering, caches | Rust. The same engine backs the CLI and Python. PyO3 releases the GIL during native conversion. |
| Typed workbook reads | Rust reads supported BIFF8 tables, parses delimited records, and scans and decodes common worksheet cells. Python manages package relationships, specialized values, layout inference, drawing metadata and replayable table views. The rich reader uses openpyxl helpers and chardet. |
| Contextual retrieval | Native `passages` handles character budgets. Python layout utilities accept application tokenizers and retain citation, group and neighbor semantics. PPTX shape layout uses python-pptx. |
| External services | A single Python OCR agent uses the caller's LangChain transport. Tesseract is a local executable. |
| Compatibility utilities | Adapted Python helpers provide familiar return types, MIME aliases, formatting, output naming and integration hooks. |

The native parser uses pdf_oxide, office_oxide, calamine, quick-xml and other Rust crates. AVIF decoding also uses libaom. The local OCR executable and optional LibreOffice helper are separate installations.

## Consumer entry points

Use `import doctwill` in new code. Applications that previously imported doc2mark can change just the package prefix for these entry points.

| Entry point | Contract |
| --- | --- |
| `UnifiedDocumentLoader`, `OutputFormat` | `load(file_path=..., output_format=..., extract_images=..., ocr_images=...)`, per-document `metadata.extra`, `json_content`, images, sections, tables, directory and file-list batches |
| `core.check_mime_support` | Boolean and compatibility format enum. For compatibility, OpenDocument MIME values map to the corresponding Office family. Native file metadata retains ODT, ODP and ODS. |
| `read_workbook`, `WorkbookLimits`, `WorkbookError`, `WorkbookLimitError`, `workbook.CellError`, `render_for_model` | Typed, replayable workbook views for XLSX, XLSM, XLS, CSV and TSV. The [XLS compatibility path](loaders.md) requires LibreOffice. Supported BIFF8 files read natively by default. Native `Loader.load` also reads XLS directly. |
| `read_layout`, `iter_spreadsheet_chunks`, `iter_contextual_records` | Citation-bearing chunks, structured layout and bounded neighbor requests. The workbook layout excludes hidden content. The typed reader intentionally retains hidden content with flags. |
| `build_context_requests`, `split_table_text`, `render_fields`, `iter_native_sections` | Windowed requests, token-aware table splitting, labeled fields and physical source sections |
| `utils.number_format.format_cell_value`, `utils.libreoffice.convert_office_to`, `core.table.markdown_cell`, `core.table.html_cell` | Display rendering, explicit local conversion and escaping |
| `ocr.ChatModelOCR`, `ocr.OCRConfig`, `ocr.openai.OpenAIOCR`, `ocr.vertex_ai.VertexAIOCR` | Compatibility constructors for one transcription agent. Settings pass through to the selected transport. |

~~~python
from doctwill import read_workbook, render_for_model

with read_workbook("ledger.xlsx", include_formulas=True) as book:
    for sheet in book.sheets:
        for table in sheet.tables:
            for row in table.iter_rows():
                print(sheet.name, row.number, row.values, row.filled_from)
    print(render_for_model(book, max_chars=8000))
~~~

## Replaying saved text

Python's `UnifiedDocumentLoader` requests `location_markers=True` from Rust. This places HTML comments such as `<!-- page 3 -->` and `<!-- slide 2 -->` before the first nonempty block and uses `# Sheet: Name` for worksheets. A boundary without content emits nothing. Word breaks are logical hints where available. Printed page numbers require a rendered document. Marker comments sit outside block offsets, measured in UTF-8 bytes. The native `Loader` defaults to clean Markdown and separate source fields.

Keep the converter version and rendering options with extracted text, cached results and index records. Reuse saved text for historical replay. To migrate stored documents, build a separate index from immutable originals and compare important searches, citations and table lookups before switching readers. Reusing previous character offsets against newly rendered text can misattribute a citation.

The PDF engine disables pdf_oxide's cross-document font cache once per process. Independent files can have different metrics with otherwise similar font identities. Per-document caching stays enabled. For unusually wide tables, `split_table_text` packs multiple labeled fields under a common row key and splits long values within the supplied budget. Row numbers identify positions within that table.

## Differences to review

- Native Markdown preserves values and source positions using its own layout and formatting conventions. PDF table inference, reading order, legacy Office conversion and OCR routing can differ on individual files.
- `Loader.load` formats worksheet values for reading and skips hidden cells. For stored precision, multi-row headers, comments, links, charts and merge-fill provenance, use `read_workbook`.
- Native media extraction normalizes supported pictures to PNG. Vector artwork, animation frames, uncommon drawing formats and page geometry are not guaranteed to round-trip. Word page hints are separate from verified page matches.
- The compatibility surface targets the audited consumer calls. It does not recreate every private doc2mark API. Cloud OCR is opt-in. Provider pricing, access control and persistence belong to the caller.

The Python utilities adapted from doc2mark 0.10.0 retain the original [MIT notice](../bindings/python/python/doctwill/DOC2MARK-LICENSE.txt). This notice applies to those portions. DocTwill's own code is available under MIT OR Apache-2.0.


## Changes in 0.1.1

Version 0.1.1 removes the TypeSafe extra and the optional classification callback from Python and Rust and drops externally supplied heading selections. Remove any classifier argument from loader construction. Use `graph_aided=True` for deterministic context. The parser bases page routing and repetitive header decisions on source evidence. Existing OCR provider options remain independent.
