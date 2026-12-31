# Migrating to DocTwill

## Changes since 0.7.0

- **PDF tables.** If you also parse Markdown to find missing tables, check the block range against `doc.tables` first. A single table block can now have a table entry. The `max_cells` limit applies to these grids even when cell output is off.
- **Search indexes.** Reingest affected files to pick up changes to PDF reading order, PowerPoint columns, compact Excel dates and literal filenames in CAD and code. Replace passages and citation offsets together.
- **Images.** When you opt into OCR or image extraction, visible HTML image buttons and video posters can add pictures. If you use a hosted OCR provider, those embedded images can reach the provider too.

## Changes since 0.6.0

- **PDF citations.** A paragraph can span two pages. Its parts still have separate blocks with their own page numbers. Use each block’s UTF-8 byte range to cite it. A numbered footnote can follow the continued sentence, so blocks need not be in page order. Explicit location markers keep page breaks.
- **Indexes.** Rebuild affected files if you want the new paragraph boundaries, list structure, headings and table labels. Replace the passages and offsets for a file together. Search records now use the micro sign (µ) for recognized units written with Greek mu (μ). Apply `doctwill.index_text()` to query text too. Quoted text retains the original spelling.
- **Private slide text.** PowerPoint notes and PPTX comments stay out of document text by default. To include them on visible slides, pass `include_slide_notes=True` to `load()` or `convert()`, or use `--include-slide-notes` with the Python command. Check the output before sharing. PowerPoint passages already include speaker notes.
- **Output formats.** Update strict XML validators to use the [current schema](convert.xsd), which allows `<u>` for underlines. With `location_markers=True`, nested tables identify their parent cell and XLSX or XLSM sheets report hidden ranges without exposing their contents.
- **Rust callers.** Add `include_slide_notes: false` to exhaustive `Options` initializers or use `..Default::default()`. Handle `Span::Underlined` and `Marks::Pdf` in exhaustive matches on the renderer’s inline types.

