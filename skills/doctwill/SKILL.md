---
name: doctwill
description: Read document files into Markdown, JSON or cited passages with the Python package doctwill. Covers PDF, Word, Excel (with formulas and VBA macros in words), PowerPoint, OpenDocument, RTF, DWG and DXF drawings, Power BI files, mail and web pages. Use it when a task needs the text or tables of a document, when documents go into a search index or a RAG pipeline, or when old .doc, .xls, .ppt or CAD files must be read without Office, LibreOffice, Java or CAD software.
license: MIT OR Apache-2.0
compatibility: CPython 3.10 or newer on Linux, macOS or Windows. Works offline. Scans and images need Tesseract or a vision model.
metadata:
  version: "0.6.0"
  homepage: https://www.doctwill.com
---

# Read documents with DocTwill

~~~sh
python -m pip install doctwill
~~~

No other program is needed. Nothing leaves the machine unless you choose a hosted model for OCR, video or audio.

## From a shell

The package brings the command `doctwill`; `uvx doctwill` runs it without an installation.

~~~sh
doctwill report.pdf                                # Markdown
doctwill plant.xlsm --explain                      # cited text, with formulas and macros in words
doctwill report.pdf -t json                        # also text, html, xml
doctwill inbox/ -o converted/                      # a Markdown file for each document
doctwill inbox/ -t passages -o passages.jsonl      # one passage with its source on each line
doctwill scan.pdf --ocr openai                     # pictures read by a model; the key is in OPENAI_API_KEY
~~~

Use `--explain` for a short reading of one file, with the source of each passage. It describes workbook formulas and
macros without running them. When the chosen output omits them, the command gives a count on standard error.

It ends with 0, with 1 if a file of many could not be read, and with 2 if nothing could be done. Notes stand on standard
error. `doctwill --help-all` lists every option.

## Choose the call

| You need | Call |
| --- | --- |
| The text of one file | `doctwill.convert(path)`: Markdown, a `str` |
| One file with citations and explanations | `doctwill.convert(path, to="explain")` |
| Another form of it | `to="json"`, `"xml"`, `"html"` or `"text"` |
| Passages for search or RAG | `doctwill.convert(path, to="chunks")`: a list of dictionaries |
| Every file of a folder, ZIP, TAR or list | `doctwill.convert_all(source, to=...)`: one item for each file, with its status |
| Text, blocks, tables, metadata and warnings as objects | `doctwill.load(path)` |

A path, `bytes` or an open binary file is accepted. The content decides how a file is read; the name only helps where the
content has no mark of its own.

## One file

~~~python
import doctwill

markdown = doctwill.convert("plant.xlsm")

doc = doctwill.load("plant.xlsm")
print(doc.content[:200])        # the same Markdown
print(len(doc.tables), doc.warnings)
~~~

## A folder

A damaged file does not stop the others. Always look at the status.

~~~python
import doctwill

for item in doctwill.convert_all("inbox"):
    if item.status != "ok":     # partial, needs_ocr, failed, ...
        print(item.path, item.status, item.warnings)
    text = item.output or ""
~~~

## Passages for a search index

~~~python
import doctwill

for chunk in doctwill.convert("plant.xlsm", to="chunks"):
    for part in chunk["embed"]:
        vector_text = part["text"]          # give this to the encoder
        around_the_hit = part["excerpt"]    # give this to the model after a hit
    whole_passage = chunk["text"]           # or the whole passage
    citation = chunk["cite"]                # "plant.xlsm, Stock, A4:F7"
~~~

- Do not split the passages again: a table keeps its column names, a slide its title, a clause its heading.
- Show `chunk["cite"]` with every answer. It names the page, slide, cells, rows or items.
- `size=1024` limits a passage to that many tokens; 4,096 is the default.

## Excel files

The Markdown shows the cells. What the formulas and the VBA macros do, in words, stands in the passages only:

~~~python
import doctwill

for chunk in doctwill.convert("plant.xlsm", to="chunks"):
    if chunk["kind"] == "program":
        print(chunk["cite"])
        print(chunk["text"])
~~~

Nothing is run. Hidden sheets, rows and columns are counted and not shown.

## Scans and pictures

OCR is off by default. A file that needs it says so (`needs_ocr`, or a `doctwill.IncompleteWarning`).
`ocr="tesseract"` uses a local Tesseract; a hosted or local vision model can be chosen instead:
https://github.com/DocTwill/doctwill/blob/main/docs/ocr.md

## Files from strangers

Read each in a process of its own with a time limit and a memory limit. `limits={"max_archive_bytes": 268435456}` caps
what an archive may unpack to.

## When something else fits better

- The exact layout of difficult PDF pages, with a layout model: Docling.
- Every word of a PDF with all page numbers and repeated headers: Apache Tika.
- What stands in a document inside another one, such as a workbook in a slide deck: Apache Tika.
- The bookmarks, the names of picture files and every address of a link, in the text itself: Apache Tika.
- What a macro does when it runs: DocTwill reads the code and runs nothing.

## More

- All formats and options: https://github.com/DocTwill/doctwill/blob/main/docs/convert.md
- Search indexes: https://github.com/DocTwill/doctwill/blob/main/docs/ingestion.md
- Power BI files: https://github.com/DocTwill/doctwill/blob/main/docs/powerbi.md
- How it compares with five other readers: https://www.doctwill.com/benchmark
