"""Offline experiment only. The library never embeds, searches, or calls a model here."""

import argparse
import hashlib
import json
import zlib
from pathlib import Path

import numpy as np
import torch
from corpus import ROOT, rows, verified
from transformers import AutoModel, AutoTokenizer

MODEL = "intfloat/multilingual-e5-small"
REVISION = "614241f622f53c4eeff9890bdc4f31cfecc418b3"


def digest(items):
    return hashlib.sha256(json.dumps(items, ensure_ascii=False).encode()).hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("mode", help="queries or the name of a chunk projection")
    p.add_argument("--texts", type=Path, help="Optional local JSON array of queries or passages")
    p.add_argument("--split", choices=["dev", "test", "tw", "all"], default="all")
    p.add_argument("--device", default="mps" if torch.backends.mps.is_available() else "cpu")
    a = p.parse_args()
    model_path = a.root / "model"
    tokenizer = AutoTokenizer.from_pretrained(model_path, local_files_only=True)
    model = (
        AutoModel.from_pretrained(model_path, local_files_only=True, attn_implementation="sdpa")
        .to(a.device)
        .eval()
    )
    if a.device == "mps":
        model = model.half()
    dest = a.root / "vectors" / a.mode
    dest.mkdir(parents=True, exist_ok=True)
    costs = []
    windowed = []

    def write(name, texts, prefix):
        path = dest / (name + ".npz")
        h = digest(texts)
        if path.exists():
            with np.load(path) as stored:
                if (
                    str(stored["digest"]) == h
                    and int(stored["truncated"]) == 0
                    and (not int(stored.get("windowed", 0)) or int(stored.get("pool_version", 0)) == 1)
                ):
                    costs.append(0)
                    windowed.append(int(stored.get("windowed", 0)))
                    return
        ids = tokenizer([prefix + t for t in texts], padding=False, truncation=False, verbose=False)[
            "input_ids"
        ]
        # Each long passage still produces one vector. Preserve all content
        # tokens, including the tail, and repeat the E5 prefix in each window.
        intro = tokenizer(prefix.rstrip(), add_special_tokens=False)["input_ids"]
        width_limit = 512 - 2 - len(intro)
        windows = {}
        for i in range(len(texts)):
            row = ids[i]
            if len(row) <= 512:
                continue
            start = 1 + len(intro)
            if row[1:start] != intro or width_limit < 1:
                raise ValueError("Unexpected E5 prefix")
            content = row[start:-1]
            n = (len(content) + width_limit - 1) // width_limit
            width = (len(content) + n - 1) // n
            windows[i] = []
            for j in range(0, len(content), width):
                part = content[j : j + width]
                seq = [*row[:start], *part, row[-1]]
                k = len(ids) if j else i
                if j:
                    ids.append(seq)
                else:
                    ids[i] = seq
                windows[i].append((k, len(part)))
            assert sum(weight for _, weight in windows[i]) == len(content)
        order = sorted(range(len(ids)), key=lambda i: len(ids[i]))
        count = sum(len(row) > 512 for row in ids)
        if count:
            raise ValueError("E5 window overflow")
        matrix = np.zeros((len(ids), 384), dtype="float32")
        with torch.inference_mode():
            for start in range(0, len(ids), 96):
                idx = order[start : start + 96]
                seq = [ids[i] for i in idx]
                width = min(512, 32 * ((len(seq[-1]) + 31) // 32))
                x = np.full((len(seq), width), tokenizer.pad_token_id, dtype="int64")
                for j, row in enumerate(seq):
                    x[j, : len(row)] = row
                data = torch.from_numpy(x).to(a.device)
                mask = data.ne(tokenizer.pad_token_id)
                out = model(input_ids=data, attention_mask=mask.long()).last_hidden_state.float()
                pooled = out.masked_fill(~mask[..., None], 0).sum(1) / mask.sum(1, keepdim=True)
                matrix[idx] = torch.nn.functional.normalize(pooled, dim=-1).cpu().numpy()
        if not np.allclose(np.linalg.norm(matrix, axis=1), 1.0, atol=1e-5):
            raise ValueError("Missing window embedding")
        for i, segments in windows.items():
            pooled = sum(matrix[idx] * weight for idx, weight in segments)
            matrix[i] = pooled / np.linalg.norm(pooled)
        matrix = matrix[: len(texts)]
        if not np.isfinite(matrix).all():
            raise ValueError("non-finite output")
        np.savez(path, embeddings=matrix, digest=h, truncated=count, windowed=len(windows), pool_version=1)
        windowed.append(len(windows))
        costs.append(count)

    if a.texts:
        if a.mode not in {"queries", "passages"}:
            raise ValueError("Specify queries or passages")
        texts = json.loads(a.texts.read_text())
        for i in range(0, len(texts), 2048):
            write(str(i), texts[i : i + 2048], "query: " if a.mode == "queries" else "passage: ")
        print(a.mode, len(texts), "truncated", sum(costs), "windowed", sum(windowed))
        return

    manifest = rows(ROOT / "manifest.jsonl")
    if a.mode == "queries":
        f = verified(a.root, next(r for r in manifest if r["split"] == "qa"))
        write("finance", [q["question"] for q in rows(f)], "query: ")
        if (ROOT / "taiwan.jsonl").exists():
            write("taiwan", [q["question"] for q in rows(ROOT / "taiwan.jsonl")], "query: ")
    else:
        for row in sorted(manifest, key=lambda r: r["split"]):
            if row["split"] == "qa" or a.split not in ("all", row["split"]):
                continue
            name = Path(row["file"]).stem
            data = json.loads(zlib.decompress((a.root / a.mode / (name + ".z")).read_bytes()))
            write(name, [c.get("index_text", c["text"]) for c in data["chunks"]], "passage: ")
            if len(costs) % 10 == 0:
                print(a.mode, len(costs), flush=True)
    print(a.mode, a.device, len(costs), "truncated", sum(costs), "windowed", sum(windowed), flush=True)


if __name__ == "__main__":
    main()
