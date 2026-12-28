# Document and data loaders

Use `load(path, **options)` for the document model, visible text, warnings and source locations. `load_bytes(name, data, **options)` reads bytes with a filename hint. Reuse a `Loader(**options)` for several inputs. For typed spreadsheet rows and hidden cells with visibility flags, use `read_workbook`. Close the workbook when finished.

## Search chunks from a document

For one file, `convert(path, to="chunks")` gives the search passages of `ingest(path)`, with the text to embed and the citations. For a workbook these can include an overview, formulas and descriptions of macros.

If you also need the document, keep the input when loading it.

```python
import doctwill

doc = doctwill.load("plant.xlsm", retain_input=True)
print(doc.content)
for chunk in doc.search_chunks(size=1024):
    print(chunk["text"])
```

`search_chunks()` parses the saved bytes in memory. It works after the original file has moved or changed. Its token budget defaults to 4096 and its `layers` option works like the one in [convert](convert.md). Each call returns a fresh result. The same keyword works on `load_bytes()`, `Loader.load()` and `Loader.load_bytes()`.

By default the reader releases the input. With `retain_input=True`, the document keeps a copy, including any private data in the file, until the document is released. The bytes stay out of the document's JSON and agent inventory. To avoid repeating OCR or video requests, use saved `readings` with this option or call `convert()` or `ingest()` directly with your provider.

Two methods operate on the text already rendered in `doc.content`. They omit the workbook overview and the descriptions of formulas and macros, even when the metadata contains those inventories.

- `doc.chunks(max_chars=1200)` splits each block by character count. Its start and end positions count UTF-8 bytes.
- `doc.passages(max_chars=1200, context_chars=2400, window=1)` adds source identifiers and neighboring text to passages measured in characters.

## Loader options

