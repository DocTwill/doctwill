"""Opt-in, billable OCR test. Only generated image-only PDFs are accepted."""

import argparse
import hashlib
import json
import logging
import os
import re
import sys
import tempfile
import time
import unicodedata
from pathlib import Path

from ocr_cases import CASES, page, score

MODELS = {
    "openai": "gpt-5.4-mini",
    "openai-compatible": "gpt-5.4-mini",
    "anthropic": "claude-sonnet-4-6",
    "gemini": "gemini-2.5-flash",
    "vertex-gemini": "gemini-2.5-flash",
    "vertex-anthropic": "claude-sonnet-4-6",
}
CASES_TO_RUN = ("ledger", "traditional")


def settings(route):
    if route == "openai":
        return {"api_key": os.environ["OPENAI_API_KEY"], "use_responses_api": True, "reasoning_effort": "low"}
    if route == "openai-compatible":
        return {"api_key": os.environ["OCR_COMPAT_API_KEY"], "base_url": os.environ["OCR_COMPAT_BASE_URL"]}
    if route == "gemini":
        return {"api_key": os.environ["GEMINI_API_KEY"], "thinking_budget": 0}
    if route == "anthropic":
        return {"api_key": os.environ["ANTHROPIC_API_KEY"], "reasoning_effort": "low"}
    import google.auth

    credentials, project = google.auth.default(scopes=["https://www.googleapis.com/auth/cloud-platform"])
    params = {
        "credentials": credentials,
        "project": os.getenv("GOOGLE_CLOUD_PROJECT") or project,
        "location": os.getenv("GOOGLE_CLOUD_LOCATION", "global"),
    }
    if route == "vertex-gemini":
        params["thinking_budget"] = 0
    else:
        params["reasoning_effort"] = "low"
    return params


def fixture(case):
    import pymupdf

    with pymupdf.open() as pdf:
        pdf.new_page(width=520, height=320).insert_image((0, 0, 520, 320), stream=page(case))
        data = pdf.tobytes(no_new_id=True)
    with pymupdf.open(stream=data, filetype="pdf") as check:
        if len(check) != 1 or check[0].get_text().strip() or len(check[0].get_images()) != 1:
            raise ValueError("Expected a single image with no text layer")
    return data


def failure(exc):
    """Never include exception text, headers, bodies or URLs in receipts."""
    result = {"exception": type(exc).__name__}
    for e in [exc, exc.__cause__, exc.__context__]:
        if e is None:
            continue
        status = getattr(e, "status_code", None) or getattr(e, "code", None)
        if type(status) is int:
            result["status"] = status
        msg = str(e).lower()
        for category, phrases in {
            "model": ("not found", "no longer available", "deprecated", "deploymentnotfound"),
            "access": ("permission denied", "forbidden", "permission_denied", "not authorized"),
            "quota": ("quota", "rate limit", "resource_exhausted", "insufficient credit"),
            "auth": ("api key", "invalid authentication", "unauthenticated", "invalid_grant"),
            "parameter": ("unsupported", "not supported", "invalid argument", "unrecognized"),
            "timeout": ("timeout", "timed out"),
        }.items():
            if any(p in msg for p in phrases):
                result["category"] = category
                break
    return result


def compact(text):
    return re.sub(r"[\s*|]", "", unicodedata.normalize("NFKC", text).replace("−", "-"))


