# Rules for three public benchmarks, written before the first run

Written on 22 December 2026, 21:34 Taipei time, before DocTwill or any other reader had read a single file of these
benchmarks. The commit that adds this page also holds the adapters. Later changes are in the history of this file, and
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
- A time-out, a stop for memory or a crash counts only when it happens twice: such a file is read once more with few
  other jobs on the machine, for every reader alike. (Added on 22 December 2026, 22:13 Taipei time, because other work
  runs on the same machine. No reading had ended this way until then: opendataloader-bench and the Office files were
  read by all their readers, ParseBench 2 by five of six, and Docling was still reading it.)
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

Written on 22 December 2026, 22:01 Taipei time, before a reader had read one of its files and before the model had seen
one of its questions. The adapter is [office_comprehension.py](office_comprehension.py).

**What it is.** Microsoft's [benchmark](https://github.com/microsoft/OfficeComprehensionBench) asks questions about
Word, Excel and PowerPoint files. A language model answers from the text of the file, and a second call to a model
judges each claim that a right answer has to make. For open models the makers give a program that takes the text from
Apache Tika. We put the texts of the other readers in the place of Tika's. Everything else stays equal, so the
benchmark compares the readers here, and not the models.

| | |
|---|---|
| Programs | commit `af9a3e15b36718fa049193ca93bf226df0a9a1ea`, MIT licence |
| Questions | data set [microsoft/OfficeComprehensionBenchmark](https://huggingface.co/datasets/microsoft/OfficeComprehensionBenchmark), `f0af07f52481e7b2ad7381fcbbfd6c7a5204841d`, CDLA-Permissive-2.0 |
| Model that answers | Qwen3.8 Flash Next, Unsloth's 4-bit file UD-IQ4_XS, on our own server, temperature 0, no thinking |
| Model that judges | the same |

**Not comparable with the makers' own list.** They let other models answer and judge, and they have all files.

### Which questions are asked

Of the 898 public questions of the File Fidelity track, those whose file can be had without an account: **763
questions with 1,118 claims on 211 files.**

| | Questions | Claims | Files | Not asked, because their file is missing |
|---|---:|---:|---:|---:|
| Word | 349 | 442 | 65 | 34 |
| Excel (with 62 CSV files and an XLSM) | 277 | 499 | 113 | 0 |
| PowerPoint | 137 | 177 | 33 | 101 |

- 108 questions need a file that the makers convert from PDF or HTML with a service of Adobe that asks for an account.
  They are not asked.
- The other files come from the addresses that the makers name, with their own download program. Addresses that no
  longer answered were looked up in the Internet Archive: 34 files, each in a copy older than the data set. 27
  questions stay without their file. The makers publish no checksums, so nobody can tell whether each file is still the
  one they had.
- **The Domain track is not asked.** That was decided before any score: 49 of its 120 questions have their file, on 15
  files, which is too few to compare six readers.

### The readers

Tika, Xberg, MarkItDown and Docling in the versions and settings above, and DocTwill twice. PyMuPDF4LLM reads no Office
files and does not appear.

| Text | Call |
|---|---|
| Apache Tika 3.3.1 | the makers' own `tika_parser.py`, unchanged, with a Tika server of this version |
| DocTwill 0.3.2, `load()` | `load(path).content` |
| DocTwill 0.3.2, `ingest()` | `convert(path, to="chunks")`, the passages of `ingest()`: all of them in their order, each with its `cite` line and its `text` |
| Xberg 1.5.5, MarkItDown 0.1.10, Docling 2.159.0 | the calls above |

None of them uses a model for these files. Docling's layout and table models are for PDFs and pictures.

### How a text is handed over

- **The makers' block, system prompt and user prompt**, word for word: the file's name, the facts about the file, the
  text, then the question. The system prompt says for every reader that the text comes from Apache Tika, and it explains
  the marks that Tika's text has. That can only help Tika. Nothing tells the model which reader made a text.
- **Facts about the file.** The makers print title, author, type and the numbers of pages, slides and words before
  Tika's text. The other readers get the same lines, as far as the same call returns the facts.
- **Long texts.** Every text is cut at 100,000 tokens of the answering model, back to the end of the line, with the
  makers' own note that the rest was left out. The makers cut at 200,000 characters. That is about 45,000 tokens of
  prose, and between 62,000 and 189,000 tokens of the CSV files here (median 122,000). The page says how often each
  reader is cut.
- **Failures.** A file has 300 seconds and 32 GiB. A reader that fails, or gives an empty text, has met none of the
  claims on that file. The model is not asked then, because "the text does not say" is the right answer to some
  questions.
- An answer has at most 2,048 tokens, as in the makers' program. An empty answer is asked for up to three times. A
  request that the server does not answer is sent again and never counted against a reader.

### How an answer is judged

- **The makers' judge prompt** (`eval_prompt.md`), unchanged, at temperature 0, **one call for each claim**. The
  functions of `multi_llm_evaluator.py` fill it in and read its answer. The makers' program for a single judge fills in
  names that do not stand in this prompt, so its judge would see neither the answer nor the claim. We do not use it.
- **Blind.** The judge sees the question, the answer and the claim. No reader's name is in a request or in its number.
  Requests with the same words are sent once.
- **The score** is the makers' formula, `calculate_categorized_accuracy_metrics`: the mean over the questions of the
  share of claims met. There is one table for each format and no mean over the formats.
- **Excel also in two parts:** workbooks (207 questions on 51 files) and CSV files (70 questions on 62 files). A CSV
  file has no sheets, formulas or formats, and tests a reader's limits instead. (Added on 23 December 2026, 00:59 Taipei
  time, while the model was answering and before any score was computed.)
