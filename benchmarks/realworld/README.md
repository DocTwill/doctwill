# Real-world conversion benchmark

## Dev9 validation

The December 15 evaluation covers 1,250 distinct public files, including 570 PDFs. The final 100 were selected from new source groups, including 14 Taiwanese PDFs. We froze the manifest before changing the parser and checked the input hashes again before reading them. The previous 1,150 examples serve as regression data. The last two fixes addressed spacing and paragraph regressions on earlier inputs and a custom OCR provider setting. The final 100 had already been scored once, and we compared the final release with that first reading.

| Measurement | doc2mark 0.10.0 | DocTwill dev9 |
|---|---:|---:|
| Original 1,000 files, five workers | 187.35 s | 12.67 s |
| Median latency on 956 shared successes in that run | 43.82 ms | 4.20 ms |
| Nonempty, standalone | 1,191 | 1,232 |
| Mean token recall across 1,186 eligible pairs | 99.13% | 99.65% |
| Mean source triples retained in order | 89.51% | 89.32% |
| Exact numeric occurrences across 357 paired PDFs | 68,756 / 68,846 | 68,753 / 68,846 |
| Numeric occurrences preserved through TeamSync | 68,768 / 68,893 | 68,777 / 68,893 |
| TeamSync PDFs preserving every checked numeric field | 324 / 358 | 322 / 358 |
| Numeric occurrences in the final 100, shared successes | 12,587 / 12,607 | 12,599 / 12,607 |
| Labeled synthetic values with their row and headers after splitting | 1,107 / 1,438 | 1,438 / 1,438 |

The accuracy tests above disabled OCR. The native and application cohorts differ because a doc2mark standalone run hit a time limit. The Linux client had no office converter, which affects older file types. No live model was involved in the six provider protocol tests. They exercised the actual SDKs with local HTTP responses. Live OpenAI results below are from dev8. A version upgrade does not imply that other commercial endpoints have been tested live.

The [rule-based extraction notes](../../docs/rule-based-extraction.md) cover the algorithm sources, handling of partial tables and limitations. The independent layout case generator writes 32 borderless financial tables with varying column counts and positions. Verify the table geometry first. Supply application run names to the scorer for the downstream check. Each run must contain a compressed array of cleaned chunks per input under the dataset's evidence directory.

~~~sh
python benchmarks/realworld/aligned.py /tmp/aligned
python benchmarks/realworld/check_aligned.py /tmp/aligned
python benchmarks/realworld/check_aligned.py /tmp/aligned client-original client-nine-release
~~~

Every counted value must occur on the same line as its expected row name. Its column label and any spanning parent must occur in the same chunk. The geometry check compares native cells, row and column indices and the exact merge rectangles. The downstream check measures co-occurrence only. It cannot prove the accuracy of generated answers.

The original values and the tighter spacing analysis are reported separately. Run field_audit.py after facts.py with the same candidate name to see how much the scores change when prices and percentages require nearby signs and symbols on one physical source line. Missing values and blank forms can otherwise create false amounts across consecutive rows.

## Dev8 comparison

The local December 15 run used doc2mark 0.10.0 at 498a95c5 and DocTwill 0.1.0.dev8. Treat the original 1,000 documents and the subsequent 100 PDFs as development sets. The second set exposed a Markdown converter crash and spacing bugs. We froze a separate 50-PDF set after those fixes, with distinct source groups and hashes. No parser changes followed the 50-file test.

