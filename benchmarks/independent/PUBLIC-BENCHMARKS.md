# Three public benchmarks made by others

DocTwill and five other readers on three benchmarks that other people made: opendataloader-bench, ParseBench 2 and
Microsoft's Office Comprehension Benchmark. DocTwill is version 0.5.0 on the first two and 0.4.0 on the third, which
was not asked again. The first two are scored by their makers' own programs, unchanged. The third needs a language
model: its prompts and its formula are the makers', the model is an open one. The [rules](PUBLIC-BENCHMARKS-RULES.md)
and the adapters were committed before the first run, and each reader read each file once. DocTwill's makers did the
runs. The makers of the benchmarks had no part in them.

**What was known.** The scores of earlier versions on these benchmarks were known while 0.4.0 and 0.5.0 were made.
DocTwill's developers were not allowed to use a file of the benchmarks.

**OCR was off in every reader.** Docling and PyMuPDF4LLM use a layout model for PDFs. The other four use no model.

**Apache Tika has two outputs.** Markdown is its default, and "Tika" means that here. On the PDF benchmarks its plain
text stands beside it.

## Where DocTwill falls behind

- **Places on the page.** For layout ParseBench 2 gives DocTwill 55.7, Docling 80.7 and PyMuPDF4LLM 77.3. DocTwill gives
  no places for pictures, and it cuts text into smaller pieces than the reference.
- **Behind PyMuPDF4LLM on ParseBench 2**, 52.8 against 56.5. That is more than chance, and nearly all of it is layout.
- **Behind OpenDataLoader's hybrid mode on opendataloader-bench**, 0.884 against 0.907. That mode uses a model, and the
  gap is more than chance.
- **Underlined and struck-out text.** DocTwill marks neither. PyMuPDF4LLM marks most of it.
- **Tables in reports and filings.** On financial tables DocTwill is 9 points behind Docling and 4 behind PyMuPDF4LLM,
  on insurance filings 7 behind PyMuPDF4LLM. On 64 of the 1,576 table pages that can be read without OCR it writes no
  table (PyMuPDF4LLM: 31, Docling: 127), and on 77 only a part of the table (13 and 37).
- **Headings that look like the text.** On opendataloader-bench it misses 35 of the 193 headings, Docling 21 and
  PyMuPDF4LLM 25. 15 of the 35 are bold lines in the size of the text around them.
- **Questions on Excel files.** On Excel `load()` is behind Tika beyond the measuring error, 36.0 against 39.2 in
  Microsoft's benchmark. DocTwill leaves out hidden rows and sheets, and its text does not say so. That costs five
  questions. It also reads nothing of the 14 CSV files that are larger than 64 MiB, and on the CSV files `ingest()` is
  behind Xberg by more than chance.

## Where it stands level or ahead

- **opendataloader-bench:** 0.884 without a model. Docling (0.887) and PyMuPDF4LLM (0.866) use a layout model, and both
  differences may be chance. Of the makers' rows, Nutrient (0.885) is level. EdgeParse (0.837) and OpenDataLoader's
  local mode (0.831), which use no model either, are behind by more than chance.
