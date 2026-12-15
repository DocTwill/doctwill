# Does a source outline improve retrieval?

DocTwill 0.2.0.dev3 · 85 public PDFs · 12,225 pages · 150 financial questions and 291 Taiwanese schema locators. The [Python projection](../../docs/graph-chunking.md) keeps indexing and reading separate. All embedding, ranking and optional heading review in this experiment run outside the library.

**For repeated field names, preserve the section alongside the hit.** At 256 index tokens, a complete match in the first five E5 results rose from 144 to 155 with local rules and 157 with external review. The same chunks ranked in the same order. The improvement was in the reader's ability to identify which message the field belonged to.

**For financial statements, prefixing every eligible passage was unreliable.** In a company-held-out comparison, five results contained every required evidence page for 24 of 94 questions at baseline, 22 with local title prefixes and 23 with reviewed prefixes. Keep title indexing opt-in. No result here establishes answer accuracy.

## Index size and reading budget

See [the size sweep](sizes.md) for the effects of changing passage length. The tests below use 256 o200k tokens as one reference point. The library accepts caller-selected limits and measurement functions.

## Isolating the outline effect

E5 ranks chunks **within the document named in the query set**. Top 5 means five chunks, including any repeated page numbers. The two tasks have different labels and denominators. Never combine their percentages.

| Projection | Finance Top 1 any page /94 | Finance Top 5 any /94 | Finance Top 5 all /94 | Taiwan scoped Top 1 /291 | Taiwan scoped Top 5 /291 |
|---|---:|---:|---:|---:|---:|
| Baseline | 15 | 31 | 24 | 65 | 144 |
| Local context | 15 | 31 | 24 | 68 | 155 |
| Hydrogen context | 15 | 31 | 24 | 68 | 157 |
| Local titles in index | 14 | 29 | 22 | 67 | 132 |
| Hydrogen titles in index | 13 | 29 | 23 | 77 | 154 |

- **Taiwan** requires the exact physical page, the field token in the primary text and the message code in that text or an inherited title on the same hit. At fixed Top 5, adding context alone cannot lose an existing match by construction. Relative to baseline, adding reviewed titles to the index gained 29 and lost 19. The local version gained 18 and lost 30. Pure page hits at Top 5 were 182, 157 and 180 for baseline, local prefixes and reviewed prefixes.
- **Finance** uses the issuer's original evidence pages. Page hits can overstate useful evidence. Mean best matching token recall per annotated excerpt on its gold page in Top 5 was 18.98% at baseline, 18.47% with local prefixes and 17.31% with reviewed prefixes. The baseline's mean reciprocal rank was 0.2414. None of these five arms covered all pages of any of the 22 multi-page test questions at this setting.
- **Lexical control** uses BM25 with k1 1.2, b 0.75 and case-folded Unicode word runs. In the same order as the table, Taiwan scoped Top 5 was 222, 228, 230, 237 and 246. Finance all-pages Top 5 was 24, 24, 24, 24 and 23. The Taiwanese queries explicitly contain identifiers. A lexical matcher benefits from this task design.

**Two traces.** Taiwan probe 27 finds `BondedAreaConfirm` on page 86 at rank one. The source block lacks its message code. The outline links to the A0102 heading on page 84. In the opposite direction, `financebench_id_00563` in the AMD 2022 10-K has evidence on page 48. It appeared at rank four at baseline and left the first five when reviewed labels entered the index.

[Per-query results](results/queries.csv) · [Counts, paired wins and losses](results/summary.csv) · [Rejected development projections](results/dev-ablation.csv) · [Source hashes](manifest.jsonl) · [Frozen heading decisions](results/decisions.jsonl)

## Data and controls