- **Intervals.** 95% intervals come from drawing the files of a format again 10,000 times with replacement. The same is
  done for the difference between DocTwill and each other reader.

### Is the judge good enough?

The judge is a small model, so it is tested twice, and the page gives both results.

1. **Before the first answer.** 79 questions with 100 claims were drawn by lot. The public data hold no reference
   answers, so we wrote a right answer to each question from the claims, in other words, and a wrong one, in which the
   fact that decides is changed ([office_judge_test.jsonl](office_judge_test.jsonl)). Each claim is judged on the right
   answer, on the wrong one, and on the right answer to another question of the same format. If the judge accepts fewer
   than 90% of the right ones, or more than 10% of those to another question, the run does not start.
2. **After the run.** 150 verdicts are drawn by lot, in equal parts over readers and formats. Claude Opus 5.6, the model
   that also wrote this adapter, reads question, claim and answer without the reader's name and without the verdict, and
   decides. If the judge differs in more than 5 of 100, the page says so beside the scores.

### The run

- Each reader reads each file once. Then the files are taken in an order by lot. All six texts of a file are asked and
  judged before the next file. If the run is broken off, the files that are done for all readers count, and the page
  says how many.
- The program was tested on four made-up files and five made-up questions only.

## The second run: DocTwill 0.4.0

Written on 23 December 2026, 15:36 Taipei time, before DocTwill 0.4.0 was released and before any build of it had read a
file of these benchmarks.

- **DocTwill 0.4.0 takes the place of 0.3.2**: the wheel of the release, with the same calls and default settings. The
  revisions, the scorers, the adapters, the limits, the prompts, the model and the judge stay as written above. In
  [parsebench2.py](parsebench2.py) only the name of the pipeline changes.
- **The five other readers are not read again.** Their outputs, their answers and their scores stay those of the first
  run. The intervals are drawn again, with the same draw for every reader.
- **Only what is new is asked.** In Microsoft's benchmark a request with the same words as one of the first run keeps
  its answer, and the same answer to the same question keeps its verdicts. Before the first new request, 40 requests of
  the first run, drawn by lot, are sent again. The page says how many of their answers are the same to the letter.
- **Asked ahead.** Before the release the model answers DocTwill's requests with the texts of two earlier builds, so
  that less is left to ask after the release. These two builds read the Office files, and no PDF. Nobody looks at
  these answers or at their verdicts, and no score is made of them. Such an answer counts only if the wheel of the
  release gives the same request to the letter. Every other request is asked anew. The page says how many answers came
  about this way. (Added on 23 December 2026, 17:34 Taipei time, before any build of 0.4.0 had read one of the files.
  At 18:16, still before the first reading, "in the night before" became "before", because the release comes earlier.)
