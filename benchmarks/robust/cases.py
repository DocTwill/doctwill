"""Keep the bytes in a private, content-addressed directory. Manifests have no extracted text."""

from __future__ import annotations

import hashlib
import json
import re
import sys
from pathlib import Path

from robust import isolate

MAX_INPUT = 10_000_000


def sha(data):
    return hashlib.sha256(data).hexdigest()


def require_isolated():
    if not sys.flags.isolated or sys.platform != "linux":
        raise SystemExit("Use python -I on Linux with systemd user scopes and bubblewrap")
    isolate.require_bubblewrap()


def store(root, data):
    key = sha(data)
    folder = root / "cache"
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / key
    if not path.exists():
        path.write_bytes(data)
    return key


def fetch(root, key):
    if not re.fullmatch("[0-9a-f]{64}", key):
        raise ValueError("invalid input key")
    path = root / "cache" / key
    if path.is_symlink() or path.stat().st_size >= MAX_INPUT:
        raise ValueError("unsafe input")
    data = path.read_bytes()
    if sha(data) != key:
        raise ValueError("input digest mismatch")
    return data


def case(root, source, project, fmt, original, kind, data, *, ext=None, **fields):
    if len(data) >= MAX_INPUT:
        raise ValueError("input exceeds suite size limit")
    return dict(
        source=source,
        project=project,
        format=fmt,
        doc=sha(original),
        kind=kind,
        ext=ext or fmt,
        sha=store(root, data),
        size=len(data),
        **fields,
    )


def write(root, items):
    root.mkdir(exist_ok=True, parents=True)
    tmp = root / "draft.jsonl"
    seen = set()
    with tmp.open("w") as stream:
        for item in items:
            key = item["doc"], item["kind"]
            if key in seen:
                raise ValueError(f"duplicate case {key}")
            seen.add(key)
            print(json.dumps(item, sort_keys=True), file=stream)
    if not seen:
        raise ValueError("no inputs")
    tmp.replace(root / "cases.jsonl")
    print(f"{len(seen)} inputs from {len({k[0] for k in seen})} documents")


def load(path: Path):
    with path.open() as stream:
        for line in stream:
            yield json.loads(line)
