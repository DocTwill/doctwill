# Reading order in scholarly PDFs

This paired test measures the row evidence available to a downstream chunker. The score counts intact sequences anywhere in a document. It says nothing about whether retrieval selects the right chunk, a particular cell has the right coordinates, or all column headers are recoverable.

## Results

| Cohort | PDFs | Eligible rows | Raw output, baseline → candidate | Visible rows, baseline → candidate |
|---|---:|---:|---:|---:|
| Development | 188 | 7,643 | 3,013 → 5,263 | 3,906 → 6,156 |
| Held out for this change | 661 | 25,497 | 9,881 → 16,807 | 12,385 → 19,311 |
| Full | 849 | 33,140 | 12,894 → 22,070 | 16,291 → 25,467 |

On the held-out files, visible-row recall rose from **48.57% to 75.74%**. Of those files, 243 gained matches and two lost matches. On all 849 papers, the candidate recovered 9,176 more row sequences under either scoring method. The number of native geometric tables stayed at 847. Reading order changed on 674 pages. The new reader uses repeated column positions to check whether the order of painted spans preserves rows better than the default column layout. It leaves the existing ruled-grid renderer in place.

[Per-paper scores and output hashes](per-paper.csv) · [All metrics by split](summary.csv) · [Timing by split](timing.csv)

Read the other measures alongside the gains. Across all documents, matching body words decreased by 65 of 4,214,043. The numeric total increased by 13 of 212,433, with eight PDFs losing numeric matches. Table caption matches increased by 48 and figure caption matches by eight. Vocabulary, captions and reference text can still change when adjacent spans are regrouped. Some subscript or superscript runs remain detached. The output contains ordered text fragments where a reliable full grid could not be established.

The separate [continuation replay](../../../complete/pages.py) kept all 1,818 labeled page pairs. True links increased from 769 to 776 of 1,076. There were 21 new true links and 14 formerly correct links were missed. False links increased from two to three among 742 negatives. Both endpoints had identified table blocks on 542 positive pairs, up from 394. This checks page associations. Complete cell geometry needs a separate test.

## Method

- Use the [original publisher PDFs](../../../complete/papers.jsonl) with [pinned JATS witnesses](../../../domains/scientific/witnesses.jsonl). The [cohort](../../../domains/scientific/README.md) has unusually many cross-page tables.
- Use only files whose SHA-256 begins with 0, 1, 2 or 3 for developing this change. Freeze the reader before scoring the remaining hashes, 4 through f. This is a split for the current experiment. The broader corpus already appeared in earlier evaluations.
- Verify each PDF digest before loading the file with both native readers. Check the XML digest and score against JATS after both reads. The reader receives only the PDF path. No model, external OCR or witness content is used in extraction.
- The [existing scorer](../../../domains/scientific/papers.py) checks authored row order across at least three populated data cells with at least five normalized tokens and a numeric token. A repeated sequence can match several source rows. For the raw score, markup tag names can interrupt that sequence. The additional visible score replaces HTML table tags with spaces, decodes HTML entities, and runs the same row check. This normalization covers only those tags and entities. Other metrics keep the original scorer unchanged.
- Counts are pooled over source items. The improved and regressed columns count PDFs. The output hashes cover UTF-8 document content. The numeric review field counts unmatched values in the reader's own diagnostics, separate from the JATS metric.

## Timing

Each worker runs both loaders on each PDF, alternating the first reader by manifest index. The timer covers native loader construction and a single default load. It excludes hashing, scoring and Python metadata access. Four processes were used on macOS arm64 with other jobs running. The sums are accumulated load times across workers. The interval uses 1,000 paired document resamples and the 2.5th and 97.5th percentile positions, with seed 1.

Median load time moved from 117.56 to 116.26 ms. Total measured time increased 0.79%, with a paired interval of −3.13% to +4.22%. On the held-out split the increase was 2.97%. A [second full replay](timing-rerun.csv) reproduced all 849 pairs of content hashes and every score. The aggregate load time moved in the opposite direction on replay (−0.82%). Neither run demonstrates a reliable speedup.

## Replay

To regenerate the two aggregate CSVs from the recorded measurements with Python 3.10 or newer, no native extension is required.

~~~sh
P=benchmarks/chunking/rag/pdf
python "$P/paired.py" summarize "$P"
~~~

For a fresh run use the dev7 benchmark bundle with `corpus/files/<sha256>.pdf` and `jats/<PMC-ID>.xml`. Set `BUNDLE` to that folder and `WHEEL` to the matching official dev7 wheel for this Python ABI and platform. Use a clean environment with Maturin and lxml. Build the candidate from the checkout and unpack the old wheel separately.

~~~sh
P=benchmarks/chunking/rag/pdf
BASE=target/paired-pdf/dev7
python -m zipfile -e "$WHEEL" "$BASE"
maturin develop --release --locked
python -I "$P/paired.py" run "$BUNDLE" "$BASE"/doctwill/_native*.so target/paired-pdf/development
python -I "$P/paired.py" run "$BUNDLE" "$BASE"/doctwill/_native*.so target/paired-pdf/full --jobs 4 --frozen
cmp "$P/summary.csv" target/paired-pdf/full/summary.csv
python -m pytest bindings/python/tests/test_pdf_row_order.py
~~~

Install ReportLab and pytest to run the generated PDF controls. They include rotated text, missing headers, wrapped cells, column-major ordering and independent columns of prose. The replay prints both native binary digests. Build paths and toolchain versions can change binary hashes and timings. The release version string was unchanged during development. On both builds, a few unsupported font maps caused the optional secondary PDF library to print a caught panic message. The main reader completed all 849 pairs.

| Recorded artifact | SHA-256 |
|---|---|
| dev7 macOS arm64 wheel | `d92e94165f094acff07664f24a6cbf43fae93ff282e962740bf39c6afb1b7ea8` |
| Baseline native extension | `8a0091b3b4d76b6af08a4bbb38e21b736fd35efbe13a3ef40c75181ba29f00ee` |
| Candidate native extension | `5da661bc4e59c2f2afb37b5dba39942864758f9bc52e606b22a5b3cde47fa625` |
| Candidate pdf_row_order.rs | `6a8e296fdf460062a62de975f856eca63c4620be6324be87d473ba1c66c46e15` |
