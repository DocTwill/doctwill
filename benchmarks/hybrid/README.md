# The second search of the question test

The question test finds passages for a question and hands them to a model. Its first search used a small encoder and gave
the model three passages. These programs are the search that followed it: vectors of a current encoder and BM25, joined,
and a reranker that orders the result. [Rule 21](../claims/CONDITIONS-040.md) says why, what was known
when it was chosen, and what else changed.

| Step | What it does |
|---|---|
| Passages | windows of 256 words, as in the first search; for DocTwill's `ingest()` its own units |
| Blanks | a run of blanks becomes one, a run of four or more dashes three |
| Vectors | harrier-oss-v1-0.6b, its own instruction in front of a question, exact inner products |
| Words | BM25, k1 1.2, b 0.75; Chinese, Japanese, Thai, Lao, Khmer and Burmese as pairs of characters |
| Together | the first 100 of each, reciprocal rank fusion, k 60 |
| Order | Qwen3-Reranker-4B over the first 30; the others follow as the fusion has them |
| Shared text | what two passages of one request share stands there once: a window shares its last 32 words with the next one of its file, and excerpts of `ingest()` in one packet can overlap |
| The model gets | the first passages until 8,000 characters are full, counted without the shared text; the last one is cut there |

No number was chosen by a score. Each is common practice or the default on a model's page, but for the 30 passages and the
8,000 characters: those keep the run short.

## With another reader

You need the reader's texts and a set of questions; [questions/README.md](../questions/README.md) says how to fetch the
files of a set. Python 3.12, and a graphics card with 12 GB or more for anything but a trial.

```sh
pip install torch==2.14.0 transformers==5.25.1 numpy huggingface-hub
hf download microsoft/harrier-oss-v1-0.6b --revision f9b9dc8d367d443f2479d27aa5d8d2850c0774ee --local-dir harrier
hf download Qwen/Qwen3-Reranker-4B --revision 22e683669bc0f0bd69640a1354a6d0aebcfeede5 --local-dir reranker
python benchmarks/questions/ask.py data/b texts out --search new --encoder harrier --reranker reranker
```

`out/work` keeps the vectors and the reranker's scores under the hash of their text, so a run that stopped goes on.
`--plain` is for a reader that gives plain text and no Markdown. `out` then holds the requests in the form that
[questions/README.md](../questions/README.md) goes on with.

## Files

| File | What it holds |
|---|---|
| `find.py` | the whole search for one reader: `find(passages, owners, files, questions, encoder, reranker, work)` |
| `bm25.py` | the words of a text in any script, and BM25 |
| `vectors.py` | vectors kept by the hash of their text, and the exact search over them |
| `models.py` | the encoder and the reranker, used as their pages say |
| `fusion.py` | the fusion, the final order, and the budget of characters |
| `joined.py` | the windows with their places in the text, and the passages for the model with shared text once; for `ingest()` the example of [its documentation](../../docs/ingestion.md), which a test holds equal to it |
| `test_hybrid.py` | tests on made-up texts; they need no model and no card |
