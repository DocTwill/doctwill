# DocTwill 0.2.0.dev6 · default ingestion and extraction

[Interactive offline report](../complete/report.html) · [32-format results](results/formats.csv) · [Per-file references](results/files.csv) · [Default usage](../../docs/ingestion.md)

The same call, `doctwill.ingest(path)`, processes each input. The default cap is **4,096 ordinary o200k tokens per index passage**. Structured packets have a separate space allowance. OCR was off. No prompt, automatic model selection, generated response or embedding service contributed to the results.

## How much fits in a single retrieval result?

For the [paired test](results/paired.csv) we ran the **same 3,005 inputs** at each size and compared the sources, including repeated encodings, by group, format, content hash and multiplicity. A policy is fixed across all formats. The [summary](results/budgets.csv) includes each format and all statuses. We did not retry individual files with a hand-picked configuration.

| Outcome | 2,048 | 4,096 (default) |
|---|---:|---:|
| Input cases | 3,005 | 3,005 |
| OK | 2,469 | 2,473 |
| Partial | 302 | 298 |
| Needs OCR | 197 | 197 |
| Empty | 35 | 35 |
| Read error | 1 | 1 |
| Stopped by a limit | 1 | 1 |
| Cases with index passages | 2,771 | 2,771 |
| Total index passages | 1,974,164 | 1,938,308 |
| Passages without a source | 0 | 0 |
| Passages over the limit | 0 | 0 |
| Document-local source IDs cited | 2,537,589 | 2,537,589 |
| Source IDs cited in more than one packet | 23,185 | 1,172 |
| Packets with counted context omissions | 0 | 1 |
| Individual context references omitted | 0 | 1 |
| Packets without a context field | 0 | 0 |
| Packets with clipped structured evidence | 4 | 2 |
| Packets with partial JSON records | 298 | 149 |
| Files with at least one of those packet limitations | 18 | 14 |

At 4,096, one DWG (digest prefix `d35aa5de9`) had two packets with clipped evidence. Another (`6ff724f6e`) omitted one context node. The 149 partial JSON fragments came from 12 cases. These are explicitly marked in the output. The optional secondary PDF decoder also logged eight caught missing-font-map panics across the two runs. Its fallback kept the primary reader active. No exception escaped the public iterator in this replay. A warning-free outcome does not guarantee full extraction.

A source ID repeated in multiple packets can reflect a split or a useful repeated caption or table header. The omitted-node count explicitly measures nodes that the packet could not hold. An incomplete-evidence warning means some structured metadata was dropped. A partial record is a JSON record split across packets. Other limitations, including unavailable cached formula inputs and partial drawings, remain in `incomplete`. These indicators overlap. None measures whether a reader would answer correctly.

The default uses at most `max(4096, 8 * chunk_size)` tokens for compact packet JSON. A dense grid can encode a row, column, span and text for every anchor. A drawing can carry a long vertex list. A [preliminary three-times allowance](baseline/packet-3x.csv) clipped 231 packets at the same 4,096 passage limit. Reproduce that historical diagnostic by substituting `size * 3` for `size * 8` in the private `_packets` call in a disposable dev6 checkout. The public API has no separate packet-size setting.

[Long-record controls](results/long-records.csv) store the same work order, event codes and disposition in CSV, JSONL, HTML, PPTX, XLSX and DOCX at eight lengths from 4 to 512 events. We require both identifiers and every event code in one cited primary text. An end marker alone does not pass. This measures extraction and packing, without a search step. It does not grade every word of the inspection notes. All required markers can be recovered across packets in all 144 runs.

| Passage limit | Whole record in one packet | Finance, 8,192 total | Finance, 32,768 total | Taiwan specification, 8,192 total |
|---:|---:|---:|---:|---:|
| 256 | 18 / 48 | 41 / 94 | 65 / 94 | 262 / 291 |
| 2,048 | 36 / 48 | 30 / 94 | 48 / 94 | 261 / 291 |
| 4,096 | 42 / 48 | 30 / 94 | 48 / 94 | 261 / 291 |

The [retrieval test](results/retrieval.csv) indexes passages returned by the actual ingestion API on 85 PDFs. It reuses [FinanceBench and Taiwan MIG](../outline/README.md) with a document-scoped lexical ranker. Score all required evidence pages for 94 held-out FinanceBench questions and the field, code and page for 291 Taiwan probes. The 56 finance development questions remain in the CSV. The reading budget includes primary passages and inherited heading text, excluding full JSON metadata. [8,192-token queries](results/queries-8192.csv) · [32,768-token queries](results/queries-32768.csv). These are retrieval proxies. They do not measure vector recall, model context limits or answer quality. Smaller chunks can retrieve more pages with the same reading budget.

The [controlled field test](results/controlled.csv) includes 150 documents across finance, legal, science, patents, manufacturing and utilities. It checks the preceding scope, field and adjacent value, including incorrect extras. There are 24 non-image formats plus a second DXF encoding. The native reader, 2,048 and 4,096 each preserve 2,250 / 2,250 known facts with zero extra associations in this small matched set.

## Source fidelity and structure

The [dev5 baseline](baseline/files.csv) and [dev6 ledger](results/files.csv) use the same independent references. The [field benchmark](../complete/README.md) supplies 2,736 distinct sources. We added 67 public fixtures, ten PPS conversions and 192 images derived from 24 SROIE receipts. That makes 3,005 input cases, 2,989 distinct byte hashes in this run. Re-encodings are correlated. The corpus includes government publications, research papers, industry examples and parser test fixtures. It is not a statistical sample of production traffic.

