# Convert any document

Use your own workbook or create `plant.xlsm` with the [example generator](../examples/make_examples.py). Replace `inbox` with a folder of local files.

~~~python
import doctwill

doctwill.convert("plant.xlsm")                 # Markdown, a str
doctwill.convert("plant.xlsm", to="explain")   # read the workbook with its calculations
doctwill.convert("plant.xlsm", to="json")      # also "xml", "html", "text"
doctwill.convert("plant.xlsm", to="chunks")    # passages of at most 4,096 tokens
doctwill.convert("plant.xlsm", to="chunks", size=1024, layers=["content", "scope"])

for item in doctwill.convert_all("inbox"):     # folder, ZIP, TAR or a list of files
    print(item.path, item.status, item.output)
~~~

These examples run with `pip install doctwill`. The converter needs no Python extras. Install Tesseract and language data for OCR on your machine. OCR by a hosted model needs its key and nothing else, apart from the two services on Google Cloud, which sign in with an extra. [OCR providers](ocr.md#choose-one-provider)

## What goes in

`convert(source, to="markdown", *, size=4096, layers=None, ocr=None, video=None, max_video_seconds=None, max_video_calls=32, include_slide_notes=False, include_macro_source=False, location_markers=False, limits=None)` reads one document from a path, `bytes`, `bytearray`, `memoryview` or a file opened in binary mode. It reads an open file from its current position. Give a folder, a ZIP or a TAR archive, or a list of inputs, to `convert_all`.

For document outputs, use `include_slide_notes=True` to put PowerPoint speaker notes and PPTX comments below each visible slide. A comment includes its author when the deck identifies them. Dates are unavailable. Check for private material before sharing the output.

With `location_markers=True`, Markdown identifies the parent table, row and column above a nested table. The numbers start at one. Text output includes the same label. HTML and XML keep the table inside its cell. The flags apply to document outputs. Chunks already carry source locations and PowerPoint speaker notes.

A recognized signature usually determines the reader. A Markdown file named `report.pdf` is read as Markdown and `convert()` emits a `doctwill.DocumentWarning`. Text formats without a signature can use a recognized text extension. For example, CSV data named `notes.txt` reads as plain text. With no recognized text extension, DocTwill samples the contents. When text has no declared encoding, DocTwill uses UTF-8 if valid and reports any inferred encoding or replacement of damaged bytes. `load`, `ingest` and the command line use the same format detection and decoding for documents. Streaming chooses by extension. [Streaming rows and records](loaders.md#streaming-rows-and-records)

The reader can retain damaged JSON as source lines. In JSON Lines, malformed records remain as text and valid records keep their parsed values. An unclosed CSV quote can leave the affected record and the rest of the file as text. Warnings for these errors and invalid UTF-8 can identify a line and column. A warning for runs of NUL characters counts the gaps. Check the warnings before using a partial result. [Loader options](loaders.md#loader-options)

For some truncated or malformed XML, the reader can resume at an intact tag or keep only the text between tags. When an uncompressed SVG needs partial recovery, the reader keeps readable text outside hidden groups and definitions, reports the damage, and sets `incomplete` and `incomplete_svg` in the metadata, even if a cut in the first tag leaves no text. Check the warning for a line and column. If field names are missing, verify the values against the original before assigning them to fields. [XML and other markup](industry.md#contracts-filings-research-and-engineering-manuals)

For a damaged DOCX, PPTX, XLSX, XLSM or OpenDocument package, the reader can keep parts with verifiable boundaries, including complete cells in a cut worksheet. In converted JSON, check `metadata.get("incomplete")` and `warnings`. The additional [package recovery flag](loaders.md#limits-for-office-and-opendocument-packages) can be absent when the ZIP directory is intact but a worksheet ends early.

A part that the text can do without costs only what it held, with a warning that names it: styles, list numbering, a theme, a slide layout or master, document properties. Some of these parts also decide what shows. Text in a Word or OpenDocument style whose definition is lost is left out, because a style can hide its text. So is the value of an Excel cell whose number format is lost, unless the formats that can still be read show that this workbook hides nothing. The warning says so, names the styles and says how to get them back: open the file in Word, Excel or LibreOffice, save it and read that copy. Styles that Word or LibreOffice itself defines, such as headings and lists, count as shown.

| Input | Format names |
| --- | --- |
| Documents and spreadsheets | PDF, DOCX, DOC, PPTX, PPT, PPS, XLSX, XLSM, XLS, SLK, DIF, Gnumeric, ODT, ODP, ODS, RTF |
| Text, records, markup and mail | TXT, MD, CSV, TSV, JSON, JSONL, HTML, XML, EML |
| Power BI | PBIX, PBIT, PBIP with its report and model folders, PBIR, BIM, TMDL ([guide](powerbi.md)) |
| CAD drawings | DXF (text or binary), DWG |
| Image files | PNG, JPEG, BMP, WebP, TIFF, GIF, HEIC, AVIF, DIB, ICO, CUR, PNM, PFM, TGA, PCX, DCX, PSD, PSB, PICT, JPEG 2000, JPEG XL, JPEG XR, JPEG-LS, QOI |
| Images of cameras, scanners, games and older systems | HDR, EXR, DPX, Cineon, FITS, DICOM, DDS, JBIG2, CALS, SGI, Sun raster, XBM, XPM, XWD, WBMP, IFF, GEM, PIX, PGX, PC Paint, Photo CD, MNG, JNG ([what is read](ocr.md#image-formats)) |
| Images with limited support | EPS (embedded preview), EMF, WMF, static SVG and the compressed forms EMZ, WMZ and SVGZ |

Templates, add-ins and flat XML files count as the documents that they hold:

- Excel: `.xltx`, `.xltm`, `.xlam`, `.xlt` and `.xla`. The sheets of an add-in are read like those of a workbook, although Excel does not show them. A sheet, row or column that the file itself hides stays out, as in a workbook.
- Word: `.docm`, `.dotx`, `.dotm` and `.dot`.
- PowerPoint: `.pptm`, `.potx`, `.potm`, `.ppsx`, `.ppsm`, `.pot` and `.ppa`.
- OpenDocument: `.ott`, `.odm`, `.oth`, `.fodt`, `.ots`, `.fods`, `.otp` and `.fodp`.

Aliases such as `.jpg`, `.tif`, `.heif`, `.ndjson`, `.markdown` and `.xhtml` share a format name. The reader renders supported drawing commands with local fonts and reports skipped records or unavailable fonts. An uncompressed SVG document keeps its existing XML or plain text. OCR and PNG export render a [limited set of SVG elements](ocr.md#every-picture-like-object). An empty metafile or EPS file without a supported preview can return identifying metadata and a warning. A request for its pixels, including OCR or image export, can raise `UnsupportedFormatError`. Archives contain separate documents and have their own batch limits. [Reading pictures](ocr.md#every-picture-like-object) · [Batch limits](loaders.md#reading-many-files)

## What comes out

| `to` | Result | What it holds |
| --- | --- | --- |
| `"markdown"` or `"md"` | `str` | The Markdown that `doctwill.load(path).content` gives. It is the rendering of record; the others are made from it. |
| `"text"` or `"txt"` | `str` | Plain text with tabs between table cells. Paragraphs and code can span lines. |
| `"html"` or `"htm"` | `str` | One page with headings, paragraphs, lists, spanned tables, code and figure placeholders. A Content Security Policy blocks scripts and external resources while allowing the page's inline styles. Web, mail and same-page fragment links remain clickable. |
| `"xml"` | `str` | UTF-8 in the vocabulary below, with a schema in [convert.xsd](convert.xsd). |
| `"json"` | `str` | The document model of `Document.to_dict()` with its `schema_version`: content, blocks with their sources, tables, metadata, warnings. |
| `"explain"` | `str` | Each passage of one file, with its place in front. Workbook formulas and macros are described in words. |
| `"chunks"` or `"chunk"` | `list[dict]` | Passages of at most `size` tokens, below. |

In Markdown a sign of the file that a reader would take for a mark has a backslash: `(12)\*(13)\*(14)`, `\# 5`, `\<draft>`. Every other sign stays as it is, as in `5 * 3`, `snake_case`, `R&D` and `p < 0.05`. A viewer counts the items of a list by itself, so it would show the item `5.` behind `2.` as 3. Such a number has a backslash too, `5\. five`, and stands in a paragraph of its own. A comment in a Markdown file, `<!-- so -->`, stays in its Markdown, and the page, the plain text and the XML leave it out. So do the lines `[label]: https://example.org` that only give a link `[words][label]` its address.

A line that ends in the document ends with `<br>` in HTML and `<br/>` in XML too, as in an address or below a greeting. Where the end of a line only wraps the text, in the source of a Markdown or XML file, the text goes on.

`math="latex"` writes the formulas of a PDF as LaTeX in Markdown and in passages, `$x_i \leq 5$`, where the reader is sure of them. By default, and in every other output, they are text. [Formulas in PDF files](formulas.md)

Raised and lowered text has tags in Markdown, HTML and XML and in passages: `10<sup>3</sup>`, `H<sub>2</sub>O`. Plain text has the signs of Unicode, `10³` and `H₂O`, or `x^(ab)` and `y_(max)` where there are none. The search text of a passage has `10^3` and `H2O`.

Text that is crossed out is `<del>` in HTML and XML. In Markdown, passages and plain text it is `~~40~~ 35`, because without the signs both prices would read as valid.

XML turns on workbook formulas. JSON also turns on structured table cells and workflow facts. Plain text, HTML and XML render the Markdown's words in order, removing layout marks such as heading hashes and table pipes. HTML and XML put a table that stands in a cell of another one into that cell. Markdown and plain text give it behind the table around it. Plain text writes raised and lowered text as `10³`, `CO₂` or `56^(a)`. Plain text displays `A & B`. HTML and XML escape it in their markup. Links, code languages and ordered-list numbers can be represented in HTML and XML attributes. Plain text writes a link target after its label, as in `text (https://...)`, when the label does not already show it. Adjacent links to one target name it once.

## Chunks

Each chunk is a plain dictionary that `json.dumps` takes.

| Key | What it is |
| --- | --- |
| `text` | The passage. Cite this text. |
| `model_text` | Optional on worksheets. The same passage followed by cell addresses and external destinations that fit the token budget. Use `chunk.get("model_text", chunk["text"])` for the model. |
| `embed` | A list of dictionaries. Encode each `text` and keep its `layer` with the vector. Default units also supply `span`, `source_ids`, `excerpt`, `lead`, `excerpt_span` and `excerpt_source_ids`. Explicit `layers` return just `layer` and `text`. |
| `id` | The first 12 hex digits of the file's SHA-256 and the passage's number in it, such as `3fa4b2c1d0e9.c4`. |
| `kind` | `data`, `program`, `drawing`, `prose` or `media`. |
| `source` | Where it stands: `file`, then `page`, `sheet`, `slide` or `layout`, then `cells`, `lines`, `items` or `rows`, for the program of a workbook `macros` with `lines` of the module, and for drawings `layer` and `handles`. The overview of a workbook names its `sheets`. `rows` is the first and the last row that the passage shows, such as `"9-15"`: of the file for CSV, of the sheet on a sheet, and of the table elsewhere, where row 1 names the columns. Picture and recording readings cite indices in the JSON `readings` array. Timed statements can also include `start_seconds`, `end_seconds`, `statement`, `model_generated`, `provider` and `model`. |
| `cite` | The same place in words for people: "plant.xlsm, Costs, B12:D12", "plant.xlsm, macro Purchasing.CreateOrder, lines 1-9", "parts.csv, rows 9-15", "report.docx, item 2, rows 2-9", and "read from a picture" for text that OCR read. |
| `packet` | A plain dictionary with the unchanged `doctwill.chunk.v1` packet that `ingest()` gives for the same passage, including evidence, context and limitations. |

`size` counts ordinary o200k tokens, as `chunk_size` does for `ingest()`. The default is 4,096 and the minimum is 4, enough for any one character. A row, section or slide can end a passage early. `size` and `layers` apply to chunks. `convert(..., to="chunks")` and `ingest()` give the same passages.

Without `layers`, `embed` holds the passage's search units from `ChunkPacket.units`. A small passage usually has one `content` unit. A longer passage, a large worksheet or macro passage with short index text or a passage spanning slides can have several `detail` units. A unit stays within one slide. `span` locates the hit in the passage's `text`, using `[start, end)` Python string offsets. Give the model `excerpt`, which adds any necessary headings or column names before `lead` and uses `excerpt_span` to identify the wider stretch behind the hit. Cite the excerpt by `excerpt_source_ids`. A unit that is part of a long table of contents or index has `contents` set to `True`, so that a search can rank it behind the others. [Search units](ingestion.md#search-units)

Only chunk output accepts a custom `size` or `layers`. Pass a single layer name or a nonempty iterable to select from these views.

- `content`: the index text of the whole passage, the same text that `records()` of `ingest()` yields: without the marks that only draw it, such as table pipes, and for JSON records their path and their `key: value` lines. One entry a passage.
- `scope`: the heading path, sheet and row identity, field names or drawing scope.
- `detail`: short local passages, a table row with its heading, or a compact projection of worksheet values.
- `relation`: explicit references and the destinations they cite, with values already resolved.

A `detail` unit holds up to 384 tokens. The `scope` and `relation` views are bounded by the smaller of 256 tokens and the passage budget. If a view is unavailable, `embed` omits it. An unknown name raises a `ValueError` that lists the valid names. [Multiple vector inputs per chunk](ingestion.md#multiple-vector-inputs-per-chunk)

## Warnings and errors

`convert` reports reader notes as `doctwill.DocumentWarning`. Its subclass `doctwill.IncompleteWarning` flags issues such as an unreadable page or an image that needs OCR. JSON metadata can include counts of hidden content the reader withheld, including hidden text in supported DOC files. If a DOC warning says hidden text could not be fully removed, review the output before sharing it. JSON and XML include the original reader warnings. To raise on incomplete conversions, set the filter before calling `convert`.

~~~python
import warnings

import doctwill

warnings.simplefilter("error", doctwill.IncompleteWarning)
text = doctwill.convert("report.pdf", to="text")
~~~

For one document, handle `FileNotFoundError` or `IsADirectoryError` for an invalid path, `TypeError` for a text stream or unsupported source type, and `ValueError` for a bad output or layer. Download web resources yourself before conversion. A bad OCR setting can raise `doctwill.OCRSettingError`, a subclass of `ValueError`. Reader errors include `doctwill.UnsupportedFormatError`, `doctwill.DocumentError` and `doctwill.LimitError`.

`limits` changes the [reading limits](loaders.md#loader-options) by their names, for example `limits={"max_blocks": 3_000_000}`. A long workbook can need this for its JSON or XML: with the default of 128 MiB for `max_output_bytes`, JSON has room for about 250,000 rows of five columns, and a longer output raises `doctwill.LimitError`.

DocTwill can read PDFs that only restrict printing or copying. It can open supported XLS files and Standard AES-128 XLSX or XLSM files that use Excel’s built-in default password. XLSX and XLSM files are subject to the [package limits](loaders.md#limits-for-office-and-opendocument-packages). For Agile encryption or files that require a password from you, supply an unlocked copy.

## Text in images

OCR is off unless asked. For a standalone image file without OCR, `convert` suggests `ocr="tesseract"` and `convert_all` reports `needs_ocr`. `ocr` means what it means for `doctwill.Loader`, and is handed to it unchanged: `True` or `"tesseract"` (`"tesseract:eng+chi_tra"` for other languages) for local Tesseract, a hosted provider as `"name"` or `"name:model"` (`openai`, `openai-compatible`, `gemini`, `anthropic`, `vertex-gemini`, `vertex-anthropic`), `doctwill.OCR(...)` for every setting of one, an `OCRAgent`, or an object with a `recognize()` method. A setting that cannot work, such as an unknown provider, a missing extra or a missing key, raises `doctwill.OCRSettingError` before any file is read, also in `convert_all`. An API key in the environment never starts a provider by itself. A hosted provider receives the images it reads. [OCR](ocr.md) says more.

All outputs include recognized text. Structured outputs also identify the source picture. The JSON lists picture readings under `readings` (where it stands, the provider and model, the status, the confidence, what was sent and why it was not read), and each block of its text has `reading`, the index of its entry. The XML writes the same entries as `<reading>` elements and gives each element of picture text a `reading` attribute. The HTML marks those elements with `data-reading` and lists the readings at the end of the page. A chunk names them in `source.readings`. Text read from pictures has the kinds of any other text: headings, paragraphs, tables and code.

Without OCR, `extract_images=True` gives the pictures themselves, for `json` under `images` and for `chunks` as the attribute `images` of the list. Each chunk names its pictures in `packet["images"]`. [Pictures without OCR](ocr.md#pictures-without-ocr) says what an entry holds.

## Embedded recordings

`video` enables [video and audio readings](video.md) separately from OCR. It defaults to off. Select a provider, a `Video` configuration or a callback. A hosted provider receives recording data. The per-document defaults are 600 seconds and 32 calls. Model-generated statements have timed sources. Invalid configuration can raise `doctwill.VideoSettingError`.

## Many files

For `to="explain"`, use `convert()` on one file. Use `convert_all(source, to="markdown", *, size=4096, layers=None, ocr=None, video=None, max_video_seconds=None, max_video_calls=32, workers=None, max_batch_bytes=None, include_slide_notes=False, include_macro_source=False, location_markers=False, limits=None)` for a folder, a ZIP, TAR, TGZ or TAR.GZ archive, or an iterable of paths, bytes and binary files. It yields one `doctwill.Converted(path, status, output, warnings, format)` per file in order. A bad file gets its own result.

By default four workers read ahead, or one when you pass your own recognizer or recording callback. An explicit worker count takes precedence. `max_batch_bytes` defaults to 256 MiB and controls admission of new inputs while earlier ones are being read or waiting for delivery. A single file runs on the caller. [Batch memory and closing](loaders.md#reading-many-files)

| `status` | Meaning |
| --- | --- |
| `ok` | Read completely. |
| `partial` | Read, with a limitation or something left out. See `warnings`. |
| `needs_ocr` | Picture content without a usable transcription. Check `warnings`. |
| `empty` | Nothing to read. |
| `unsupported` | Unsupported format. `output` is `None`. |
| `limit` | Beyond a reading limit. `output` is `None`. Worksheets, CSV files and texts are read [up to the limit](loaders.md#loader-options) and are `partial`. |
| `failed` | Could not be read; `warnings` says why. `output` is `None`. |

## Command line

`pip install doctwill` brings the command `doctwill`. `uvx doctwill report.pdf` runs it without an installation, and `python -m doctwill` is the same program.

~~~sh
doctwill report.pdf                                 # Markdown
doctwill plant.xlsm --explain                       # cited text, with formulas and macros in words
doctwill report.pdf -t json -o report.json          # also text, html and xml
doctwill reports/ -o converted/                     # a Markdown file for each document of a folder or archive
doctwill reports/ -t passages -o passages.jsonl     # passages with their sources, for a search index
doctwill scan.pdf --ocr                             # Tesseract on this machine reads the pictures
doctwill scan.pdf --ocr openai                      # a model reads them; its key is in OPENAI_API_KEY
curl -sL https://example.org/a.pdf | doctwill - -t text
~~~

Use `--explain` to read one file. Each passage appears once, with its source on the line above it. Short citations save space on pages with little text. If even the shortest citation would add more than 30% to a single brief passage, its location appears in a note on standard error or in a Python warning. The text stays whole. The Rust program, the Python command and `convert(path, to="explain")` give the same text. No macro runs, no query is refreshed and no VBA source is included. For a search index, `-t passages` and `-t chunks` keep the evidence and search fields as JSON Lines. The text of a file can hold lines that look like a citation; a program that has to be sure takes `-t passages`.

When the chosen output omits workbook formulas, macros or queries, the command gives the counts on standard error. Power BI rows also omit queries and measures. `--quiet` silences the note. In Python, `load()`, `load_bytes()` and `convert()` issue a `DocumentWarning` for this choice of output. `convert_all()` includes the note in the result's `warnings`. The note alone leaves the status and the serialized document unchanged.

`PATH` is a file, a folder, a ZIP, TAR, TAR.GZ or TGZ archive, or `-` for standard input. `doctwill --help` shows the options that are used most, `doctwill --help-all` all of them.

### Outputs

| `--to` (`-t`) | What it writes |
| --- | --- |
| `markdown` (`md`), `text` (`txt`), `html`, `xml`, `json` | What `convert()` gives, byte for byte |
| `explain` | The same text as `--explain`, for one file |
| `chunks` | One JSON line for each chunk of `convert(..., to="chunks")`, with the `path` of its file in front |
| `passages` | One JSON line for each packet of [`ingest()`](ingestion.md), with the `path` of its file in front and its [search units](ingestion.md#search-units) under `units` at the end |
| `png` | The pages of a PDF, or a picture, as [PNG files](ocr.md#any-image-as-png) |

The lines of `chunks` and `passages` are what Python writes like this:

~~~python
import json

import doctwill

for doc in doctwill.ingest("incoming"):
    for packet in doc.chunks:
        line = json.dumps({"path": doc.path, **packet, "units": packet.units}, ensure_ascii=False, separators=(",", ":"))
~~~

`--output` (`-o`) names a file or a folder. A folder gets one file for each document, called like the document with `.md`, `.txt`, `.html`, `.xml`, `.json` or `.jsonl` behind its own name: `reports/a.docx` becomes `converted/a.docx.md`. Markdown, text and JSON of many files can also go into one file: `doctwill reports/ -o all.md` puts the name of each file above its text, and JSON gives one line for each file. What the command writes below the folder that it reads is never read as an input. It refuses to write over the file that it reads.

`--format` (`-f`) takes `markdown` (the default), `json`, `agent` for [one document](agent-output.md), `rows` and `records` for [the lines of a data file](loaders.md#streaming-rows-and-records), and `batch` for every file of a folder or archive. `--to json` automatically includes formulas, table cells and workflows; `--format json` lets you ask for each. Rows, records and batches are JSON Lines. `--to` and `--format` exclude each other.

Notes of the reader go to standard error, one line each. `--quiet` (`-q`) leaves them out. The command ends with 0 on success, with 1 if a file of many could not be read or a service read none of the pictures that it got, and with 2 for a wrong line, one file that cannot be read, or a service that takes no request.

### Pictures and OCR

`--ocr` alone reads pictures with Tesseract on this machine. `--ocr NAME` sends them to a service: `openai`, `anthropic`, `gemini`, `openai-compatible`, `vertex-gemini` or `vertex-anthropic`. `NAME:MODEL` or `--ocr-model` chooses the model. The word behind `--ocr` counts as a service only if it is one of these names, so `doctwill --ocr scan.pdf` reads `scan.pdf` with Tesseract.

~~~sh
doctwill scan.pdf --ocr anthropic:claude-opus-5-5
doctwill scans/ --ocr gemini -t passages -o scans.jsonl
doctwill scan.pdf --ocr openai-compatible --ocr-url http://localhost:11434/v1 --ocr-model qwen3-vl   # Ollama
~~~

- **Nothing leaves the machine without the name of a service**, also with a key in the environment. Before the first request of a file one line says what is sent: `note: 5 pictures of scan.pdf go to openai (api.openai.com), model gpt-6.3-astra.`
- **A key is never an argument**, because other users of a machine see the arguments of a program. It comes from the variable of the [provider](ocr.md), or from the one that `--ocr-key-env` names. The key of one service is never sent to the address of another. A server on your own machine or in a private network needs none; for another server without a key write `--ocr-key-env none`.
- `--ocr-set NAME=VALUE` gives any other setting of [OCR](ocr.md), as often as you need it: `--ocr-set max_tokens=4000 --ocr-set reasoning_effort=low`.
- `--images FOLDER` writes the pictures of the documents as PNG files instead, and the text has a sign where each stands. Read them with whatever you have, write `img-3f9c2a81b04d.txt` beside `img-3f9c2a81b04d.png`, and `--readings FOLDER` puts the texts in their places. `--readings` also takes a JSON file with a text for each id. [Pictures without OCR](ocr.md#pictures-without-ocr)
- `--cache-dir FOLDER` keeps documents and answers, so that a second run asks for nothing again.

### Every parameter has an option

| In Python | On the command line |
| --- | --- |
| `source`, `path` | `PATH` |
| `to` | `--to` |
| `size`, `chunk_size` | `--size` |
| `layers` | `--layers content,scope` |
| `math` | `--math latex` |
| `limits` and the limits of `Loader` | `--max-input-bytes`, `--max-output-bytes`, `--max-archive-bytes`, `--max-entries`, `--max-blocks`, `--max-cells`, `--max-media-bytes`, `--max-pixels` |
| `workers`, `max_batch_bytes` | `--workers` (`-w`), `--max-batch-bytes` |
| `extract_images`, `readings`, `image_references` | `--extract-images` or `--images FOLDER`, `--readings`, `--image-references` |
| `include_slide_notes` | `--include-slide-notes` |
| `include_formulas`, `include_workflows`, `include_macro_source`, `include_table_cells` | `--include-formulas`, `--include-workflows`, `--include-macro-source`, `--include-table-cells` |
| `delimiter`, `encoding`, `strict_jsonl`, `table_style`, `location_markers` | `--delimiter`, `--encoding`, `--strict-jsonl`, `--table-style`, `--location-markers` |
| `cache_dir`, `cache_ttl` | `--cache-dir`, `--cache-ttl` |
| `ocr`, `languages`, `force_ocr`, `context_pages`, `estimate_ocr`, `timeout` | `--ocr`, `--languages`, `--force-ocr`, `--context-pages`, `--estimate-ocr`, `--ocr-timeout` |
| `OCR(provider, model=, language=, scope=)` | `--ocr`, `--ocr-model`, `--languages`, `--ocr-scope` |
| `OCR(before_send=)` | the line before the first request, which `--quiet` leaves out |
| `OCR(config=, **settings)` | `--ocr-requests` for `max_concurrency`, `--ocr-url` for `base_url`, `--ocr-key-env` for `api_key`, `--ocr-timeout`, and `--ocr-set` for every other one |
| `video`, `max_video_seconds`, `max_video_calls` | `--video NAME[:MODEL]`, `--max-video-seconds`, `--max-video-calls`, with `--video-key-env` and `--video-set` for the settings of `Video` |
| `load_bytes(name, data)` | `-` and `--name` |
| `load(path, retain_input=True).search_chunks()` | `--to chunks` returns the chunks in one call. Only Python keeps a copy of the input for later calls. |
| `to_png(source, dpi=)` | `--to png`, `--dpi` |
| `rows(path, table=)`, `records(path)`, `batch(path)` | `--format rows`, `--table`, `--format records`, `--format batch` |

A command line cannot have these:

| Only in Python | Why |
| --- | --- |
| a recognizer or a chat model of your own for `ocr` | it is a Python object |
| a function for `video` or `api_key` | it is a Python function |
| `api_key` | other users of a machine see the arguments of a program |
| `credentials` of Google | they are a Python object. The command takes those of the machine, or a token from the variable that `--ocr-key-env` names |

### The Rust program

The [release page](https://github.com/DocTwill/doctwill/releases) has a program of the same name that needs no Python, and `cargo install doctwill-cli --locked` builds it. Every option that both have means the same and writes the same bytes. It sends pictures to the same services, with two differences: it does not sign in at Google, so `vertex-gemini` and `vertex-anthropic` need a token in the variable that `--ocr-key-env` names, and it takes a proxy from `HTTPS_PROXY` alone, not from the settings of Windows or macOS. `doctwill --version` says which of the two you call.

## Rust

~~~rust
fn main() -> doctwill::Result<()> {
    let mut loader = doctwill::Loader::default();
    loader.options.include_formulas = true;
    let doc = loader.load("plant.xlsm")?;
    let limit = loader.options.limits.max_output_bytes;
    let xml = doctwill::render(&doc, doctwill::Output::Xml, limit)?;
    println!("{xml}");
    Ok(())
}
~~~

`Output` parses from the same names. In Rust the caller chooses the loader options, such as `include_formulas`.

## The XML

This abridged example uses a separate [test workbook](../bindings/python/tests/test_convert.py) named `plant.xlsm` with a Costs sheet. It shows a header, a formula with its stored value and a merged cell. The size and digest identify one generated file.

~~~xml
<?xml version="1.0" encoding="UTF-8"?>
<document schema_version="1" file="plant.xlsm" format="xlsm" bytes="6024" sha256="8442839c64800f8e248ce1ed2f3246d2819fa3f1643f1883ff7a526ac07af05e">
  <sheet name="Costs">
    <section level="1">
      <heading level="1">Costs</heading>
      <table columns="4" range="A1:D4">
        <row number="1" header="true">
          <cell column="1" address="A1">Item</cell>
          <cell column="2" address="B1">Unit cost</cell>
          <cell column="3" address="C1">Quantity</cell>
          <cell column="4" address="D1">Total</cell>
        </row>
        <row number="2">
          <cell column="1" address="A2">Pump</cell>
          <cell column="2" address="B2">1200</cell>
          <cell column="3" address="C2">2</cell>
          <cell column="4" address="D2" formula="=B2*C2">2400</cell>
        </row>
        <!-- Other rows omitted. -->
      </table>
      <table columns="4" range="A6:D7">
        <!-- Header omitted. -->
        <row number="7">
          <cell column="1" address="A7" colspan="4">Prices exclude freight.</cell>
        </row>
      </table>
    </section>
  </sheet>
</document>
~~~

| Element | Attributes | Holds |
| --- | --- | --- |
| `document` | `schema_version`, `file`, `format`, `bytes`, `sha256` | `warning` elements, `reading` elements, then places and content in reading order |
| `warning` | | One reader warning |
| `reading` | `index`, `object`, `status`, `provider`, `model`, `confidence`, `width`, `height`, `sha256`, `frame`, `same_as` | One OCR or recording reading, with its `source`, a `sent` element for each piece sent and a `reason` where available |
| `source` | `type` and the applicable JSON source keys, such as `page`, `slide`, `sheet`, `layout` or `handle` | Where the picture or recording stands |
| `sent` | `media_type`, `width`, `height`, `bytes` | One piece sent to the recognizer |
| `page`, `slide` | `number` | The content of one page or slide |
| `sheet`, `layout` | `name` | The content of one worksheet or drawing layout |
| `section` | `level` | A heading and everything up to the next heading of the same or a higher level |
| `heading` | `level` | Heading text |
| `p` | `kind`: `caption` or `quote` | A paragraph |
| `object` | `entity`, `layer`, `handle`, `block` | Text of one drawing entity |
| `list` | `ordered` | `item` elements |
| `item` | `number` | Entry text, then what belongs to it below: nested lists, further paragraphs, code, tables |
| `table` | `columns`, `range`; `entity`, `layer`, `handle` for a drawing table | `row` elements |
| `row` | `number` (sheet or file row), `header` for a row that names the columns and for a title right above it | `cell` elements |
| `cell` | `column`, `address`, `rowspan`, `colspan`, `formula` | Cell text, then the tables in the cell, each below its caption. A position that a span covers has no cell. |
| `pre` | `language`, `line` | Code or a data record, verbatim |
| `figure` | `width`, `height`, `src`, `title` | A picture's placeholder or alternative text, or nothing for a picture that is not read and that nobody described |
| `strong`, `em`, `del`, `code`, `link` (`href`, `title`), `sup`, `sub`, `br` | | Inline marks |

`heading`, `p`, `object`, `list`, `table`, `pre` and `figure` can have a `reading` attribute. It gives the zero-based index of the OCR or recording reading behind the text.

The places are those of the JSON: a block whose `source` names a page, slide, sheet or layout stands in that element, and content without one stands directly in `document`. A cell has an `address` where its table lies on a sheet column for column; a table that skips hidden columns gives `column` alone. Characters that XML 1.0 forbids are written as U+FFFD.

## Related interfaces

Use `Loader` for document options and streaming rows, `ingest` for evidence packets, and `read_agent` for the structured inventory. [Loaders](loaders.md) · [Ingestion](ingestion.md) · [Agent output](agent-output.md) · [Migration](migration.md#changes-since-011)
