# One OCR task, six provider routes

The Rust engine selects the image, page or embedded picture to read. The Python agent passes a LangChain human message containing the target PNG, optional neighboring pages and the transcription instructions. Model output is normalized into text, refusal status and input/output token counts. This is a transcription task. The engine does not generate embeddings.

See the [live E2E results](../benchmarks/realworld/providers.md) for all six routes, including both Vertex clients and the independent TypeSafe check.

## Choose one provider

Choose a vision-capable model and install the matching extra. All six routes call the same agent. No search tools are enabled. Read the model ID, URL and secret from your own configuration. A hyphen and an underscore are interchangeable in provider names. Existing callers using `vertex_ai` select Vertex Gemini.

| Provider | Python extra | Authentication and endpoint |
|---|---|---|
| `openai` or `openai-official` | `openai` | OpenAI API key. Chat Completions by default, Responses with `use_responses_api=True`. |
| `openai-compatible` | `openai` | Set `base_url` to the complete API prefix, normally ending in `/v1`. Set the endpoint's `api_key`. |
| `anthropic` | `anthropic` | Anthropic API key. The SDK appends `/v1/messages`. |
| `gemini` | `gemini` | Gemini Developer API key. The SDK appends its API version and `generateContent` path. |
| `vertex-gemini` | `vertex-gemini` | Google project and location with Application Default Credentials or `credentials=`. An explicit `api_key` supplies a bearer token for the project endpoint. |
| `vertex-anthropic` | `vertex-anthropic` | Google project and location with Application Default Credentials or `credentials=`. An explicit `api_key` supplies a bearer token. The Anthropic Vertex SDK appends the project and `rawPredict` path to the API prefix, normally ending in `/v1`. |

~~~python
import os
from doctwill import Loader, OCRAgent, OCRConfig, UnifiedDocumentLoader

agent = OCRAgent.from_provider(
    "openai-compatible",
    model=os.environ["VISION_MODEL"],
    base_url=os.environ["VISION_BASE_URL"],
    api_key=os.environ["VISION_API_KEY"],
    config=OCRConfig(language="Traditional Chinese", max_concurrency=2),
    max_tokens=4096,
    timeout=60,
    max_retries=1,
)
result = Loader(ocr=agent).load("scan.pdf")
print(result.metadata.get("token_usage"), result.warnings)

vertex = UnifiedDocumentLoader(
    ocr_provider="vertex-gemini",
    model="gemini-2.5-flash",
    project=os.environ["GOOGLE_CLOUD_PROJECT"],
    location="global",
    thinking_budget=1024,
)
document = vertex.load("scan.pdf", ocr_images=True)
~~~

Each route accepts per-agent `base_url` and `api_key`. Custom URLs require explicit credentials to prevent accidental reuse of an unrelated account. Keep credentials out of the URL. The Vertex routes use project-scoped credentials. A static access token is not refreshed. Supply Google credentials for long-lived clients. Keep the deployment and tenant distinct in cache namespaces. Avoid logging settings or client objects.

### Model settings

