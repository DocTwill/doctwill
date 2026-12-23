# Three public benchmarks made by others

DocTwill 0.3.2 and five other readers on three benchmarks that other people made: opendataloader-bench, ParseBench 2
and Microsoft's Office Comprehension Benchmark. The first two are scored by their makers' own programs, unchanged. The
third needs a language model: its prompts and its formula are the makers', the model is an open one. The
[rules](PUBLIC-BENCHMARKS-RULES.md) and the adapters were committed before the first run, and each reader read each file
once. DocTwill's makers did the runs. The makers of the benchmarks had no part in them.

**OCR was off in every reader.** Docling and PyMuPDF4LLM use a layout model for PDFs. The other four use no model.

## Where DocTwill falls behind

- **Behind the readers with a layout model on PDFs.** opendataloader-bench: 0.766 against 0.887 (Docling) and 0.866
  (PyMuPDF4LLM). ParseBench 2: 47.8 against 56.5 (PyMuPDF4LLM) and 53.5 (Docling).
- **Behind three fast readers without OCR.** The makers of opendataloader-bench publish Nutrient (0.885), EdgeParse
  (0.837) and OpenDataLoader's local mode (0.831). All three mark headings far better than DocTwill: 0.71 to 0.82
  against 0.39. DocTwill's tables are better than OpenDataLoader's. Its lead there over the other two may be chance.
- **Headings.** On opendataloader-bench DocTwill scores 0.390. Docling has 0.836, and Xberg, without a model, 0.465.
  Headings are nearly the whole gap: with Docling's heading scores in the place of its own, DocTwill would stand at
  0.880. It misses 121 of the 193. **53 of these begin with a digit**, as in "2. General Profile". That is a fault in
  DocTwill: it takes such a line for a value, however large it is printed. It marks one of these headings out of 54,
  and Docling 51. **25 more are bold lines in the size of the body text**, which it does not take for headings.
- **Tables.** On ParseBench 2 DocTwill scores 48.6, PyMuPDF4LLM 60.3 and Docling 53.9. 1,576 table pages can be read
  without OCR. On 142 of them DocTwill writes no table (PyMuPDF4LLM: 31, Docling: 127). On 146 only a part of the table
  comes out as a table and the rest as running text (PyMuPDF4LLM: 13, Docling: 37).
- **Places on the page.** On ParseBench 2 47.8 against 80.7 (Docling) and 77.3 (PyMuPDF4LLM). DocTwill gives no places
  for pictures.
- **Underlined and struck-out text.** It marks neither. PyMuPDF4LLM marks most of it.
- **Questions on Excel files.** In Microsoft's benchmark `load()` scores 34.8 and Xberg 39.1, which is more than chance.
  DocTwill leaves out hidden rows and sheets, and its text does not say so. And it reads nothing of 16 of the 62 CSV
  files, most of them because they are larger than 64 MiB.

## opendataloader-bench

