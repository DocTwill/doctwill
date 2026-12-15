# Multiple vectors per evidence packet

[Recalculate the scorecard](case.json) · [Measurements](scores.csv) · [Per-index results](results/summary.csv) · [Per-question ranks](results/queries.csv) · [Paired intervals](results/intervals.csv)

This optional research environment consumes the text produced by [DocTwill](../../../docs/ingestion.md). No embedding library is imported by the loader. No model is used to create the layers. For 150 non-image controls a network-denied environment with no model packages produced 966 packets and 2,586 projections. The complete sorted JSON output matched the development environment (SHA-256 `52b4af59a65d209b286ae82885de1b733e17b986850c4dffbb22dff92f880fdd`).

The encoder is the open checkpoint [Voyage-4-nano](https://huggingface.co/MongoDB/voyage-4-nano/tree/587d8d6dcaec029a9779c2098d6af020e4a07c01). The harness verifies model and tokenizer file hashes. It reads the checkpoint's own query and document prefixes and applies bidirectional attention, projected mean pooling and normalization. MLX on Apple Silicon computes 2,048-dimensional vectors. Eight examples spanning two languages, sequence lengths and both roles had cosine similarity at least 0.99995 against the pinned Transformers implementation. This limited parity check does not guarantee identical ranks at near ties. The local cache contains private text fingerprints and vectors. No hosted API was invoked.

## Experimental design

For each question use exact cosine similarity on resident vectors. Deduplicate at the parent **before** ranking the top five. A parent receives the highest score of its participating layers. Use stable source order for ties. All variants share the original index text, answer labels, candidate set and underlying evidence. Extra embeddings increase search opportunities, memory and compute. The design has no equal-vector-cost control.

- `content` uses one index vector per chunk. `detail`, `scope` and `relation` each add one family to that baseline. `all` uses all available projections. A family can be absent or supply multiple texts.
- The workbook test evaluates 125 file-scoped sheet, field and integer lookups on 14 public workbooks. The default table view supplied complete evidence for only 90. All 125 remain in the denominator.
- The Taiwan MIG questions require the right page, field and code within one parent, allowing its heading path. These 291 correlated probes come from one document.
- FinanceBench uses all test-split 10-Q and earnings reports from the frozen 85-PDF set. All labeled pages must occur in the first k distinct parents. This is 17 questions across eight documents. MRR uses the first relevant page.
- The JATS caption test uses 360 queries in 78 of the 83 SCIE-journal articles. Six caption words are supplied as a query and twelve must be present in a parent. This is source localization.
- Matched controls pit six industries against each other within a format. The non-image controls use the shipped 150 inputs. The image controls use local Tesseract first, then the same transcription for every vector ablation. The small generated controls saturate, so improvements should not be inferred from them.
- The `shared` cohort uses the same normalized 256-term windows from the [100-file engine comparison](../../comparison/README.md). Ask a four-term anchor and withhold the following two terms. Require all six terms together in the correct file. It uses one content vector for each engine and is distinct from DocTwill's native packet study.

Resident search is timed after encoding and after constructing the dense matrix. Each score is a median of three warm runs per query, including max pooling and sort. Query encoding, I/O, vector database overhead, and answer generation are excluded. The two encoding passes processed 8,250,304 and 3,563,417 checkpoint tokens in 425.0 and 175.79 seconds respectively, including SQLite writes and excluding model loading and tokenization. Raw float32 vector storage is 8,192 bytes per item, before index overhead.

## Reproduction

First run the [comparison](../../comparison/README.md), [scientific extraction](../../domains/scientific/README.md) and [cross-format acquisition](../../cross_format/README.md). Use a clean scratch directory. Set `RUN` to its root, `OUTLINE` to the folder containing `files/`, `BOOKS` to the 14 public books and `EXTRA` to the directory with generated images in `matched/`. The context tasks use only original PDFs and the regular ingestion call. The local Tesseract executable must be on PATH for the separate OCR controls.

~~~sh
A=benchmarks/chunking/multivector
python -I "$A/capture.py" "$RUN/inputs" --outline "$OUTLINE" --books "$BOOKS" --controlled --images "$EXTRA/matched"
uv venv --python 3.12 "$RUN/encoder"
uv pip install --python "$RUN/encoder/bin/python" -r "$A/encoder-requirements.txt"
"$RUN/encoder/bin/python" -I "$A/voyage.py" "$RUN/model" --fetch
export HF_HUB_OFFLINE=1 TOKENIZERS_PARALLELISM=false VECLIB_MAXIMUM_THREADS=1 OPENBLAS_NUM_THREADS=1
"$RUN/encoder/bin/python" -I "$A/voyage.py" "$RUN/model" --verify --inputs "$RUN/inputs" --cache "$RUN/vectors.db"
"$RUN/encoder/bin/python" -I "$A/voyage.py" "$RUN/model" --inputs "$RUN/journal" --cache "$RUN/vectors.db"
"$RUN/encoder/bin/python" -I "$A/score.py" "$RUN/vectors.db" "$RUN/ranking" "$RUN/inputs" "$RUN/journal"
python -I benchmarks/comparison/study.py --results "$RUN/scored" --dense "$RUN/ranking"
~~~

Only `--fetch` downloads the pinned checkpoint. `--verify` executes the hash-pinned local model code. The optional MLX replay requires Apple Silicon. Use `python -I benchmarks/suite.py chunking/multivector` to verify committed aggregate scores on other platforms.