1. The [FinanceBench public subset](https://github.com/patronus-ai/financebench/tree/cc39aeb4afdf33909ee1412188bf89035950c2eb) contributes 84 PDFs and 12,013 pages. The issuer name and a fixed salt determine the split. Twelve companies contribute 35 development files and 56 questions. Twenty other companies contribute 49 files and 94 questions. The scorer adds one to the dataset's zero-based evidence page numbers. Files, labels and candidate sequences are hash checked. The split holds out issuers from projection development. Later size comparisons reuse it and are exploratory.
2. The [Taiwan Ministry of Finance MIG 4.1](https://www.einvoice.nat.gov.tw/static/ptl/ein_upload/download/5340.pdf) contributes one 212-page file. Poppler's independent layout text supplies [291 locator probes](taiwan.jsonl) across 21 message codes, 71 reused field names and 78 target pages. Only a field that appears under multiple message codes and has a unique target page within a code qualifies. These are deterministic probes from a single document. They are correlated and do not represent 291 independent user questions.
3. Capture reads each source with DocTwill. PyMuPDF counts pages and inventories bookmarks. Only 16 files have bookmarks. The outline algorithm does not receive bookmark labels. No OCR, generated answers, external retrieval tools or private documents participate in this comparison.
4. The benchmark uses [multilingual-e5-small](https://huggingface.co/intfloat/multilingual-e5-small/tree/614241f622f53c4eeff9890bdc4f31cfecc418b3) with query and passage prefixes, attention-masked mean pooling, L2 normalization, exact dot products and stable ties. The main 256-token run has 60,826 primary chunks with zero truncated E5 inputs. Replaying from the PDFs with cached, text-hash-verified vectors reproduced 4,410 scored rows byte for byte. Device precision can affect near ties on a new embedding run.
5. The labels `baseline`, `context` and `reviewed_context` share the original index. `selective` and `external` index bounded local and reviewed titles respectively. They prefix 42,536 and 45,194 passages and leave the primary text intact. In both cases, even the longest heading path plus primary text fits under 512 tokens on this corpus. The JSON envelope has a separate budget.
6. The optional [Gemini 4 Hydrogen](https://docs.cloud.google.com/gemini/platform/models/guides/gemini-4-hydrogen) reviewer only received candidate titles, ordinal positions and pages from the public inputs. It selected 12,319 of 33,748 candidates. The experiment made 187 attempts. Five malformed responses were rejected and 182 successful batches reported 1,121,160 tokens in total. Early batches held up to 400 titles, later batches up to 200. The replay uses positions and levels checked against file and candidate digests. No calls or credentials are required for replay. A fresh model run can differ.

## What was rejected during development

Repacking at inferred headings raised the development index from 20,930 to 25,168 chunks and lowered E5 all-pages Top 5 from 24 to 19 out of 56. Removing formatting and dense numeric runs gave 20. On the same development split, an early reviewed prefix that could truncate the indexed body gave 26, but Top 1 fell from 14 to 12. Keeping original values and evidence intact took priority. The early variants are isolated in [projection.py](projection.py). They were never promoted to the runtime.

## Coverage beyond PDFs

This historical run checked preservation only. The [cross-format benchmark](../cross_format/README.md) adds retrieval measurements and covers the missing PPS route.

- [186 generated files](results/format-coverage.csv) cover 31 formats across six business scenarios. All 319 primary chunks kept their original citations and text. 115 had at least one relationship or inherited anchor and 204 used physical source context alone. These simple fixtures had no additional indexed prefixes.
- [82 independent public files and project fixtures](results/public-files.csv) produced 19,283 layout chunks. Every text, citation and default index passage matched the unmodified projection. 13,600 carried an inherited anchor or explicit relationship. Under a 4,096-character compact JSON budget, 104 of 21,044 packets carried only some extra context and two procedure packets had no space for extra references. These counters do not certify the correctness of the underlying extraction.
- [Full packet replay on MIG](results/mig-packets.csv) preserved all 822 passages, primary pages and inherited heading paths under 2,048 tokens per serialized packet for both selectors. Under 1,024 tokens, dense citation groups split into 840 packets and one packet per selector lacked extra references. One additional reviewed packet had partial context.

## Reproduce locally

Start with a build of this checkout and its Python utilities extra. The capture and scoring environment used Python 3.12.12, tiktoken 0.14.0, PyMuPDF 1.28.2 and NumPy 2.5.5. Embeddings used PyTorch 2.15.0 and Transformers 5.27.1 on Apple Silicon with MPS half precision. CPU mode uses float32. Fetch the model and data separately. Keep downloaded PDFs, queries, model weights and vectors outside version control.

~~~sh
set -eu
B=benchmarks/outline
T="$PWD/target/outline-run"
mkdir -p "$T"
python "$B/corpus.py" "$T" fetch
python "$B/taiwan.py" "$T"  # optional, requires pdftotext
python "$B/corpus.py" "$T" capture --jobs 4
hf download intfloat/multilingual-e5-small --revision 614241f622f53c4eeff9890bdc4f31cfecc418b3 \
  --local-dir "$T/model" --include '*.json' 'sentencepiece.bpe.model' 'model.safetensors'
for mode in baseline selective external; do
  python "$B/prepare.py" "$T" "$mode"
done
for mode in queries baseline selective external; do
  python "$B/embed.py" "$T" "$mode"
done
python "$B/score.py" "$T" baseline context reviewed_context selective external --split all --dest "$T/queries.csv"
python "$B/summarize.py" "$T/queries.csv" "$T/summary.csv"
python "$B/check_mig.py" "$T" "$T/mig-packets.csv"
~~~

To replay the development ablations, prepare and embed `rules compact guided path hydrogen` with `--split dev`, then score those modes with `baseline` first and `selective external` last. For other formats, use `format_check.py FOLDER OUTPUT.csv` on the [accuracy fixtures](../accuracy/README.md) with Tesseract on the path. Use `check_real.py ROOT --output OUTPUT.csv` on the [public domain corpus](../domain/README.md).

A new paid review requires a **separate explicit** invocation of `adjudicate.py ROOT --split dev --live` with Vertex ADC and google-genai. Choose only a public corpus split already captured and verified. The current harness batches up to 200 candidates. Prepare and embed mode `live` on that same split and score it separately. The live harness never receives evaluation labels.
