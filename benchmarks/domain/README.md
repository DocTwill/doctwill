# Document retrieval and workflow validation

Local runs on macOS ARM64 with CPython 3.12, 15 December 2026. Development paths are measured separately from the published DocTwill 0.1.0 wheel. No model calls, embeddings or macro execution were used. These are document and retrieval probes. They do not measure the correctness of generated answers.

## Public workbooks

The retrieval exercise produced 76 file-scoped lookups from **nine** public XLSM workbooks. The index used 256-character chunks. Each hit required the source file, sheet name, text label and expected integer in one chunk. Three views of the first 67 questions are especially useful for comparing the cost of preserving structure.

| First group, 67 questions | Top 1 | Top 5 | Chunks | Indexed characters |
|---|---:|---:|---:|---:|
| 0.1.0 Markdown windows | 7 | 7 | 645 | 164,212 |
| Development Markdown windows | 7 | 7 | 645 | 164,212 |
| Inferred tables | 15 | 27 | 4,385 | 472,844 |
| Physical rows | 25 | 51 | 4,122 | 440,002 |

Physical rows indexed 2.68 times as many characters as the fixed windows. They missed 16 of the first 67 lookups even at rank five. The second group adds nine questions from two workbooks. The released reader failed on one workbook. Those questions remained in its denominator.

| Second group, 9 questions | Top 1 | Top 5 |
|---|---:|---:|
| 0.1.0 Markdown windows | 2 | 2 |
| Development Markdown windows | 2 | 2 |
| Inferred tables | 6 | 9 |
| Physical rows | 7 | 8 |

Across both groups, physical rows had **32/76** top-one hits and **59/76** top-five hits. The table view had 21/76 and 36/76. The groups were ranked separately. The first group motivated a separate physical row option. A missing hidden-sheet relationship in the second group motivated a recovery path. Both are diagnostic results after iteration. Neither group is a blind estimate of performance on other workbooks.

[Workbooks](workbooks.py) uses openpyxl with cached values, independently of the DocTwill output. It selects up to five rows per visible sheet by digest, ignoring hidden rows and columns and worksheets above two million grid positions. Each candidate has a distinctive short text label and a positive integer. The question contains the sheet and label. The expected integer is excluded from the query. A label and number on the same physical row need not refer to the same business field. Repeated values, formatted numbers and unrelated side-by-side records can confound this proxy.

[Retrieval](retrieval.py) uses BM25 with case-folded alphanumeric terms, k1 1.2 and b 0.75. Windows overlap by 48 characters. The layout arms use `pack_rows=False` and include workflow records. All views share the same query set. The public search is restricted to the target workbook. [Raw counts](retrieval.csv) include answer-only matches and top hits containing another expected answer from the domain without the requested answer. The latter is a confusion indicator, not a factual error rate.

## Controlled cases

The generator creates **178** queries over seven files. It includes repeated work order numbers across sites, financial periods, contract exceptions, identifiers declared on XML claims, technical specifications, research cohorts and CAD component lots. All files compete in one index. The graph scored 178/178 at rank one, versus 24 for development Markdown windows and 22 for released Markdown windows. The graph indexed 183 chunks and 25,264 characters compared with 105 chunks and 25,751 characters for development windows. These synthetic cases intentionally have compact identifiers and clear boundaries. The public results above show how much harder irregular inputs are.

## File coverage

[Source manifest](sources.jsonl) · [Per-file evidence](coverage.csv) · [Audit runner](corpus.py)

The first set contains 66 public inputs. The second adds 16 distinct workbooks. The 82 inputs include 36 XLSM, eight XLSX, 21 DXF, 13 XML, two XHTML, one HTML and one PDF. This is a convenience sample of public documents, examples and library test files. XLSM and CAD files were treated as data only.

- All 82 produced nonempty text and chunks. Of 16,047 chunks, none exceeded 512 characters or lacked a source or valid block ID. All graph links had existing endpoints. Four documents were marked partial, including two with legacy macro sheets, one unreadable VBA project and one workbook with orphaned hidden sheet declarations.
- Of 36 XLSM workbooks, 28 yielded VBA source inventories, seven had no VBA project and one had an unreadable project. The reader identified 300 procedures and 90 control bindings. These counts measure coverage, not the validity of runtime control flow.
- An independent ezdxf 1.4.5 pass matched 1,396 reference entity handles to the same entity type, layout and layer. DocTwill reported 1,400 entities in that comparison. After whitespace normalization, the reference text appeared on 1,289/1,289 TEXT, 11/11 ATTRIB and 67/80 MTEXT records. The comparison is limited to these annotations. It does not assess geometry or DWG.
- The original merged-table suite was replayed after development. All 144 generated grids and 5,788 explicit merges matched in both Markdown and native output. All 144 passed both range-preserving chunk checks. The separate 98-file Office XML audit still matched 2,513 ranges. The [historical report](../engines/merged/README.md) remains the record for 0.1.0.

## Reproduction

Use a separate local installation of the published wheel for RELEASE and the development build for DEV. The development environment also needs the utilities extra, python-docx, XlsxWriter and openpyxl. Use a fresh output folder. Fetch only in a suitable environment for public, potentially untrusted files. The fetcher checks file hashes and will fail if a publisher changes a file. Use a network-isolated environment and process limits for parsing. Do not open macro-enabled inputs in Excel.

~~~sh
D=benchmarks/domain
OUT="$PWD/target/domain"
"$DEV" "$D/corpus.py" "$OUT" fetch
"$DEV" "$D/corpus.py" "$OUT" audit
for SET in frozen fresh; do
  DIR="$OUT/$SET"
  "$DEV" "$D/workbooks.py" "$DIR"
  "$RELEASE" "$D/retrieval.py" "$DIR" release
  for MODE in flat graph physical score; do
    "$DEV" "$D/retrieval.py" "$DIR" "$MODE"
  done
done
"$DEV" "$D/retrieval.py" "$OUT/generated" generate --project "$LOCAL_VBA_PROJECT"
"$RELEASE" "$D/retrieval.py" "$OUT/generated" release
for MODE in flat graph score; do
  "$DEV" "$D/retrieval.py" "$OUT/generated" "$MODE"
done
"$EZDXF_PYTHON" "$D/cad.py" references "$OUT/frozen" > "$OUT/frozen/refs.jsonl"
"$DEV" "$D/cad.py" score "$OUT/frozen"
~~~

The controlled run used the [XlsxWriter example VBA project](https://github.com/jmcnamara/XlsxWriter/blob/main/examples/vbaProject.bin) only to package a macro-enabled workbook. Omit the project option to generate an XLSX alternative. That changes the input. No workbook binaries, extracted source code, cell values or question text from the public inputs are distributed here.
