# Extraction/Numeric Fidelity

Check original data types, displayed values and exact digits separately.

Recompute this scorecard from the recorded observations at the repository root.

~~~sh
python -I benchmarks/suite.py extraction/numeric_fidelity
~~~

[Scores](scores.csv) · [Definitions and source ledgers](case.json)

Regenerate the controlled observations with `python -I benchmarks/run.py --complete`. Timing includes case setup and verification. See [performance](../../performance/README.md) for the protocol.
