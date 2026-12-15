# When a question does not identify a file

The fixed embedding set contains **98,705 source-specific questions on 5,184 files**. Across the full index, 60,069 of those questions share their normalized wording with a question on another file. They represent 5,584 distinct prompts. In 3,532 of these groups the expected answers differ across sources. A prompt can ask about a row in a table without identifying which document owns the table.

[Summary and cohort splits](results/summary.csv) · [Per-format results](results/formats.csv) · [Exact-text bounds](results/exact.csv) · [Receipt reconciliation](results/checks.csv)

| Search scope | Unique-source prompts | Repeated prompts | Rows under repeated prompts | Repeated prompts with conflicting answers |
| --- | ---: | ---: | ---: | ---: |
| Global | 38,636 | 5,584 | 60,069 | 3,532 |
| Within format | 41,098 | 4,863 | 57,607 | 3,540 |

This is a post-hoc diagnostic of saved top-five retrieval results. It does not change the upstream scores, queries, index or file labels. For example, DocTwill dev7 retrieved a passage from the labelled file containing the answer on **11.64% of unique global prompts** and **1.51% of repeated global prompts** with equal prompt weights. When retrieval was restricted to the correct file, those rates were 68.38% and 81.84%. The split reflects file ambiguity and differences in question and document difficulty. It cannot isolate a causal effect.

## Reading the tables

- Select `dimension=all`, `name=all` for pooled results. Set `scope=global` for search across the index, or `scope=format` for search among files of the known type. Both are paired with the same file-restricted oracle receipts. Each format's subset is available under both search scopes.
- `questions` counts eligible source-query pairs. `file5` counts retrieval of the correct source. `hit5` requires the correct source and an answer-containing passage. `oracle5` counts answer-containing passages when the file is supplied. Ranks 1–5 count, zero means a miss. These counts retain upstream denominators. PyMuPDF4LLM was evaluated on 34,192 PDF queries only.
- **Use the macro columns to compare wording groups.** Within each normalized prompt average the binary file-level indicators over all eligible annotated files in the displayed slice. Then average those means with one vote per prompt. `macro_file5`, `macro_hit5` and `macro_oracle5` are rates from 0 to 1. A question with two targets and one successful retrieval contributes 0.5. No first-file tie break or substitution of another document's answer is allowed. The any-target and all-target columns give descriptive bounds. They do not replace the per-source checks.
- The bank normalization is Unicode NFKC, case folding and whitespace collapse. Global keys use this text alone. Format keys also include the format. Source multiplicity and answer disagreement are determined on the fixed bank **before** slicing by reader, format, source cohort or question type. The same wording can belong to multiple slices, so prompt counts across slices need not add up. `repeated` comprises `same_answer` and `conflicting`. `unique` means a single labelled source in this bank, with no claim of semantic uniqueness.
- Cohort `real` covers government, papers, original, fresh, blind, validation, outline, workbooks and holdout. `fixture` covers earlier-grids, merged, matched, field-controls and aligned. `mixed` separates rich, additional, domain and converted inputs, where public examples, derived files and parser fixtures coexist. Origin separates agent-authored, masked or cloze, and other direct rule questions.
- [Leakage screen](results/screen.json) checks literal normalized answer overlap, alphanumeric overlap after punctuation removal for answers at least three characters long, and source hashes. The 28 flagged rows include one direct substring inside a longer word. These are conservative review flags. The clear sensitivity slice excludes every source sharing a flagged normalized question. No source hash was detected. The screen cannot rule out paraphrases, document titles, near duplicates or implicit clues.
- The exact-text audit groups **identical input strings** separately. A deterministic top-five list can contain at most five distinct source files. On the 59,956 globally repeated exact-text rows, even perfect source selection with one ranking per input could recover at most 18,926 labelled targets. Different surface forms normalized together may have different vectors. The audit counts positive rank collisions across distinct files as a consistency check. Repeated prompts are not independent evidence for confidence intervals.

## Replay

Use Python 3.12 and NumPy 2.5.5. Set `BANK` to the frozen dev7 `bank/qa.sqlite` and `INDEX` to the embedding run's index directory. The code validates the fixed query ID digest, each receipt's ID and source, all rank pairs, and upstream summary counts. It reads no passage or generated answer to decide which file should match. Candidate replay requires the sibling completion marker `results8/retrieval.csv` plus complete `doctwill8` receipts. Omit `--candidate` for only the six frozen readers.

```sh
A=benchmarks/chunking/rag/ambiguity
python -I "$A/diagnose.py" "$BANK" "$INDEX" "$A/results" --candidate
python -m unittest discover -s "$A" -p test_ambiguity.py
```
