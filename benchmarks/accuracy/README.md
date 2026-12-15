# Accuracy checks for DocTwill 0.2.0.dev2

The historical fixture writer missed PPS. The [updated suite](../cross_format/README.md) verifies all 32 formats against the Rust enum.

The tests below ask different questions. A successful decode, a matching coordinate, a retrieved fact and a correct model answer have separate denominators. The public and generated datasets overlap earlier work. Do not add them together as unique customers or independently scored documents.

## Workbook evidence retrieval

125 questions from public workbooks. Search was restricted to the source file. A scoped hit requires the expected integer, sheet and row label in a single piece of evidence. Every arm uses the [same BM25 ranker](../domain/retrieval.py), 256-character text limit and question sets. The scorer uses an agent packet's text projection, never its structured answer fields. [Results](results/lookups.csv)

| View | Original 76 · top 1 / top 5 | Additional 49 · top 1 / top 5 | All 125 · top 1 / top 5 |
|---|---:|---:|---:|
| dev1 physical rows with workflows | 32 / 59 | 21 / 31 | 53 / 90 |
| dev1 physical rows without workflows | 36 / 72 | 29 / 42 | 65 / 114 |
| dev2 data packets with linked calculation evidence | **51 / 72** | **33 / 43** | **84 / 115** |

The [data projection](../../docs/agent-output.md) keeps coordinates in structured fields, searches record text and separates program-only entries from data. Disabling workflows on dev1 already recovers much of the top-five improvement. The final view missed 41 questions at rank one and ten at rank five. Four of the original 67, one of the next nine and two of the additional 49 returned a different probe's number without the requested number at rank one. This is a confusion indicator. It does not establish an erroneous answer by a model.

The first 76 cases are the [previous diagnostic datasets](../domain/README.md). We separately froze [eight UK workbooks](lookup-inputs.jsonl) from industrial energy, international energy prices, returns and procurement. Five had qualifying rows, yielding 49 questions. The initial projection scored 36/49 and 44/49 on these extra questions. Splitting oversized formula evidence by column reduced these to 33/49 and 43/49. We retained the split because all primary data records now fit the 4,096-character packet budget without discarding an evidence section. The additional set was examined during iteration. Further independent validation is needed.

## One chunk, one question

We used Google Cloud ADC to call Gemini 4 Argon. Each independent call received one preselected synthetic packet and a question. No raw workbook, macro source, answer key, graph lookup, search results or preceding conversation was supplied. A correct reply must match a fixed answer and cite an eligible evidence ID. The dynamic formula question requires an explicit unknown. [Questions, answers and accepted IDs](results/answers.jsonl) · [Runner](agent_check.py)

| Input | Check | Correct answers with valid citations |
|---|---|---:|
| XLSM | Leading zeros, cross-sheet calculation, dynamic reference, control binding | 4/4 |
| HTML, XML, TXT | Period and currency, claim number, clause, squared unit | 4/4 |
| DXF, DWG | Placed line length, layer and unit | 2/2 |

This measures interpretation after the correct packet has already been selected. It is a small live smoke test on generated examples during development. The live run preceded the final wide-row split and extra world geometry fields. The evidence IDs and expected answers were also checked locally on the final build.

## CAD

[Manifest and original download links](cad-inputs.jsonl) · [Per-drawing checks](results/cad-scores.csv) · [Independent decoder](oracle/src/main.rs)

| Encoding | Files | Decoded | Partial | Unsupported or rejected | Files with reference primitives | Reference primitives matched |
|---|---:|---:|---:|---:|---:|---:|
| DWG | 171 | 164 | 1 | 6 | 132 | 57,930/57,930 |
| ASCII DXF | 110 | 107 | 2 | 1 | 53 | 646/646 |
| Binary DXF | 9 | 8 | 1 | 0 | 9 | 310/310 |
| **Total** | **290** | **279** | **4** | **7** | **194** | **58,886/58,886** |