- **ParseBench 2:** level with Docling (52.8 against 53.5, which may be chance), and the best of the six in text (60.0)
  and in forms (77.7), both by more than chance. 18 of the 600 form pages show
  [forms that DocTwill's developers had as well](#were-the-files-new-to-doctwill). Without them the lead in forms is 4.3
  points and not 4.4.
- **Microsoft's questions:** on Word and PowerPoint `load()` and Tika are level, with 75.0 and 46.0 each. `ingest()` has
  the highest score on Excel and on PowerPoint. But its leads over the next readers may be chance, and [no second
  judge](#office-comprehension-benchmark-microsoft) has graded all the answers, so we claim nothing from them.

## opendataloader-bench

200 one-page PDFs with reference texts, [made](https://github.com/opendataloader-project/opendataloader-bench) by the
people who make the reader OpenDataLoader. Values go from 0 to 1. The overall value is the mean over the documents of
the parts that a document has: reading order in 200, tables in 42, headings in 107.

| Reader | Model | Overall | 95% interval | DocTwill's lead | Reading order | Tables | Headings |
|---|---|---:|---:|---:|---:|---:|---:|
| Docling 2.159.0 | layout and table models | **0.887** | 0.868 to 0.905 | -0.003 (-0.019 to +0.012) | 0.902 | **0.879** | **0.836** |
| DocTwill 0.5.0 | none | 0.884 | 0.862 to 0.905 |  | **0.920** | 0.828 | 0.813 |
| PyMuPDF4LLM 2.2 | layout model | 0.866 | 0.845 to 0.886 | +0.018 (-0.001 to +0.036) | 0.906 | 0.773 | 0.782 |
| Xberg 1.5.5 | none | 0.750 | 0.717 to 0.781 | +0.134 (+0.104 to +0.166) | 0.897 | 0.396 | 0.465 |
| MarkItDown 0.1.10 | none | 0.589 | 0.552 to 0.625 | +0.296 (+0.259 to +0.333) | 0.844 | 0.273 | 0.000 |
| Apache Tika 4.3.0, plain text | none | 0.577 | 0.541 to 0.612 | +0.308 (+0.272 to +0.344) | 0.868 | 0.000 | 0.000 |
| Apache Tika 4.3.0 | none | 0.573 | 0.537 to 0.608 | +0.312 (+0.275 to +0.348) | 0.861 | 0.000 | 0.000 |

Bold marks the best value of a column. No reader failed on a file.

- **DocTwill, Docling and PyMuPDF4LLM cannot be told apart** in the overall value. Both differences may be chance.
- **Reading order** is the only part in which DocTwill leads all five others by more than chance: 0.920, then
  PyMuPDF4LLM with 0.906, Docling with 0.902 and Xberg with 0.897.
- **Tables rest on 42 documents.** DocTwill's 0.828 is the best value of a reader without a model. The differences to
  Docling (0.879) and PyMuPDF4LLM (0.773) may be chance.
- **Headings.** Of the 193 DocTwill finds 158, Docling 172, PyMuPDF4LLM 168 and Xberg 91. Of the 35 that DocTwill
  misses, 15 are bold lines in the size of the text, 8 are neither larger nor bold, and 6 stand only in pictures.
- **Tika marks no table and no heading** in these 200 PDFs, not in its Markdown either. MarkItDown marks no headings in
  PDFs. Both get 0 there.
- **A table or heading where the reference has none costs nothing** in this benchmark. Of the 158 documents without a
  table, MarkItDown writes one in 20, Docling in 10, PyMuPDF4LLM in 9, Xberg in 6, DocTwill in 3 and Tika in none.

**Where DocTwill is far behind.** Tables, by more than 0.3 on three documents: one with a single column (`149`) and one
with an empty second column (`165`), both of which DocTwill writes as running text, and one whose header row stands
outside the lines (`182`). Reading order, by more than 0.3 on two (`113`, `114`): tables of contents, in which DocTwill
leaves out the rows of dots that the reference keeps. Headings: in six of the 107 documents it marks none (Docling in 2,
PyMuPDF4LLM in 4).

### The makers' own rows

The benchmark's repository publishes twelve tools, with older versions, other settings and partly with OCR. The values
are the makers' own. Scored again here, the stored outputs give the same, but for Marker (0.867), MinerU (0.835) and
PyMuPDF4LLM (0.735): the reference texts have changed since these three were scored.

| Tool and version (makers' values) | Overall | Reading order | Tables | Headings |
|---|---:|---:|---:|---:|
| OpenDataLoader 2.2.1, hybrid mode (with a model) | 0.907 | 0.934 | 0.928 | 0.821 |
| Nutrient 1.0.1 (reads the text layer, no OCR) | 0.885 | 0.925 | 0.708 | 0.819 |
| Docling 2.84.0 | 0.882 | 0.898 | 0.887 | 0.824 |
| Marker 1.10.1 | 0.861 | 0.890 | 0.808 | 0.796 |
| Unstructured 0.17.2, hi_res | 0.841 | 0.904 | 0.588 | 0.749 |
| EdgeParse 0.3.0 (no model) | 0.837 | 0.894 | 0.717 | 0.706 |
| MinerU 2.7.0 | 0.831 | 0.857 | 0.873 | 0.743 |
| OpenDataLoader 2.2.1, local mode (rules, no model) | 0.831 | 0.902 | 0.489 | 0.739 |
| PyMuPDF4LLM 0.2.0 | 0.732 | 0.885 | 0.401 | 0.412 |
| Unstructured 0.17.2 | 0.686 | 0.882 | 0.000 | 0.388 |
| MarkItDown 0.1.5 | 0.589 | 0.844 | 0.273 | 0.000 |
| LiteParse 1.2.1 | 0.576 | 0.866 | 0.000 | 0.000 |

What is said here about models comes from the makers' own pages
([OpenDataLoader](https://github.com/opendataloader-project/opendataloader-pdf),
[EdgeParse](https://github.com/raphaelmansuy/edgeparse),
[Nutrient](https://www.nutrient.io/blog/pdf-extraction-benchmark-opendataloader-bench/)).

## ParseBench 2

4,317 cases by [LlamaIndex](https://github.com/run-llama/ParseBench) on one-page files, scored by rules, without a
language model. Values go from 0 to 100. The overall value is the package's own: the plain mean of six dimensions.

| Reader | Model | Overall | 95% interval | DocTwill's lead | Text | Formatting | Tables | Charts | Layout | Forms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| PyMuPDF4LLM 2.2 | layout model | **56.5** | 55.2 to 57.7 | -3.7 (-4.5 to -2.9) | 56.4 | **70.7** | **60.3** | **1.3** | 77.3 | 73.0 |
| Docling 2.159.0 | layout and table models | 53.5 | 52.2 to 54.7 | -0.7 (-1.5 to +0.1) | 52.6 | 61.1 | 53.9 | 0.8 | **80.7** | 71.8 |
| DocTwill 0.5.0 | none | 52.8 | 51.5 to 54.1 |  | **60.0** | 63.6 | 58.6 | 1.1 | 55.7 | **77.7** |
| Xberg 1.5.5 | none | 44.0 | 42.6 to 45.2 | +8.8 (+8.0 to +9.8) | 55.4 | 61.8 | 27.1 | 0.6 | 45.6 | 73.3 |
| MarkItDown 0.1.10 | none | 32.6 | 31.5 to 33.6 | +20.2 (+19.4 to +21.1) | 54.0 | 56.9 | 11.7 | 0.4 | 0.0 | 72.5 |
| Apache Tika 4.3.0, plain text | none | 29.7 | 28.8 to 30.7 | +23.1 (+22.2 to +23.8) | 53.6 | 57.1 | 0.1 | 0.0 | 0.0 | 67.5 |
| Apache Tika 4.3.0 | none | 29.6 | 28.6 to 30.6 | +23.2 (+22.4 to +24.0) | 53.0 | 56.4 | 1.4 | 0.0 | 0.0 | 66.7 |

Bold marks the best value of a column.

- **Charts are near 0 for every reader here.** The values of a chart are drawn, and mostly not in the file as text. To
  read them, a reader needs a model that looks at the picture, and none of the six has one. The models of Docling and
  PyMuPDF4LLM only find where a chart stands. DocTwill is above 0 on 16 of the 568 pages. The best of them print the
  numbers in a table beside the chart.
- **Layout is 0 for Tika and MarkItDown** because they give no places on the page.
- **One page in fourteen needs OCR.** 215 of the 4,296 PDFs have no text layer (fewer than 20 characters), among them
  94 of the 508 text pages and 101 of the 149 pages with complex table headers. Every reader here gets 0 on all but two
  of them. On 84 more the fonts do not say which letters they draw, among them 53 of the 319 financial tables. 71 of
  these are table pages, and every reader gets 0 on each of them.
- **Text and forms.** DocTwill has the best value of the six in both, by more than chance: 3.5 points more than
  PyMuPDF4LLM in text and 4.4 more than Xberg in forms. The other five lie within 4 points of each other in text and
  within 7 in forms.
- **DocTwill's lead over Xberg (8.8) comes mostly from tables.** They alone give 5.2 of it.
- **Tables differ by kind.** On dense tables DocTwill (66.9) is level with PyMuPDF4LLM and far ahead of Docling (38.2).
  On financial tables it is behind both by more than chance, and on insurance filings behind PyMuPDF4LLM. The 6 points
  to Docling there may be chance.

Scores of all 13 subsets, the best value of each row in bold:

| Dimension | Subset | Weight | Cases | PyMuPDF4LLM | Docling | DocTwill | Xberg | MarkItDown | Tika, plain text | Tika |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| text | text | 1 | 508 | 56.4 | 52.6 | **60.0** | 55.4 | 54.0 | 53.6 | 53.0 |
| formatting | text | 0.75 | 508 | 65.8 | 63.1 | **66.4** | 64.4 | 59.3 | 59.6 | 58.6 |
| formatting | headings | 0.125 | 100 | **94.8** | 94.2 | 93.5 | 91.6 | 82.5 | 82.5 | 82.5 |
| formatting | strikeout | 0.0625 | 128 | **79.9** | 11.9 | 13.8 | 13.3 | 14.1 | 14.1 | 14.1 |
| formatting | underline | 0.0625 | 125 | **71.7** | 20.0 | 20.0 | 20.0 | 20.0 | 20.0 | 20.0 |
| tables | tables | 0.5 | 500 | **69.1** | 61.9 | 68.0 | 34.9 | 13.2 | 0.2 | 0.2 |
| tables | complex table headers | 0.125 | 149 | **15.2** | 15.1 | 14.8 | 3.8 | 2.2 | 0.0 | 0.0 |
| tables | financial tables | 0.125 | 319 | 58.2 | **63.4** | 54.2 | 15.7 | 11.4 | 0.0 | 0.0 |
| tables | insurance filing tables | 0.125 | 412 | **68.0** | 66.7 | 60.8 | 33.0 | 16.9 | 0.0 | 0.0 |
| tables | dense tables | 0.125 | 373 | 64.1 | 38.2 | **66.9** | 24.7 | 9.8 | 0.0 | 10.2 |
| charts | charts | 1 | 568 | **1.3** | 0.8 | 1.1 | 0.6 | 0.4 | 0.0 | 0.0 |
| layout | layout | 1 | 535 | 77.3 | **80.7** | 55.7 | 45.6 | 0.0 | 0.0 | 0.0 |
| forms | forms | 0.875 | 500 | 70.9 | 69.2 | **75.5** | 71.2 | 70.4 | 64.3 | 63.4 |
| forms | fillable forms | 0.125 | 100 | 87.8 | 90.4 | **93.6** | 88.2 | 87.2 | 89.9 | 89.8 |

### Where the points go

**Tables.** The points that each reader loses in the tables dimension, with the number of pages in brackets. Each of the
1,753 pages stands in one row at most. The kinds of fault are ours, counted by [public_faults.py](public_faults.py).

| Kind of fault | DocTwill | Xberg | Docling | PyMuPDF4LLM |
|---|---:|---:|---:|---:|
| Page without a text layer | 9.0 (106) | 9.0 (106) | 9.0 (106) | 9.0 (106) |
| Letters that the file does not name | 3.4 (71) | 3.4 (71) | 3.4 (71) | 3.4 (71) |
| No table written | 3.2 (64) | 17.8 (308) | 7.3 (127) | 1.8 (31) |
| Part of the table written as text | 4.0 (77) | 15.5 (338) | 1.8 (37) | 0.7 (13) |
| Rows joined | 3.7 (61) | 2.3 (40) | 9.3 (186) | 4.4 (82) |
| Another fault, under half of the points | 12.6 (285) | 20.5 (418) | 10.4 (231) | 14.7 (319) |
| Small faults, half of the points or more | 5.6 (592) | 4.4 (353) | 4.9 (600) | 5.8 (713) |
| Points left | 58.6 | 27.1 | 53.9 | 60.3 |

- *No table written:* the words are there, as running text or with one figure on each line. In
  `SERFF_TX_random_pages 1_page1139` it is a list of 16 ages and discounts in two columns without lines (Docling and
  PyMuPDF4LLM 100, Xberg 0), in `dense_table_226` a table of 75 rows and 20 columns (PyMuPDF4LLM 99, Xberg 81,
  Docling 0).
- *Part of the table as text:* in `285fac5b4f5be190_p11` three tables stand below each other. DocTwill makes one of the
  first two, and the rows of the third are running text (Docling 100, Xberg 80, PyMuPDF4LLM 50).
- *Rows joined:* in `1ef5f63cfda43c56_p17` lines separate only the columns, and all 31 rows below the head become one
  (Docling and PyMuPDF4LLM 95, Xberg 0). Columns can be joined in the same way: in `spar-2026-08-19_page1` the six
  fields of each row stand in one cell (Docling and PyMuPDF4LLM 100, Xberg 0).

DocTwill scores 0 on each of these five pages. The first two kinds cost it 7.2 points, Docling 9.1 and PyMuPDF4LLM 2.5.
Where both write the whole table, they are close: DocTwill has 72 and PyMuPDF4LLM 71 on 1,410 pages, and DocTwill has 72
and Docling 69 on 1,298 pages.

**Text.** DocTwill leaves running heads, running feet and page numbers out of the text and lists them in its metadata.
ParseBench 2 wants them in the text. On the 36 pages where DocTwill left some out, it scores 73.9 and PyMuPDF4LLM 75.7.
On the other 378 pages with a text layer it scores 73.0 and PyMuPDF4LLM 68.1. Faults that remain:

- *Columns read across:* an index in two columns that run into each other (`text_simple__caldera`: 0, Tika 95), and a
  contents page with eight columns at different heights (`text_multicolumns__tableOfContent8col`: 5, Tika 45, its plain
  text 60).
- *Nothing at all:* a damaged file from which DocTwill and PyMuPDF4LLM get no text (`text_multicolumns__2col`). Docling
  fails on it. Xberg, Tika and MarkItDown read it.

**Layout.** DocTwill gives no places for pictures, and pictures are 16 of the 100 points. It also cuts text into smaller
pieces than the reference. 20 of the 100 points go to text blocks in the wrong size, or in a place where it gives none.

**Formatting.** DocTwill writes headings, bold and italic, and no mark for underlined or struck-out text. The 13.8 and
20.0 there are what a reader gets that marks nothing. Tika gets 14.1 and 20.0.

**Forms.** DocTwill has the highest score. Still, 1,908 entries of the forms are missing in its text (Docling 2,325,
PyMuPDF4LLM 1,196). It writes 277 ticked boxes without the tick (Docling 242, PyMuPDF4LLM 613), and 80 boxes in the
wrong state (Docling 305, PyMuPDF4LLM 227).

### The makers' own board

The [board](https://github.com/run-llama/ParseBench/blob/09780b9130c55c89f9973491929803cdf09fee96/leaderboard-v2.csv)
has 69 systems, from 43.0 to 92.4. **All of them use OCR or a model that sees the page, and none is a reader like the
six here.** They are shown as a scale, with the makers' values. DocTwill's 52.8 would stand above only the last three.

| System (makers' values) | Overall | Text | Formatting | Tables | Charts | Layout | Forms |
|---|---:|---:|---:|---:|---:|---:|---:|
| LlamaParse (Agentic Plus), the first row | 92.4 | 90.9 | 94.5 | 94.9 | 94.0 | 91.1 | 89.2 |
| Azure Document Intelligence (layout) | 67.1 | 80.1 | 77.8 | 77.6 | 1.5 | 82.5 | 83.2 |
| AWS Textract | 66.3 | 73.8 | 76.8 | 80.9 | 3.2 | 83.2 | 80.0 |
| Granite Docling V2 500M | 63.0 | 71.3 | 77.4 | 67.7 | 1.3 | 80.1 | 80.2 |
| Google Cloud Document AI (layout) | 57.1 | 68.3 | 79.8 | 89.7 | 18.8 | 1.9 | 84.5 |
| jina-ocr-v1 | 49.2 | 75.2 | 79.9 | 55.0 | 8.7 | 0.0 | 76.5 |
| gemma-4-E4B-it, the last row | 43.0 | 65.2 | 70.6 | 30.8 | 5.4 | 22.7 | 63.5 |

As a control, the makers' own program scored the published outputs of Granite Docling V2 500M again on our machine. It
gives 62.99 and the same six values as the board.

## Office Comprehension Benchmark (Microsoft)

Microsoft's [benchmark](https://github.com/microsoft/OfficeComprehensionBench) asks questions about Word, Excel and
PowerPoint files. A language model answers from the text that a reader has made of the file, and a second call judges
each claim that a right answer has to make. The score is the mean share of claims met, from 0 to 100.

**This compares readers, not models.** Qwen3.8 Flash Next, an open model on our own server, answers and judges for every
reader alike. Microsoft uses other models and has more of the files, so no value here can stand beside theirs.

DocTwill has two rows, and so two chances at the highest score. `load()` gives the text of a file, `ingest()` the
passages for a search index. PyMuPDF4LLM reads no Office files. No reader uses a model for them.

No second judge has graded all these answers. So no value is in bold, and under our own rules we claim no advantage from
DocTwill's leads.

### Word

349 questions with 442 claims on 65 files.

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead |
|---|---:|---:|---:|---:|
| Apache Tika 4.3.0 | 75.0 | 66.1 to 83.1 | -0.1 (-2.5 to +2.7) | -2.2 (-5.6 to +1.2) |
| DocTwill 0.4.0, `load()` | 75.0 | 65.9 to 82.9 |  | -2.1 (-4.7 to +0.3) |
| Xberg 1.5.5 | 73.5 | 63.7 to 82.0 | +1.5 (-1.3 to +4.5) | -0.6 (-4.0 to +3.0) |
| DocTwill 0.4.0, `ingest()` | 72.9 | 63.2 to 81.4 | +2.1 (-0.3 to +4.7) |  |
| MarkItDown 0.1.10 | 67.6 | 56.4 to 77.7 | +7.3 (+3.5 to +12.0) | +5.2 (+1.4 to +9.9) |
| Docling 2.159.0 | 64.0 | 52.4 to 74.5 | +10.9 (+6.5 to +15.9) | +8.8 (+4.7 to +13.6) |

Highest score: Tika and DocTwill's `load()`, with 75.0 each. The gaps between `load()`, Tika, Xberg and `ingest()` may
be chance.

- **Plain text and tables hardly tell the readers apart.** On these 193 questions they score from 95.2 (Docling) to 99.0
  (`load()`, Tika and Xberg). The other 156 ask for details such as fonts, links, footers and comments. There Tika has
  45.5, `load()` 45.2, Xberg 42.0, and Docling, the last, 25.5.
- **Footers, headers and comments give `load()` its lead over Xberg.** Only DocTwill and Tika write headers and footers,
  and only DocTwill writes the names of those who comment. All six texts say where a link leads, and each gets all the
  points on the 17 questions about links. A part of the lead [is luck](#how-much-of-this-is-the-model).
- **`ingest()`'s passages hold no facts on the file**, such as author and date. That alone costs it 2.9 points against
  `load()`.
- **Nobody gets a point on 64 questions.** About half of them ask for fonts, colours and highlights.
- Four texts were too long and were cut, the same four for every reader.

### Excel

277 questions with 499 claims on 113 files.

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| DocTwill 0.4.0, `ingest()` | 39.5 | 29.7 to 49.1 | -3.6 (-8.6 to +1.1) |  | 45 | 15 |
| Apache Tika 4.3.0 | 39.2 | 30.1 to 48.2 | -3.3 (-6.4 to -0.4) | +0.3 (-4.7 to +5.5) | 58 | 1 |
| Xberg 1.5.5 | 39.1 | 29.8 to 48.8 | -3.2 (-7.7 to +0.7) | +0.4 (-6.0 to +6.5) | 59 | 1 |
| MarkItDown 0.1.10 | 37.1 | 27.4 to 46.9 | -1.1 (-6.2 to +3.5) | +2.5 (-4.7 to +9.4) | 47 | 13 |
| DocTwill 0.4.0, `load()` | 36.0 | 27.6 to 44.5 |  | +3.6 (-1.1 to +8.6) | 45 | 15 |
| Docling 2.159.0 | 34.6 | 25.8 to 43.8 | +1.3 (-4.0 to +6.0) | +4.9 (-1.8 to +11.3) | 30 | 31 |

Highest score: DocTwill's `ingest()` (39.5). Its leads may be chance. `load()` is behind Tika by more than chance, and
its other differences may be chance.

"Texts cut" counts the files whose text was longer than 100,000 tokens and was cut there. "No text" counts the files
from which a reader gave nothing. Their questions count as wrong.

Workbooks and CSV files are different tasks, so each kind also has a table of its own. The 51 workbooks, with 207
questions:

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| DocTwill 0.4.0, `ingest()` | 48.4 | 35.6 to 61.4 | -6.0 (-12.5 to -0.2) |  | 4 | 0 |
| Apache Tika 4.3.0 | 45.6 | 33.5 to 58.5 | -3.2 (-6.6 to -0.1) | +2.8 (-3.0 to +9.1) | 4 | 0 |
| Xberg 1.5.5 | 45.2 | 32.7 to 59.1 | -2.8 (-8.5 to +2.2) | +3.2 (-4.9 to +11.0) | 4 | 1 |
| MarkItDown 0.1.10 | 43.9 | 31.1 to 58.4 | -1.5 (-7.9 to +4.3) | +4.5 (-4.6 to +13.4) | 4 | 0 |
| Docling 2.159.0 | 43.2 | 31.5 to 57.2 | -0.8 (-7.6 to +5.1) | +5.2 (-3.6 to +13.3) | 4 | 0 |
| DocTwill 0.4.0, `load()` | 42.4 | 31.2 to 55.0 |  | +6.0 (+0.2 to +12.5) | 4 | 0 |

Highest score: DocTwill's `ingest()` (48.4). Its leads over the other four readers may be chance. `load()` is behind
Tika by more than chance.

The 62 CSV files, with 70 questions:

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| Xberg 1.5.5 | 21.2 | 12.9 to 30.6 | -4.3 (-11.0 to +1.4) | -7.9 (-14.9 to -2.0) | 55 | 0 |
| Apache Tika 4.3.0 | 20.5 | 12.3 to 29.4 | -3.6 (-10.6 to +3.0) | -7.1 (-14.5 to 0.0) | 54 | 1 |
| DocTwill 0.4.0, `load()` | 16.9 | 9.9 to 25.0 |  | -3.6 (-7.6 to -0.7) | 41 | 15 |
| MarkItDown 0.1.10 | 16.9 | 9.6 to 25.1 | +0.0 (-6.8 to +6.6) | -3.6 (-10.6 to +3.3) | 43 | 13 |
| DocTwill 0.4.0, `ingest()` | 13.3 | 6.8 to 20.8 | +3.6 (+0.7 to +7.6) |  | 41 | 15 |
| Docling 2.159.0 | 9.3 | 3.5 to 16.4 | +7.6 (+2.0 to +13.7) | +4.0 (-2.3 to +10.4) | 26 | 31 |

Highest score: Xberg (21.2). `ingest()` is behind Xberg by more than chance. Its gap to Tika may be chance, and so may
`load()`'s gaps to both.

- **Nobody gets a point on 119 of the 277 questions.** Many ask for pictures, colours, charts or a forecast, or for a
  sum over more rows than the model can read. One workbook has 25 questions, and its first sheet alone fills the 100,000
  tokens. That is so for every reader, and 24 of the 25 get no point.
- **Only `ingest()` writes formulas, named ranges and the rules behind colours**, and an overview of all sheets first.
  On 11 questions no other text holds the answer, as on "What formula is used to calculate the due date for invoice
  INV2?"
- **CSV files test a reader's limits.** On 34 of the 70 questions the right answer is that the file cannot tell.
  DocTwill reads nothing of 14 files, because they are larger than its default limit of 64 MiB. Docling reads nothing of
  30 files, because its default limit is a million cells in a table. MarkItDown stops on 12 at a letter that it cannot
  decode. One more file holds only line breaks.

### PowerPoint

137 questions with 177 claims on 33 files.

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead |
|---|---:|---:|---:|---:|
| DocTwill 0.4.0, `ingest()` | 47.7 | 37.7 to 58.6 | -1.7 (-8.3 to +4.4) |  |
| Apache Tika 4.3.0 | 46.0 | 36.6 to 56.8 | +0.0 (-5.4 to +5.4) | +1.7 (-3.8 to +7.3) |
| DocTwill 0.4.0, `load()` | 46.0 | 37.0 to 55.8 |  | +1.7 (-4.4 to +8.3) |
| MarkItDown 0.1.10 | 44.5 | 35.3 to 54.5 | +1.5 (-5.5 to +8.0) | +3.2 (-2.0 to +9.0) |
| Xberg 1.5.5 | 41.6 | 30.6 to 54.0 | +4.4 (-2.0 to +10.3) | +6.1 (+0.0 to +12.4) |
| Docling 2.159.0 | 35.8 | 26.3 to 46.8 | +10.2 (+4.7 to +14.8) | +11.9 (+6.4 to +17.6) |

Highest score: DocTwill's `ingest()` (47.7). Only Docling is behind DocTwill by more than chance.

- **Nobody gets a point on 55 of the 137 questions.** Most of these ask for what is only drawn: pictures, arrows,
  colours, handwriting. One deck with four questions is 21 pictures of slides. No reader finds a word on them, and
  DocTwill gives no text at all.
- Tika's text of one deck was cut.

### Where DocTwill loses

- **Hidden rows and sheets.** DocTwill leaves out what Excel hides. In one workbook (`4b1734a4….xlsx`) a filter hides
  1,365 of 1,370 rows. The other four readers write them all. DocTwill writes five, and its text does not say that rows
  are missing. Only `metadata["hidden_content"]` does. The model took the list for cut off, and four questions were
  lost, such as "Which entity has the DBA name 'Synergy Academy For Success'?" A fifth lost question asks for a hidden
  sheet of another workbook. On the 45 workbooks that hide nothing, `load()` scores 49.5, Xberg 50.0, Tika 53.1 and
  `ingest()` 58.9.
- **Large CSV files.** 14 of the 62 are larger than 64 MiB, DocTwill's default limit for a file, and it reads nothing of
  them. Xberg and Tika read them all, and each gets 3.5 points on the 16 questions about them.
- **Footnotes counted from 2.** Six questions on four Word files use the numbers that the file has inside, and there the
  first note is number 2. Word prints 1, and so does DocTwill. It gets 0 on all six, as do Tika, Xberg and Docling.
  MarkItDown gets two of them.
- **Headers and footers without a label.** `load()` writes them as lines like any other. The model took the footer
  "Private" for a part of the text (`13349f8d….docx`). Page numbers are missing, so one footer reads "Page of 22".
- **Slides without their number.** 52 questions name a slide by its number. MarkItDown writes it on every slide, Tika
  only where the slide itself shows it. `ingest()` names the slides of a passage, often several together, and `load()`
  writes none. On these questions `load()` has 33.7, `ingest()` and Tika 32.7 and MarkItDown 36.5. On the other 85
  `load()` has 53.5, `ingest()` 56.9, Tika 54.1 and MarkItDown 49.4.
- **Speaker notes.** They are in `ingest()`'s text and not in `load()`'s, which lost two questions by that.

### How much of this is the model?

A good part, so small gaps say little about the readers.

- **Against DocTwill:** on 16 workbook questions Xberg scores more than `load()`. On 10 of them both texts hold what the
  answer needs. In `Bikes_1.xlsx` both have the same ten rows. Asked which item to invest in, the model says from
  Xberg's text that Tires and Tubes have the highest sales (63,700). From `load()`'s text it says Locks (29,800).
- **For DocTwill:** two questions on one Word file ask for the styles of two headings. The texts of Tika, Xberg,
  MarkItDown and `load()` all mark both headings with the right level. Only from DocTwill's texts did the model tell a
  style: from `load()`'s one of the two, and from `ingest()`'s both.
- **The judge, too.** Asked for a player's assists, the model says "0.4" from all six texts, and the judge accepts only
  the answer from `ingest()`. Asked for currency codes, it says from five texts that there is no such column. The judge
  accepts that three times and refuses it for both of DocTwill's.

### How the questions were asked

- **763 of the 898 public questions**, with 1,118 claims on 211 files. 108 need a file that Microsoft converts with a
  service of Adobe, and 27 have a file that is no longer to be had. 29 of the 211 files came from the Internet Archive,
  in copies older than the benchmark's data.
- **The prompts are Microsoft's own**, word for word. They say for every reader that the text comes from Apache Tika,
  and explain the marks that Tika's text has. That can only help Tika. Nothing tells the model which reader made a text.
- **An answer has at most 2,048 tokens**, as in Microsoft's program. 63 of the 4,482 answers stopped there: Tika 15,
  Xberg 13, MarkItDown 12, `load()` 9, `ingest()` 8 and Docling 6. They were judged as they stood.
- **A reader that gave no text got no answer**, and its questions count as wrong. Of the deck of pictures the other four
  readers give marks or names of pictures and nothing else. There the model was asked, and it got nothing right.
- **Not asked:** the Domain track. Only 49 of its questions have their file, on 15 files. That was decided before the
  first score.

### Can the judge be trusted?

The judge is the open model that also answers, so it was tested four times.

1. **Before the first question**, on 100 claims drawn by lot. It accepted all 100 right answers, none of the 100 in
   which the fact that decides was changed, and none of the 100 answers to another question. We wrote these answers
   ourselves ([office_judge_test.jsonl](office_judge_test.jsonl)), and they are clear cases.
2. **On 150 real verdicts**, drawn by lot over readers and formats on 23 December, before DocTwill 0.4.0 and Tika 4.3.0
   were asked. Claude Opus 5.6, the model that also wrote the adapter, read question, claim and answer without the
   reader's name and without the verdict, and decided. It differs from the judge on 2 of the 150, or 1.3 in 100. The
   judge had accepted both answers.
3. **On 100 more**, after DocTwill 0.4.0 was asked: 50 on DocTwill's answers and 50 on the other readers', mixed and
   read in the same way. Claude Opus 5.6 differs from the judge on 4 of the 100. The judge had refused three answers
   that Claude accepts, two of them from `load()`'s text and one from Docling's, and accepted one from Xberg's that
   Claude refuses.
4. **On 50 more**, all on answers from Tika 4.3.0's text, read in the same way. Claude Opus 5.6 differs from the judge
   on none.

7 of the 6,554 verdicts could not be read and count as not met: two each for `load()` and MarkItDown, and one each for
`ingest()`, Xberg and Docling. One of them says "true", for Docling. It would add 0.2 to Docling's score in Excel.

## How the runs were made

- **One reading, one scoring.** Each reader read each file once with its default limits: Xberg, MarkItDown, Docling
  and PyMuPDF4LLM on 22 December 2026, DocTwill 0.4.0 on 23 December, after its release, Tika 4.3.0 on 24 December and
  DocTwill 0.5.0 on 25 December, also after its release, when the scores of the others were known. Neither a setting
  nor the way a reader's output is handed over was changed after a score.
- **0.5.0 scores exactly as 0.4.0 did.** It read the two PDF benchmarks alone. First 0.4.0 went through the same steps
  on the same machine, and every published value came out again. Then 0.5.0 gave the same output on 4,488 of the 4,517
  pages. On the other 29, all of them pages for underlined or struck-out text, it leaves out tables without a word in
  them. No score changed, so all that this page says of single pages and of kinds of faults holds for 0.5.0.
- **A request that was sent before keeps its answer**, in Microsoft's benchmark, if its words are the same to the
  letter: 276 of DocTwill's 1,484 requests. Another 1,063 were asked ahead, with the texts of two builds before the
  release. They read the Office files for this, and no PDF. Nobody looked at an answer before the wheel of the release
  had given the same request. All 762 requests of Tika 4.3.0 were asked anew.
- **The server stayed the same.** 40 requests, drawn by lot, were sent again before the first request of DocTwill 0.4.0
  and again before the first one of Tika 4.3.0. All 40 got the same answer to the letter, both times.
- **The chain gives the same again.** An earlier version of DocTwill went through all of it twice, on two days. All its
  texts and all its scores came out the same.
- **Added after the first rules:** Microsoft's benchmark, before its first question. The second reading after a
  time-out, before the first time-out. Excel in two parts, before the first score of that benchmark.
- **Added after the first scores**, without effect on any score: the intervals of the two PDF benchmarks, those of
  `ingest()`'s lead in Microsoft's benchmark, the kinds of fault, and a repair of `parsebench2.py`, which looked for the
  readers' packages when it had only to score. After the scores of DocTwill 0.4.0: the comparison of the pages' text
  with the PDFs of DocTwill's developers.
- **Machines.** The files were read on shared machines with ARM cores and much other work, by 0.5.0 on our own DGX
  Spark, so no times are given.
- **Failures.** On opendataloader-bench no reader failed. On ParseBench 2 MarkItDown stopped on one page
  (`dense_table_168`) and Docling on another (`text_multicolumns__2col`). Docling also ran into the limit of 300 seconds
  on 28 pages while the machine was busy with other work. As the rules say, each was read once more, and all gave a
  result. 13 of them came after a first scoring, in which Docling had 53.47 instead of 53.49. Of Microsoft's files, only
  CSV files stopped a reader ([Excel](#excel)).
- **Control of the scorers.** Of the 14 outputs that opendataloader-bench stores, 11 give exactly the stored scores
  here. The other three are named above. The published row of ParseBench 2 that we scored again comes out the same.
- **Newer reference texts.** ParseBench 2 released data v2.16 on 22 December 2026, with 54 corrected table references.
  On it, the overall value of no reader changes by more than about 0.01; that of DocTwill 0.5.0 goes from 52.771 to
  52.769. Tika 4.3.0 was not scored on it.
- **Intervals.** 95% intervals come from drawing the documents again 10,000 times, with the same draw for every reader
  ([public_intervals.py](public_intervals.py)). Pages that come from one document, as far as the file names show it,
  stay together. "May be chance" means that the interval of a difference holds 0.

## Were the files new to DocTwill?

**As whole files, yes.** Before the first file was read, the SHA-256 of every file was compared with those of 133,948
files that DocTwill was developed and measured with until 21 December 2026, and with the PDF and Office files that its
developers used on the day after. None was among them. Since then the files stand on a list of files that no developer
may use. On the afternoon of 23 December the document files on the seven machines on which 0.4.0 was made were
compared as well, and none has the content of a file of these benchmarks. This was not done again for 0.5.0.

**As pages, not quite.** A page that was cut out of a larger document, or a form that was filled in again, has another
checksum. So we also compared the text of every benchmark PDF with that of 50,000 PDFs, about 330,000 pages, that the
developers had. 18 of the 600 form pages of ParseBench 2 show the same public form in both, filled in differently. They
come from 12 forms of the USA, Canada, Australia and France, such as the W-9 and the 1040. Without these pages the
values for forms are 77.8 for DocTwill, 73.5 for Xberg, 73.0 for PyMuPDF4LLM, 72.5 for MarkItDown, 72.0 for Docling and
66.8 for Tika. No reader's overall value changes by more than 0.02. No other page was found in both. 269 pages have too
little text for this comparison, and the PDFs of machines that were already closed could only be compared by their
checksums.

## Run it yourself

On Linux, with [uv](https://docs.astral.sh/uv/) and Git LFS. The setup fetches the readers, the benchmarks and their
scorers at the revisions above, about 15 GB. The Office files come from the addresses that Microsoft names, and
[office_files.csv](office_files.csv) holds their checksums.

```bash
T=$PWD/target/public B=benchmarks/independent
bash $B/setup_public.sh $T
export PUBLIC_ENVS=$T/bench/envs PUBLIC_HOME=$T/bench/home PUBLIC_LOGS=$T/logs PUBLIC_PROCESSES=8

# opendataloader-bench, all six readers, Tika with both outputs
python3 -I $B/opendataloader_bench.py convert $T/opendataloader-bench $T/odl --envs $PUBLIC_ENVS --home $PUBLIC_HOME
python3 -I $B/opendataloader_bench.py score $T/opendataloader-bench $T/odl --scorer $T/envs/opendataloader/bin/python

# ParseBench 2, one reader; the other names stand in parsebench2.py
for s in $T/parsebench-2/*/; do
  $T/envs/parsebench-run/bin/python $B/parsebench2.py inference run doctwill_0_4_0 --input_dir $s \
    --output_dir $T/pb/parsebench-2/$(basename $s) --max_concurrent 8
done
$T/envs/parsebench/bin/python $B/parsebench2.py run doctwill_0_4_0 --dataset parsebench-2 \
  --input_dir $T/parsebench-2 --output_dir $T/pb --skip_inference --open_report False

# The intervals of both
uv run --with numpy python $B/public_intervals.py opendataloader $T/odl
uv run --with numpy python $B/public_intervals.py parsebench $T/pb/parsebench-2

# The kinds of fault, for the readers that are scored
python3 -I $B/public_faults.py headings $T/opendataloader-bench $T/odl doctwill xberg docling pymupdf4llm
$T/envs/parsebench/bin/python $B/public_faults.py tables $T/parsebench-2 $T/pb/parsebench-2 \
  doctwill_0_4_0 xberg_1_5_5 docling_2_159_0 pymupdf4llm_2_2

# Microsoft's benchmark
P="$T/envs/office/bin/python -I $B/office_comprehension.py" M=$T/OfficeComprehensionBench O=$T/office
MODEL="--port 8080 --model NAME --key-file FILE"   # an OpenAI-compatible server on this machine
$P questions $M $O
$P read $O --envs $PUBLIC_ENVS --home $PUBLIC_HOME
$P requests $M $O --tokenizer $O/tokenizer.json
$P judge-test $M $O $MODEL
$P run $M $O $MODEL
$P score $M $O
```