All Python `Loader` arguments are keyword-only. Use the same keywords on `load` and `load_bytes`. In Rust, configure `loader.options`, its `limits`, and `loader.services`. The command `doctwill` of the Python package has [an option for each](convert.md#every-parameter-has-an-option). The Rust program has a subset, which its `--help` shows.

| Python keyword | Default | Effect |
| --- | --- | --- |
| `encoding` | `None` | Override the encoding of text input. Use UTF-8 for streaming. |
| `delimiter` | `None` | Detect the CSV separator or supply an ASCII character other than NUL, CR, LF or double quote. TSV always uses a tab. |
| `strict_jsonl` | `False` | Set to `True` to fail on an invalid JSON Lines record. By default the document reader keeps the line as text, warns and marks the document incomplete. |
| `table_style` | `"minimal_html"` | Choose `"minimal_html"`, `"compact_html"`, `"styled_html"` or `"markdown_grid"` for rendered tables. `"compact_html"` leaves out the end tags of the cells of merged tables, which shortens them; the spans stay. |
| `include_table_cells` | `False` | Keep sparse [table cell records](tables.md) and merge anchors. |
| `include_formulas`, `include_workflows` | `False` | Request workbook formulas or static workflow information. No macro runs. |
| `include_macro_source` | `False` | Add the source code of macros to the workflow information. It can hold [passwords, names and paths](industry.md#the-source-code-of-macros). |
| `math` | `"text"` | `"latex"` writes the formulas of a PDF as [LaTeX](formulas.md) where the reader is sure of them. |
| `location_markers` | `False` | Add page, slide or sheet comments to Markdown. Nested tables identify their parent cell. XLSX and XLSM sheets list hidden row and column ranges and the count of hidden worksheets. Hidden values stay out. Block positions are UTF-8 byte offsets. |
| `include_slide_notes` | `False` | Add speaker notes after each visible PowerPoint slide and comments from PPTX slides with author names when available. Notes and comments can contain private information. |
| `extract_images` | `False` | Give [the pictures of the document](ocr.md#pictures-without-ocr) as OCR would get them, with their places, and put a sign into the text where each one stands. For whole files, [`to_png()`](ocr.md#any-image-as-png) returns PNG bytes. |
| `readings` | `None` | Give back what you have read in the pictures of `extract_images`, as a dictionary from their ids to texts. [Each text stands where its picture does](ocr.md#pictures-without-ocr). |
| `image_references` | `False` | Request PDF image locations without exporting their pixels. |
| `estimate_ocr` | `False` | Estimate PDF OCR inputs without OCR or image extraction. |
| `ocr`, `force_ocr` | `None`, `False` | Choose an [OCR provider](ocr.md). With a recognizer, forcing OCR broadens selection within its scope. |
| `video` | `None` | Opt into [readings of embedded recordings](video.md) with a provider, `Video` settings or a callback. |
| `max_video_seconds`, `max_video_calls` | `None` (600 seconds), `32` | Per-document recording duration and call budgets. |
| `languages`, `timeout` | `"eng"`, `60` | Local Tesseract languages and timeout in seconds. |
| `context_pages` | `0` | Include up to four neighboring PDF pages on each side with a page OCR request. |
| `cache_dir`, `cache_ttl` | `None`, `None` | Enable local caching by setting a directory. Set expiry in seconds. The default has no expiry. |

To split saved Markdown with location markers, call `doctwill.split_table_text(text, max_size=4096, measure=len, split_text=split_prose)` with your own function `split_prose` that returns a list of strings for passages outside tables.

| Limit | Default | Applies to |
| --- | ---: | --- |
| `max_input_bytes` | 64 MiB | One input file |
| `max_output_bytes` | 128 MiB | Document text |
| `max_archive_bytes` | 512 MiB | Expanded archive data. Ordinary large workbooks unpack to several hundred MiB. Cells of an XLSX, XLSM or ODS file that hold nothing do not count. Neither do the pictures of an Office or OpenDocument file, up to four times the limit, unless OCR or `extract_images=True` reads them from a DOCX or PPTX file. The worst case of one file doubled from 256 MiB; set it lower for untrusted uploads |
| `max_entries` | 4,096 | Archive members in a batch, media placements and OCR readings, with a separate package default below. The files of a folder or a list do not count |
| `max_blocks` | 1,000,000 | Document blocks. Each row of a table is one |
| `max_cells` | 10,000,000 | Cells of tables. In a worksheet only those that hold something and show |
| `max_media_bytes` | 64 MiB | Media and image data |
| `max_pixels` | 32,000,000 | Decoded image or rendered PDF page, subject to format-specific limits |

A worksheet, CSV or TSV file that needs more than `max_blocks`, `max_cells` or `max_output_bytes` is read up to the last row that fits. So are texts, Markdown and JSON Lines, up to a line, and the records of a JSON file. An XLSX, XLSM or ODS file that unpacks to more than `max_archive_bytes` ends at a row too, and so does an ODS file with [more elements than one tree may have](ingestion.md#parts-that-would-take-too-much-memory). A warning names the first missing row, for example `Left out the rows of sheet Deliveries from row 700001 on: max_cells (10000000) is reached.` The metadata has `incomplete`, and `ingest()` and `convert_all()` report `partial`. The sheets, charts, text boxes and notes behind that row still get a part of the room. What finds none is named as well. In other formats, or when not even the first row fits, a limit raises `LimitError`. Pass larger values to read more, for example `Loader(max_blocks=3_000_000)`. `ingest()`, `convert()` and `convert_all()` take them as `limits={"max_blocks": 3_000_000}`, and the command line as `--max-blocks 3000000`. A million rows of five columns take about 1.3 GB of memory.

A document stands without a picture that breaks a limit. With `extract_images=True`, a picture beyond `max_pixels` or `max_media_bytes` is left out. Once all pictures together reach `max_media_bytes`, the rest are left out as well. The pictures that OCR or `extract_images=True` reads from a DOCX or PPTX file share the part of `max_archive_bytes` that the text leaves. A warning names what is missing, for example `Left out 2 pictures, larger than max_pixels (32000000) allows: slide 2, slide 4.` The metadata has `incomplete`. A file that is a picture itself still raises `LimitError`.

Pass byte limits as integers, for example `max_input_bytes=32 << 20`. Each limit applies to the operation named above. Overall process memory and time can exceed these individual budgets. A workbook takes up to 175 bytes of memory for each cell in `load()` and about 400 in `ingest()`, which gives every cell as a dictionary. Ten million cells took 1.2 GB and 3.9 GB, so lower `max_cells` for untrusted uploads. Complex PDF pages such as charts are read a second time to recover painted labels. That reading is left out, with a warning, when the object streams of the PDF would take more than 4 GiB of memory in it. Encrypted PDFs are not read a second time. A hostile PDF can still use much memory in the rest of the reading, and a process that runs out of memory stops without raising an error, so read untrusted PDFs in a process of their own with a memory cap. The typed reader has independent `WorkbookLimits` for sheets, rows, columns, cells, merges, annotations, value bytes, total bytes, media bytes and time. Pass them to `read_workbook(limits=...)`. A `WorkbookLimitError` names the exceeded limit and its allowed value.

## Streaming rows and records

`Loader.rows(path)` yields lists of strings for CSV or TSV, including the first row. For a PBIX report, [stream a visible model table](powerbi.md#stored-rows) with `Loader.rows(path, table="Orders")`. Power BI nulls are `None`. Use a CSV or TSV extension. CSV detects a comma, semicolon, tab or pipe unless you pass a delimiter. TSV uses tabs and keeps literal quotes. `Loader.records(path)` yields pairs of one-based physical line number and parsed value for JSON Lines, skipping blank lines. Use a `.jsonl` or `.ndjson` extension. An invalid record raises `DocumentError`, and the next call can continue with the following record. Both iterators require UTF-8 and support `close()`. They and `read_workbook` give the values as the file holds them, also [signs that no viewer shows](ingestion.md#files-without-text), which `load()` leaves out.

~~~python
from contextlib import closing
from doctwill import Loader

loader = Loader()
with closing(loader.rows("parts.csv")) as rows:
    for row in rows:
        print(row)
with closing(loader.records("events.jsonl")) as records:
    for number, value in records:
        print(number, value)
~~~

The CLI writes one JSON value per line with `doctwill parts.csv -f rows` or `doctwill events.jsonl -f records`. Each record has `line` and `value` fields.

For a CSV file with an unclosed quote, `rows()` can return the remaining lines in one quoted field. Use [document conversion](convert.md#what-goes-in) to inspect recovery warnings and the unfinished record as text.

## Selecting the XLS reader

The `xls_engine` option belongs to the typed `read_workbook` API. The document converter reads XLS in Rust and has no such option.

~~~python
from doctwill import read_workbook

with read_workbook("historical.xls", xls_engine="auto") as book:
    for sheet in book.sheets:
        for table in sheet.tables:
            for row in table.iter_rows():
                print(sheet.name, row.number, row.values)
~~~

- `auto` reads the workbooks of Excel 2 to Excel 2003 in this process and starts no other program. Formulas have the values that the file stores, and their text with `include_formulas=True`. Notes, hyperlinks, pictures, charts and hidden or very hidden sheets come out as they do for XLSX. A damaged workbook gives what is left of it, and `warnings` names what is missing. A reader limit, a password or a file without any readable sheet raises an error.
- `native` does the same. It stays for callers that name it.
- `libreoffice` converts the workbook with LibreOffice first, which you install separately. Use this to replay imports that depend on that conversion.

LibreOffice calculates many formulas anew, rounds numbers to fifteen digits, turns a text centered across cells into a merged range and writes chart sheets as worksheets. `auto` calculates nothing. A formula whose result the file leaves out is in `uncached_formulas`, as in XLSX.

The switch applies to BIFF input, including an XLS workbook named with an XLSX suffix. With `libreoffice` it also applies to every other file named `.xls`. Native reads hold the decoded workbook in memory and serve bounded batches from it. The reader enforces a cell budget on the expanded grid. A very sparse range can reach that limit even with fewer populated cells. The CSV and XLSX row paths remain incremental.

The native XLS reader can open supported workbooks protected with Excel’s built-in default password. For XLSX and XLSM, see the encrypted workbook limits below. If a workbook requires a password from you, supply an unlocked copy.

A label that is centered across the blank cells after it heads their columns as a merged cell does, in XLS, XLSX and Excel 2003 XML files. It creates no merged range and fills no blank data cells. Check the differences from a LibreOffice conversion before replacing stored typed results. Use the same loader version and options for replay.

### Files named .xls that are something else

Programs on the web name pages, XML and plain text `.xls`, because Excel opens them. `read_workbook` reads such a file by its content, as `load()` does, and starts no other program. `Workbook.format` tells what the file is:

| `format` | The file | What comes out |
| --- | --- | --- |
| `xml` | Excel 2003 XML | what an XLSX file gives: types, formulas, notes, hyperlinks, merged ranges, hidden sheets, rows and columns |
| `html` | a web page | one sheet with the tables of the page and the text between them |
| `eml` | a web archive (MHTML) | the same, with a sheet for each page that the workbook names |
| `csv`, `tsv`, `txt`, `md` | text in fields | what a CSV file gives |

The cells of a page get types as the fields of a CSV file do. Notes of Excel in the page come first, such as `x:num`, `x:str` and `mso-number-format`. A page does not say whether it writes `1,234.5` or `1.234,5`, but its other numbers can: beside `1.003.473`, the text `920.871` is the number 920871. If nothing on the page tells it, `1,234` is a number in a column that also has numbers below 1,000, and text in any other column. A column with codes such as `00123` stays text.

What the page hides is left out, and `warnings` counts it. Formulas and comments of pages are not read. Excel can save a workbook as a page that only names its sheets, with the sheets in a folder beside it. That page has no cells and raises an error.

Excel takes away the quotes around fields, so tab-separated text named `.xls` is read as `csv`, without them. A file named `.tsv` keeps them.

### Files of other spreadsheet programs

`load()`, `ingest()` and `read_workbook()` read three more formats, also when the file has the name `.xls`:

| `format` | The file | What comes out |
| --- | --- | --- |
| `slk` | SYLK (`.slk`, `.sylk`), one sheet as text | values with their number formats, formulas, notes, hidden rows and columns |
| `dif` | DIF (`.dif`), one table as text | values. The format has no number formats, so a date is what the program wrote |
| `gnumeric` | a Gnumeric workbook, packed or as plain XML | the same as from XLSX for values, number formats, merged ranges, notes, hyperlinks, hidden sheets, rows and columns |

A Gnumeric file holds no results of formulas. As everywhere, DocTwill calculates nothing: `read_workbook()` lists each formula in `uncached_formulas`, and `load()` writes `[no cached result]` and the formula. Save the workbook as XLSX in Gnumeric to get the numbers. Its charts, pictures and shapes are not read, and a warning counts them.

A file named `.txt` or `.csv` stays text, whatever it holds. Lotus 1-2-3 and dBase files raise an error. With `xls_engine="libreoffice"` LibreOffice converts those that are named `.xls`.

## Limits for Office and OpenDocument packages

The default ceiling for ZIP parts inside one Office or OpenDocument file is
100,000, matching the Office reader. Each slide can use several parts.
The 64 MiB input and 512 MiB expanded package limits still apply.
Archive members in a batch, media placements and OCR readings use the
separate `max_entries` default of 4,096.

An explicit Python `max_entries` or CLI `--max-entries` sets the limit for
both package parts and readings, even when set to 4,096. In Rust use
`limits.set_max_entries(n)` for the same effect. To limit only internal
parts, set `limits.max_package_entries = Some(n)`. Assigning a non-default
`limits.max_entries` directly still applies to packages unless you set a
separate package limit.

The document and typed workbook readers can open Standard AES-128 XLSX and XLSM files that use Excel’s built-in default password. Supply an unlocked copy for Agile encryption or other passwords. In document conversion, the decrypted ZIP and its expanded parts share `max_archive_bytes`. In `read_workbook()`, the encrypted file must fit both 64 MiB and `WorkbookLimits.max_total_bytes`. The decrypted ZIP counts toward `max_total_bytes` along with the expanded parts.

The [workbook guide](tables.md) explains the difference between stored and displayed values.

The reader can recover verifiable parts of a DOCX, PPTX, XLSX, XLSM, ODT, ODP or ODS package after some ZIP damage, subject to the same limits and visibility rules. When it rebuilds a package in memory, it sets `doc.metadata["package_recovered"]` and keeps the digest of the original bytes.

If a package member is cut, recovery can keep complete paragraphs, table rows or drawing shapes before the break. Worksheets can keep complete cells from an unfinished row.

If the checksum of the document body, a slide or the shared strings is wrong, its text is read up to the first fault in its markup, and a notice names the part, because words of it can be wrong. A part that hides text, rows or shapes is left out instead: the mark that hides them can be damaged too. So is a worksheet, whose numbers can be wrong without a sign. The other slides and sheets are read as always.

Even without a rebuild, check `doc.metadata.get("incomplete")` and `doc.warnings` for a damaged part. For a typed workbook, use `Workbook.incomplete` and `Workbook.warnings`.

## Reading many files

```python
from contextlib import closing
from doctwill import Loader

with closing(Loader().batch("inbox", workers=8, max_batch_bytes=256 << 20)) as batch:
    for item in batch:
        if item.error:
            print(item.path, item.error)
        else:
            print(item.path, len(item.document.content))
```

Use `Loader.batch_files(paths, ...)` for a list in its original order. `batch` walks a
directory in sorted depth-first order, or an archive in member order. The CLI
equivalent is `doctwill inbox -f batch --workers 8 --max-batch-bytes 268435456`.
Both go by the [names of the files](convert.md#what-goes-in): in a directory `batch` passes over
a file with an unknown extension, and in an archive such a member gives an error item.
`ingest` and `convert_all` try every file and tell its format by the content.
A folder or a list can hold any number of files: `max_entries` counts the
members of an archive only, as its listing comes from the data itself. The walk
does not follow links. A folder mounted inside itself gives one error item and
is not entered again.
The compatibility methods take `max_workers` and `max_batch_bytes`. In Rust pass
a worker count or `BatchOptions { workers: 8, max_batch_bytes: 256 << 20 }`.
Workers range from 1 through 64. The Python `Loader` methods and the CLI default to one worker. Each Python `BatchItem` has a path, duration in seconds and either a document or an error string.

A worker can begin another file while earlier results are still pending. The
default read-ahead budget is 256 MiB, half the default expanded archive limit.
It counts open inputs by size, the archive buffer and waiting results including
text, encoded media, tables, blocks and metadata. One input can run alone when
it exceeds the budget. The usual per-file limits still apply.

This is an admission budget. Output size is known only at completion, so the
files already running can overshoot it. No further input starts while over
budget. Allow additional memory for the parsers, allocator and results you
keep. Reduce workers to reduce simultaneous parser memory. Close the iterator
when you stop early, especially if you keep a reference after `break`. Closing
waits for workers to stop. A call into an external library or a custom OCR
callback may have to finish first.

Finish or close batches before `os.fork()` because a child can inherit locks
from other libraries and cannot use the parent's batch. Create a new reader
in the child. Advancing an inherited batch raises `RuntimeError`.

When OCR is on, read-ahead can cost money. At most `2 * workers` files can
be outstanding, including running and finished files. If you take one result
and close, at most `2 * workers + 1` files can have started. One file can
contain many pictures or pages and incur several requests. Use individual
calls for exact control over which files go to a paid provider.

If a Python OCR provider raises `KeyboardInterrupt`, `SystemExit`, `GeneratorExit`
or another exception outside `Exception`, the read stops and raises the original
exception. Run the consumer on the main Python thread to handle Ctrl-C.
Workers check with that thread while it waits for a result and continue
reading ahead while the caller processes the result. Calls already underway
can finish and may still be billed. Close the iterator when stopping early.

For `ingest` and `convert_all`, an iterable is advanced on the producer
thread. Pass a list of paths if your source is a thread-bound database
cursor. The input bytes and results of files already read stay subject to
the batch budget. Caller-supplied streams are read one at a time.
