# Relationships/Contamination

Test unrelated rows, ambiguous keys, hidden cells and document cache boundaries.

Recompute this scorecard from the recorded observations at the repository root.

~~~sh
python -I benchmarks/suite.py relationships/contamination
~~~

[Scores](scores.csv) · [Definitions and source ledgers](case.json)

Regenerate the controlled observations with `python -I benchmarks/run.py --complete`. Timing includes case setup and verification. See [performance](../../performance/README.md) for the protocol.
