# Ingestion for a vector index

This interface is in the 0.2.0.dev6 checkout. Build it once with `python -m pip install ".[utilities]"`. The utilities extra includes Office layout readers and an encoding detector. The base wheel can return native evidence with a `partial` warning if one of these readers is unavailable.

~~~python
from doctwill import ingest

for doc in ingest("incoming"):
    if doc.status != "ok":
        print(doc.path, doc.status, doc.warnings)
    for passage, packet in doc.records():
        print(doc.sha256, packet["id"], passage[:80])
~~~

Use the passage for embedding. Persist the packet, member path, status and warnings with the hit. Preserve the outer source identifier, access controls and a version of your indexing policy separately. A packet ID is local to its document and chunking policy. Two files can have the same bytes under different paths and permissions.

The input can be a file, a directory or a ZIP, TAR, TGZ or TAR.GZ archive. The native loader uses bounded, ordered discovery. It does not extract archive members to disk or recurse into archive members. The iterator holds one document's layout and packets in memory at a time. For a streaming export of very large tables use the lower-level row reader.

## One policy per index

- `chunk_size` defaults to **4,096**. It limits the text returned by `records()` in ordinary o200k tokens counted locally. Keep the default unless your embedding model or service requires a smaller limit. Leave room for any prefixes added by your application. Other tokenizers can disagree.
- `ocr` defaults to `None`. Set it only for a configured OCR path, such as local Tesseract. The rest of the ingestion pipeline calls no model. It does not create embeddings, run retrieval or execute workbook programs.

The maximum passage size is a ceiling. A short row, section, slide or placed drawing may end a packet early. The compact JSON packet includes citations, values, dependencies and optional context. Its separate limit is `max(4096, 8 * chunk_size)` ordinary o200k tokens including the embedded text. At the default, this means up to 32,768 tokens including metadata. Send only the index passage to an embedding service. The generation model's window, its prompt and the number of hits determine how many full packets a reader can use.

## Multiple vector inputs per chunk

~~~python
from doctwill import ingest

for document in ingest("incoming"):
    for record in document.layered_records():
        parent = (record["path"], record["document_sha256"], record["chunk_id"])
        evidence = record["packet"]
        for layer in record["layers"]:
            vector_key = (*parent, layer["id"])
            print(vector_key, layer["kind"], layer["text"][:80])
~~~

Each `doctwill.layers.v1` record holds **one** unchanged `doctwill.chunk.v1` packet and its candidate vector inputs. Index only the selected strings. Keep the original packet in storage once. Add your own tenant, outer container, document identity and ingestion-policy version to the parent key. Keep access checks at the parent and vector level. The parent ID depends on the file and the chunking policy. Layer IDs are unique within one parent.

| Kind | Index text | When available |
|---|---|---|
| `content` | Original single-vector passage | Every nonempty chunk |
| `scope` | Source heading path, sheet and row identity, field names or drawing scope | Grounded labels that fit |
| `detail` | Short local passages, a table row with its heading, or a compact projection of spreadsheet values | Long or structured passages |
| `relation` | Explicit references and their cited destinations, including already-resolved values | Relationships surviving the packet's scope and budget checks |

The primary text retains the configured limit. Each auxiliary view is bounded by the smaller of 256 ordinary o200k tokens and the ingestion limit. Blank and whitespace-equivalent duplicate views within a packet are skipped. A standalone fragment can have only one view. The optional projections do not consume the compact JSON packet's evidence budget. `source_ids` identify supporting blocks within the same document. These are block-level references, not character offsets.

For existing code, read `packet.layers` from an ingestion or agent packet, `chunk.layers` from a Python layout chunk, or call `doctwill.embedding_layers(packet)` on a persisted dictionary or a native span/passage dictionary. A persisted packet cannot restore a nondefault auxiliary budget. Use `layered_records()` to persist the exact projections. The ordinary `records()` iterable and the JSON of each evidence packet remain unchanged.

For a first vector index try `content` and `detail`. Retain one result per parent before taking top k. More layers can change rankings and storage requirements. The [Voyage study](../benchmarks/chunking/multivector/README.md) reports gains and regressions. Your application supplies embeddings, ranking and the retrieval store. No vector model, model service or additional tuning parameter is required by DocTwill.

## Route by outcome

| Status | Meaning | Suggested handling |
|---|---|---|
| `ok` | Searchable content was returned without reported limitations | Index the passage and store its evidence |
| `partial` | Cited content is available with a warning or an incomplete relationship | Preserve the warning and inspect the affected packets before relying on them |
| `needs_ocr` | No usable transcription is available | Queue for approved OCR if needed |
| `empty` | No searchable primary content | Keep the receipt, skip embedding |
| `unsupported` | No supported reader was identified | Route to a different loader |
| `limit` or `failed` | An extraction limit or read error stopped this input | Inspect the warning and keep the original |

Use `packet["category"]` to distinguish data, prose, program, drawing and media. A formula with an unavailable cached result cannot supply a computed answer. Inspect `limitations`, `context_omitted` and `context_nodes` before making claims. A reported reference follows a supported rule. Ambiguous links, unknown business joins, visual-only information and some proprietary CAD semantics may be missing even from an `ok` document.

For exact, application-declared cross-table keys use the [graph API](graph-chunking.md). For raw workbook sheets, CAD assembly trees or the unchunked native representation use the [structured output](agent-output.md). See the [paired benchmark](../benchmarks/extraction/README.md) before changing an index-wide policy.

### Reading table evidence in dev8

The PDF loader checks whether repeated aligned text positions support the original drawing order when the current layout has separated table rows. A recovered sequence is useful for reading, but it does not guarantee cell coordinates or a reconstructed grid. For numerical answers, keep the source page with the passage.

A workbook can have a blank column between its row labels and calculations. The native reader records a connection only with evidence on at least three rows and at least half the band. It checks local formula references or a shared fixed pivot reference. A separate label or hidden separator blocks the connection. The layout graph can add a `row_label` edge to a uniquely identified row, with the original sheet and address. This does not run VBA, refresh a pivot or change hidden-sheet policy. The default call and token budget are unchanged.

The [retrieval study](../benchmarks/chunking/rag/README.md) compares embedding views independently. Keep the original parent text and citations for display and scoring. In the known-document experiment, adding detail to content raised recall, while using every view with a single maximum score reduced it on average.