[Changes and measured trade-offs in 0.7.0](../CHANGELOG.md#070-28-december-2026)

## Changes since 0.5.0

**Check your status filter before reindexing.** A PDF with readable text can also draw letters as outlines. In that case `ingest()` may return `partial` with chunks and an OCR warning. Keep the usable chunks if your application permits partial results. Check the warnings and `unread_pages` before deciding whether to run OCR. An OCR warning does not start an OCR request.

In a comparison of 29,944 PDFs, 3,170 moved from `ok` to `partial`. All returned chunks and 2,660 kept the same indexed text. If you filter for `ok` alone, you will drop those documents.

- **Existing indexes.** Reingest affected PDFs, slide decks, Word files and workbooks to pick up corrected passages and citations. Replace each file's old passages and source offsets together. Across ten formats, search units changed in 6,077 of 103,831 files.
- **Worksheet links.** Keep using the original text for indexing and offsets. For display with destinations, use `packet.model_text` or `chunk.get("model_text", chunk["text"])` on converted chunks. Strict schemas should allow the optional `model_text` field and `packet_link_refs` in metadata. Treat addresses as untrusted file content. [Worksheet links](ingestion.md)
- **Saved input.** To call `doc.search_chunks()` after loading a file, use `doctwill.load(path, retain_input=True)`. The document keeps the original bytes in memory until released, including private content. The default still releases the input. [Search chunks from a document](loaders.md#search-chunks-from-a-document)

[Changes and measured trade-offs in 0.6.0](../CHANGELOG.md#060-27-december-2026)

## Changes since 0.4.1

Rebuild your index if it holds workbooks: passages or search units change in three of four Excel files with macros, in one of four without, and in XLS files with formulas. In Word, PowerPoint and PDF files they change in 3 of 100 or fewer. In code, look at these points:

- **Warnings of Python.** `load()`, `load_bytes()` and `convert()` give a `DocumentWarning` for a workbook whose formulas, macros or queries the output leaves out. A program that turns warnings into errors (`python -W error`) stops there. `warnings.filterwarnings("ignore", category=doctwill.DocumentWarning)` switches it off, and `--quiet` does so on the command line, where the note stands on standard error. `doc.warnings` and the status stay as they were.
- **Pages whose letters are pictures.** Of a PDF that draws its lines behind masks, as Word 365 does, the lines that can be told for certain are read, where all of them were left out. Such a file can be `partial` where it was `needs_ocr`. If your program sends files to OCR by their status, let it look for `OCR may be required` in the warnings as well.
- **Files inside a file** that are not read are named in `doc.warnings`, and the metadata has `embedded_package_count` and `embedded_package_types`. The status does not change by it.
- **Formulas of XLS files** stand in JSON and XML and have passages of the category `program`, as those of XLSX. A file with a formula that cannot be decoded, or that has no stored result, is `partial`.
- **Metadata has four more lists,** `links`, `bookmarks`, `form_fields` and `pictures`, where the file has such things. JSON grows by them.
- **Accounts of macros** say `if this branch is taken` where a step is not certain, and how many steps they leave out. Code that matches their wording may need a change.
- **Rust.** `TableStyle` has one more variant, `CompactHtml`, so an exhaustive `match` needs it.

Details: [0.5.0 in the changelog](../CHANGELOG.md#050-25-december-2026).

## Changes since 0.4.0

Your index stays as it is. If you read pictures with OpenAI, Anthropic, Gemini or Vertex AI, look at these points:

- **Extras.** `doctwill[openai]`, `doctwill[anthropic]` and `doctwill[gemini]` are empty names; `pip install doctwill` is enough. `vertex-gemini` and `vertex-anthropic` install `google-auth` alone. If your own program imports LangChain or the package of a maker, install it yourself.
- **Settings of LangChain** and clients of your own, such as `callbacks`, `metadata` or `http_client`, are refused with a sentence that says what to use instead. A chat model that you make yourself goes on working: `OCRAgent(chat_model, model_id="...")`.
- **Errors** of `recognize()` are those of `doctwill.ocr.errors`, no longer those of `openai`, `anthropic` or `google.genai`.
- **Network.** A proxy comes from `HTTPS_PROXY`, certificates are checked against the authorities of the system or of `SSL_CERT_FILE`, and a server that sends its callers on is not followed.

Details: [0.4.1 in the changelog](../CHANGELOG.md#041-24-december-2026).

## Changes since 0.3.3

Rebuild your index: passages and search units change in PDFs, slide decks, workbooks, Word, RTF and ODT files, in web pages and mails with raised or hidden text, in files read with OCR, and in every file that holds `²`, `₂`, `㎡` or `℃`. In code, look at these points:

- **Slides.** The title of a PPT slide is a heading of level 2, `## Results`, as in PPTX and ODP files. PPTX and PPT slides of several parts have headings of level 3 below it.
- **Links on cells.** For a cell with a link in an XLSX, XLSM, XLS or ODS file, `load()` and `convert()` write `[Bolt](https://example.org/bolt)`, where they wrote `Bolt`. The cells in `tables`, the passages and the words for search stay plain, and a cell that holds nothing but an amount gets no address.
- **Names of sheets.** Where two sheets of a workbook have one name, the second one is called `Plan_2` in every call, with a warning. 0.3.3 gave the cells of the first one for both.
- **Search texts** write `m²` as `m2` and `CO₂` as `CO2`. Give questions the same form with `index_text()`. A small table and the short text beside it are one search unit now, several small tables that follow each other share one passage, and long tables of contents have units of their own with `contents: True`, which a search can leave out.
- **Limits.** With `extract_images=True`, `load()` leaves out a picture beyond `max_pixels` or `max_media_bytes` and says so in `warnings`, where it ended with `LimitError` before. JSON files with their records in an object end at a whole record. A file that is a picture itself still raises the error.
- **Pictures.** `load(extract_images=True)` gives each picture [as OCR would get it](ocr.md#pictures-without-ocr): upright, with white behind transparent parts, and no longer as the file stores it. One that comes again is in `images` once, with all its `places`, and a scanned page of a PDF comes as the page. The text has `![description](img-3f9c2a81b04d.png)` where it had `[Image 640 × 480]`; a picture that holds nothing to read has no sign, and `images` gives the reason under `skip`. All keys of an entry are still there.
- **Gnumeric, SYLK and DIF files** are read without LibreOffice, also when they are named `.xls`. A Gnumeric file holds no results of formulas: `read_workbook()` lists them in `uncached_formulas`.
- **XML and HTML from `convert()`.** A line break is `<br/>` within `<p>`, where there were two `<p>`. What stands below an item of a list is inside `<item>`, and a table in a cell is inside `<cell>`. Take the new [`convert.xsd`](convert.xsd).
- **OCR sends many pictures at the same time.** With a hosted provider, up to 16 requests are under way at once. Set `OCRConfig(max_concurrency=2)` for an account with few requests a minute; with 1, each picture waits for the answer before it, as in 0.3.3. A picture that the model does not find clear is sent twice, and the model [says what it is not sure of](ocr.md#what-a-model-says-beside-the-text); `OCRConfig(structured=False)` asks for the plain text only, once. A recognizer of your own needs no change, and [can take part](ocr.md#many-pictures-at-the-same-time). What is read in one picture stays together in one passage, and `packet["figures"]` names the pictures of a passage.
- **Pictures that OCR leaves out.** When you read with OCR, a DOCX, PPTX, XLSX, XLSM or OpenDocument file with such a picture, as one that fills a shape, lies behind a sheet or stands in a footnote, has the status `partial` in `ingest()`, where it was `ok`.
- **Rust.** `Format` has three more variants, `Slk`, `Dif` and `Gnumeric`, so an exhaustive `match` needs them. `Options` has the new field `math`, and `Picture` has four more fields.
- **Passwords.** Indexes of workbooks with macros and of Power BI files that an earlier version made may hold a password that stands in a message, a formula or a parameter. Rebuild them.

Details: [0.4.0 in the changelog](../CHANGELOG.md#040-23-december-2026).


## Changes since 0.3.2

Rebuild your index: passages change in most PDFs and slide decks and in about half of the other Office files. In code, look at these points:

- **Tables with merged cells** are plain rows in passages, `| Yard 1 | Peat | 100 |`, without the addresses of cells. Each cell with its place is in `packet["data"]["cells"]`. A value merged over several columns stands below each of their names, an amount with `←` before each repeat. In XLSX and XLSM a merged text stands once, and `←` and `↑` tell how far it reaches.
- **Limits.** A workbook, CSV, text, Markdown or JSON file beyond a limit is `partial` and read up to there, where `load()` and `ingest()` ended with `LimitError` before. The warning names the first missing row, and the metadata has `incomplete`. Set lower limits where strangers send files.
- **`read_workbook()`** reads old XLS files itself and starts LibreOffice only for `xls_engine="libreoffice"`. It calculates no formulas: one without a stored value is empty and listed in `uncached_formulas`. Lotus 1-2-3 and dBase files that are named `.xls` need that argument. A heading that is centered over blank cells names all its columns, also in XLSX.
- **Raised and lowered text** is `<sup>` and `<sub>` in the Markdown and HTML of every format, where web pages, mails and RTF files gave `m^{2}`. Typed cells, names of columns, titles and plain text hold `10³`, `CO₂` or `56^(a)`.
- **Signs.** Markdown has a backslash before a sign of the document that a viewer would take for a mark, and table cells hold `&` and `<` bare where no parser takes them for markup. Code that looks for `&amp;` in table text needs a change.
- **Notes of XLS cells** are no longer in the text of `load()`. `metadata["hidden_content"]["notes"]` counts them, and `ingest()` gives them as passages.
- **Paths of local files** lose their folders in what is written about macros, queries, connections and formulas. An index that an older version made can still hold them, and passwords of macros from Chinese, Japanese and Korean computers too. Rebuild it.

Details: [0.3.3 in the changelog](../CHANGELOG.md#033-23-december-2026).

## Changes since 0.3.1

Rebuild your index: passages change in three of four PDFs and in about three of ten other files. A PDF no longer gives words that its page hides, except under a picture, and lists, headings, notes and tables of most formats come out differently, so texts, heading paths and the place of footnotes and comments change. The search units of spreadsheets and slide tables repeat more column names, so an index of them grows. A file in which the text of a picture is left out, in whole or in part, is `partial`, with a warning. The field for a slide number gives the place of the slide in the deck. A table can have the new field [`header_table`](tables.md#interpreting-coordinates). In Rust, `Table` has the new field `header_table`, which code that builds a `Table` must set to `None`, and `Options` has `include_macro_source`: a struct literal must add it or end with `..Default::default()`. Details: [0.3.2 in the changelog](../CHANGELOG.md#032-22-december-2026).

## Changes since 0.3.0

Passages and excerpts hold the plain words of the file: where it holds `&`, `<`, `>` or other signs that Markdown escapes, they change, and an index of such files should be rebuilt to get the repaired text. The Markdown, text, HTML, XML and JSON outputs keep their escapes. Some files give more text than before (rows with an empty hidden flag, words drawn in EMF and WMF pictures, PDF forms), and a damaged supporting part no longer fails an Office file. Messages name more; code that matches their wording may need a change. Details: [0.3.1 in the changelog](../CHANGELOG.md#031-21-december-2026).

## Changes since 0.2.2

Power BI files and project folders become documents of their own ([guide](powerbi.md)). The other formats give the same output. An index that holds no Power BI files needs no rebuilding. Coming from 0.2.1 or older, also read [0.2.2 in the changelog](../CHANGELOG.md): some PDFs read differently, and more table rows have search units.

## Changes since 0.1.1

**Rebuild indexes from the original files.** This version changes passage boundaries, IDs, offsets and citations. Keep the old output for replay. All 54 top-level Python names of 0.1.1 remain available. Coming from 0.1.0 on PyPI, read [the section for 0.1.0 users](#coming-from-010-on-pypi) as well.

- **Search.** `ingest()` packs worksheet rows and joins short passages. Embed each `packet.units` entry. For one vector per passage, pass `layers=["content"]` to `convert(..., to="chunks")`. Use `span` for the match and `excerpt_span` and `excerpt_source_ids` for the wider excerpt. Keep `packet["text"]` for amounts omitted from index text. [Search units](ingestion.md#search-units)
- **Output.** Recheck headings, automatic list numbers, comments, Word headers and footers, and table headers and ranges. PDF boxes in `block_boxes`, `table_parts` and `figure_text` use the top left of the visible crop. Text inside a graphic that the page marks as `PlacedPDF` comes as a block of its own at the graphic's place, one line per label, and `figure_text` lists every such block. A page whose text comes all or mostly from placements, as the articles of a newspaper can, keeps its ordinary paragraphs, headings and tables. Text that the graphic's clip or layer hides is not printed, while an invisible text layer that the clip shows is kept. Check `hidden_content` for withheld values, shapes and speaker notes. The passages of a PPTX, PPT or PPS deck give each shown slide's speaker notes after its text, labelled `Notes`, as a unit of their own: leave out units whose evidence has the type `notes` where notes must not be indexed. Damaged workbook cells can leave partial results. [Tables](tables.md) · [Damaged worksheets](ingestion.md#worksheets-that-are-damaged-in-places)
- **PDF page margins.** Page numbers, running heads and running feet no longer stand in the text of each page. What such a line says stays in the text once. The lines left out are in `metadata["page_furniture"]`, with their page and place. If you search for text that only a page margin shows, read that list too.
- **Warnings.** File signatures can override extensions. Review format, encoding, damage and partial-read warnings. [`convert()`](convert.md) emits `DocumentWarning` or its subclass `IncompleteWarning`. `convert_all()` returns per-file statuses and warnings.
- **Limits.** `chunk_size` still defaults to 4,096 tokens, minimum 4. Agent packets require `max_size >= 12` and `max_text_size >= 4`. [Office packages](loaders.md#limits-for-office-and-opendocument-packages) allow 100,000 parts by default. Set `max_entries=4096` for the old ceiling.
- **Batches and media.** `ingest()` and `convert_all()` default to four workers, one with a supplied recognizer or video callback. OCR and recording analysis are opt-in. Custom OCR replies default to Markdown. Set `markdown = False` for plain text. Look for `block.reading` in place of the old `ocr` kind. Repeated pictures use the first reading's text and cite it through `same_as`. [OCR](ocr.md) · [Recording analysis](video.md)

## Coming from 0.1.0 on PyPI

0.1.1 was published for Rust only, so Python users go from 0.1.0 straight to 0.2.0, and everything in this guide applies to you as well. 0.1.1 also removed the optional TypeSafe judge, whose callbacks classified page legibility, repeated lines at the page edges and OCR refusals: the `typesafe` extra, `doctwill.TypeSafeJudge` and the `doctwill.judge` module, the `judge` argument of `load()`, `load_bytes()`, `Loader` and `UnifiedDocumentLoader`, the `judge_usage` argument of `doctwill.compat.as_document()`, the `DOCTWILL_JUDGE`, `DOCTWILL_JUDGE_CACHE` and `DOCTWILL_JUDGE_HOOKS` environment variables and `metadata["judge"]`. Remove them from your calls; the file alone now decides these points. The other 45 top-level names of 0.1.0 are still there, and apart from the judge, 0.1.1 removed no argument and changed no default of 0.1.0's Python calls.

## Examples to check before switching

The table summarizes the small generated files used for the upgrade checks. Counts depend on the input and chunk settings. The [installation tests](../bindings/python/tests/test_one_install.py) and [OCR interruption tests](../bindings/python/tests/test_ocr_interrupt.py) cover related cases.

| Input | Earlier result | This version |
| --- | --- | --- |
| Markdown named `misnamed.pdf` or undeclared Windows-1252 text | Read failed | Ingestion returns `partial` with a format or encoding warning |
| Plain text with an unknown suffix | Document error | Text recovered |
| TXT containing only `OK` | Heading `## OK` | Text block |
| Visible HTML paragraph and a hidden division | Hidden text could be included | Only the paragraph, with an omission count |
| CSV with a wider second row | Same table text in the tested file | Adds `first_row_fields` and `ragged_rows` |
| CSV data row `Valve,18` below `name,quantity` | Amount in search text | `IngestedDocument.records()` keeps `Valve` in the search text. The evidence still includes `18`. |
| Workbook with 4,100 extra package parts | Rejected | Within the default part limit |
| Worksheet with one hidden row | No count on the ingestion result | `hidden_content` includes `{"rows": 1}` |
| Three-page scan without OCR | Three warnings | One warning for the page range |
| Custom OCR returning a Markdown heading and table | One OCR block | A heading and two table blocks linked to `Document.readings` |
| Provider interrupt on page two of a three-page scan | Page three was also sent | The interrupt stops the read. Already started requests can finish. |
| Slide containing only a recording, or PNM image | `empty` or `unsupported`, respectively | `needs_ocr` |
| PPTX, PPT or PPS slide with speaker notes | Notes left out of the passages and counted | The passage gives them after the slide's text, labelled `Notes`, as a unit of their own. They are still counted. |
| Two Markdown sections and a deck with charts and grouped shapes | 2 and 5 packets at the default size | 1 and 3 packets |
| Three-row Costs worksheet with a chart and copied formulas | 6 packets at the default size | 3 packets covering the rows, chart and formulas |
| Two JSON or JSON Lines records | Two packets | One packet. Search text includes fields such as `sku: Pump`. |

## Installing and updating clients

The `utilities` extra is empty, so install openpyxl, chardet or python-pptx separately if your application imports them. The wheel itself reads typed tables and slide layouts. `UnifiedDocumentLoader.load_directory()` and `batch_process()` recognize more picture extensions, and like `Loader.batch()` and the command line they recognize [templates, add-ins and flat OpenDocument files](convert.md#what-goes-in), so the same folder can yield more files. Older clients should remove `TypeSafeJudge`, the `typesafe` extra, `judge=` and externally supplied heading selections. Even `judge=None` raises `TypeError` on `Loader`. These removals predate this version. An older reader also returned a single block for an array of two JSON objects. Since 0.1.1 the objects have separate source blocks with the same Markdown rendering.

- **Reading.** `load` returns a native document. `Document.render()` renders data already read. `convert` returns a string or a list of `Chunk` dictionaries. `convert_all` yields ordered `Converted` results. The CLI exposes single-document rendering with `--to`. Allow new `DocumentFormat` members and metadata fields, including Office `properties`.
- **Indexing.** `ingest` also accepts bytes, binary streams and iterables. `IngestedDocument` adds `hidden_content`, `metadata` and `readings`. `Document.passages()` can include `index_text`. Use `index_text()` to prepare standalone text. Table `header_rows` are one-based. `LayoutChunk` and `GraphChunk` can carry `rows`. Neighbor packing is on for ingestion and off by default for `DocumentGraph.chunks()` and `AgentDocument.chunks()`.
- **Batches.** Native `Loader` batches still default to one reader. `max_batch_bytes` defaults to 256 MiB. Close a retained iterator when stopping early. OCR callbacks can interrupt a batch. If Tesseract is missing, `ocr=True` raises `OCRSettingError` at loader creation. Use `ocr=False` to disable it. Picture-only files now warn when OCR is off. For recordings, check `metadata["media"]` and handle `VideoSettingError` when setting up a reader. The default budgets are 32 calls and 600 seconds per document.
- **Replay.** `UnifiedDocumentLoader` returns `ProcessedDocument` with location markers. Marker comments sit outside the block offsets, measured in UTF-8 bytes. A Word page break can be a layout hint. Keep the reader version and options alongside saved offsets.

## Workbook passages

`ingest()` groups copied formulas and describes their calculations in words. Check `packet["program"]["formulas"]` for expressions, ranges and visible inputs, and `packet["limitations"]` for omitted details. A formula result comes from the cached value. Macro packets cite cells by sheet and address, and the row packets hold their values. [Worksheet formulas](ingestion.md#formulas-of-a-worksheet)

Allow three [workbook passage kinds](ingestion.md#what-a-workbook-is-made-of-its-notes-and-its-rules-for-input) in the `prose` category. A `workbook` overview comes first when available. A `note` describes a cell comment and a `rule` describes data validation.

## Typed spreadsheet imports

`read_workbook` can include hidden values. Inspect visibility flags before sharing results. Old XLS workbooks read directly too. [LibreOffice converts them](loaders.md#selecting-the-xls-reader) only on request.

~~~python
from doctwill import read_workbook, render_for_model

with read_workbook("ledger.xlsx", include_formulas=True) as book:
    for sheet in book.sheets:
        for table in sheet.tables:
            for row in table.iter_rows():
                print(sheet.name, row.number, row.values, row.filled_from)
    print(render_for_model(book, max_chars=8000))
~~~

## Rust callers

Update exhaustive matches for new `Format` and `Source` variants. `PdfDocument::page_layout()` returns the body spans of a page, the spans of its diagonal lines and the text of each placed graphic apart. `extract_spans()` still returns them together in reading order. When constructing structs directly, account for new fields on `Limits`, `Services`, `Answer`, blocks, documents, tables and cells. Prefer `..Default::default()` where available. `Loader::batch` and `batch_files` accept a worker count or `BatchOptions`. OCR implementations can override `Recognizer::profile`, `reader` and `markdown`. Recognizers receive PNG or JPEG bytes. Use `..Answer::default()` for optional fields including `cut` and `model`.

## Compatibility

The compatibility helpers adapted from doc2mark retain their [MIT notice](../bindings/python/python/doctwill/DOC2MARK-LICENSE.txt). See [loaders](loaders.md), [agent output](agent-output.md) and [graph-aided chunks](graph-chunking.md) for the supported interfaces.
