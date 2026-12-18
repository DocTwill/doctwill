"""Blind loopback-only generation worker. Only opaque IDs and user-approved messages are consumed."""

import argparse
import concurrent.futures
import json
import os
import time
import urllib.error
import urllib.request
from pathlib import Path


def answer(task, port, model, key=None):
    payload = {
        "model": model,
        "messages": task["messages"],
        "temperature": 0,
        "max_tokens": 96,
        "chat_template_kwargs": {"enable_thinking": False},
        "stream": False,
    }
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/v1/chat/completions",
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json"} | ({"Authorization": f"Bearer {key}"} if key else {}),
    )
    start = time.perf_counter()
    result = {"id": task["id"], "model": model}
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=240) as resp:
            data = json.load(resp)
        choice = data["choices"][0]
        result.update(
            text=choice["message"].get("content") or "",
            finish=choice["finish_reason"],
            usage=data.get("usage", {}),
        )
    except (OSError, ValueError, KeyError, IndexError) as exc:
        result.update(text="", finish=type(exc).__name__, error=getattr(exc, "code", None))
    result["ms"] = round((time.perf_counter() - start) * 1000, 3)
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("tasks", type=Path)
    cli.add_argument("output", type=Path)
    cli.add_argument("--port", required=True, type=int)
    cli.add_argument("--model", required=True)
    cli.add_argument("--parallel", type=int, default=1)
    cli.add_argument("--key-variable", help="environment variable that holds the key of the server")
    args = cli.parse_args()
    key = os.environ[args.key_variable] if args.key_variable else None
    tasks = list(map(json.loads, args.tasks.open(encoding="utf-8")))
    if (
        not tasks
        or any(set(r) != {"id", "messages"} for r in tasks)
        or len({r["id"] for r in tasks}) != len(tasks)
    ):
        raise ValueError("Expected unique blind requests")
    existing = set()
    if args.output.exists():
        for r in map(json.loads, args.output.open(encoding="utf-8")):
            if r["id"] in existing or r["model"] != args.model:
                raise ValueError("Invalid receipts")
            existing.add(r["id"])
    with (
        args.output.open("a", buffering=1) as f,
        concurrent.futures.ThreadPoolExecutor(args.parallel) as pool,
    ):
        start = time.perf_counter()
        pending = [r for r in tasks if r["id"] not in existing]
        for i, row in enumerate(pool.map(lambda r: answer(r, args.port, args.model, key), pending), 1):
            print(json.dumps(row, ensure_ascii=False), file=f)
            if i % 10 == 0 or i == len(pending):
                print(i, round(time.perf_counter() - start, 3), flush=True)
