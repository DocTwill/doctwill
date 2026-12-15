# Office source questions

These questions measure recoverable content and layout. Generating an answer key alone establishes no engine accuracy. The generator never imports DocTwill, reads an extraction result, calls an external service or executes document code.

## Reproduction

The recorded run used macOS, Python 3.12.12, lxml 6.2.1, olefile 0.47 and LibreOffice 26.2.1.2. Run from the project root with the multi-format corpus manifest and its sibling files directory already present.

```sh
python -m pytest -q benchmarks/qa/test_office.py
python benchmarks/qa/office.py target/multi7/all \
    --output target/multi7/qa/office.jsonl.gz \
    --ledger target/multi7/qa/office-audit.jsonl
```

The optional `--cache` stores legacy conversions locally for repeat runs. Use a new directory to verify cold conversion. The default deletes temporary conversions. Keep proxies, archives and per-file ledgers out of git. All input SHA-256 values must match both the manifest and the filename.

- DOCX, PPTX, ODT and ODP use the original XML parts. Presentation order comes from slide relationships. Word rows and cells can be wrapped in structured document tags. Nested tables retain independent coordinates. A depth-limited event reader handles extremely nested Word text without inferring its table geometry.
- DOC, PPT, PPS and RTF use a separate LibreOffice conversion. The script skips OLE VBA storage, runs a fresh macro-disabled user profile and uses the macOS sandbox to deny outbound IP traffic. Legacy references are proxies. Font substitution, pagination and conversion failures may affect them. One header-only RTF is checked against the source bytes directly because the proxy lost its header.
- Questions cover body text, field values, linked running text, headings, diagram nodes, embedded pictures and chart caches. Chart answers refer to cached values and raw point indices. External relationships are ignored. No OCR or interpretation of image pixels occurs.
- The rule generator limits each file to 50 distinct prompts and spreads samples across question kinds and source positions. It leaves sparse files short. Comparisons require consistently ordered fields in at least three numbered sections and unique numeric extremes. Numeric IDs are compared as printed integers, without assuming an economic or physical interpretation.
- This is an extraction task suite. The grid controls contain coordinate-like values, and paragraph completion questions can be answered with literal text. Report these separately from semantic reading and from real-world material. Six PPT/PPS pairs share byte-identical source data. Keep those pairs and matched controls together when splitting the corpus.

## Source and scoring conventions

`origin=agent` identifies questions written by an AI reviewer after inspecting specific source passages or legacy proxies. The short reviewed set is in [office_review.txt](office_review.txt), keyed by full content filename. Every answer is checked against the indicated location on regeneration. A literal match checks provenance only. No human review is asserted. The remaining `origin=rule` rows are generated from independent source facts.

Slide, shape, table, paragraph and R/C coordinates are one-based. Word body paragraphs count nonempty paragraphs outside tables. Shapes and presentation paragraphs use XML record order. A query about a covered coordinate points back to the top-left merged anchor. Grid ranges include both endpoints. A comparison locator spans source paragraphs and names its field.

| Scoring | Required evidence |
| --- | --- |
| `located_text` | Match the requested value with the named source location and scope. Normalize whitespace. |
| `grid_range`, `grid_dimensions` | Compare the rectangle or logical shape after expanding merged coverage. |
| `integer` | Derive the count within the requested scope. |
| `cached_value` | Match the series, zero-based point index and cached value. |
| `comparison`, `ordered_list` | Recover all relevant field associations, then compare or list them in the requested order. |

A repeated answer elsewhere in the file provides no evidence for the requested location. The benchmark excludes dynamic Word header/footer fields because page numbers can change on a fresh conversion. Two independent runs with separately converted legacy files produced the same compressed SHA-256, `24d785f24b42fd013f63009b7424ebab8056e9eb717dd0c649690635f3d23d75`.

## Recorded coverage

| Format | Files | 30–50 QA | 1–29 QA | 0 QA | Questions |
| --- | ---: | ---: | ---: | ---: | ---: |
| DOC | 37 | 28 | 9 | 0 | 1,342 |
| DOCX | 685 | 567 | 112 | 6 | 28,794 |
| PPT | 18 | 6 | 12 | 0 | 228 |
| PPS | 16 | 15 | 1 | 0 | 624 |
| PPTX | 611 | 516 | 85 | 10 | 25,866 |
| ODT | 17 | 6 | 11 | 0 | 275 |
| ODP | 15 | 7 | 7 | 1 | 242 |
| RTF | 17 | 6 | 11 | 0 | 234 |
| Total | 1,416 | 1,151 | 248 | 17 | 57,605 |

Of the 57,605 questions, 57,374 are rule-derived and 231 are AI-authored. The 1,151 files with at least 30 questions include 710 earlier grids, 68 merged-table fixtures, 48 matched controls, 211 original, 55 rich, 49 government, 9 converted and 1 additional file. The 248 partial files include 42 field controls. The 17 with no supported question include empty bodies, decks without slide relationships, and image or shape fixtures without supported text or chart data. Zero means the reader did not find a supported question. It makes no claim about all visual content. The ledger preserves these files in the denominator.

### AI-authored source list

| SHA-256 prefix and format | Inspected source | AI questions |
| --- | --- | ---: |
| 0027021e PPTX | Business Central performance slides | 30 |
| 00abd740 DOCX | Branch and unit quarterly table | 30 |
| 0278a486 DOCX | Analysis Services ASTrace installation guide | 30 |
| 06087178 PPTX | Quarterly branch table with merged status cells | 30 |
| 19558acb DOC | Canadian Open Government Implementation Plan | 30 |
| 1fbb574d ODP | Medicine and Health Care lecture | 30 |
| 31f0b282 PPTX | Bilingual Pay Centre report, including ordered transaction percentages | 30 |
| 37f9d6cd PPS | DSM2 historical simulation update | 9 |
| dc320c16 RTF | Header-only animal hospital record | 5 |
| 5a3cef66 ODT | Court publication table and dated text | 3 |
| 1298d7e5 RTF | Formatting demonstration | 2 |
| 499ccd0d PPT | Sample slide software version | 2 |