200 one-page PDFs with reference texts, [made](https://github.com/opendataloader-project/opendataloader-bench) by the
people who make the reader OpenDataLoader. Values go from 0 to 1. The overall value is the mean over the documents of
the parts that a document has: reading order in 200, tables in 42, headings in 107.

| Reader | Model | Overall | 95% interval | DocTwill's lead | Reading order | Tables | Headings |
|---|---|---:|---:|---:|---:|---:|---:|
| Docling 2.159.0 | layout and table models | **0.887** | 0.868 to 0.905 | -0.121 (-0.150 to -0.094) | 0.902 | **0.879** | **0.836** |
| PyMuPDF4LLM 2.2 | layout model | 0.866 | 0.845 to 0.886 | -0.101 (-0.130 to -0.072) | **0.906** | 0.773 | 0.782 |
| DocTwill 0.3.2 | none | 0.766 | 0.735 to 0.795 |  | 0.905 | 0.801 | 0.390 |
| Xberg 1.5.5 | none | 0.750 | 0.717 to 0.781 | +0.016 (-0.007 to +0.040) | 0.897 | 0.396 | 0.465 |
| MarkItDown 0.1.10 | none | 0.589 | 0.552 to 0.625 | +0.177 (+0.147 to +0.210) | 0.844 | 0.273 | 0.000 |
| Apache Tika 3.3.1 | none | 0.577 | 0.541 to 0.612 | +0.189 (+0.157 to +0.223) | 0.868 | 0.000 | 0.000 |

Bold marks the best value of a column. No reader failed on a file.

- **DocTwill and Xberg cannot be told apart.** The lead of 0.016 may be chance. DocTwill gains on tables what it loses
  on headings.
- **Reading order says little here.** Four readers lie within 0.01 of each other, and their differences may be chance.
- **Tables rest on 42 documents.** DocTwill's 0.801 is the best value of a reader without a model. Its lead over
  PyMuPDF4LLM (0.773) may be chance.
- **Tika writes plain text**, without marks for tables and headings, and MarkItDown marks no headings in PDFs. Both get
  0 there by design.
- **A table or heading where the reference has none costs nothing** in this benchmark. Of the 158 documents without a
  table, MarkItDown writes one in 20, Docling in 10, DocTwill and PyMuPDF4LLM in 9, Xberg in 6 and Tika in none.

**Where DocTwill is far behind.** Tables, by more than 0.3 on four documents: a table with empty cells (`119`), one with
a single column (`149`), one with an empty second column (`165`), and one whose header row stands outside the lines
(`182`). DocTwill writes the first three as running text. Reading order, by more than 0.3 on four: three are tables of
contents (`155`, `108`, `016`), which DocTwill, Docling and PyMuPDF4LLM write as tables and the reference as lines. In
the fourth (`149`) DocTwill takes a sentence at the foot of the page for a page footer and leaves it out.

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
| PyMuPDF4LLM 2.2 | layout model | **56.5** | 55.2 to 57.7 | -8.7 (-9.5 to -7.8) | **56.4** | **70.7** | **60.3** | **1.3** | 77.3 | 73.0 |
| Docling 2.159.0 | layout and table models | 53.5 | 52.2 to 54.7 | -5.7 (-6.6 to -4.8) | 52.6 | 61.1 | 53.9 | 0.8 | **80.7** | 71.8 |
| DocTwill 0.3.2 | none | 47.8 | 46.6 to 49.1 |  | 56.1 | 61.3 | 48.6 | 0.8 | 47.8 | 72.5 |
| Xberg 1.5.5 | none | 44.0 | 42.6 to 45.2 | +3.9 (+3.2 to +4.7) | 55.4 | 61.8 | 27.1 | 0.6 | 45.6 | **73.3** |
| MarkItDown 0.1.10 | none | 32.6 | 31.5 to 33.6 | +15.3 (+14.5 to +16.0) | 54.0 | 56.9 | 11.7 | 0.4 | 0.0 | 72.5 |
| Apache Tika 3.3.1 | none | 29.7 | 28.8 to 30.7 | +18.1 (+17.3 to +18.8) | 53.7 | 57.1 | 0.1 | 0.0 | 0.0 | 67.5 |

Bold marks the best value of a column.

- **Charts are near 0 for every reader here.** The values of a chart are drawn, and mostly not in the file as text. To
  read them, a reader needs a model that looks at the picture, and none of the six has one. The models of Docling and
  PyMuPDF4LLM only find where a chart stands. DocTwill is above 0 on 10 of the 568 pages. The best of them print the
  numbers in a table beside the chart.
- **Layout is 0 for Tika and MarkItDown** because they give no places on the page.
- **One page in fourteen needs OCR.** 215 of the 4,296 PDFs have no text layer (fewer than 20 characters), among them
  94 of the 508 text pages and 101 of the 149 pages with complex table headers. Every reader here gets 0 on all but two
  of them. On 84 more the fonts do not say which letters they draw, among them 53 of the 319 financial tables. 71 of
  these are table pages, and every reader gets 0 on each of them.
- **Text and forms hardly tell the readers apart.** DocTwill, PyMuPDF4LLM and Xberg lie within 1.1 points of each other
  in both, and what separates DocTwill from the other two may be chance. Docling is 3.5 points behind DocTwill in text.
- **DocTwill's lead over Xberg (3.9) comes from tables.** They alone give 3.6 of it.
- **Tables differ by kind.** On dense tables DocTwill is ahead of Docling, 53.7 against 38.2. On financial tables it is
  22 points behind Docling and 17 behind PyMuPDF4LLM, on insurance filings 15 and 17.

Scores of all 13 subsets, the best value of each row in bold:

| Dimension | Subset | Weight | Cases | PyMuPDF4LLM | Docling | DocTwill | Xberg | MarkItDown | Tika |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| text | text | 1 | 508 | **56.4** | 52.6 | 56.1 | 55.4 | 54.0 | 53.7 |
| formatting | text | 0.75 | 508 | **65.8** | 63.1 | 64.0 | 64.4 | 59.3 | 59.6 |
| formatting | headings | 0.125 | 100 | **94.8** | 94.2 | 89.1 | 91.6 | 82.5 | 82.5 |
| formatting | strikeout | 0.0625 | 128 | **79.9** | 11.9 | 13.8 | 13.3 | 14.1 | 14.1 |
| formatting | underline | 0.0625 | 125 | **71.7** | 20.0 | 20.1 | 20.0 | 20.0 | 20.0 |
| tables | tables | 0.5 | 500 | **69.1** | 61.9 | 58.1 | 34.9 | 13.2 | 0.2 |
| tables | complex table headers | 0.125 | 149 | **15.2** | 15.1 | 9.8 | 3.8 | 2.2 | 0.0 |
| tables | financial tables | 0.125 | 319 | 58.2 | **63.4** | 41.2 | 15.7 | 11.4 | 0.0 |
| tables | insurance filing tables | 0.125 | 412 | **68.0** | 66.7 | 51.4 | 33.0 | 16.9 | 0.0 |
| tables | dense tables | 0.125 | 373 | **64.1** | 38.2 | 53.7 | 24.7 | 9.8 | 0.0 |
| charts | charts | 1 | 568 | **1.3** | 0.8 | 0.8 | 0.6 | 0.4 | 0.0 |
| layout | layout | 1 | 535 | 77.3 | **80.7** | 47.8 | 45.6 | 0.0 | 0.0 |
| forms | forms | 0.875 | 500 | 70.9 | 69.2 | 69.9 | **71.2** | 70.4 | 64.3 |
| forms | fillable forms | 0.125 | 100 | 87.8 | 90.4 | **90.5** | 88.2 | 87.2 | 89.9 |

### Where the points go

**Tables.** The points that each reader loses in the tables dimension, with the number of pages in brackets. Each of the
1,753 pages stands in one row at most. The kinds of fault are ours, counted by [public_faults.py](public_faults.py).

| Kind of fault | DocTwill | Xberg | Docling | PyMuPDF4LLM |
|---|---:|---:|---:|---:|
| Page without a text layer | 9.0 (106) | 9.0 (106) | 9.0 (106) | 9.0 (106) |
| Letters that the file does not name | 3.4 (71) | 3.4 (71) | 3.4 (71) | 3.4 (71) |
| No table written | 7.3 (142) | 17.8 (308) | 7.3 (127) | 1.8 (31) |
| Part of the table written as text | 7.3 (146) | 15.5 (338) | 1.8 (37) | 0.7 (13) |
| Rows joined | 4.6 (81) | 2.3 (40) | 9.3 (186) | 4.4 (82) |
| Another fault, under half of the points | 14.6 (327) | 20.5 (418) | 10.4 (231) | 14.7 (319) |
| Small faults, half of the points or more | 5.2 (534) | 4.4 (353) | 4.9 (600) | 5.8 (713) |
| Points left | 48.6 | 27.1 | 53.9 | 60.3 |

- *No table written:* the words are there, as running text or with one figure on each line. In `Apple 10-k_page28` it is
  a table of three rows (Docling and PyMuPDF4LLM 100, Xberg 80), in `dense_table_226` one of 75 rows and 20 columns
  (PyMuPDF4LLM 99, Xberg 81, Docling 0).
- *Part of the table as text:* mostly the part with lines becomes a table, and the rest does not. In
  `1653739079_page39` the boxed heads of three tables are tables, and the 30 rows below them are running text
  (PyMuPDF4LLM 100, Docling 58). A whole statement of earnings (`Home Depot 10-k unrestricted_page33`) has one figure on
  each line (Docling 100, PyMuPDF4LLM 77).
- *Rows joined:* where lines separate only groups of rows, each group becomes one row. In `dense_table_232` that is five
  years in one cell (Xberg 89, Docling 2, PyMuPDF4LLM 0), in `complex_header_081` three territories (PyMuPDF4LLM 100,
  Xberg 84, Docling 41).

DocTwill scores 0 on each of these six pages. The first two kinds cost it 14.6 points, Docling 9.1 and PyMuPDF4LLM 2.5.
But finding the table is not all. On the 1,269 pages where both write the whole table, DocTwill scores 64 and
PyMuPDF4LLM 72. With Docling it is 65 against 69 on 1,161 pages.

**Text.** DocTwill leaves running heads, running feet and page numbers out of the text and lists them in its metadata.
ParseBench 2 wants them in the text. On the 78 pages where DocTwill left some out, it scores 73.7 and PyMuPDF4LLM 81.8.
On the other 336 pages with a text layer it scores 67.1 and PyMuPDF4LLM 65.7. Other faults:

- *Columns read across:* an index in two columns that run into each other (`text_simple__caldera`: 0, Tika 95), and two
  short columns under a part in one column (`text_multilang__suomen`: 26, Tika and PyMuPDF4LLM 100).
- *Links in pieces:* a reference list in which each piece of a linked line becomes a Markdown link of its own, with the
  whole address (`text_multicolumns__bluecol`: 0, PyMuPDF4LLM and Xberg 93).
- *Nothing at all:* a damaged file from which DocTwill and PyMuPDF4LLM get no text (`text_multicolumns__2col`). Docling
  fails on it. Xberg, Tika and MarkItDown read it.

**Layout.** DocTwill gives no places for pictures, and pictures are 16 of the 100 points. It also cuts text into smaller
pieces than the reference. 26 of the 100 points go to text blocks in the wrong size, or in a place where it gives none.

**Formatting.** DocTwill writes headings, bold and italic, and no mark for underlined or struck-out text. The 13.8 and
20.1 there are what a reader gets that marks nothing. Tika gets 14.1 and 20.0.

**Forms.** The scores are close, but the faults are not the same. DocTwill writes 875 ticked boxes without the tick
(Docling 242, PyMuPDF4LLM 613), and 150 boxes in the wrong state (Docling 305, PyMuPDF4LLM 227).

### The makers' own board

The [board](https://github.com/run-llama/ParseBench/blob/09780b9130c55c89f9973491929803cdf09fee96/leaderboard-v2.csv)
has 69 systems, from 43.0 to 92.4. **All of them use OCR or a model that sees the page, and none is a reader like the
six here.** They are shown as a scale, with the makers' values. DocTwill's 47.8 would stand above only the last two.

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
| DocTwill 0.3.2, `load()` | 76.4 | 67.5 to 84.3 |  | -3.9 (-6.8 to -1.3) |
| Xberg 1.5.5 | 73.5 | 63.7 to 82.0 | +2.9 (-0.4 to +6.8) | -1.0 (-4.2 to +2.5) |
| DocTwill 0.3.2, `ingest()` | 72.5 | 62.7 to 81.1 | +3.9 (+1.3 to +6.8) |  |
| MarkItDown 0.1.10 | 67.6 | 56.4 to 77.7 | +8.8 (+4.6 to +14.0) | +4.9 (+1.1 to +9.5) |
| Apache Tika 3.3.1 | 65.4 | 54.6 to 74.9 | +11.0 (+6.4 to +16.0) | +7.1 (+2.8 to +11.6) |
| Docling 2.159.0 | 64.0 | 52.4 to 74.5 | +12.4 (+7.7 to +17.7) | +8.5 (+4.7 to +12.9) |

Highest score: DocTwill's `load()` (76.4). Its lead over Xberg may be chance.

- **Plain text and tables hardly tell the readers apart.** On these 193 questions they score from 92.7 (Tika) to 99.5
  (`load()`). The other 156 ask for details such as fonts, links, footers and comments. There `load()` has 47.9, Xberg
  42.0, and Docling, the last, 25.5.
- **Footers, headers and comments make most of `load()`'s lead over Xberg.** Only DocTwill and Tika write headers,
  footers and the names of those who comment. But Tika leaves out where a link leads, and gets 0 on the 17 questions
  about links. A part of the lead [is luck](#how-much-of-this-is-the-model).
- **`ingest()` is behind `load()`** mostly because its passages hold no facts on the file, such as author and date.
- **Nobody gets a point on 58 questions.** More than half of them ask for fonts, colours and highlights.
- Four texts were too long and were cut, the same four for every reader.

### Excel

277 questions with 499 claims on 113 files.

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| Xberg 1.5.5 | 39.1 | 29.8 to 48.8 | -4.3 (-8.8 to -0.5) | -0.4 (-6.6 to +5.4) | 59 | 1 |
| DocTwill 0.3.2, `ingest()` | 38.7 | 29.2 to 48.0 | -3.9 (-8.2 to 0.0) |  | 43 | 17 |
| MarkItDown 0.1.10 | 37.1 | 27.4 to 46.9 | -2.3 (-7.4 to +2.3) | +1.6 (-5.1 to +8.2) | 47 | 13 |
| Apache Tika 3.3.1 | 36.3 | 28.0 to 44.9 | -1.5 (-4.7 to +1.1) | +2.4 (-3.1 to +8.1) | 59 | 1 |
| DocTwill 0.3.2, `load()` | 34.8 | 26.3 to 43.4 |  | +3.9 (0.0 to +8.2) | 43 | 17 |
| Docling 2.159.0 | 34.6 | 25.8 to 43.8 | +0.2 (-5.1 to +4.7) | +4.1 (-2.4 to +10.1) | 30 | 31 |

Highest score: Xberg (39.1). `load()` is behind it by more than chance. For `ingest()` the gap may be chance.

"Texts cut" counts the files whose text was longer than 100,000 tokens and was cut there. "No text" counts the files
from which a reader gave nothing. Their questions count as wrong.

Workbooks and CSV files are different tasks, so each kind also has a table of its own. The 51 workbooks, with 207
questions:

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| DocTwill 0.3.2, `ingest()` | 47.6 | 35.0 to 60.3 | -5.7 (-11.3 to -0.8) |  | 4 | 0 |
| Xberg 1.5.5 | 45.2 | 32.7 to 59.1 | -3.3 (-9.2 to +1.6) | +2.4 (-5.4 to +9.9) | 4 | 1 |
| MarkItDown 0.1.10 | 43.9 | 31.1 to 58.4 | -2.1 (-8.6 to +3.6) | +3.7 (-5.0 to +12.0) | 4 | 0 |
| Docling 2.159.0 | 43.2 | 31.5 to 57.2 | -1.4 (-8.3 to +4.4) | +4.4 (-4.0 to +12.0) | 4 | 0 |
| DocTwill 0.3.2, `load()` | 41.8 | 30.6 to 54.2 |  | +5.7 (+0.8 to +11.3) | 4 | 0 |
| Apache Tika 3.3.1 | 41.7 | 30.6 to 54.3 | +0.1 (-3.3 to +3.0) | +5.8 (-0.4 to +13.1) | 4 | 0 |

Highest score: DocTwill's `ingest()` (47.6). Its lead over the other four readers may be chance.

The 62 CSV files, with 70 questions:

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead | Texts cut | No text |
|---|---:|---:|---:|---:|---:|---:|
| Xberg 1.5.5 | 21.2 | 12.9 to 30.6 | -7.1 (-13.0 to -2.2) | -8.6 (-15.4 to -2.8) | 55 | 0 |
| Apache Tika 3.3.1 | 20.5 | 12.3 to 29.6 | -6.4 (-12.7 to -0.8) | -7.9 (-14.6 to -2.0) | 55 | 1 |
| MarkItDown 0.1.10 | 16.9 | 9.6 to 25.1 | -2.9 (-9.4 to +3.6) | -4.3 (-11.3 to +2.8) | 43 | 13 |
| DocTwill 0.3.2, `load()` | 14.0 | 7.2 to 22.0 |  | -1.4 (-5.3 to +1.5) | 39 | 17 |
| DocTwill 0.3.2, `ingest()` | 12.6 | 6.2 to 20.2 | +1.4 (-1.5 to +5.3) |  | 39 | 17 |
| Docling 2.159.0 | 9.3 | 3.5 to 16.4 | +4.8 (-0.8 to +10.9) | +3.3 (-2.9 to +9.7) | 26 | 31 |

Highest score: Xberg (21.2). Both of DocTwill's texts are behind Xberg and Tika by more than chance.

- **Nobody gets a point on 123 of the 277 questions.** Many ask for pictures, colours, charts or a forecast, or for a
  sum over more rows than the model can read. One workbook has 25 questions, and its first sheet alone fills the 100,000
  tokens. That is so for every reader, and 24 of the 25 get no point.
- **Only `ingest()` writes formulas, named ranges and the rules behind colours**, and an overview of all sheets first.
  On 11 questions no other text holds the answer, as on "What formula is used to calculate the due date for invoice
  INV2?"
- **CSV files test a reader's limits.** On 34 of the 70 questions the right answer is that the file cannot tell. Docling
  reads nothing of 30 files, because its default limit is a million cells in a table. MarkItDown stops on 12 at a letter
  that it cannot decode. One more file holds only line breaks.

### PowerPoint

137 questions with 177 claims on 33 files.

| Reader | Score | 95% interval | `load()`'s lead | `ingest()`'s lead |
|---|---:|---:|---:|---:|
| DocTwill 0.3.2, `ingest()` | 45.9 | 35.3 to 56.6 | -1.7 (-7.4 to +4.1) |  |
| MarkItDown 0.1.10 | 44.5 | 35.3 to 54.5 | -0.4 (-7.3 to +6.1) | +1.3 (-3.8 to +5.4) |
| DocTwill 0.3.2, `load()` | 44.2 | 34.3 to 53.9 |  | +1.7 (-4.1 to +7.4) |
| Apache Tika 3.3.1 | 43.1 | 34.4 to 53.0 | +1.1 (-4.6 to +5.6) | +2.8 (-2.7 to +7.5) |
| Xberg 1.5.5 | 41.6 | 30.6 to 54.0 | +2.6 (-3.5 to +8.1) | +4.3 (-1.4 to +9.6) |
| Docling 2.159.0 | 35.8 | 26.3 to 46.8 | +8.4 (+4.0 to +12.1) | +10.1 (+3.1 to +16.7) |

Highest score: DocTwill's `ingest()` (45.9). Only Docling is behind DocTwill by more than chance.

- **Nobody gets a point on 58 of the 137 questions.** Most of these ask for what is only drawn: pictures, arrows,
  colours, handwriting. One deck with four questions is 21 pictures of slides. No reader finds a word on them, and
  DocTwill gives no text at all.
- Tika's text of one deck was cut.

### Where DocTwill loses

- **Hidden rows and sheets.** DocTwill leaves out what Excel hides. In one workbook (`4b1734a4….xlsx`) a filter hides
  1,365 of 1,370 rows. The other four readers write them all. DocTwill writes five, and its text does not say
  that rows are missing. Only `metadata["hidden_content"]` does. The model took the list for cut off, and four questions
  were lost, such as "Which entity has the DBA name 'Synergy Academy For Success'?" A fifth lost question asks for a
  hidden sheet of another workbook. On the 45 workbooks that hide nothing, `load()` scores 49.6 and Xberg 50.0.
- **Large CSV files.** 16 of the 62 are beyond DocTwill's default limits: 14 are larger than 64 MiB, one has more than
  10 million cells, and one makes more than a million blocks. DocTwill reads nothing of them. Xberg and Tika read them
  all.
- **Footnotes counted from 2.** Six questions on four Word files use the numbers that the file has inside, and there the
  first note is number 2. Word prints 1, and so does DocTwill. It gets 0 on all six, and Tika gets them all.
- **Headers and footers without a label.** `load()` writes them as lines like any other. The model took the footer
  "Private" for a part of the text (`13349f8d….docx`). Page numbers are missing, so one footer reads "Page of 6".
- **Slides without their number.** 52 questions name a slide by its number, which only Tika and MarkItDown write. There
  `load()` has 31.7, Tika 32.7 and MarkItDown 36.5. On the other 85 `load()` has 51.8, and the two have 49.4 each.
- **Speaker notes.** They are in `ingest()`'s text and not in `load()`'s, which lost two questions by that.

### How much of this is the model?

A good part, so small gaps say little about the readers.

- **Against DocTwill:** on 17 workbook questions Xberg scores more than `load()`. On 11 of them both texts hold what the
  answer needs. In `Bikes_1.xlsx` both have the same ten rows. Asked which item to invest in, the model says from
  Xberg's text that Tires and Tubes have the highest sales (63,700). From `load()`'s text it says Locks (29,800).
- **For DocTwill:** three questions on one Word file ask for the styles of headings. The marks of the headings stand in
  the texts of all readers but `ingest()`. Only from `load()`'s text did the model tell the styles.
- **The judge, too.** Asked for a player's assists, the model says "0.4" from all six texts, and the judge accepts only
  the answer from `ingest()`. Asked for currency codes, it says from five texts that there is no such column. The judge
  accepts that three times and refuses it for both of DocTwill's.

### How the questions were asked

- **763 of the 898 public questions**, with 1,118 claims on 211 files. 108 need a file that Microsoft converts with a
  service of Adobe, and 27 have a file that is no longer to be had. 29 of the 211 files came from the Internet Archive,
  in copies older than the benchmark's data.
- **The prompts are Microsoft's own**, word for word. They say for every reader that the text comes from Apache Tika,
  and explain the marks that Tika's text has. That can only help Tika. Nothing tells the model which reader made a text.
- **An answer has at most 2,048 tokens**, as in Microsoft's program. 58 of the 4,474 answers stopped there: Tika 14,
  Xberg 13, MarkItDown 12, `ingest()` 7, `load()` and Docling 6 each. They were judged as they stood.
- **A reader that gave no text got no answer**, and its questions count as wrong. Of the deck of pictures the other four
  readers give marks or names of pictures and nothing else. There the model was asked, and it got nothing right.
- **Not asked:** the Domain track. Only 49 of its questions have their file, on 15 files. That was decided before the
  first score.

### Can the judge be trusted?

The judge is the open model that also answers, so it was tested twice.

1. **Before the run**, on 100 claims drawn by lot. It accepted all 100 right answers, none of the 100 in which the fact
   that decides was changed, and none of the 100 answers to another question. We wrote these answers ourselves
   ([office_judge_test.jsonl](office_judge_test.jsonl)), and they are clear cases.
2. **After the run**, on 150 real verdicts drawn by lot over readers and formats. Claude Opus 5.6, the model that also
   wrote the adapter, read question, claim and answer without the reader's name and without the verdict, and decided.
   It differs from the judge on 2 of the 150, or 1.3 in 100. The judge had accepted both answers, one from Tika's text
   and one from `ingest()`'s.

8 of the 6,542 verdicts could not be read and count as not met: two each for `load()` and MarkItDown, and one each for
the others. One of them says "true", for Docling. It would add 0.2 to Docling's score in Excel.

## How the runs were made

- **One reading, one scoring.** Each reader read each file once with its default limits. Neither a setting nor the way
  a reader's output is handed over was changed after a score.
- **Added after the first rules:** Microsoft's benchmark, before its first question. The second reading after a
  time-out, before the first time-out. Excel in two parts, before the first score of that benchmark.
- **Added after the first scores**, without effect on any score: the intervals of the two PDF benchmarks, those of
  `ingest()`'s lead in Microsoft's benchmark, the kinds of fault, and a repair of `parsebench2.py`, which looked for the
  readers' packages when it had only to score.
- **Machine.** The files were read on a shared machine with 64 ARM cores and much other work, so no times are given.
- **Failures.** On opendataloader-bench no reader failed. On ParseBench 2 MarkItDown stopped on one page
  (`dense_table_168`) and Docling on another (`text_multicolumns__2col`). Docling also ran into the limit of 300 seconds
  on 28 pages while the machine was busy with other work. As the rules say, each was read once more, and all gave a
  result. 13 of them came after a first scoring, in which Docling had 53.47 instead of 53.49. Of Microsoft's files, only
  CSV files stopped a reader ([Excel](#excel)).
- **Control of the scorers.** Of the 14 outputs that opendataloader-bench stores, 11 give exactly the stored scores
  here. The other three are named above. The published row of ParseBench 2 that we scored again comes out the same.
- **Newer reference texts.** ParseBench 2 released data v2.16 on the day of the run, with 54 corrected table references.
  On it, no reader's overall value changes by more than about 0.01.
- **Intervals.** 95% intervals come from drawing the documents again 10,000 times, with the same draw for every reader
  ([public_intervals.py](public_intervals.py)). Pages that come from one document, as far as the file names show it,
  stay together. "May be chance" means that the interval of a difference holds 0.

## Were the files new to DocTwill?

Yes, as far as whole files can tell. The SHA-256 of every file was compared with those of 133,948 files that DocTwill
was developed and measured with until 21 December 2026, and with the PDF and Office files that its developers used on
the day after. None is among them. A page that was cut out of a larger document, or a file saved again, would not be
found this way.

## Run it yourself

On Linux, with [uv](https://docs.astral.sh/uv/) and Git LFS. The setup fetches the readers, the benchmarks and their
scorers at the revisions above, about 15 GB. The Office files come from the addresses that Microsoft names, and
[office_files.csv](office_files.csv) holds their checksums.

```bash
T=$PWD/target/public B=benchmarks/independent
bash $B/setup_public.sh $T
export PUBLIC_ENVS=$T/bench/envs PUBLIC_HOME=$T/bench/home PUBLIC_LOGS=$T/logs PUBLIC_PROCESSES=8

# opendataloader-bench, all six readers
python3 -I $B/opendataloader_bench.py convert $T/opendataloader-bench $T/odl --envs $PUBLIC_ENVS --home $PUBLIC_HOME
python3 -I $B/opendataloader_bench.py score $T/opendataloader-bench $T/odl --scorer $T/envs/opendataloader/bin/python

# ParseBench 2, one reader; the other names stand in parsebench2.py
for s in $T/parsebench-2/*/; do
  $T/envs/parsebench-run/bin/python $B/parsebench2.py inference run doctwill_0_3_2 --input_dir $s \
    --output_dir $T/pb/parsebench-2/$(basename $s) --max_concurrent 8
done
$T/envs/parsebench/bin/python $B/parsebench2.py run doctwill_0_3_2 --dataset parsebench-2 \
  --input_dir $T/parsebench-2 --output_dir $T/pb --skip_inference --open_report False

# The intervals of both
uv run --with numpy python $B/public_intervals.py opendataloader $T/odl
uv run --with numpy python $B/public_intervals.py parsebench $T/pb/parsebench-2

# The kinds of fault, for the readers that are scored
python3 -I $B/public_faults.py headings $T/opendataloader-bench $T/odl doctwill xberg docling pymupdf4llm
$T/envs/parsebench/bin/python $B/public_faults.py tables $T/parsebench-2 $T/pb/parsebench-2 \
  doctwill_0_3_2 xberg_1_5_5 docling_2_159_0 pymupdf4llm_2_2

# Microsoft's benchmark. Tika needs its server: java -jar $T/office/tika-server.jar --port=9998
P="$T/envs/office/bin/python -I $B/office_comprehension.py" M=$T/OfficeComprehensionBench O=$T/office
MODEL="--port 8080 --model NAME --key-file FILE"   # an OpenAI-compatible server on this machine
$P questions $M $O
$P read $O --envs $PUBLIC_ENVS --home $PUBLIC_HOME
$P tika $M $O --server http://127.0.0.1:9998
$P requests $M $O --tokenizer $O/tokenizer.json
$P judge-test $M $O $MODEL
$P run $M $O $MODEL
$P score $M $O
```
