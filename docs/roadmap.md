# Native engine roadmap

DocTwill owns parsing, local resource budgets, source coordinates and rendering. Applications own user permissions, storage, provider policy and indexing. Keep client-specific adapters outside the engine. Consumers can adopt the API by format while their existing loaders remain in place.

## 1. Baseline and repeatability

The development build supports local documents, raw rows, records and archive batches through one Rust library. Before distributing builds, select a license, review dependency notices, run clean builds on Linux, macOS and Windows, and exercise wheels across the supported Python matrix. Keep parser versions and fixture digests with each benchmark.

## 2. Fidelity before a migration

- Score document order, hidden content, numeric precision, merged cells, formulas, sheet visibility and source spans independently. Include multilingual, scanned, multi-column and table-heavy examples.
- Preserve heading paths, repeated table headers and exact source coordinates across chunk splits. Add golden files for citations and serialized schema changes.
- Measure p50 and p95 latency, peak RSS, throughput and failure isolation at fixed worker counts. Exercise sparse and wide workbooks, long fields and mixed archives. Compare the same extracted values before comparing timings.
- Pilot a single format at a time with paired outputs and a per-format rollback path. A benchmark improvement alone does not establish compatibility.

## 3. Broader inputs

Extend native record streaming to workbook rows with typed values and explicit date, number and formula handling. Add encoding selection for legacy data files, additional archive codecs, cancellation and reader-based loading for non-seekable inputs. Add image decoding and OCR through explicit optional providers with page-level provenance. Keep deterministic offline extraction available by default.

## 4. Distribution

Stage Python wheels and standalone binaries after the license decision. Consider Node and WebAssembly once the Rust document model and error types have stable consumers. No cloud product or embedding service is required to use the engine.
