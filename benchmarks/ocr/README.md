# Ocr

Score archived vision transcripts independently from extraction or retrieval. This command makes no model requests.

Recompute this scorecard from the recorded observations at the repository root.

~~~sh
python -I benchmarks/suite.py ocr
~~~

[Scores](scores.csv) · [Definitions and source ledgers](case.json)

Re-score archived provider receipts via `python -I benchmarks/run.py --ocr-report`.
