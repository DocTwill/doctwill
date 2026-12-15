# Office source questions

These questions measure recoverable content and layout. Generating an answer key alone establishes no engine accuracy. The generator never imports DocTwill, reads an extraction result, calls an external service or executes document code.

## Reproduction

The recorded run used macOS, Python 3.12.12, lxml 6.2.1, Pillow 13.0.0, olefile 0.47 and LibreOffice 26.2.1.2. Run from the project root with the multi-format corpus manifest and its sibling files directory already present.

```sh
python -m pytest -q benchmarks/qa/test_office.py
python benchmarks/qa/office.py target/multi7/all \
    --output target/multi7/qa/office.jsonl.gz \
    --ledger target/multi7/qa/office-audit.jsonl
```

The optional `--cache` stores legacy conversions locally for repeat runs. Use a new directory to verify cold conversion. The default deletes temporary conversions. Keep proxies, archives and per-file ledgers out of git. All input SHA-256 values must match both the manifest and the filename.

- DOCX, PPTX, ODT and ODP use the original XML parts. Presentation order comes from slide relationships. Word rows and cells can be wrapped in structured document tags. Nested tables retain independent coordinates. A depth-limited event reader handles extremely nested Word text without inferring its table geometry.
- DOC, PPT, PPS and RTF use a separate LibreOffice conversion. The script skips OLE VBA storage, runs a fresh macro-disabled user profile and uses the macOS sandbox to deny outbound IP traffic. Legacy references are proxies. Font substitution, pagination and conversion failures may affect them. One header-only RTF is checked against the source bytes directly because the proxy lost its header.
- Questions cover body text, field values, linked running text, headings, diagram nodes, embedded pictures and chart caches. Chart answers refer to cached values and raw point indices. External resources are never fetched. Picture-size questions read the encoded width and height of each unique linked image part once, before cropping or scaling. No OCR occurs. The AI reviewer separately viewed all 17 previously unscored pages.
- The rule generator limits each file to 50 distinct prompts and spreads samples across question kinds and source positions. For short inputs it also samples chart types, grouping modes, cached category labels, image dimensions and counts of explicit shape presets. It leaves sparse files short. Comparisons require consistently ordered fields in at least three numbered sections and unique numeric extremes. Numeric IDs are compared as printed integers, without assuming an economic or physical interpretation.
- This is an extraction task suite. The grid controls contain coordinate-like values, and paragraph completion questions can be answered with literal text. Report these separately from semantic reading and from real-world material. Six PPT/PPS pairs share byte-identical source data. Keep those pairs and matched controls together when splitting the corpus.

## Source and scoring conventions

`origin=agent` identifies questions written by an AI reviewer after inspecting specific source passages or legacy proxies and checking the selected layouts. The short reviewed set is in [office_review.txt](office_review.txt), keyed by full content filename. Textual answers are checked against their locations on regeneration. Reviewed structural facts, including verified empty inputs, are recomputed from the named XML parts. A literal match checks provenance only. No human review is asserted. The remaining `origin=rule` rows are generated from independent source facts.

Slide, shape, table, paragraph and R/C coordinates are one-based. Word body paragraphs count nonempty paragraphs outside tables. Shapes and presentation paragraphs use XML record order. A query about a covered coordinate points back to the top-left merged anchor. Grid ranges include both endpoints. A comparison locator spans source paragraphs and names its field.

| Scoring | Required evidence |
| --- | --- |
| `located_text` | Match the requested value with the named source location and scope. Normalize whitespace. |
| `grid_range`, `grid_dimensions` | Compare the rectangle or logical shape after expanding merged coverage. |
| `integer` | Derive the count within the requested scope. |
| `cached_value` | Match the series, zero-based point index and cached value. |
| `comparison`, `ordered_list` | Recover all relevant field associations, then compare or list them in the requested order. |
| `negative_control` | Verify the cited collection is genuinely empty. An extraction failure or missing file does not earn credit. |
| `shape_geometry`, `position`, `direction`, `rgb` | Check geometry, transform or explicit RGB fills against the cited shape or set of shapes. |
| `pixel_dimensions`, `xml_name` | Read the original picture header or the chart type and grouping from the specified part. |
| `attachment_mode`, `notes_text` | Check relationship metadata or the presenter body. Keep them separate from visible slide content. |

A repeated answer elsewhere in the file provides no evidence for the requested location. The benchmark excludes dynamic Word header/footer fields because page numbers can change on a fresh conversion. Two independent runs with separately converted legacy files produced the same compressed SHA-256, `9cd2ae06198e0da37fccc706d48d02a4e25fab400b7e7635ca65f63467ff5c8e`.

## Recorded coverage

| Format | Files | 30–50 QA | 1–29 QA | 0 QA | Questions |
| --- | ---: | ---: | ---: | ---: | ---: |
| DOC | 37 | 28 | 9 | 0 | 1,342 |
| DOCX | 685 | 571 | 114 | 0 | 28,869 |
| PPT | 18 | 6 | 12 | 0 | 246 |
| PPS | 16 | 15 | 1 | 0 | 629 |
| PPTX | 611 | 523 | 88 | 0 | 26,116 |
| ODT | 17 | 6 | 11 | 0 | 275 |
| ODP | 15 | 7 | 8 | 0 | 244 |
| RTF | 17 | 6 | 11 | 0 | 234 |
| Total | 1,416 | 1,162 | 254 | 0 | 57,955 |

Of 57,955 questions, 57,695 are rule-derived and 260 are AI-authored across 29 files. The 1,162 files with at least 30 questions include 710 earlier grids, 68 merged-table fixtures, 48 matched controls, 215 original, 62 rich, 49 government, 9 converted and 1 additional file. The 254 partial files include 42 field controls and 12 files that support only negative checks.

The layout pass retained every previous question and added 321 scoped rule questions and 29 AI-authored checks. The latter include 14 positive structural or textual checks and 15 negative controls. The per-file ledger includes the negative count. Separate these checks from positive content recovery. In total 1,404 inputs support a positive question.

### Review of 17 initially unscored files

The reviewer inspected each underlying XML package and its LibreOffice PDF rendering at 500 pixels on the long side. Negative findings are scoped to specific source structures. A renderer can synthesize a blank page for a presentation with no slides. Each of the five zero-slide packages was verified against its slide ID list.

| SHA-256 prefixes | Source and display observations | AI checks |
| --- | --- | ---: |
| 0cde4019, 358ba162, 546b2866, 560b0e29 | DOCX files with an internal bookmark and no body text | 4 |
| 2094b5bd, eb885bd1 | DOCX files with section properties alone or an empty paragraph | 2 |
| 6f2a9083, 76b8a109, 86d8810f, 88539e71, fa33b35e | PPTX files with zero listed slides. One contains an image in a layout | 5 |
| a4159b1d | One PPTX slide without drawing objects | 1 |
| 664dc139 | Empty slide with a separate speaker note and a notes-master image | 2 |
| ca460765 | Empty placeholders and an externally linked picture without embedded data | 2 |
| 18a574b2 | Centered blue chevron pointing right | 3 |
| a8639e12 | Gray supports, upright blocks, triangular markers and overlapping shape groups | 8 |
| c786aecf | ODP slide with an empty title and a visible footer inherited from its master | 2 |

### Additional 12 sources with AI-authored reading questions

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
