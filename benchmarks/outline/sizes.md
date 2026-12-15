# Passage sizes under equal reading limits

[Method, sources and replay commands](README.md). Each cell counts successful questions with **original passages / passages plus rule-based context**. Both arms use identical BM25 rankings at each size. From the top, take whole hits until the next one would exceed the reading limit. Include repeated headings in the limit. Metadata and caller prompts are excluded. This sweep is exploratory.

| Maximum indexed tokens | Taiwan scoped Top 5 /291 | Taiwan at 4,096 /291 | Finance all pages at 4,096 /94 |
|---:|---:|---:|---:|
| 128 | 44 / 101 | 50 / 231 | 44 / 39 |
| 256 | 222 / 228 | 237 / 257 | 39 / 38 |
| 384 | 188 / 191 | 238 / 249 | 35 / 35 |
| 512 | 157 / 160 | 231 / 238 | 29 / 29 |
| 768 | 157 / 161 | 230 / 237 | 29 / 28 |
| 1,024 | 161 / 164 | 230 / 237 | 27 / 26 |

A title can identify a repeated field while consuming space for other pages. For example, the 128-token setting loses five financial all-page matches at a 4,096-token reading limit. At 384 tokens and a smaller 2,048-token reading limit, the same context changes Taiwan scoped matches from 233 to 231. Treat passage length and the reading budget as separate controls.

[Full results for 2,048 tokens](results/sizes.csv) · [Full results for 4,096 tokens](results/sizes-4096.csv) · [Per-question detail](results/size-queries.csv) · [Heading scope audit](results/size-audit.csv)
