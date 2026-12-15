# Live OCR provider tests

On 15 December 2026, DocTwill 0.1.0.dev9 processed two generated image-only PDFs through each of six live routes. Every case used one real provider response, took the native OCR route, produced a nonempty result, reported both input and output tokens, and replayed from the document cache with zero new usage. Both Vertex clients used Google Application Default Credentials (ADC). No customer documents, production uploads or benchmark corpus files were sent.

| Provider | Deployment | Literal fields | Normalized label and value on one line | Seconds for both calls | Reported tokens |
|---|---|---:|---:|---:|---:|
| OpenAI Responses | gpt-5.4-mini | 9 / 10 | 10 / 10 | 7.11 | 2,970 |
| OpenAI-compatible, Azure | gpt-5.4-mini | 9 / 10 | 10 / 10 | 5.94 | 2,680 |
| Anthropic | claude-sonnet-4-6 | 9 / 10 | 10 / 10 | 6.11 | 2,885 |
| Gemini Developer API | gemini-2.5-flash | 9 / 10 | 10 / 10 | 4.35 | 2,669 |
| Vertex Gemini | gemini-2.5-flash | 10 / 10 | 10 / 10 | 4.09 | 4,084 |
| Vertex Anthropic | claude-sonnet-4-6 | 9 / 10 | 10 / 10 | 8.81 | 2,892 |

[Per-case receipts](receipts/ocr.csv) · [TeamSync replay](receipts/consumer.json) · [TypeSafe verdicts](receipts/typesafe.json) · [Provider settings](../../docs/ocr.md)

These are connectivity and correctness checks on a small fixture, with only two observations per route. Durations include the loader, rendering, client setup on the first read, network time, transcription and cache writing. Several routes ran concurrently. Provider tokenizers, models and schemas differ. The times and tokens do not support a general price or quality ranking.

## What passed

- Each PDF contains one raster image and no embedded text. A control read with OCR turned off must be empty. The PDF and rendered image hashes match across providers for each case.
- The [English ledger and Traditional Chinese receipt](ocr_cases.py) each contain five fields. All 60 numeric values survived with the expected label in the same chunk and line after normalization. The five literal mismatches were all the date 113年10月30日. The two Claude routes used full-width digits. OpenAI, Azure and Gemini Developer inserted spaces. Unicode NFKC alone gave 57 of 60 contiguous values. The last three needed spacing normalization. Checks retain signs, decimal points and leading zeros.
- The live path ran the actual TeamSync layout splitter from an isolated checkout with the DocTwill import. A separate network-disabled Linux run replayed the 12 saved transcriptions and their usage through the upload loader. All 12 raster hashes and cleaned chunk arrays matched. The first read recorded the expected token count and the second recorded zero. No billing records were written. This tests the consumer boundary and does not simulate an entire production deployment.
- The independent [TypeSafe integration](typesafe_e2e.py) used a generated document with two text pages and an image-only ledger. Local Tesseract transcribed the ledger. Jev 1.13.0 handled two legibility decisions, one repeated header and one OCR non-content decision. The first pass used 1,974 input tokens. The second pass reused all four verdicts. One copy of the header remained, both body values survived, and the five ledger fields matched.

## Run a provider

The scripts accept only generated documents. Each live command requires explicit opt-in, sends generated test data to a hosted service and can incur fees. Install DocTwill's corresponding extra, PyMuPDF and tiktoken. Run with an empty output path. Supply credentials externally, never in the command line or in the output directory.

| Route | Environment |
|---|---|
| openai | OPENAI_API_KEY |
| openai-compatible | OCR_COMPAT_BASE_URL and OCR_COMPAT_API_KEY |
| anthropic | ANTHROPIC_API_KEY |
| gemini | GEMINI_API_KEY |
| vertex-gemini and vertex-anthropic | Google ADC, GOOGLE_CLOUD_PROJECT and optionally GOOGLE_CLOUD_LOCATION |
| TypeSafe | TYPESAFE_API_KEY, the TypeSafe extra and local Tesseract with English data |

~~~sh
python benchmarks/realworld/provider_e2e.py --live --provider vertex-gemini /tmp/ocr/vertex-gemini
python benchmarks/realworld/typesafe_e2e.py --live /tmp/ocr-judge
~~~

Pass the optional --model argument to select an available deployment. For a consumer run, --teamsync takes a trusted local TeamSync checkout configured to import DocTwill. Without it the script uses the public table splitter and a small-fixture text fallback. The saved output directory includes the synthetic transcription, chunks and receipts. After running all six routes into directories named after each provider, verify the results locally without further requests.

~~~sh
python benchmarks/realworld/verify_providers.py /tmp/ocr /tmp/ocr-summary.csv
~~~

The live harness is separate from the regular test suite. Local protocol tests use a loopback HTTP server to verify request shape, authentication overrides, token handling and model parameter validation.