| Local OCR-free conversion | doc2mark | DocTwill |
|---|---:|---:|
| Original 1,000 inputs, five workers | 174.27 s | 12.40 s |
| Nonempty documents | 956 | 995 |
| Median over 956 shared successes | 41.14 ms | 3.99 ms |
| Source token recall over 951 pairs | 99.42% | 99.81% |
| Exact numeric matches across 206 PDFs | 49,171 / 49,231 | 49,182 / 49,231 |
| PDFs preserving every tested number | 192 / 206 | 190 / 206 |
| PDFs preserving every tested number in TeamSync chunks | 186 / 206 | 184 / 206 |
| Additional 100 PDFs, numeric matches after fixes | 2,177 / 2,182 | 2,106 / 2,182 |
| Final 50 PDFs, nonempty documents | 49 | 50 |
| Final 50 PDFs, median over 49 shared successes | 700.37 ms | 26.40 ms |
| Final 50 PDFs, mean token recall on paired inputs | 97.33% | 98.20% |
| Final 50 PDFs, mean three-token order recall on paired inputs | 89.15% | 88.80% |
| Final 50 PDFs, numeric matches across 30 eligible pairs | 4,821 / 4,826 | 4,815 / 4,826 |

The large-set doc2mark timing is reused from the dev7 comparison with the same environment, input hashes and five-worker settings. The 50-PDF comparison used fresh runs, DocTwill first. One doc2mark worker exceeded the memory cap on one input. Paired scores exclude this file. These are observed times on a shared Mac. The field checks count matching date, ID, currency and percentage occurrences per document, with source evidence from two independent readers. Exact field coverage and table associations still need review before an unconditional replacement.

### Rechecking OCR and TypeSafe

Run these from the checkout with both packages and their respective optional dependencies installed. The local OCR comparison requires Tesseract and the eng, chi_tra and cym language packs. The corpus path must contain the frozen 1,000 files, their text witnesses and the four previously identified image-only scans. The judge comparison takes a doc2mark checkout. It makes no model requests.

~~~sh
export CORPUS=/path/to/real-world-1000
export OMP_THREAD_LIMIT=1
python benchmarks/realworld/ocr_local.py /tmp/doctwill-local
python benchmarks/realworld/judge_parity.py /path/to/doc2mark
~~~

The local comparison renders 24 pages from 24 real PDFs into image-only PDFs, scores OCR output against source text and also measures six generated cases and four original scans. One low-confidence bilingual page triggered the primary-language retry. That change increased mean token F1 across 24 pages from 92.39% to 96.46%. Doc2mark reached 94.59%. One two-page original scan still required review. A total of 3,416 simulated TypeSafe decision comparisons on 427 inputs agreed, including question payloads, cache replay and action thresholds. This measures adapter parity only.

The optional live comparison sends six generated images to OpenAI through each library. It requires an OpenAI API key, incurs charges and uses a new output directory. The live command is separate from the local benchmark. Both agents use structured output. Doc2mark requests its raw document schema. DocTwill requests transcription and status only.

~~~sh
python benchmarks/realworld/ocr_openai.py /tmp/doctwill-live --live
~~~

The live gpt-5.4-mini trial used 12 requests. Both engines preserved 29 of 30 whole fields and 30 of 30 after allowing horizontal spacing. The Chinese date had spaces between digits. Summed latency was 20.31 seconds for doc2mark and 8.69 for DocTwill. Reported token totals were 38,819 and 5,833. The sample is small and network latency, schemas and output lengths all influence timings.

For separately frozen manifests, set DOCTWILL_BENCH_FILE_COUNT to the exact expected size and use an independent CORPUS directory. The standard run, score and facts scripts check the manifest length and uniqueness. A recorded failed conversion contributes zero facts. Unrecorded missing output still fails the check.

## Dev7 typed-loader checks

The [loader audit](../../docs/loaders.md) describes the routes. The typed timing includes open, table discovery, walking every row and reading the number of cell positions. Timing does not include digest calculation. Each version uses the same files and interpreter in an isolated process. The first reader alternates, and the next round reverses the order. Data comparison is a separate check. Ordinary extraction is measured independently with the Markdown loader.

