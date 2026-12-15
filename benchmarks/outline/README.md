# Rule-based PDF retrieval

0.2.0.dev5 · 85 public PDFs · 12,225 pages. This suite measures the extra scope supplied by a source outline. The library returns passages and provenance. [BM25](../lexical.py) runs only in the evaluation script. No provider, OCR, learned ranker or training step is involved. Start with [the offline suite](../rules/README.md) for all non-image formats.

## Outcomes at 256 index tokens

| Mode | Finance Top 1 any page /94 | Finance Top 5 all pages /94 | Taiwan scoped Top 1 /291 | Taiwan scoped Top 5 /291 |
|---|---:|---:|---:|---:|
| Original passage | 12 | 24 | 61 | 222 |
| Passage plus local context for reading | 12 | 24 | 61 | 228 |
| Eligible local headings also indexed | 13 | 24 | 65 | 237 |

The second mode preserves the rankings. Its six extra hits are cases where a returned field acquires its parent message code. Indexing eligible titles gained 17 and lost two scoped Top 5 matches relative to the original. It left financial all-page Top 5 unchanged. None of the three modes found all required pages in five hits for the 22 multi-page financial questions at this size. See [the size comparison](sizes.md) for tradeoffs at equal reading budgets.

- [FinanceBench](https://github.com/patronus-ai/financebench/tree/cc39aeb4afdf33909ee1412188bf89035950c2eb) provides 84 original filings, 12,013 pages and 150 questions. Twelve issuers contribute 56 development questions and 20 other issuers contribute 94 test questions. The scorer adds one to the zero-based evidence page numbers. The issuer split has been inspected during development.
- [Taiwan Ministry of Finance MIG 4.1](https://www.einvoice.nat.gov.tw/static/ptl/ein_upload/download/5340.pdf) contributes a 212-page source. Poppler layout text independently supplies [291 locator probes](taiwan.jsonl) for 71 reused field names in 21 message chapters on 78 target pages. These are correlated probes from one document. A hit requires the correct primary page, field token in the primary body and message code in that body or its inherited title. A supporting page cannot replace the primary citation.
- Rank within each named document. Count five chunks even if pages repeat. BM25 uses Unicode case-folded word runs, k1 of 1.2, b of 0.75 and stable source order on ties. The scorer checks identical primary text, blocks and pages in all three modes. It never passes the questions, answers or PDF bookmarks to the graph builder.
- Primary and contextual text use o200k token counts. The JSON envelope has a different budget. [Full-packet checks](results/mig-packets.csv) retained all 822 Taiwan passages and their headings at 2,048 serialized tokens. At 1,024 tokens, the reader split citation-heavy groups and one packet lost supplemental context.

[Input manifest](manifest.jsonl) · [Per-query results](results/queries.csv) · [Aggregate and paired changes](results/summary.csv)

## Reproduce

Use the checkout build in [the offline instructions](../rules/README.md), plus PyMuPDF 1.28.2, tiktoken 0.14.0 and Poppler. Download the pinned files explicitly. The first use of o200k can fetch tokenizer vocabulary. Use a fresh output folder. Publication changes cause a digest failure.

~~~sh
set -eu
O=benchmarks/outline
F="$PWD/target/outline-replay"
python "$O/corpus.py" "$F" fetch
python "$O/taiwan.py" "$F"
python "$O/corpus.py" "$F" capture --jobs 4
for n in 128 256 384 512 768 1024; do
  folder="$F/size$n"
  mkdir -p "$folder"
  ln -s "$F/files" "$folder/files"
  ln -s "$F/graphs" "$folder/graphs"
  python "$O/prepare.py" "$folder" context --budget "$n"
done
for mode in baseline selective; do
  python "$O/prepare.py" "$F/size256" "$mode"
done
python "$O/check_mig.py" "$F/size256" "$F/mig-packets.csv"
python "$O/score.py" "$F/size256" baseline context selective --split all --dest "$F/queries.csv"
python "$O/summarize.py" "$F/queries.csv" "$F/summary.csv"
python "$O/audit_sizes.py" "$F" "$F/size-audit.csv" 128 256 384 512 768 1024
for cap in 2048 4096; do
  python "$O/sizes.py" "$F" "$F/cap$cap" 128 256 384 512 768 1024 --cap "$cap"
done
~~~
