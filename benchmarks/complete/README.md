# Complete benchmark · 0.2.0.dev8

16 December 2026, Apple Silicon, CPython 3.12.12. [Open the offline report](report.html) in a browser or use the [per-cohort table](summary.csv). This update reruns the generated suite, field replay and 549 older Office sources. The [dev5 comparison](../extraction/baseline/complete-summary.csv) is preserved. Separate engine timing, prior CAD, legacy DOC and supplemental profiles remain historical dev5 runs. No model, macro, external workbook link or data refresh was invoked by the evaluation. OCR has its [own archived scorecard](../rules/results/ocr.csv).

**Read the [32-format comparison and token budget study](../extraction/README.md) alongside these structure checks.** Scores count different objects. Correctly reading an input, locating an item and reconstructing an entire table are separate tests.

## Run it

Install the checkout as in the [offline instructions](../rules/README.md) and add the two document writers. The generated suite is self-contained once dependencies are installed.

~~~sh
python -m pip install -r benchmarks/complete/requirements.txt
python -I benchmarks/run.py --complete
~~~

This also runs the original offline suite. Results are written under `target/benchmarks/rules`. Use `--out DIRECTORY` to redirect output. Only a deliberate `--record` updates the reference ledgers. The runner checks row contents rather than elapsed times. Unknown files, hash failures and dropped records are errors. Tests of negative and positive scoring controls are in [test_scoring.py](test_scoring.py).

To add the 2,736 new public inputs and the earlier 14 public workbooks, download the pinned sources separately. About 3 GB of downloads and additional working space are needed. Keep untrusted inputs isolated. Do not enable macros or external data refresh. The CAD reference decoder is a separate, locked Rust program.

~~~sh
set -eu
python -m pip install -r benchmarks/complete/public-requirements.txt
CARGO_TARGET_DIR="$PWD/target" cargo build --locked --manifest-path benchmarks/accuracy/oracle/Cargo.toml
python benchmarks/complete/download.py target/field
python benchmarks/rules/public.py target/public-books
python -I benchmarks/run.py --complete --public target/public-books --field-data target/field --out target/verified
~~~

A machine that holds the [local data](../local_data.py) rebuilds both input folders from the frozen corpus without a download. Each file is checked against its hash.

~~~sh
python benchmarks/local_data.py view field target/field
python benchmarks/local_data.py view public target/public-books
~~~

The second command below adds the binary Word proxy. The first explains additional formula coordinates for the new workbooks. Use LibreOffice for the DOC reference. These reports are diagnostic and separate from the portable snapshot check.

~~~sh
python benchmarks/complete/arrays.py target/field/rich target/verified/arrays.csv
python benchmarks/complete/legacy.py target/verified/legacy.csv --fresh target/field/government
python benchmarks/complete/report.py
~~~

The report builder uses the committed reference ledgers by default. The public replay runs without network access once fetched. It checks the contents of local files, refuses silent substitutions and uses the installed reader. A publisher can still withdraw or replace a source. The large files are outside Git. The durable artifacts are the source metadata, hashes, generators, scorers and result ledgers.

## New sources

The manifests were built before scoring each cohort. Membership was based on source, format, topic, file size and package validity. Files were deduplicated by SHA-256 against the previous corpora and each other. The 2,736 count is distinct byte content. Different files can share authors, templates, images or even represent the same underlying design.