- For [OpenAI reasoning models](https://developers.openai.com/api/docs/guides/reasoning), pass `reasoning_effort` directly. Responses requests use `reasoning.effort`. Omit sampling controls for reasoning configurations that reject them. Compatible services can forward native parameters with `extra_body`. The legacy OpenAI constructor still forwards private sampling settings to custom endpoints.
- For [Gemini](https://ai.google.dev/gemini-api/docs/thinking), the GenerateContent adapter uses a level for Gemini 3 and later and a budget for 2.5. Choose one setting. DocTwill offers optional 2.5 presets for `reasoning_effort`. The values for `none`, `minimal`, `low`, `medium`, and `high` are 0, 512, 1024, 4096, and 8192 tokens. These are DocTwill choices. Use `thinking_budget` for an exact limit. Gemini 2.5 Pro rejects zero. Gemini 3 Pro accepts low and high. The Vertex alias uses the same settings.
- For [Claude effort](https://platform.claude.com/docs/en/build-with-claude/effort), `reasoning_effort` maps to `output_config.effort`. Use `thinking={"type": "adaptive"}` where supported. For models with manual budgets, a positive `thinking_budget` must be at least 1024 and smaller than `max_tokens`. Use a model available on your [Vertex Claude endpoint](https://platform.claude.com/docs/en/build-with-claude/claude-models-on-google-cloud/google-managed).
- `OCRConfig` supports `reasoning_effort`, `thinking_budget`, `temperature`, `top_p`, `top_k` and `max_tokens`. Explicit agent settings override config defaults. No thinking preset is applied implicitly. Model availability and accepted options still depend on the server. Unknown deployment names cannot be validated exhaustively.

You can also pass a caller-owned vision runnable with `OCRAgent(chat_model, model_id="deployment-v3")`. Set `OCRConfig(structured=False)` for plain transcription. Structured mode asks for JSON with `text` and `status` and accepts plain-text replies from transports that return text directly. Reasoning blocks are ignored.

## What gets sent

By default the loader keeps legible PDF text. With OCR enabled, missing or garbled text, a low legibility verdict or a dominant image with sparse text can route the page to a raster. Eligible embedded pictures on other pages may be sent separately. `force_ocr=True` requests every PDF page. `context_pages=1` includes up to one neighboring page on each side of a page request. The default is zero and the maximum is four. An OCR failure preserves available native text and marks the result incomplete. Standalone image OCR can produce an empty document when no usable answer is available.

Install `typesafe-sdk>=0.7.2,<0.8` for the optional judge. With `TYPESAFE_API_KEY` configured, pass `judge="typesafe"` or create an explicit judge. It can send sampled page text, a repeated edge line, or a short OCR answer to the service. Configure only the hooks permitted for the document. A judge without an answer leaves the deterministic decision in place.

~~~python
from doctwill import Loader, TypeSafeJudge

judge = TypeSafeJudge(hooks=("boilerplate",), cache_dir=False)
try:
    doc = Loader(judge=judge).load("report.pdf")
    print(doc.metadata.get("judge"))
finally:
    judge.close()
~~~

## Accounting and cache lifetime

- `cache_dir` on the loader enables atomic local JSON document and OCR caches. Leave it unset for no persistent loader cache. Set `cache_ttl` in seconds for expiry. Use a separate private directory per authorization scope. Cache files contain document text and can include images.
- Cloud agents require an explicit `cache_namespace` before the loader writes persistent entries. Give each deployment, credential scope and answer-changing configuration its own non-secret namespace. A caller-provided `model_id` identifies an injected runnable. The model, prompt, schema, settings and image context participate in the cache identity.
- OCR refusals, empty responses and unavailable judgments prevent a complete-document cache write. Answers from the document cache move historical token counts to `token_usage_cached`. Image cache hits report no new tokens.
- TypeSafe verdict caching is separate. `cache_dir=False` on the judge selects memory only. `VerdictCache` implementations can be supplied by the application, including shared caches. Use `judge.close()` to release a client.
- The optional APIs have been exercised with the real client libraries pointed at local protocol fixtures. No remote accuracy, billing or provider availability is implied.

## OCR preflight and incomplete documents

For a PDF, call `Loader(estimate_ocr=True).load(path)` without a provider to inspect `metadata["ocr_candidates"]`. With a provider configured, the compatibility loader's text-only read supplies the estimate as `metadata.extra["image_count"]`. The estimate includes predicted full-page renders and distinct embedded figures. It is approximate. A judge, shared pictures, different rendering options, refusals and transport retries can change usage. Use actual provider receipts for billing.

A skipped or undecodable embedded image during OCR leaves a warning, a failure count and incomplete metadata. Preserve the text already read and its token usage. Route incomplete documents to review and keep them out of the completed-result cache. Explicit image extraction without OCR still enforces hard resource limits. Some Office screenshots have a bitmap inside an EMF container. Only the single bitmap form is decoded. Arbitrary EMF drawing commands are unsupported.

The local Tesseract adapter uses word confidence weighted by character count. A nonempty transcript with mean confidence below 55 is withheld. This heuristic can reject useful text or accept errors. Review the original page when correct numbers, handwriting or mixed scripts matter.

### Local orientation retry

The local Tesseract provider uses the original language list first. A low-confidence multilingual result can trigger a retry with its primary CJK language. If that still fails, the loader tries automatic orientation and script detection with page segmentation mode 1. Install Tesseract's OSD data to enable that path. All passes share the request deadline and run locally. The final candidate must meet the same character-weighted confidence threshold of 55. A withheld result marks the document incomplete, and earlier successful readings are left alone.
