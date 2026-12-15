# How PDF text order affects table rows

**Keep both the drawing order and the page coordinates until the reader knows what kind of region it is processing.** Ordering by position helped a sideways table. It separated counts from their percentages on a different page. A font decoding error survived either ordering choice.

## What the readers do

- Apache Tika 3.3.1 has [position sorting and marked-content extraction disabled by default](https://github.com/apache/tika/blob/3.3.1/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-pdf-module/src/main/java/org/apache/tika/parser/pdf/PDFParserConfig.java#L58-L97). Its [PDF adapter applies the sort option](https://github.com/apache/tika/blob/3.3.1/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-pdf-module/src/main/java/org/apache/tika/parser/pdf/PDFParserConfig.java#L190-L205) to [PDFBox 3.0.7](https://github.com/apache/tika/blob/3.3.1/tika-parent/pom.xml#L415). [PDFBox's text stripper](https://github.com/apache/pdfbox/blob/3.0.7/pdfbox/src/main/java/org/apache/pdfbox/text/PDFTextStripper.java#L454-L635) conditionally sorts text positions within article groups. It also estimates word and line boundaries from geometry. Tika's plain text can therefore preserve a publisher's row sequence without emitting a cell grid.
- The [DocTwill benchmark adapter](../../../engines/worker.py#L36-L116) disables OCR on both readers and uses Docling 2.159.0's CPU PDF pipeline with table recognition and Markdown export. Docling's [default table options](https://github.com/docling-project/docling/blob/v2.159.0/docling/datamodel/pipeline_options.py#L155-L175) enable TableFormer cell matching in accurate mode. Its [pipeline](https://github.com/docling-project/docling/blob/v2.159.0/docling/pipeline/standard_pdf_pipeline.py#L642-L660) has a separate reading-order stage. The final Markdown shows which values stayed together. It cannot establish which internal stage caused a particular mistake.
- [DocTwill's frozen reader](../../../../crates/parsers/src/pdf_row_order.rs) considers the sequence of visible spans on pages without a native grid. It requires repeated aligned columns and evidence that the existing rendering broke rows. It can group wrapped cells and handle rotated runs. The [paired evaluation](README.md) reports raw and HTML-normalized results separately.

## Controlled experiment

For the 188 development PDFs, the unmodified Tika adapter reproduced every archived plain-text output byte for byte. Changing only `PDFParserConfig.setSortByPosition(true)` reduced complete rows from **7,041 to 5,769 out of 7,643** (92.12% to 75.48%). Six documents improved, 106 declined and 76 tied. Docling's archived Markdown matched 6,278 rows. DocTwill dev7 matched 3,013 and the frozen reader matched 5,263 using the same raw scorer.

These are [whole-document row-sequence matches](../../../domains/scientific/papers.py#L69-L91). They do not verify cell coordinates, spans or header associations. Tika's [29,749 of 33,140 rows](../../../comparison/results/papers-summary.csv) on all 849 papers is the original baseline. The setting experiment covered only the development partition.

| Original PDF and physical page | Eligible rows in file | Tika default | Tika sorted | Docling | DocTwill dev7 | Frozen DocTwill |
|---|---:|---:|---:|---:|---:|---:|
| [PMC11402483, p. 4](https://pmc-oa-opendata.s3.amazonaws.com/PMC11402483.1/PMC11402483.1.pdf#page=4) | 86 | 65 | 0 | 38 | 0 | 73 |
| [PMC10957819, p. 12](https://pmc-oa-opendata.s3.amazonaws.com/PMC10957819.1/PMC10957819.1.pdf#page=12) | 58 | 4 | 49 | 2 | 0 | 52 |
| [PMC11376543, p. 7](https://pmc-oa-opendata.s3.amazonaws.com/PMC11376543.1/PMC11376543.1.pdf#page=7) | 100 | 100 | 100 | 98 | 0 | 0 |

### Wrapped counts

In PMC11402483 Table 1, the male row contains 126 over 63.96% and 61 over 30.96%. The next row begins with 162. Default Tika keeps each count beside its percentage in token order. With position sorting enabled the first three numbers become 126, 61 and 197, ahead of the percentages. Docling's Markdown includes 162 alongside the first pair. DocTwill dev7 places 126 beside 61 before either percentage. The frozen reader preserves the pairs and emits the shared gender label separately. A passing row can therefore still need layout context.

### Rotated text on an upright page

PMC10957819 page 12 reports zero page rotation. The table glyphs run up the page, while the running header is horizontal. The first intercept row contains 1.463, 0.447 and 3.275 in sequence. The frozen reader keeps them together. Tika with position sorting also recovers that numeric sequence, but moves part of the wrapped row label to the next line. Docling places values from different rows beside 1.463. Of the 54 eligible rows in Table 2, the frozen reader matches 52, compared with zero for default Tika and Docling. A page-level rotation flag alone would miss this distinction.

### Character mapping before layout

PMC11376543 page 7, Table 2 has a visible age label and a group size of 350. The PDF's text operators contain the correct letters. DocTwill emits a label starting with C instead of A and a group size of 352. Both Tika variants preserve this row.

A separate in-memory diagnostic changed only the line wrapping inside the two font destination arrays. The untouched serialization reproduced the error. With one or two destinations per line, the label and group sizes were correct. At eight per line they were wrong again. The document still scored zero complete rows after correcting the labels. The native reader also reported two columns where the page shows four.

[PDFBox's CMap reader](https://github.com/apache/pdfbox/blob/3.0.7/fontbox/src/main/java/org/apache/fontbox/cmap/CMapParser.java#L352-L421) distinguishes an array of destinations from one starting destination. A testable hypothesis for DocTwill is that a run of three adjacent destination values may be interpreted as another mapping range. The experiment establishes sensitivity to line breaks. It does not identify the faulty routine. A useful regression test would vary whitespace, array length and subset fonts independently, then verify both the label and the four-column structure.

## Reproduction

1. Use the [dev7 comparison environments](../../../comparison/README.md) and the [paired PDF data](per-paper.csv). Select `split=development`. Check the raw PDF and [JATS](../../../domains/scientific/witnesses.jsonl) hashes before scoring. The three examples have PDF digest prefixes `06e27d97`, `3c3fc74a` and `318f3704`.
2. In the Tika environment run the existing `tika_plain_text()` adapter. Compare each result with the UTF-8 text decompressed by zlib from `output/tika/<sha256>.pdf.z`. For the second pass set the sort flag on a fresh PDF configuration immediately before registering it in the parse context. Keep the same verified JAR, parser, handler, OCR settings and inputs. Use the same [measure function](../../../domains/scientific/papers.py) on both strings. Sum `row_matched` across the 188 pairs. The [archived per-reader scores](../../../comparison/results/full-papers.csv) provide the unchanged comparison.
3. For the font diagnostic, use PyMuPDF 2.2 in memory. On the pinned third PDF inspect font objects 8 and 15, whose ToUnicode streams are 589 and 411. In each stream retain the original 220 hexadecimal destinations for the inclusive hexadecimal range 0x20–0xFB. Regroup their existing tokens into lines of 1, 2 and 8 values, leaving endpoint codes, array delimiters and mapping order unchanged. Serialize with garbage collection disabled, then call the frozen reader's `load_bytes` on each result. Use an unchanged round trip as a control. None of the variants enters the benchmark.

### Isolating the decoder

A [standalone Rust probe](cmap_probe.rs) calls the public font mapping API of the lockfile dependency pdf_oxide 0.3.78. It never opens a paper, calls DocTwill layout code or uses code from another reader. A synthetic identity mapping of 24 codes from hex 30 through 47 changes only whitespace. With the range and all destinations on one line, all 24 decode correctly. When the destinations occupy separate lines of eight, six codes decode incorrectly and 18 are absent. The numeral 0 maps to 2 and the letter A maps to C. Lines of one or two yield an empty mapping. This explains why falling back to an identity encoding can appear to fix some PDFs while silently losing a custom mapping. See the [complete outcomes](cmap.csv).

The pinned decoder processes a range section line by line. A line containing three destinations can be interpreted as a new scalar range. This is sufficient to reproduce the observed substitutions independently of column detection. It cannot establish that every error on the source page has this cause. No repair is applied to the documents or to the released dependency in this study. A future correction should parse complete ranges across whitespace, handle surrogate pairs and ligatures, bound declared ranges and preserve the order of duplicate mappings. The acceptance criterion is identical codepoint results for all equivalent serializations, including nonidentity mappings.

From the repository root, use the locked Rust dependencies and the installed compiler.

~~~sh
G=benchmarks/chunking/rag
W=target/cmap-replay
mkdir -p "$W"
LIB=$(cargo build -p doctwill-parsers --locked --offline --message-format=json | python -c 'import json,sys
for row in map(json.loads,sys.stdin):
 if row.get("target",{}).get("name")=="pdf_oxide":
  print(next(f for f in row["filenames"] if f.endswith(".rlib")))')
rustc --edition=2024 "$G/pdf/cmap_probe.rs" -L dependency="$(dirname "$LIB")" --extern "pdf_oxide=$LIB" -o "$W/font"
"$W/font" | tee "$W/cmap.csv"
cmp "$G/pdf/cmap.csv" "$W/cmap.csv"
~~~