| Cohort | Files | How to interpret it |
|---|---:|---|
| [Government](manifests/government.jsonl) | 927 | 412 Taiwan, 131 Australia, 122 Canada, 100 California, 56 UK, 54 US IRS, 52 US Federal Reserve. Separate public catalog groups. |
| [Office, business and design files](manifests/rich.jsonl) | 741 | 67 XLSM, 165 XLSX, 30 XLS, 98 DOCX, 109 PPTX, 238 DXF and 34 DWG. Includes public business examples and software test fixtures. |
| [City of San Diego CAD blocks](manifests/civil.jsonl) | 219 | Distinct drawings from the [city CAD resource archive](https://www.sandiego.gov/ecp/edocref/drawings), with both member and parent archive digests. |
| [Research papers](papers.jsonl) | 849 | Original PDFs from [PMC](https://pmc.ncbi.nlm.nih.gov/tools/pmcaws/), evaluated using the [PubTables-v2 test annotations](https://huggingface.co/datasets/kensho/PubTables-v2/tree/aa575e798cb00a296925e2086addb3e3fd9a1903). |

The [government catalog](https://data.gov.tw/datasets/datasets_download) and [US open-data portal](https://data.chhs.ca.gov/) supply part of the field set. The source tables include exact URLs. Selected projects include [Power BI Desktop samples](https://github.com/microsoft/powerbi-desktop-samples), [Business Central samples](https://github.com/microsoft/BCTech), LibreCAD, QCAD, Voron and Office library fixtures. Selection was deliberately biased toward feature-rich files and available independent references. These are diagnostic data, not a random estimate of customer traffic.

**Two extraction exceptions** remain in 2,736 files. One DOCX exceeded the 32-level nesting limit and one legacy XLS was locked. Two previously unreadable ExcelJS XLSX fixtures now open with warnings about worksheet ranges or visibility metadata. Blank content and partial outcomes stay in the ledger.

## Office and CAD

The combined Office totals use [549 regression inputs](results/regression.csv) in addition to new files. The CAD results in the dashboard use only the new set. An extra [290 earlier CAD sources](results/cad-previous.csv) were rerun separately with the optional legacy converter disabled. Repeated results from the same file never count as additional input files.

| Measurement | New inputs | New plus previous Office inputs |
|---|---:|---:|
| DOC whole tables against a LibreOffice proxy | 34 / 41 | 58 / 65 |
| DOCX whole tables | 207 / 218 | 757 / 794 |
| DOCX values at the correct location | 5,249 / 5,262 | 20,562 / 20,681 |
| PPTX whole tables | 19 / 19 | 283 / 283 |
| XLSX primary picture bytes and anchors | 56 / 56 | 114 / 114 |
| XLSX chart anchors | 60 / 60 | 110 / 110 |
| XLSX series references | 218 / 218 | 428 / 428 |
| XLSX cached points, binary numeric comparison | 36,086 / 36,086 | 59,623 / 59,623 |
| XLSX hierarchical category points with level and index | 16,859 / 16,859 | 16,859 / 16,859 |
| XLSM explicit visible formula locations | 27,878 / 27,878 | 35,498 / 35,498 |
| XLSM static procedure declarations | 1,808 / 1,808 | 2,108 / 2,110 |
| XLSM static button targets | 47 / 47 | 137 / 137 |

- [Office scorer](office.py). Compare tables in document order or slide and frame order. The whole-table score compares a multiset of populated or merged anchors with their row, column, spans and normalized text. Unit blank cells are not scored. Empty reference grids are excluded. Nested Word text belongs only to the closest table cell. DOC conversion is an indirect reference. DOCX and PPTX read the source XML directly. One over-nested DOCX failed the independent XML reader too. Of 284 DOCX and 210 PPTX files, 162 and 67 respectively supplied eligible tables. These tables are clustered by file.
- 75 new XLSX files contained scorable drawing objects. Pictures require matching worksheet, both declared corners and byte hash. Both compatibility fallback pictures are preserved separately. Cached points require the series, axis, index and value. Binary and exact comparisons now agree. Multi-level category scores additionally require level ordinal. The reader also emits points outside the reference (4 XLSX and 186 XLSM across cohorts). Full recall cannot establish the validity of those extra points.
- 52 of the new XLSM files came from California health reporting datasets. Another five were classified as business examples. 66 of 67 had an embedded VBA project. Across all 103 XLSM files, 95 had VBA, including one unreadable project. Procedure checks use independently decoded module and procedure names. Control checks compare explicitly declared macro targets on visible sheets. The [array follow-up](results/arrays.csv) accounts for 6,202 additional native formula locations in eight files. They were covered by source array ranges. Formula location is not calculation accuracy.
- Ten workbooks are official Microsoft Power BI sample XLSX inputs. Three XLSM files contain an internal model part. 56 XLSM files contain pivot definitions. This tests the workbook surface only. It does not establish Power BI export lineage, PBIX parsing, Power Query refresh, DAX results, pivot recalculation or VBA runtime behavior. 23 XLSM files and 43 binary XLS files have creation metadata dated 2006 or earlier. Such dates can come from templates and do not prove the age of the current workbook.
- [CAD checks](real.py) cover 491 new files. Cadkit supplied comparable visible top-level geometry in 257 of them. Matching required handle, family, layer and coordinates. All 28,722 reference primitives matched, while the reader reported 28,772 comparable keys. Additional objects lack independent confirmation. Separately, ezdxf checked 644 / 681 DXF annotation identities, 480 / 491 annotation texts, 132 / 136 named inserts and 133 / 136 transforms. Transforms compare the origin and three unit axes at absolute tolerance 1e-6 and relative tolerance 1e-9. Five DXF annotation references failed independently. Four new drawings were marked partial. Geometry agreement cannot establish the meaning of a drawing, an assembly BOM or a dimension tolerance. The [assembly audit](../extraction/results/cad_assembly.json) independently matches 186 / 189 DXF paths including source handles and 189 / 189 without handles. It checks DWG assembly consistency internally.

## Rule challenges

[Individual observations](results/probes.csv) · [54 metrics](results/metrics.csv) · [Table geometry](results/tables.csv) · [Chunk fidelity](results/table_chunks.csv)

- **Complex tables.** 144 merged grids across DOCX, PPTX, XLSX, HTML and digitally ruled PDF. Both Markdown and native output retained every grid and all 5,788 merge rectangles. Both chunk paths passed for every merged grid. All ten plain controls also passed. The [independent public Office check](results/office.csv) matched all 2,513 XML-declared spans in 98 files. The generated cases reuse 32 logical layouts. The [borderless suite](results/borderless.csv) kept 1,438 values in 245 ordered rows. Twelve [column-order controls](results/order.csv) passed.
- **Continuation.** The twelve generated three-page ledgers retained 288 / 288 rows and source citations. All 48 repeated-header rows and all 48 omitted-header rows have the proper header. The six first data records on headerless pages stayed data.
- **Independent page pairs.** Of 878 candidate papers, 26 exceeded 12 MiB and three URLs returned 404. Of [849 read](results/papers.csv), 811 have [1,818 annotated page pairs](results/pairs.csv). There are 1,076 positives, 542 with a native table on both pages. The graph linked 776 positives and 3 of 742 negatives (72.1% recall, 99.6% precision). Among true links, 326 connect two native tables, 134 connect one table and one text fragment and 316 connect two fragments. Page-pair labels do not certify grid reconstruction or the exact table on a multi-table page. A separate caption-only heuristic matched 366 positives and zero negatives. These labels were available during development.
- **Hierarchy, cross-references and isolation.** All 60 generated paths matched. All 36 resolvable internal references reached the expected destination. The 12 missing targets remained unlinked. The [public HTML audit](../extraction/results/public-xrefs.csv) checks emitted edges only.
- **Single-packet evidence.** 29 / 29 orders include site, SKU, referenced rate, source sheet and cell at each of 1,024, 2,048 and 4,096 serialized JSON characters. All 96 packets meet their limits. The [ingestion comparison](../extraction/README.md) uses token limits on index passages instead.
- **Data types, language and dirty inputs.** 256 / 256 displayed worksheet values and 255 / 256 strictly typed values matched. Zero percent was numerically correct but came back as integer zero instead of float zero. This checks unit text, not unit conversion. All 160 multilingual text fields, 160 cited chunks and 16 horizontal or vertical Japanese PDF checks passed. The vertical probes use a digital text layer. Ten recoverable inputs, ten explicit rejections and a mixed-archive failure isolation case passed.
- **Scale and conversion.** Every generated CSV and JSONL row matched for 100,000 rows each. Four archive containers retained member order and content on 200 members each. [Single-run timing](results/scale-timing.json) includes validation work and is not a throughput guarantee. The [100-file comparison](results/engines.csv) used three warm batch passes in isolated environments. DocTwill dev5 took a median 0.625 seconds, doc2mark 0.10.0 took 9.694 seconds and MarkItDown 0.1.10 took 8.483 seconds. DocTwill had 99.93% reference token recall. Three-token order was slightly lower than doc2mark, 94.04% versus 94.45%.

## Existing corpus replays and scope

The supplemental runner [replay.py](replay.py) takes a profile, a local dataset root and a new output folder. The `outline` profile expects `pdf/` from the [PDF data instructions](../outline/README.md). The `sources` and `extended` profiles use `gov/` for the original 1,000 files and independent witnesses, `domain/` for the 82 previously frozen files and labels, `cad/` for the earlier drawings, scenes and holdout workbook set, and `additional/` for the [cross-format inputs](../cross_format/README.md). They use local directory symlinks. Use [regression.py](regression.py) to recheck the earlier Office subset. Third-party conversion tools and data witnesses are needed only for those extended checks. See [engine comparison](../engines/README.md) for the isolated timing protocol. This run selected only doctwill, doc2mark and markitdown with the current checkout installed in the doctwill environment.

The original [1,000-document text audit](results/retention.csv), [82-file graph audit](results/graph-files.csv), [85-PDF comparison](results/outline.csv) and [cross-format run](results/extended.csv) were replayed separately under dev5. Their counts are not added to the 2,736. OCR is excluded throughout. No generated answer is graded, and no model is used for policy selection.
