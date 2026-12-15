"""Opt-in, billable comparison of two OCR agents. Only the generated pages are sent."""

import argparse
import hashlib
import json
import logging
import os
import time
from pathlib import Path

from ocr_cases import CASES, page, score


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--live",
        action="store_true",
        required=True,
        help="Send generated pages to OpenAI. Up to 12 HTTP calls.",
    )
    parser.add_argument("--model", default="gpt-5.4-mini")
    args = parser.parse_args()
    os.environ.update(LANGSMITH_TRACING="false", LANGCHAIN_TRACING_V2="false")
    logging.disable(logging.CRITICAL)
    import doctwill
    import httpx
    from doc2mark.ocr import OCRConfig
    from doc2mark.ocr.base import Task
    from doc2mark.ocr.openai import OpenAIOCR

    token = os.environ["OPENAI_API_KEY"]
    args.output.mkdir(parents=True, exist_ok=False)
    counter = args.output / "openai-count.txt"

    def guard(request):
        if request.url.host != "api.openai.com" or request.url.scheme != "https":
            raise ValueError("Expected a direct connection to OpenAI")
        count = len(counter.read_text().splitlines()) if counter.exists() else 0
        if count >= 12:
            raise RuntimeError("Request limit reached")
        with counter.open("a") as log:
            print(count + 1, file=log)

    with (
        httpx.Client(event_hooks={"request": [guard]}, timeout=40) as client,
        (args.output / "openai.jsonl").open("x") as journal,
    ):
        settings = {
            "model": args.model,
            "api_key": token,
            "max_tokens": 1600,
            "max_retries": 0,
            "temperature": None,
            "http_client": client,
            "timeout": 40,
        }
        agents = {
            "doctwill": doctwill.OCRAgent.from_provider(
                "openai", config=doctwill.OCRConfig(structured=True), **settings
            ),
            "doc2mark": OpenAIOCR(
                config=OCRConfig(structured=True, detail="raw", task=Task.DOCUMENT), **settings
            ),
        }
        for index, name in enumerate(CASES):
            png = page(name)
            (args.output / (name + ".png")).write_bytes(png)
            for key in list(agents)[:: (-1) ** index]:
                start = time.monotonic()
                try:
                    result = agents[key].batch_process_images([png])[0]
                except Exception as exc:  # noqa: BLE001 - avoid printing model credentials and response bodies
                    raise SystemExit(f"{key} failed on {name} ({type(exc).__name__})") from None
                elapsed = time.monotonic() - start
                usage = result.metadata.get("token_usage", {})
                record = {
                    "case": name,
                    "engine": key,
                    "model": args.model,
                    "seconds": elapsed,
                    "sha": hashlib.sha256(png).hexdigest(),
                    "tokens": {k: v for k, v in usage.items() if "token" in k and type(v) is int},
                    **score(name, result.text),
                }
                (args.output / (key + "-" + name + ".txt")).write_text(result.text)
                print(json.dumps(record), file=journal, flush=True)


if __name__ == "__main__":
    main()
