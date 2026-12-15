# Choosing a passage size

DocTwill accepts a user-selected size and a length function. This exploratory comparison varies the maximum indexed passage across the same 85 PDFs, 150 financial questions and 291 schema probes as the [outline experiment](README.md). The application decides how much of the retrieved evidence it reads.

## Compare the same amount of reading

Every cell below counts successful queries. The three counts in each cell use **original text / local context / Hydrogen context**, in that order. All three rank the same original passages at a given size. Each heading costs tokens when a result is read.

| Index limit | Total chunks | Finance all pages /94 at 2,048 | Taiwan exact scope /291 at 2,048 | Finance all pages /94 at 4,096 | Taiwan exact scope /291 at 4,096 |
|---:|---:|---:|---:|---:|---:|
| 128 | 116,706 | 38 / 37 / 37 | 36 / 140 / 139 | 48 / 44 / 43 | 37 / 157 / 159 |
| 256 | 60,826 | 30 / 29 / 29 | 170 / 177 / 178 | 43 / 42 / 42 | 196 / 207 / 210 |
| 384 | 43,257 | 26 / 26 / 26 | 178 / 183 / 184 | 32 / 32 / 32 | 199 / 216 / 218 |
| 512 | 35,204 | 21 / 19 / 19 | 146 / 154 / 154 | 28 / 28 / 28 | 177 / 191 / 190 |
| 768 | 27,827 | 20 / 20 / 20 | 141 / 150 / 150 | 27 / 27 / 27 | 175 / 185 / 185 |
| 1024 | 24,373 | 15 / 15 / 15 | 141 / 150 / 150 | 22 / 22 / 22 | 175 / 185 / 185 |

**Repeated schema fields.** A 384-token passage gave the most complete matches in this specification at both reading limits. At 4,096, local rules gained 17 matches over the same-size original, and reviewed headings gained 19. That is a 6.53 percentage point increase for the reviewed version. Only two matches separate it from local rules. Check another specification before preferring one selector.

**Financial reports.** Short passages allowed more distinct pages to fit. With 4,096 tokens, the original 128-token index recovered all labeled pages for 48 questions, compared with 43 for 256 tokens. But mean single-passage excerpt coverage fell from 28.7% to 23.7%, and full coverage of multi-page questions fell from 5/22 to 4/22. The 128-token index with reviewed titles lost five page matches to context overhead. The page count alone does not justify a global change.

**Implication for integrators.** Start an evaluation with 384 tokens for recurring technical fields. For financial content compare shorter passages and a larger surrounding evidence window. Budget for headings separately. Keep the same embedding text when only changing how the reader sees the supporting evidence.

## Fixed number of results

| Index limit | Finance Top 1 any /94 | Finance Top 5 all /94 | Finance mean excerpt coverage in Top 5 | Taiwan scoped Top 5 /291, original / local / Hydrogen |
|---:|---:|---:|---:|---:|
| 128 | 16 | 20 | 12.3% | 30 / 104 / 105 |
| 256 | 15 | 24 | 19.0% | 144 / 155 / 157 |
| 384 | 12 | 23 | 19.2% | 155 / 169 / 169 |
| 512 | 9 | 21 | 19.2% | 145 / 159 / 159 |
| 768 | 9 | 24 | 23.1% | 142 / 156 / 156 |
| 1024 | 8 | 22 | 21.4% | 142 / 156 / 156 |

At fixed Top 5, larger passages can carry more of the gold excerpt even when they miss the right page more often. A page hit alone does not establish that a value, unit and period survived together. Excerpt coverage is the average maximum token recall of a single returned passage on the annotated page for each evidence excerpt. A zero counts for an absent page.

[Paired results at 2,048](results/size-queries.csv) · [Summary at 2,048](results/sizes.csv) · [Summary at 4,096](results/sizes-4096.csv) · [Scope and embedding audit](results/size-audit.csv)

## Controls and limitations

- Reuse the exact source files, issuer split and verified decisions. No new model reviews are needed for different passage sizes. These sizes were evaluated after the original comparison. The test split is no longer unseen for selecting a preferred size.
- Use o200k tokens for the primary text and count the actual rendered title path plus text for each result. Read whole hits in rank order until the next one would exceed the cap. Do not skip, clip, deduplicate or backfill. Unused space remains. The reading limit covers visible text and titles. Serialized metadata, questions, prompts and any application overhead are excluded.
- Query and passage vectors use the same E5 weights. Its tokenizer differs from o200k. When an input exceeds 512 E5 tokens, partition the content into balanced, non-overlapping token windows, repeat the prefix on each, then average normalized vectors weighted by content length and renormalize. Keep one vector per passage. Check every window and vector norm. The comparison therefore includes the effects of window pooling at larger sizes.
- The scope audit compares inherited message codes with independently located schema pages. A missing code means no tracked code in the title path. A conflicting code is any known code other than the one assigned to the page. The audit covers only these message identifiers.
- Scope codes help distinguish repeated fields. Financial evidence can instead require multiple pages. Heading references consume some of the available context, which may displace a relevant passage. Neither result predicts performance on another index or language.

## Reproduce

Start with the [main run](README.md#reproduce-locally), its model, captured graphs and query vectors. Use an absolute path for `T` and fresh folders for the sizes. Reusing the 256-token baseline is optional. The commands below recompute its vectors.

~~~sh
set -eu
for budget in 128 256 384 512 768 1024; do
  folder="$T/size$budget"
  mkdir -p "$folder/vectors"
  for shared in files graphs model; do
    ln -s "$T/$shared" "$folder/$shared"
  done
  ln -s "$T/vectors/queries" "$folder/vectors/queries"
  for mode in context reviewed_context; do
    python "$B/prepare.py" "$folder" "$mode" --budget "$budget"
  done
  python "$B/embed.py" "$folder" context
done
python "$B/audit_sizes.py" "$T" "$T/size-audit.csv" 128 256 384 512 768 1024
python "$B/sizes.py" "$T" "$T/cap2048" 128 256 384 512 768 1024
python "$B/sizes.py" "$T" "$T/cap4096" 128 256 384 512 768 1024 --cap 4096
~~~
