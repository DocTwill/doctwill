# Performance

Warm process measurements keep conversion separate from ingestion and projection.

Recompute this scorecard from the recorded observations at the repository root.

~~~sh
python -I benchmarks/suite.py performance
~~~

[Scores](scores.csv) · [Definitions and source ledgers](case.json)

Run `python -I benchmarks/performance/profile.py OUTPUT.csv` to repeat the three passes.