def run(args):
    import doctwill

    if args.teamsync:
        sys.path.insert(0, str((args.teamsync / "src/components").resolve()))
        from rag.document_layout import TOKENS, split_layout
        from rag.index_content import token_count

        if (
            "from doctwill import split_table_text"
            not in (args.teamsync / "src/components/rag/document_layout.py").read_text()
        ):
            raise ValueError("Expected a consumer snapshot configured for DocTwill")
    else:
        import tiktoken

        encoder = tiktoken.encoding_for_model("gpt-4o")
        TOKENS = 256

        def token_count(text):
            return len(encoder.encode_ordinary(text))

        def split_layout(text):
            return doctwill.split_table_text(
                text, max_size=TOKENS, measure=token_count, split_text=lambda s: [s]
            )

    token_count("warmup")
    route = args.provider
    model = args.model or MODELS[route]
    params = settings(route)
    base = {
        "provider": route,
        "model": model,
        "version": doctwill.__version__,
        "auth": "adc" if route.startswith("vertex-") else "key",
        "consumer": "teamsync" if args.teamsync else "standalone",
    }
    with tempfile.TemporaryDirectory() as tmp:
        loader = doctwill.UnifiedDocumentLoader(
            ocr_provider=route,
            model=model,
            judge="none",
            cache_dir=str(Path(tmp) / "cache"),
            cache_namespace="generated-ocr-test",
            max_retries=0,
            timeout=45,
            max_tokens=1600,
            **params,
        )
        original = loader.ocr._request
        attempts = []

        def audited(png, neighbors, structured):
            if len(attempts) >= 2 or replay:
                raise RuntimeError("Unexpected extra provider request")
            entry = {"structured": structured, "png_sha256": hashlib.sha256(png).hexdigest()}
            attempts.append(entry)
            try:
                response = original(png, neighbors, structured)
            except Exception as exc:
                entry.update(failure(exc))
                raise
            entry["answered"] = True
            return response

        loader.ocr._request = audited
        for case in args.cases:
            attempts = []
            replay = False
            data = fixture(case)
            path = Path(tmp) / f"{case}.pdf"
            path.write_bytes(data)
            receipt = {**base, "case": case, "sha256": hashlib.sha256(data).hexdigest(), "attempts": attempts}
            result_file = args.output / (case + ".json")
            raw = doctwill.load(path)
            if raw.content.strip() or raw.metadata.get("page_routes") != ["unread"]:
                raise ValueError("No clean negative control")
            start = time.perf_counter()
            try:
                doc = loader.load(path, ocr_images=True)
                elapsed = time.perf_counter() - start
                meta = doc.native.metadata
                usage = meta.get("token_usage", {})
                chunks = split_layout(doc.content)
                checks = score(case, doc.content)
                joined = sum(
                    any(compact(key) in compact(part) and compact(value) in compact(part) for part in chunks)
                    for key, value in CASES[case]
                )
                association = sum(
                    any(
                        compact(key) in compact(line) and compact(value) in compact(line)
                        for part in chunks
                        for line in part.splitlines()
                    )
                    for key, value in CASES[case]
                )
                receipt.update(
                    elapsed_s=round(elapsed, 4),
                    routes=meta.get("page_routes"),
                    tokens=usage,
                    ocr=meta.get("ocr"),
                    incomplete=bool(meta.get("incomplete")),
                    chunks=len(chunks),
                    peak_tokens=max(map(token_count, chunks), default=0),
                    same_chunk=joined,
                    same_row=association,
                    **checks,
                )
                if doc.content.strip() and not meta.get("incomplete"):
                    replay = True
                    second = loader.load(path, ocr_images=True)
                    second_meta = second.native.metadata
                    receipt["cache_ok"] = bool(
                        second_meta.get("cache_hit")
                        and second.content == doc.content
                        and not second_meta.get("token_usage")
                        and second_meta.get("token_usage_cached") == usage
                    )
                receipt["transport_ok"] = bool(
                    any(x.get("answered") for x in attempts)
                    and receipt["routes"] == ["ocr"]
                    and usage.get("input_tokens", 0) > 0
                    and usage.get("output_tokens", 0) > 0
                    and not receipt["incomplete"]
                )
                receipt["passed"] = bool(
                    receipt["transport_ok"]
                    and receipt.get("cache_ok")
                    and 0 < receipt["peak_tokens"] <= TOKENS
                    and joined == association == checks["expected"] == checks["matched"]
                )
                if receipt["transport_ok"]:
                    (args.output / (case + ".md")).write_text(doc.content)
                    (args.output / (case + "-chunks.json")).write_text(json.dumps(chunks, ensure_ascii=False))
            except Exception as exc:  # noqa: BLE001 - exclude credential-bearing SDK error bodies
                receipt.update(passed=False, **failure(exc))
            result_file.write_text(json.dumps(receipt, ensure_ascii=False, indent=2))
            print(
                route,
                case,
                "OK" if receipt["passed"] else "FAIL",
                receipt.get("matched"),
                receipt.get("same_chunk"),
                receipt.get("same_row"),
                receipt.get("elapsed_s"),
                [s.get("status", s.get("exception", "response")) for s in attempts],
                flush=True,
            )
            if not receipt.get("transport_ok"):
                break


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--live",
        action="store_true",
        required=True,
        help="Allow paid provider requests on generated scans only.",
    )
    p.add_argument("--provider", choices=tuple(MODELS), required=True)
    p.add_argument("--cases", nargs="+", choices=CASES_TO_RUN, default=CASES_TO_RUN)
    p.add_argument("--model")
    p.add_argument("--teamsync", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    if len(args.cases) != len(set(args.cases)):
        p.error("duplicate OCR case")
    os.environ.update(LANGCHAIN_TRACING_V2="false", LANGSMITH_TRACING="false", LANGCHAIN_TRACING="false")
    logging.disable(logging.CRITICAL)
    args.output.mkdir(parents=True, exist_ok=False)
    try:
        run(args)
    except Exception as exc:  # noqa: BLE001 - exclude credential-bearing SDK error bodies
        print(args.provider, failure(exc), flush=True)
        raise SystemExit(1) from None
    if not all(
        (args.output / (name + ".json")).exists()
        and json.loads((args.output / (name + ".json")).read_text())["passed"]
        for name in args.cases
    ):
        raise SystemExit(1)
