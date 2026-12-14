# Native engine roadmap

The local development build covers extraction, typed workbook views, archives, source-aware chunking, local OCR and optional provider adapters. Applications own access policy, storage and indexing.

## Before distribution

1. Decide the project license and review dependency notices. Keep the upstream notice with the Python utilities.
2. Build and test wheels for Linux, macOS and Windows. Exercise a clean installation, CLI, ABI compatibility and codec availability on each supported architecture.
3. Compare golden output on independently labeled multilingual files. Track merged spans, columns, figures, worksheet types, source locators and incomplete conversions separately.
4. Stress large mixed archives and sparse sheets. Measure throughput, p95 latency and peak memory at fixed concurrency. Add cancellation and hard worker budgets before processing untrusted uploads in a shared service.
5. Qualify opt-in provider integrations with authorized non-sensitive examples and explicit request budgets. Keep native extraction available offline.

## Consumer adoption

Exercise paired reads with immutable source versions. Compare retrieval quality, exact rows, cost preflight and actual token receipts. Change one format at a time and retain the original path for rollback. A matching import surface or a microbenchmark alone cannot establish readiness.

The project has no hosted service or embedding dependency. Additional language bindings can follow once consumers have validated the document model.
