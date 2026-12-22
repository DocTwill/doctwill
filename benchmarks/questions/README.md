# The questions of the benchmark

DocTwill and five other readers were asked these questions about real files ([results](../../docs/results.md)). Here
are the questions, their answers and the list of the files, so that anybody can repeat the test or take it with
another reader.

| Set | Its files | Questions | The file answers | On files | Files searched | For DocTwill 0.3.2 |
|---|---|---:|---:|---:|---:|---|
| `a` | from the benchmark's own collection, 22 formats | 1,271 | 1,154 | 365 | 6,690 | not blind |
| `b` | collected for this test, in 29 languages | 600 | 541 | 200 | 6,805 | not blind |
| `c` | drawn by lot from public collections, first draw | 984 | 886 | 393 | 7,205 | not blind |
| `d` | second draw | 1,108 | 1,024 | 408 | 7,205 | not blind |
| `e` | third draw | 1,096 | 1,004 | 391 | 7,205 | **blind** |

Only set E is blind. The other four were known, and partly used, while the reader was being developed:
[the rules](../claims/CONDITIONS-032.md).

The answers of a set were searched in the 6,605 files of [`files.jsonl`](files.jsonl), the benchmark's own collection,
and in the files of the set's own list. AI agents (Claude) wrote and checked the questions; no person did.

## The lists

One JSON record in a line, with the same fields in every set. A field that has nothing to say is missing.

- **`questions.jsonl`**: `id`, `file`, `format`, `language`, `type` and `question`.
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

With Python 3.12 or later; `check.py` and `fetch.py` need 3.10 and nothing else.

```sh
python benchmarks/questions/fetch.py b data/b --index
# your part: read every file in data/b/files and write its text to texts/, as 3f8a....pdf.txt for 3f8a....pdf
pip install model2vec==0.13.0 numpy==2.5.5 huggingface-hub
hf download minishlab/potion-multilingual-128M config.json model.safetensors tokenizer.json \
  --revision 73908c3438cf03b6a01bcb9611d62b23d0726f08 --local-dir encoder
python benchmarks/questions/ask.py data/b texts out --encoder encoder
python benchmarks/chunking/rag/generate.py out/tasks.jsonl out/receipts.jsonl --model NAME --port 8000
python benchmarks/questions/score.py out
```

`--index` fetches every file that was searched (5 GB). Without it only the numbers for "the right file" compare with
ours. `ask.py` cuts, searches and asks as our run did. `generate.py` needs a model server with OpenAI's protocol on
your computer; ours ran Qwen3.8 Flash Next in four bits (`qwen3.8-flash-next-unsloth-ud-iq4_xs`), and another model
gives other numbers for every reader. `score.py` runs the grader of our run and checks its hash first.

## What is not here

- **50 of the 5,109 graded questions**: 39 tell something about a private person, a family or a one-person firm, 4 are
  about a signature, 7 ask for or print the number of a bank account or a tax number (10 of set `a`, 10 of set `c`, 12
  of set `d`, 18 of set `e`).
- **182 addresses**: 52 hold a key or a token, 19 name a private person, 94 lead to files with private data of people,
  such as lists of pupils, club members or licence holders, and 17 lead to spam, copied books or the like. For all but
  the 52 with a key, the maker is not named either, unless the lists give the address of another file of the same
  maker. For 65 of these files the list names a copy in a public archive instead.
- **281 files have no public place**: the other 117 of these, 154 pictures (receipts of a public collection, saved in
  seven more formats; the test runs without OCR, so no reader has text of them) and ten slide decks that we converted
  from public ones. The list names the originals. 115 questions stand on such files, 6 of them in set `a` on three of
  the ten decks.
- 11 quotations in `evidence` are cut at 300 characters.

A repeated test therefore counts some questions fewer than ours.

Set `e` was frozen before the code of 0.3.2 was final ([FROZEN-032.md](../claims/FROZEN-032.md)). Of its 1,120
questions, 1,114 were graded; six were left out before the grading, for every reader, for the reason given in
[the rules](../claims/CONDITIONS-032.md). The lists here are another form of the same questions, without some fields
and without the 18 questions of this set named above, so they have other hashes. SHA-256 of the frozen set, one
tarball: `86317cafd6c1debc07da0b43458c338d60e57057508a08dd907cf9067689f3a9`. SHA-256 of the lists here:
`d058a51d33de6a9d3995cd2ccb9e3e163cc259e236643f95617b81159a74943c` (`e/questions.jsonl`) and
`880b4c83754b12aad21b7f38494b4ce025131051a99f9ac11cfdca57a132a90a` (`e/answers.jsonl`).

## Licence

The questions, answers and lists are under the licence of this repository, MIT or Apache-2.0. The files are not here:
they belong to their makers.