The CAD set contains 165 format fixtures from [LibreDWG](https://github.com/LibreDWG/libredwg/tree/master/test/test-data) and [ACadSharp](https://github.com/DomCR/ACadSharp/tree/master/samples), 29 [Philadelphia water drawings](https://water.phila.gov/design/water-standard-details/), 61 [Portland stormwater drawings](https://www.portland.gov/bes/stormwater/2025-stormwater-management-manual/design-details-and-cad-support-files), 21 [machine component files](https://github.com/VoronDesign/Voron-2), 11 electronics drawings from [Sofle](https://github.com/josefadamcik/SofleKeyboard) and [Adafruit](https://github.com/adafruit/Adafruit_CAD_Parts), and three [university examples](https://people.math.sc.edu/Burkardt/data/dxf/dxf.html). Different encodings or versions can represent the same design.

The production reader uses acadrust 0.6.9. Cadkit 0.5.8 separately read 277 of the files. In 194 it supplied visible, top-level points, line segments, arcs or circles with handles. For those objects we compare handle, family, layer and coordinates with absolute tolerance 1e-6 and relative tolerance 1e-9. We check point locations, both line endpoints, circle and arc centers and radii. The arc sweep and the whole drawing are outside this score. DocTwill returned 60,759 comparable keys across the 277 files. The remaining 1,873 keys lack reference confirmation. The municipal subsets contributed 30,696 water and 26,561 drainage reference primitives.

An initial run missed 11 reference objects. Recovery now uses explicit model-space entity handles when the model block is empty. The affected drawing was rerun as a regression. Six early DWGs preceding R10 were unsupported. One historical DXF had no usable records. Four files had recovery or skipped-record diagnostics. A decoded file can still contain unsupported or invisible content. No claim of complete visual or object fidelity follows from these counts.

The [placement check](placements.py) independently composes ezdxf matrices for a nested, rotated, nonuniformly scaled rectangular array on three planes. All 54 line placements matched at five decimal places across nine generated DWG, ASCII DXF and binary DXF files. The DWG writer shares the acadrust dependency with the reader, so this complements the independent public checks. An additional [21-file DXF annotation replay](../domain/cad.py) matched all 1,396 reference handle/type/layout/layer keys. Text contained the normalized reference on 1,289/1,289 TEXT, 11/11 ATTRIB and 72/80 MTEXT records. The remaining MTEXT discrepancies include fraction separators.

## Format and domain coverage

- [Public files by topic](results/sectors.csv) · [File-level hashes and scores](results/sector-files.csv). We replayed 1,000 public files in ten formats from the [original corpus](../realworld/README.md). A deterministic [publisher and subject classifier](sectors.py) assigned 612 files to eight broad topics and left 388 unclassified. The 62 nonempty format/topic cells with independent reference text are indicative. Some contain just one document. Four PDFs had no reference text and one XML input could not be parsed. Mean reference-token recall on 995 scorable files was 99.81%. This measures text retention only.
- [Generated fields](results/fields.csv). Six controlled contexts cover finance, manufacturing, law, research, patents and utilities. Each supplies five paired labels and integers to writers for 31 input formats available in that historical run. We recovered 930/930 pairs from the document text, 870/930 from adjacent terms in cited chunk text, and 930/930 when also checking adjacent structured cells on the same row. Excel field and value headers account for the 60 differences. Images use local Tesseract. These are simple legibility and association tests. They do not fill missing real-sector validation.

## Reproduce

Use the checkout's Python wheel and utilities extra, the previous preview for comparison, and separate directories for generated data. The original reports use macOS ARM64, Python 3.12 and the same offline settings as the [domain validation](../domain/README.md). Hash changes are reported rather than silently substituting inputs.

~~~sh
A=benchmarks/accuracy
OUT="$PWD/target/accuracy"
mkdir -p "$OUT"
CARGO_TARGET_DIR="$PWD/target" cargo build --manifest-path "$A/oracle/Cargo.toml" --locked
python "$A/cad_audit.py" "$OUT" fetch
python "$A/cad_audit.py" "$OUT" audit
python "$A/placements.py" "$OUT/scenes" generate
target/debug/make_dwg "$OUT"/scenes/{valve,mirror,plane}.dxf
python "$A/placements.py" "$OUT/scenes" check
python "$A/formats.py" "$OUT/formats" generate --font "$FONT_PATH" --project "$LOCAL_VBA_PROJECT" --soffice "$SOFFICE"
python "$A/formats.py" "$OUT/formats" cad
target/debug/make_dwg "$OUT"/formats/*.dxf
python "$A/formats.py" "$OUT/formats" evaluate
~~~

Generation uses ezdxf, python-docx, python-pptx, xlwt, XlsxWriter, reportlab, Pillow, pillow-heif, LibreOffice and a local [XlsxWriter VBA example](https://github.com/jmcnamara/XlsxWriter/blob/main/examples/vbaProject.bin). Use a font with the required glyphs. Copy the example project to the scenes directory as `vbaProject.bin` to generate the ten QA packets with `python benchmarks/accuracy/agent_check.py "$OUT/scenes"`. Only an explicit `--live` sends those generated packets to the selected Vertex model. It requires google-genai, Google ADC, a project and may incur charges. Use the generated scenes only.

For the 1,000-document replay set CORPUS to the existing corpus containing manifest.jsonl and files/. Run `python benchmarks/accuracy/sectors.py "$OUT"` with the original reference dependencies, including Poppler, xlrd and LibreOffice. For row lookups use the two [workbook sets](../domain/README.md) and download the separate lookup-inputs.jsonl URLs to their hash-based filenames in a third directory. Run workbooks.py from the domain suite on each. Run workbook_packets.py with that directory and each view. Use dev1 for baseline and no_flows, then dev2 for packets. No ranking changes or model calls are involved in these comparisons.