- **The judge is checked again.** After the run 50 verdicts are drawn by lot from DocTwill's new answers and 50 from the
  answers of the other readers, none of them among the 150 of the first run. They are mixed and read as in the first
  run, without the reader's name and without the verdict. If the judge differs in more than 5 of 100, the page says so
  beside the scores. (Added on 23 December 2026, 15:40 Taipei time, also before the release.)
- **What was known.** The scores of 0.3.2, and what it lost them by, were known to those who led the work on 0.4.0. Its
  developers were not allowed to use a file of these benchmarks in any form.
- **The page shows the numbers of 0.4.0** in the place of those of 0.3.2, whether they are better or worse. The first
  run stays in the history of the page (commit `6b5682e30eb0`).

## Apache Tika 4.3.0 in the place of 3.3.1

Written on 24 December 2026, 12:17 Taipei time, before Tika 4.3.0 had read one file of these benchmarks. Every score of
3.3.1 was known. The reason stands in rule 24 of [our own conditions](../claims/CONDITIONS-040.md): the first runs were
made with the Tika of May, and version 4 was out by then.

- **Tika 4.3.0** reads through [tika4.py](../engines/tika4.py), as in our own measurement: the defaults of its library,
  OCR off, the same Java runtime.
- **Two outputs.** Since version 4 the default of Tika is Markdown. It stands in the tables under the name Tika. Its
  plain text, which the first runs took, is read and scored as well and stands beside it.
- **opendataloader-bench and ParseBench 2.** Both outputs are handed over as they come. In ParseBench 2 a Markdown table
  becomes HTML through the function that ParseBench has for MarkItDown, as for the others. Tika gives no places on the
  page, so its layout score stays 0. Revisions, scorers, limits and the rule for failures stay.
- **Microsoft's questions.** The default Markdown is handed over like the text of every other reader. Beside it stands
  what the makers' own `tika_parser.py`, unchanged, makes of a Tika server 4.3.0. It asks the server for XHTML and keeps
  the tables, so it takes the place of the plain text here. The model, the judge and the prompts stay.
- **The makers' own parser gets no text from Tika 4.** (Added on 24 December 2026, 15:37 Taipei time; it was found
  before the first question was asked, at 14:24.) A Tika server 4.3.0 returns the text of a file under the name
  `tk:content`. The makers' program looks for `X-TIKA:content`, the name in the versions before, and stops on every file
  because it finds no text. We do not change the makers' program, so this second text falls away and counts against
  nobody. In Microsoft's benchmark Tika stands with its default Markdown alone.
- **The other readers are not read, asked or judged again.** Their scores stay. The intervals are drawn again, with the
  same draw for every reader.
- **The page shows 4.3.0 in the place of 3.3.1**, whether its numbers are better or worse. The runs of 3.3.1 stay in the
  history of the page.

## The third run: DocTwill 0.5.0 on the PDF benchmarks

Written on 25 December 2026, 05:46 Taipei time, before DocTwill 0.5.0 had read one file of these benchmarks. [Rule
29](../claims/CONDITIONS-050.md) of our own conditions says why it is made and what was known.

- **DocTwill 0.5.0 takes the place of 0.4.0** on opendataloader-bench and ParseBench 2: the wheel on PyPI, with the
  same call and default settings. The revisions, the scorers, the adapters, the limits and the rule for failures stay
  as written above. In [parsebench2.py](parsebench2.py) only the name of the pipeline changes.
- **The five other readers are not read or scored again.** The intervals are drawn again, with the same draw for every
  reader.
- **The machine** is our own DGX Spark with 20 ARM cores. 0.4.0 goes through every step there first, and its published
  scores have to come out again. If they do not, 0.5.0 is not read.
- **Microsoft's questions are not asked again.** DocTwill stands there with 0.4.0, and the page says so.
- **What was known.** The scores of 0.3.2 and 0.4.0 and of every other reader. The rule that DocTwill's developers may
  not use a file of these two benchmarks stayed in force for 0.5.0.
- **The page shows the numbers of 0.5.0**, whether they are better or worse. The run of 0.4.0 stays in its history.
