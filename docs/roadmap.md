# Native engine roadmap

The native engine covers extraction, typed workbook views, archives, source-aware chunking, local OCR and optional provider adapters. Applications own access policy, storage and indexing.

## Release and validation priorities

1. Review dependency notices for each release. Keep the upstream notice with the Python utilities.
2. Build and test wheels for Linux, macOS and Windows. Exercise a clean installation, CLI, ABI compatibility and codec availability on each supported architecture.
3. Compare golden output on independently labeled multilingual files. Track merged spans, columns, figures, worksheet types, source locators and incomplete conversions separately.
4. Stress large mixed archives and sparse sheets. Measure throughput, p95 latency and peak memory at fixed concurrency. Add cancellation and hard worker budgets before processing untrusted uploads in a shared service.
5. Qualify opt-in provider integrations with authorized non-sensitive examples and explicit request budgets. Keep native extraction available offline.

## Graph-aided retrieval preparation

The [Python preview](graph-chunking.md) exports section ranges, source relationships and a separate index passage. The [benchmark](../benchmarks/outline/README.md) found a gain on repeated XML field names and regressions when prefixing English financial passages. Chunk size remains configurable.

1. Prioritize source-backed links between repeated table headers, continued rows, footnotes, periods and units. Track every missing or contradictory citation, especially for evidence on multiple pages.
2. Label fresh tasks across industries, languages, drawings and workbooks. Compare fixed Top K and equal reading budgets before changing any default.
3. Validate the Python representation and source invariants before exposing equivalent graph options in the Rust API and CLI. Keep embedding, search and external review under caller control.

## Consumer adoption

Exercise paired reads with immutable source versions. Compare retrieval quality, exact rows, cost preflight and actual token receipts. Change one format at a time and retain the original path for rollback. A matching import surface or a microbenchmark alone cannot establish readiness.

The project has no hosted service or embedding dependency. Additional language bindings can follow once consumers have validated the document model.

## Domain coverage

1. Extend static workbook evidence to structured references, shared formulas, named expressions and additional controls. Keep code execution and data refresh outside the reader. Validate individual dependency edges separately from file counts.
2. Extend DXF and DWG checks to dimensions, dynamic blocks, external references, revision tables and BOM joins. Keep layout transforms, units and definitions separately traceable.
3. Evaluate independently annotated retrieval tasks for legal cross-references, inline XBRL contexts, scientific equations, dependent patent claims and multi-page manuals. Measure retrieval failures, contradictory values, latency and indexed bytes together.

## Candidate readers

These are proposals, not implemented formats.

| Priority | Formats | Evidence to preserve | Reference implementations |
|---|---|---|---|
| 1 | STEP / IGES, IFC | Assemblies, placements, part numbers, property sets, material and quantity relationships | [VTK OCCT reader](https://vtk.org/doc/nightly/html/classvtkOCCTReader.html), [IfcOpenShell](https://github.com/IfcOpenShell/IfcOpenShell) |
| 2 | glTF / GLB, OBJ, STL | Node transforms, materials, mesh connectivity and explicitly declared units | [Blender import and export](https://docs.blender.org/manual/en/latest/files/import_export/index.html) |
| 3 | VTK / VTU, OpenFOAM, HDF5 / NetCDF | Time steps, field names, coordinate systems, units and point versus cell values | [ParaView readers](https://docs.paraview.org/en/latest/UsersGuide/dataIngestion.html), [VTK formats](https://docs.vtk.org/en/latest/supported_data_formats.html) |
