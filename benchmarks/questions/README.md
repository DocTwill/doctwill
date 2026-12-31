# The questions of the benchmark

**30 December 2026** · [DocTwill 0.7.0 benchmark report (PDF)](https://github.com/DocTwill/doctwill/raw/d959825464fa929d56c012ca0e013902bdce7075/benchmarks/doctwill-report.pdf) · [Graded questions](../questions/graded-0.7.0/README.md) · [Protocol](../claims/CONDITIONS-070.md)

DocTwill and five other readers were asked these questions about real files ([results](../../docs/results.md);
[right or wrong, question by question](graded-0.5.0/README.md)). Here are the questions, their answers and the
list of the files, so that anybody can repeat the test or take it with another reader.

| Set | Its files | Questions | The file answers | On files | Asked | Files searched | While 0.4.0 was made |
|---|---|---:|---:|---:|---:|---:|---|
| `a` | from the benchmark's own collection, 22 formats | 1,271 | 1,154 | 365 | 1,271 | 6,661 | known |
| `b` | collected for this test, in 29 languages | 600 | 541 | 200 | 591 | 6,773 | known |
| `c` | drawn by lot from public collections, first draw | 984 | 886 | 393 | 920 | 7,123 | known |
| `d` | second draw | 1,108 | 1,024 | 408 | 1,044 | 7,130 | known |
| `e` | third draw | 1,096 | 1,004 | 391 | 1,014 | 7,125 | known |
| `f` | fourth draw | 1,218 | 1,126 | 411 | 1,153 | 7,108 | **unseen** |

Nobody who worked on the reader knew set F until the code was final. The other five were known, and partly used, while
it was being developed. No set is blind for the final [rules](../claims/CONDITIONS-040.md), because some of them were
settled when results were known.

The answers of a set were searched in the files of [`files.jsonl`](files.jsonl), the benchmark's own collection of
6,605, and in those of the set's own list. Not searched, and not asked about, are the 250 files that these lists leave
out ([why](#what-is-not-here)): **asked** are the questions that remain, 5,993 in all. AI agents (Claude) wrote and
checked the questions; no person did.

## The lists

One JSON record in a line, with the same fields in every set. A field that has nothing to say is missing.

- **`questions.jsonl`**: `id`, `file`, `format`, `language`, `type` and `question`. In the sets `d`, `e` and `f` the
  questions whose `id` ends in 1001 to 1160 are about the macros and formulas of workbooks, and in set `f` those from
  1201 on are about tables with merged cells. Our results count each of these blocks by itself.
  Seven more questions of set `f`, of the type `result and basis` on XLSM files, count in the block on macros and
  formulas too, as [the rules](../claims/CONDITIONS-030.md) say for this type.
- **`answers.jsonl`**: `answerable` is false where the file does not hold the answer; the right reply is then that it
  cannot be told. Otherwise `answer`, other ways to write it in `accept`, its `unit`, and `unit_in_question` where the
  question names the unit. `locator` and `evidence` say where it stands, `hops` how many places must be put together,
  `same_answer_in` which other files give the same answer, `needs` what a drawing does not show (graded apart).
- **`files.jsonl`**: `file` is the name a file is kept under, its SHA-256 and format. Then `bytes`, `source`, `maker`,
  the day it was `fetched`, its address in `url` (`member` is its path when a zip archive lies there), a copy in a
  public `archive`, and how many `questions` stand on it (in the common list: those of set `a`). Where there is no
  `url`, `no_url` says why; `made_from` names the original of a file that was converted.

## Fetch and check

In the top folder of a clone of this repository:

```sh
python benchmarks/questions/check.py                  # counts and hashes; every question has its answer and its file
python benchmarks/questions/fetch.py b data/b         # the 197 files of set b, 0.7 GB; try --sample 10 first
python benchmarks/questions/check.py --files data/b   # the hash of every file that came
```

`fetch.py` keeps a file only when it has the listed hash. A site gets one request at a time, with two seconds of rest.
Addresses die: on 22 December 2026, 34 of 43 files came from their own address, 42 with the copies in public archives.
1,901 files were made by our own programs and are one download from the release page, which `fetch.py` takes when it
needs them:
[doctwill-benchmark-made-files.zip](https://github.com/DocTwill/doctwill/releases/download/v0.3.2/doctwill-benchmark-made-files.zip),
SHA-256 `bfb0a81e9bfeca40cc68ce991f34576c92d2aee01266ba6d694828897ba825a0`.

## Repeat the test

`check.py` and `fetch.py` need Python 3.10 and nothing else, the search Python 3.12 and a graphics card.

```sh
python benchmarks/questions/fetch.py b data/b --index
# your part: read every file in data/b/files and write its text to texts/, as 3f8a....pdf.txt for 3f8a....pdf
pip install torch==2.14.0 transformers==5.25.1 numpy==2.5.5 huggingface-hub
hf download microsoft/harrier-oss-v1-0.6b --revision f9b9dc8d367d443f2479d27aa5d8d2850c0774ee --local-dir harrier
hf download Qwen/Qwen3-Reranker-4B --revision 22e683669bc0f0bd69640a1354a6d0aebcfeede5 --local-dir reranker
python benchmarks/questions/ask.py data/b texts out --search new --encoder harrier --reranker reranker
python benchmarks/chunking/rag/generate.py out/tasks.jsonl out/receipts.jsonl --model NAME --port 8000
python benchmarks/questions/score.py out --answers answers                # what the graders read
python benchmarks/answers/three_graders.py pairs answers votes
python benchmarks/answers/three_graders.py ask votes --grader jev
python benchmarks/answers/three_graders.py ask votes --grader hydrogen
python benchmarks/answers/three_graders.py ask votes --grader qwen --url http://127.0.0.1:8000/v1 --model NAME
python benchmarks/answers/three_graders.py vote answers votes
python benchmarks/questions/score.py out --votes votes/votes.csv          # right answers, by format
```

`--index` fetches every file that was searched (5 GB). Without it only the numbers for "the right file" compare with
ours; leave out what the lists leave out, as we did. The search is the one of [rule 21](../claims/CONDITIONS-040.md):
harrier-oss-v1-0.6b and BM25 find passages, Qwen3-Reranker-4B puts them in order, and the model gets the first ones as
they are, up to 8,000 characters. A reader's text is searched and handed over exactly as the reader gives it ([rule
26](../claims/CONDITIONS-040.md)); [untouched.py](untouched.py) proves that for every passage of every request. The rows
made before that rule can be repeated with `--cleaned`, that of Tika 4.3.0's Markdown with `--no-picture-addresses`
beside it. `generate.py` needs a model server with OpenAI's protocol. Ours ran Qwen3.8 Flash Next in the four-bit
version of NVIDIA (`nvidia/Qwen3.8-Flash-Next-NVFP4`) on vLLM, and another model gives other numbers for every reader.

Three language models grade the replies, and two of three decide ([rule 22](../claims/CONDITIONS-040.md)): Jev 1.16 of
TypeSafe, Gemini 4 Hydrogen of Google and Qwen3.8 Flash Next. What they are asked stands in
[three_graders.py](../answers/three_graders.py). Jev needs a key of TypeSafe in `TYPESAFE_API_KEY`, Hydrogen a login at
Google Cloud and a project in `GOOGLE_CLOUD_PROJECT`, Qwen a server of your own. Without them,
`score.py out --search new` runs the fixed program that graded before them, after a look at its hash. It refuses many
right replies, and no number of our pages comes from it.

`score.py` counts every question once. In Excel with macros, and where one maker made more than a fifth of a format's
files, `shares.py` counts each maker of the set once, so there the two differ a little.

`ask.py` without `--search new` uses a simpler search, a small encoder and three passages for each question; the rows in
[graded-0.4.0](graded-0.4.0/README.md) were made so. It needs `model2vec==0.13.0`, `numpy==2.5.5` and, as `--encoder`,
[potion-multilingual-128M](https://huggingface.co/minishlab/potion-multilingual-128M) at commit
`73908c3438cf03b6a01bcb9611d62b23d0726f08`.

## What is not here

- **50 of the 6,327 questions**: 39 tell something about a private person, a family or a one-person firm, 4 are
  about a signature, 7 ask for or print the number of a bank account or a tax number (10 of set `a`, 10 of set `c`, 12
  of set `d`, 18 of set `e`; none of the sets `b` and `f`).
- **250 addresses**: 73 hold a key or a token, 25 name a private person, 132 lead to files with private data of
  people, such as lists of pupils, club members or licence holders, and 20 lead to spam, copied books or the like. For
  all but the 73 with a key, the maker is not named either, unless the lists give the address of another file of the
  same maker. For 89 of these files the list names a copy in a public archive instead.
- **325 files have no public place**: the other 161 of these, 154 pictures (receipts of a public collection, saved in
  seven more formats; the test runs without OCR, so no reader has text of them) and ten slide decks that we converted
  from public ones. The list names the originals. 132 questions stand on such files, 6 of them in set `a` on three of
  the ten decks.
- 11 quotations in `evidence` are cut at 300 characters.

Our test does without these 50 questions, and without the 250 files and the 284 questions on them. So a repeated test
lacks only the ten slide decks, with six questions of set `a`, and the files that have left their address since.

Set `e` was frozen before the code of 0.3.2 was final ([FROZEN-032.md](../claims/FROZEN-032.md)), and set `f` before
that of 0.4.0 ([FROZEN-040.md](../claims/FROZEN-040.md)). The lists here are another form of the same questions,
without some fields and without the 18 questions of set `e` named above, so they have other hashes. SHA-256 of the
frozen sets, one tarball each, and of the lists here:

- Set `e`: tarball `86317cafd6c1debc07da0b43458c338d60e57057508a08dd907cf9067689f3a9`, `e/questions.jsonl`
  `d058a51d33de6a9d3995cd2ccb9e3e163cc259e236643f95617b81159a74943c`, `e/answers.jsonl`
  `880b4c83754b12aad21b7f38494b4ce025131051a99f9ac11cfdca57a132a90a`. Of its 1,120 questions, 1,114 were graded; six
  were left out before the grading, for every reader, for the reason given in
  [the rules of 0.3.2](../claims/CONDITIONS-032.md).
- Set `f`: tarball `74cbe90f333b2d3d931ab51659bf88e40562a85bc217b197c1c711bc31d5ce55`, `f/questions.jsonl`
  `36e80de8fdd34883646b8b90b43c4622d3cb75451c554364c2c701cf189f8aa2`, `f/answers.jsonl`
  `e846416f1ec4e1fd1e41ffb659e49d45666a2256f43336eebff4dba2d268e39e`. Of its 1,218 questions 1,153 were asked;
  the other 65 are about files that these lists leave out.

## Licence

The questions, answers and lists are under the licence of this repository, MIT or Apache-2.0. The files are not here:
they belong to their makers.