~~~sh
b=benchmarks/realworld
python "$b/paired.py" target/before target/after "$CORPUS/paired-typed.json" --typed
python "$b/paired.py" target/before target/after "$CORPUS/paired-markdown.json"
python "$b/paired.py" target/before target/after "$CORPUS/typed-sample.json" --typed --sample 5 --reference /path/to/doc2mark
python "$b/paired.py" target/before target/after "$CORPUS/markdown-sample.json" --sample 5 --reference /path/to/doc2mark
python "$b/legacy.py" --compare-conversion
python "$b/run.py" typed-native typed-auto --split all --ext csv xlsx xls
python "$b/run.py" typed-native typed-converted --xls-engine libreoffice --split all --ext csv xlsx xls
~~~

Use separate local installs as described below. The reference sample selects the five lowest SHA-256 values in each format with a previously nonempty doc2mark result. This intentionally small comparison overrepresents costly legacy Office conversion. Use the full paired results for the previous-release comparison. All counts and timings describe the known corpus on one shared host.

The 335-file typed timing uses default reads. The strict journals use formula annotations and therefore hit the same 100,000-annotation ceiling on one workbook. Compare the converted journal against the original doc2mark hashes for exact compatibility. The default path can legitimately differ on BIFF8 data. Check the automatic journal separately against the BIFF source with xlrd. The audit checks original cell values and actual merge declarations first. It also counts display format changes and tiny floating-point differences when compared with the converted workbook. The unmodified strict verifier continues to reject any fingerprint difference.

## Dev6 comparison

The December 15 run compared the local macOS arm64 dev5 and dev6 wheels on the same 1,000 source files in CPython 3.12. The harness alternated two persistent workers, with only one timed conversion in flight. It reversed the order for each file on the second pass. The results below use the mean of the two times per file. Timing starts at the compatibility loader call and ends after accessing the Markdown string. It includes the file read. It excludes imports, worker startup, hashing, OCR, other model calls and index writes. The OS file cache was warm, and document caching was off. These are local observations on a shared host.

| Metric | dev5 | dev6 |
|---|---:|---:|
| Total conversion time | 53.06 s | 40.63 s |
| Median file | 3.87 ms | 3.52 ms |
| 95th percentile | 261.87 ms | 230.71 ms |
| Total for 320 PDFs | 42.39 s | 30.64 s |

The candidate was faster on 730 files. All 995 nonempty reads were retained. The existing PDF field probe found 42 additional matching occurrences across six documents and zero previously matched occurrences lost. The changes were nine dates, eight long digit sequences, 22 percentages and three currency amounts. These patterns are proxies. They cannot establish meaning, and extraction gaps remain. Table cell separators and list markers can affect the counts.

For a paired run, install each local wheel into a separate empty folder. Run from an environment with the same optional dependencies for both workers. Set `CORPUS` to the frozen data directory first.

~~~sh
python -m pip install --no-deps --target target/before /path/to/previous.whl
python -m pip install --no-deps --target target/after /path/to/candidate.whl
python benchmarks/realworld/paired.py target/before target/after "$CORPUS/paired.json"
python benchmarks/realworld/facts.py v6 --before quality --fail-on-loss
~~~

The last command expects the dev5 and dev6 compatibility runs in journals named `quality` and `v6`. For new versions choose new journal names. The pinned checks also cover separate row numbers and identifiers, a timeline split across fonts, euro amounts and percentage labels inside placed charts. They require the original frozen corpus.

## PDF field checks

The dev5 comparison reused the same 320 public PDFs from the original 1,000-file benchmark. The development set includes these files. Counts describe a regression run on known inputs. PyMuPDF and Poppler independently produced text. Only matching occurrences in both readers entered the denominator. 230 files contributed at least one occurrence. The new reader retained all previously matched occurrences in this comparison. Thirty-four documents still have one or more occurrences retained by doc2mark and missed by DocTwill.

| Pattern | Independent occurrences | doc2mark 0.10.0 | DocTwill dev4 | DocTwill dev5 |
|---|---:|---:|---:|---:|
| Complete calendar date | 2,328 | 2,297 | 2,035 | 2,281 |
| Digit run of length seven or more | 4,976 | 4,970 | 4,890 | 4,954 |
| Percentage | 20,750 | 20,741 | 20,519 | 20,700 |
| Currency amount | 21,177 | 21,163 | 21,135 | 21,135 |
| Number followed by a two-word label | 1,306 | 936 | 1,019 | 1,047 |