- [Per-format scores](results/formats.csv) cover all 32 canonical names. The native reader opened 3,003 of 3,005 inputs. A locked XLS and an intentionally deeply nested DOCX remained blocked. Every file stays in the ledger. 2,664 have comparable, nonempty reference content. Of the remaining 341, 333 have empty references for this particular metric and eight could not be independently decoded.
- **Text** uses a multiset intersection of normalized tokens relative to a source-side reference. We separately compare contiguous three-token sequences. References include Poppler, source XML, independent spreadsheet, MIME and OLE readers and LibreOffice exports. Macro recall is the mean over scorable files. Micro recall weights by reference item count. Additional text can coexist with high recall. Neither measure certifies exact positions or all relationships.
- **Images** compare independently decoded RGB pixels, allowing a difference of at most three in each channel. The audit explicitly requests decoded images from the native loader. OCR and visual understanding are outside this score. The default ingestion path routes untranscribed images to `needs_ocr`.
- **CAD** compares reference primitives by handle, type, layer and coordinates at absolute tolerance 1e-6 and relative tolerance 1e-9. Only 257 drawings have eligible geometry. [Assembly validation](results/cad_assembly.json) is separate. All 491 drawings passed internal checks. Among 233 readable DXFs, 186 of 189 full placement paths including handles matched, or 189 of 189 without handles. Three attributes and 220 declared unit codes matched. Five DXFs could not be read by ezdxf. Four DWGs were partial. DWG placement semantics still lack an independent field oracle.
- **Limitations** include six legacy PPT files with 49 / 78 matched tokens. Dynamic dates rendered by LibreOffice account for 12 missing tokens and a legacy Microsoft Graph chart for 17. For EML, the strict reference includes HTML head, CSS and script content excluded by the reader. Neither score has been adjusted to remove these discrepancies.

[Structural comparisons](../complete/summary.csv) include 757 / 794 complete DOCX tables, 283 / 283 PPTX tables and 59,623 / 59,623 reference XLSX chart points. The [old ledgers](baseline/complete-summary.csv) use the same reference counts. The [cross-page labels](../complete/results/pairs.csv) distinguish native tables from text fragments. The [HTML destination audit](results/public-xrefs.csv) verified all 1,311 emitted references across 13 files, including files with zero links. It does not supply a denominator for missing links.

## Reproduce

Use Python 3.12 with the current checkout. The small controlled tests use only local inputs. Run from the repository root.

~~~sh
set -eu
python -m pip install ".[utilities]" -r benchmarks/complete/public-requirements.txt pillow-heif==1.9.0
Q=benchmarks/extraction
O=target/extraction-run
mkdir -p "$O"
python -I "$Q/controlled.py" "$O/controlled.csv"
python -I "$Q/long_records.py" "$O/long-records.csv"
python -I benchmarks/run.py --complete --out "$O/complete"
~~~

For the public replay, first acquire [the complete field set and CAD oracle](../complete/README.md#run-it), [original 1,000-file corpus](../realworld/README.md), [outline files](../outline/README.md) and the [domain sources](../domain/README.md). Set `FIELD` to the folder with government, rich, civil and papers subdirectories. Set `CORPUS` to the historical corpus with `files/`. Set `OUTLINE` to the folder with the 85 PDFs and question file under `files/`. Set `DOMAIN` to the directory containing frozen and fresh domain inputs. Install Poppler and LibreOffice on PATH. Source verification stops when a pinned original changes. These commands fetch only the supplemental public files and generate the comparison encodings.

~~~sh
X=target/extraction-extra
python benchmarks/cross_format/fetch.py "$X" --render
python benchmarks/cross_format/fixtures.py "$X" receipts
python "$Q/slides.py" "$CORPUS" "$X"
~~~

Once these inputs are present, reuse the same generated binaries and rendered references across versions. LibreOffice dates and package timestamps, codecs and source availability can vary. Cache the tiktoken o200k vocabulary for the independent retrieval counter before running offline. The library's Rust counter embeds its vocabulary.

~~~sh
python -I "$Q/audit.py" "$FIELD" "$X" "$CORPUS" "$O"
python -I "$Q/defaults.py" "$FIELD" "$O/paired.csv" --extra "$X"
python -I "$Q/budgets.py" "$O/paired.csv" "$O/files.csv" "$O/budgets.csv"
python -I "$Q/cad_assembly.py" "$FIELD" "$O"
python -I "$Q/xref_audit.py" "$X" "$DOMAIN" "$O/public-xrefs.csv"
python -I "$Q/retrieval.py" "$OUTLINE" "$O"
python benchmarks/complete/report.py --ingestion "$O" --out "$O/dashboard"
~~~

The dashboard combines the newly measured ingestion data with the committed complete-suite ledgers. To compare dev5, use a second environment built from commit `47759f6`. With that interpreter, run the current `audit.py` against the same files into a separate destination. Run `cad_assembly.py FIELD OLD --capture` with dev5 and pass `--baseline OLD/cad_baseline.jsonl` to the candidate. The separate [low-level graph size study](results/size-retrieval.csv) uses `outline/prepare.py` in context mode for 256, 512, 1,024, 2,048 and 4,096 tokens followed by `outline/sizes.py` at 8,192. It is separate from the public ingestion API results.
