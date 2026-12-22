# Rules for three public benchmarks, written before the first run

Written on 22 December 2026, 21:34 Taipei time, before DocTwill or any other reader had read a single file of these benchmarks. The commit that
adds this page also holds the adapters. Later changes are in the history of this file, and
[the page of results](PUBLIC-BENCHMARKS.md) names each one.

DocTwill's makers wrote this page and the adapters. The benchmarks, their reference texts and their scorers are other
people's work and run unchanged.

## The benchmarks

| | opendataloader-bench | ParseBench 2 |
|---|---|---|
| Makers | [opendataloader-project](https://github.com/opendataloader-project/opendataloader-bench) | [LlamaIndex](https://github.com/run-llama/ParseBench) |
| Licence | Apache-2.0 | Apache-2.0, code and data |
| Files | 200 PDFs of one page | 4,317 cases on files of one page, PDFs but for a few JPEG pictures |
| Revision of the files | commit `7af1d8f4d0c09f51ea1a5c6ba5f66e993286d109` | data set v2.14, `861fc05269f23628d3089921c0274d719491f233` |
| Scorer | `src/evaluator.py` of the same commit, with the package versions of its `uv.lock` | package `parse-bench` 2.3.0, commit `09780b9130c55c89f9973491929803cdf09fee96`, with its `uv.lock` |
| What counts | the evaluator's four means over all 200 files: overall, reading order (NID), tables (TEDS), headings (MHS) | all six dimensions over all 13 subsets, and the package's own overall score, the plain mean of the six |

**Why v2.14.** The makers scored their public board on this data revision, so its rows and ours have the same reference
texts. Today they released v2.16, which corrects 54 table references and changes no file. The same saved outputs are
also scored on v2.16 (`b725f340eef5a8ccc5db2eb9164d0ac523350ce6`), and the page gives that result in one sentence.

No other total is formed. No dimension, subset or file is left out of a total, also where no reader here can score.

## The readers

The six readers and settings of our [timing run](../speed/README.md), each installed by its setup script from the same
pins:

| Reader | Call | OCR | Model |
|---|---|---|---|
| DocTwill 0.3.2, the wheel from PyPI | `load(path)`, default settings, one call for the text and the places | none | none |
| Apache Tika 3.3.1 | `AutoDetectParser`, `BodyContentHandler(-1)` | off | none |
| Xberg 1.5.5 | `extract(...)`, `output_format="markdown"` | off | none |
| MarkItDown 0.1.10 | `convert_local(path)`, plugins off | none | none |
| Docling 2.159.0 | standard PDF pipeline, accurate TableFormer | off | layout and table models |
| PyMuPDF4LLM 2.2 | `to_markdown(path, use_ocr=False)` | off | layout model |

Differences from the timing run:

- The machine is a shared one with 64 ARM cores. Several processes of a reader run side by side, and Docling uses 4
  threads in each, its own default. So no times are given.
- The network is not cut, because the machine lacks the tool for it. Model downloads are turned off.

## How each reader's output is handed over

**opendataloader-bench** takes a Markdown file per PDF. Every reader's text is saved as it comes. Tika writes plain
text, without marks for headings and tables.

**ParseBench 2** takes Markdown with tables as HTML, and for its layout dimension the place of each piece of text on
the page. The adapter ([parsebench2.py](parsebench2.py)) uses the package's own extension points and does only this:

- **Tables.** ParseBench sees only HTML tables. A Markdown table becomes HTML through the function that ParseBench has
  for MarkItDown, for DocTwill, Tika, Xberg and MarkItDown alike. Docling's document and PyMuPDF4LLM's pages go through
  ParseBench's own code for these two readers, which asks both for HTML tables.
- **Places.** DocTwill's `block_boxes`, the boxes of Xberg's elements, and those of Docling and PyMuPDF4LLM are handed
  over as fractions of the page as shown. For this Xberg runs with `result_format="element_based"` and PyMuPDF4LLM with
  `page_chunks=True, table_output="html"`. The text of Xberg stays the same. Text without a box has no place. Tika and
  MarkItDown give no boxes, so their layout score is 0.
- **Nothing is added.** DocTwill leaves running heads and page numbers out of its text and lists them in its metadata.
  ParseBench 2 wants them in the text. They are not put back, because `load(path)` alone is what is measured.

The adapters were tested on made-up PDFs only: a page with headings, a list, a plain and a merged table, the same page
cropped and turned by 90, 180 and 270 degrees, a form, a page that is only a picture, and a broken file.

## Failures

- A file has 300 seconds and 32 GiB, as in the timing run. An error, a crash or a passed limit is a failure.
- opendataloader-bench: a failure is an empty text and stays in the count.
- ParseBench 2: a failure has no result. The package then scores an empty page, and 0 on layout.
- The page gives the number of failures for each reader.

## One run

- Each reader reads each file once, and each benchmark is scored once.
- If an adapter turns out to be broken, the page says so. The repair applies to every reader alike, and the first
  score stays on the page.
- DocTwill is not changed for these benchmarks, and no option is chosen by a score.
- The results are published whatever they are.

## The makers' own rows

- **opendataloader-bench** publishes twelve tools with older versions and other settings than ours, among them Docling
  2.84.0 with OCR on. We show the rows as published and marked as theirs.
- **ParseBench 2** publishes no reader without OCR. Its rows for pypdf, PyMuPDF, MarkItDown and "LiteParse (no OCR)"
  belong to ParseBench 1, whose scores its makers call not comparable. We name some rows of the ParseBench 2 board as a
  scale, marked as theirs.
- **Control of the scorers.** The stored outputs of the makers' tools are scored again here. For opendataloader-bench
  this was done before this page was written: 11 of the 14 stored outputs give exactly the stored scores. Marker, MinerU
  and PyMuPDF4LLM differ by up to 0.006 overall, because their rows are older than the last change of the reference
  texts on 30 January 2026. For ParseBench 2 the published outputs of Granite Docling V2 500M are scored.

## Were the files new to DocTwill?

The SHA-256 of every file is compared with the lists of files that DocTwill was developed and measured with. The page
gives the number found. If there are any, it also gives all scores without them.

## Office Comprehension Benchmark (Microsoft)

Its rules follow on this page, before the first question is answered.