These patterns are intentionally narrow. Document-level frequency counts cannot distinguish repeated occurrences attached to the wrong field, validate reading order, or guarantee the correct sign, units or business meaning. Label patterns include ordinary prose. To catch consequential single-field losses, `check_fields.py` also checks five dates bound to their original reference numbers, nine numbered form labels and twenty table values bound to their headers and units. It checks extraction, table coordinates, source page and bounded layout chunks on two visually reviewed files. The pinned checks need the original corpus.

After collecting `witness`, `reference010` and compatibility-loader runs for both releases as described below, install PyMuPDF in the benchmark environment. The following commands assume those compatibility journals are named `span` (dev4) and `quality` (dev5).

~~~sh
b=benchmarks/realworld
python "$b/facts.py" quality --before span --reference reference010 --fail-on-loss
TIKTOKEN_CACHE_DIR=/tmp/data-gym-cache python "$b/check_fields.py"
~~~

For application checks, supply `--uploads` to `facts.py` with three saved application run names. Each input is a zlib-compressed JSON array of chunk strings in the corresponding evidence folder. No value is counted across a chunk boundary. Pass `--uploads RUN_NAME` to `check_fields.py` to require the same field relationships in the saved chunks.

The runtime diagnostic compares visible PDF spans and rendered output independently on each non-OCR page. A mismatch adds a warning and an entry in `numeric_review`. It can include formatting differences. The absence of a warning does not prove accuracy. The parser reports pages with recovered repeated glyphs in `restored_digit_pages` and pages read in reconstructed visual order in `reflowed_pages`. For raw text without OCR the dev5 run flagged 38 pages in 14 files across 10,322 pages. Invalidate previously cached conversions and rebuild affected text and chunks before relying on corrected output.

## Original benchmark

The local 2026-12-15 run compared doc2mark 0.10.0 (`498a95c5`) with the DocTwill 0.1.0.dev3 release wheel. All 1,000 inputs came from public catalogs. The corpus, fetched metadata, reports and source files stay outside Git. Each local manifest row contains the original URL, publisher, file size, split and SHA-256. The frozen manifest digest was `8cdb0be575409a5b9c88396ae32774c8b187785c719699e62717fd8e2365e1c8`.

## What the run established

| Check | doc2mark | DocTwill |
|---|---:|---:|
| Nonempty without OCR, 1,000 files | 956 | 995 |
| Median conversion on 956 shared successes | 40.52 ms | 6.09 ms |
| Mean source-token coverage on 951 eligible pairs | 99.42% | 99.80% |
| Mean numeric coverage on 865 eligible pairs | 96.24% | 99.51% |
| Mean adjacent-triple recall on 951 eligible pairs | 89.68% | 89.55% |
| Nonempty document layouts, 760 files | 754 | 756 |
| Matching typed workbooks with formulas, 335 files | 334 | 334 |
| Standalone layout BM25 top-five hits, 710 title queries | 458 | 452 |

The comparison uses the public Python compatibility loader on macOS arm64 and CPython 3.12. Five workers per engine measured file reading, conversion and Markdown access once per source. Worker start and imports were excluded. Runs overlapped other jobs, so the timings are indicative. Legacy DOC and XLS require LibreOffice in the reference environment. Those costs do not apply to every deployment.

All 956 shared successes differed in raw Markdown. 423 had the same normalized token multiset. Headings, table delimiters, JSON syntax, inferred PDF lines and repeating headers affect downstream chunking. No file met the declared material loss rule. One infographic had only 67.28% coverage with both tools. Revalidate retrieval before switching an existing index.

The 39 additional reads were 35 ODS files and four JSON files with a UTF-8 byte order mark. Both engines found no text in four scans and rejected one malformed XML file. The typed comparison matched 935,213 rows. Both strict reads hit the same 100,000-annotation ceiling on one workbook. Its ordinary read separately matched all 80,044 rows. The list, ZIP and TAR.GZ paths matched the individual native read statuses and Markdown digests for every input.

