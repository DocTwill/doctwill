# One OCR task, three transports

The Rust engine selects the image, page or embedded picture to read. The Python agent passes a LangChain human message containing the target PNG, optional neighboring pages and the transcription instructions. Model output is normalized into text, refusal status and input/output token counts. This is a transcription task. The engine does not generate embeddings.

## Choose one provider

Use the corresponding Python extra from the local build. For development, install `langchain-openai`, `langchain-google-genai` or `langchain-anthropic`. Configure the provider's credentials using its SDK and select a vision-capable model you have access to.

~~~python
import os
from doctwill import Loader, OCRAgent, OCRConfig

agent = OCRAgent.from_provider(
    provider=os.environ["VISION_PROVIDER"],  # openai, gemini or anthropic
    model=os.environ["VISION_MODEL"],
    config=OCRConfig(language="Traditional Chinese", max_concurrency=2),
    timeout=60,
    max_retries=1,
)
result = Loader(ocr=agent).load("scan.pdf")
print(result.content, result.metadata.get("token_usage"), result.warnings)
~~~

`vertex_ai` selects the Vertex transport of the same Gemini integration. `base_url` forwards a custom endpoint. You can also pass a caller-owned vision runnable with `OCRAgent(chat_model, model_id="deployment-v3")`. Set `OCRConfig(structured=False)` for plain transcription. Structured mode asks for JSON with `text` and `status` and accepts plain-text replies from transports that return text directly. Reasoning blocks are ignored. This is independent of doc2mark's broader interpretation schema.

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
