# Independent benchmark: olmOCR-bench

All other pages in `benchmarks/` score readers with measures this project built. This page uses a benchmark built by
someone else, with that benchmark's own scorer, run unchanged on the output of all six readers.

Three more public benchmarks, opendataloader-bench, ParseBench 2 and Microsoft's Office Comprehension Benchmark, are on
[a page of their own](PUBLIC-BENCHMARKS.md).

## Which benchmark, and why

| Benchmark | Data licence | Size | What it tests | Used |
|---|---|---|---|---|
| [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench) (Ai2) | ODC-BY 1.0; scorer [allenai/olmocr](https://github.com/allenai/olmocr) Apache-2.0 | 1,403 one-page PDFs (357 MB); 7,019 unit tests, plus a baseline test the scorer adds to each page that has none | text present or absent, reading order, table cell neighbours, formulas rendered with KaTeX, in 7 categories plus a baseline | yes |
| [OmniDocBench](https://github.com/opendatalab/OmniDocBench) (OpenDataLab) | "for research purposes only and not for commercial use" (dataset README); code Apache-2.0 | 1,651 page images (1.55 GB) | layout, text, tables and formulas by edit distance and TEDS | no |

OmniDocBench is not used for two reasons. Its data may not be used commercially, and DocTwill is a product. Its pages
are pictures without a text layer, so every reader here, none of which uses OCR, would return nothing.

olmOCR-bench is pinned to data revision `54a96a6fb6a2bd3b297e59869491db4d3625b711` and scorer commit
`f7cfe4c22098b154c76b6ec950d1c0a464eecf8d`. The data is kept in `~/code/doctwill/dist/independent/olmOCR-bench`, outside
the repository. Neither the data nor any reader's output is committed.

## How it is run

- **Readers.** All six readers use the settings of the timing run ([speed](../speed/README.md)): the same worker,
  one page per call, no network, OCR off. A page that fails, gives no text or passes the 300 s deadline gets an empty
  output file, so it stays in the denominator. The scorer would instead fail a reader with a missing file.
- **Scorer.** `python -m olmocr.bench.benchmark --dir OUT --bootstrap_samples 1000` of the pinned commit, unchanged.
  Its whole output is kept in `OUT/score.txt`. The overall score is its own: the mean of the per-category pass rates,
  with a 95% bootstrap interval.
- **Pages.** The results use all 1,403 pages and the released version of every reader. The pages are not new to
  DocTwill: the work on the layout of PDF pages was chosen partly by the categories of all pages, and it measured the
  total over all pages at each step.

## What a reader without OCR cannot pass

- *Old scans* and *Old scans math* are scanned pages, pictures with no text layer. No reader here gives any text for
  them, and their tests fail for every reader, except the few that check that a text is absent: an empty page passes
  those. So *Old scans* gives every reader the same low score.
- *ArXiv* tests check formulas by rendering the reader's LaTeX with KaTeX. A reader of the PDF text layer gives the
  formula's characters, not LaTeX. Most of these tests fail for every reader here, by design of the test.

The published systems below are OCR or vision-language models that read the page image. They read scans and write
LaTeX, so the two groups are not compared row by row. The table shows where a text-layer reader stands, and what it
costs not to run a model.

## Published results of other systems

From the olmOCR repository's [`olmocr/bench/README.md`](https://github.com/allenai/olmocr/blob/f7cfe4c22098b154c76b6ec950d1c0a464eecf8d/olmocr/bench/README.md)
at the pinned commit, over all 1,403 pages. Rows marked * were reported by the systems' authors; Ai2 reproduced the
others.

| System | ArXiv | Old scans math | Tables | Old scans | Headers & footers | Multi column | Long tiny text | Base | Overall |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Mistral OCR API | 77.2 | 67.5 | 60.6 | 29.3 | 93.6 | 71.3 | 77.1 | 99.4 | 72.0 ± 1.1 |
| Marker 1.10.1 | 83.8 | 66.8 | 72.9 | 33.5 | 86.6 | 80.0 | 85.7 | 99.3 | 76.1 ± 1.1 |
| MinerU 2.5.4* | 76.6 | 54.6 | 84.9 | 33.7 | 96.6 | 78.2 | 83.5 | 93.7 | 75.2 ± 1.1 |
| DeepSeek-OCR | 77.2 | 73.6 | 80.2 | 33.3 | 96.1 | 66.4 | 79.4 | 99.8 | 75.7 ± 1.0 |
| Nanonets-OCR2-3B | 75.4 | 46.1 | 86.8 | 40.9 | 32.1 | 81.9 | 93.0 | 99.6 | 69.5 ± 1.1 |
| PaddleOCR-VL* | 85.7 | 71.0 | 84.1 | 37.8 | 97.0 | 79.9 | 85.7 | 98.5 | 80.0 ± 1.0 |
| Infinity-Parser 7B* | 84.4 | 83.8 | 85.0 | 47.9 | 88.7 | 84.2 | 86.4 | 99.8 | 82.5 |
| Chandra OCR 0.1.0* | 82.2 | 80.3 | 88.0 | 50.4 | 90.8 | 81.2 | 92.3 | 99.9 | 83.1 ± 0.9 |
| olmOCR, first release | 63.3 | 67.5 | 62.3 | 38.6 | 93.4 | 67.6 | 54.8 | 97.9 | 68.2 ± 1.1 |
| olmOCR v0.4.0 | 83.0 | 82.3 | 84.9 | 47.7 | 96.1 | 83.7 | 81.9 | 99.7 | 82.4 ± 1.1 |

That README also lists intermediate olmOCR versions.

## Results

The scores of the six readers, per category and overall, stand on the
[results page](../../docs/results.md#layout-of-pdf-pages-olmocr-bench). Both they and the published ones above cover all
1,403 pages, ours without OCR, the published ones read by OCR or vision models. Two things help to read them:

- **Headers & footers.** These tests require running heads and page numbers to be absent. Docling's layout model drops
  them. DocTwill leaves out those that the file's tags or its pages prove, and lists them in
  `metadata["page_furniture"]`.
- **ArXiv.** Xberg writes the formulas of the PDF text layer as LaTeX and is the only reader here that passes some of
  these tests.

## Commands

```bash
bash benchmarks/independent/setup.sh                       # scorer env, Chromium for KaTeX, data at the pinned revision
P=target/bench/envs/controller/bin/python                  # from benchmarks/speed/setup.sh
O=~/code/doctwill/dist/runs/bench/olmocr
$P -I benchmarks/independent/olmocr_bench.py prepare ~/code/doctwill/dist/independent/olmOCR-bench/bench_data $O --split all
$P -I benchmarks/independent/olmocr_bench.py convert $O --envs target/bench/envs --home target/bench/home
PLAYWRIGHT_BROWSERS_PATH=target/bench/playwright \
  $P -I benchmarks/independent/olmocr_bench.py score $O --scorer target/bench/envs/olmocr/bin/python
```

`score` writes `scores.csv`, `scores.md` and the scorer's full output `score.txt` into the scoring folder.