## Sampling and interpretation

The set contains 320 PDF, 200 XLSX, 140 DOCX, 100 PPTX, 85 CSV, 50 XLS, 35 ODS, 30 JSON, 25 XML and 15 DOC files. The collector uses publisher quotas, source checks, content deduplication, an 8 MiB file limit, 2 MiB text limit and 64 MiB expanded Office package limit. It excludes locked and macro-bearing packages. This is a stratified convenience sample, with possible shared templates. The 800 development and 200 holdout files were split by digest within format. A merged-cell issue and two image-limit layout failures surfaced on the first holdout run. The final results include those fixes and reruns. The holdout no longer represents an untouched evaluation.

Source checks use Poppler text in layout order, visible Office XML, XLS text from xlrd, LibreOffice for DOC, and independent structured text readers. Coverage counts matching token occurrences after Unicode normalization, case folding, markup removal and limited thousands separator normalization. Only documents with at least 20 source tokens enter the primary paired mean. Numeric coverage counts repeated digit runs with at least two digits. Order checks sampled adjacent token triples. These checks cannot establish correct dates, decimal scales, cell association, chart meaning, or human reading order.

The title probe searches aggregated layout chunk text with BM25. It only uses unique catalog titles with at least three distinct tokens on shared nonempty documents, with ties ranked against the target. It is a coarse lexical regression check. Real questions, semantic ranking and final answers need separate evaluation.

## Reproduce with a fresh output directory

Use a dedicated Python 3.12 environment with both distributions installed, including the reference format dependencies and DocTwill's utilities extra. Install Poppler and LibreOffice. Prepare the tokenizer cache once. Use an isolated runner for downloaded documents. The process watchdog enforces time and sampled worker memory limits. It does not isolate the host or disable networking.

~~~sh
export CORPUS="$PWD/dist/evaluation"
b=benchmarks/realworld
python -m pip install requests beautifulsoup4 psutil lxml xlrd tiktoken openpyxl python-pptx chardet
TIKTOKEN_CACHE_DIR=/tmp/data-gym-cache python -c 'import tiktoken; tiktoken.encoding_for_model("gpt-4o")'
python "$b/catalog.py"
python "$b/collect.py"
python "$b/collect.py" --fill
python "$b/collect.py" --freeze
~~~

Public catalogs change. A new collection gives a new sample. For the same inputs, start with the frozen manifest and its files instead. Run names resume existing journals. Choose a fresh prefix after changing a candidate or a fresh directory after changing the reference.

~~~sh
b=benchmarks/realworld
run=v3
python "$b/run.py" reference witness --split all --jobs 5
python "$b/run.py" base reference010 --split all --jobs 5
python "$b/run.py" compat "$run" --split all --jobs 5
python "$b/run.py" native "$run-core" --split all --jobs 5
python "$b/run.py" layout-base layout010 --split all --ext pdf docx pptx xlsx
python "$b/run.py" layout-native "$run-layout" --split all --ext pdf docx pptx xlsx
python "$b/run.py" typed-base typed010 --split all --ext csv xls xlsx
python "$b/run.py" typed-native "$run-typed" --split all --ext csv xls xlsx
python "$b/score.py" "$run" --split all
python "$b/batch.py" "$run-core"
python "$b/retrieval.py" "$run-layout"
python "$b/verify.py" "$run"
python "$b/report.py" "$run"
~~~

The verifier fails on missing or duplicate records, changed source or output digests, worker failures, previously readable documents going blank, typed mismatches, invalid layout spans, chunk or context budget violations and inconsistent batch results. It also flags losses of at least three percentage points of source coverage with at least three formerly retained occurrences missing. Inspect the per-file CSV for smaller losses, order differences and low coverage. The offline HTML report links to full Markdown as inert plain text.
