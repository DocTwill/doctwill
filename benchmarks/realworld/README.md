# Real-world conversion benchmark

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
