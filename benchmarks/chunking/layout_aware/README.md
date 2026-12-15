# Chunking/Layout Aware

Verify merged cells across both independent chunk paths at the recorded bounds.

Recompute this scorecard from the recorded observations at the repository root.

~~~sh
python -I benchmarks/suite.py chunking/layout_aware
~~~

[Scores](scores.csv) · [Definitions and source ledgers](case.json)

Regenerate the controlled observations with `python -I benchmarks/run.py --complete`. Timing includes case setup and verification. See [performance](../../performance/README.md) for the protocol.
