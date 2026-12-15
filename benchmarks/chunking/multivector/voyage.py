"""Optional local Voyage-4-nano encoder for the benchmark only. No document upload."""

import argparse
import hashlib
import json
import sqlite3
import time
from pathlib import Path

import numpy as np

REV = "587d8d6dcaec029a9779c2098d6af020e4a07c01"
FILES = {
    name: digest
    for digest, name in (
        line.split() for line in Path(__file__).with_name("checkpoint.sha256").read_text().splitlines()
    )
}


def check(root, fetch=False):
    for name, digest in FILES.items():
        path = root / name
        if fetch and not path.exists():
            from shutil import copyfileobj
            from urllib.request import urlopen

            root.mkdir(parents=True, exist_ok=True)
            with (
                urlopen(
                    f"https://huggingface.co/MongoDB/voyage-4-nano/resolve/{REV}/{name}", timeout=180
                ) as src,
                path.open("xb") as dst,
            ):
                copyfileobj(src, dst)
        with path.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != digest:
                raise ValueError("Unexpected model file " + name)


def identity(role, text):
    return hashlib.sha256((REV + "\0" + role + "\0" + text).encode()).digest()


class Encoder:
    """Metal inference for the fixed bidirectional Qwen3 checkpoint. Cross-check against Transformers."""

    def __init__(self, model):
        import mlx.core as mx
        from tokenizers import Tokenizer

        self.w = mx.load(str(model / "model.safetensors"))
        self.tokenizer = Tokenizer.from_file(str(model / "tokenizer.json"))
        self.tokenizer.no_padding()
        self.tokenizer.no_truncation()
        self.prompts = json.loads((model / "config_sentence_transformers.json").read_text())["prompts"]
        self.config = json.loads((model / "config.json").read_text())
        self.model = model

    def tokens(self, role, text):
        tokens = self.tokenizer.encode(self.prompts[role] + text).ids
        if len(tokens) > 32000:
            raise ValueError("Refuse silent truncation")
        return tokens

    def encode(self, items):
        import mlx.core as mx

        cfg = self.config
        n = max(map(len, items))
        batch = len(items)
        # Right pad. Ignore padding in every attention layer and in pooling.
        ids = mx.array([t + [0] * (n - len(t)) for t in items])
        keep = mx.arange(n)[None, :] < mx.array(list(map(len, items)))[:, None]
        mask = None if all(len(t) == n for t in items) else keep[:, None, None, :]
        x = self.w["model.embed_tokens.weight"][ids]
        d = cfg["head_dim"]
        eps = cfg["rms_norm_eps"]
        for i in range(cfg["num_hidden_layers"]):
            key = f"model.layers.{i}."

            def weight(name, key=key):
                return self.w[key + name + ".weight"]

            h = mx.fast.rms_norm(x, weight("input_layernorm"), eps)

            def project(tag, h=h, weight=weight):
                y = (
                    (h @ weight("self_attn." + tag + "_proj").T)
                    .reshape(batch, n, -1, d)
                    .transpose(0, 2, 1, 3)
                )
                if tag == "v":
                    return y
                y = mx.fast.rms_norm(y, weight("self_attn." + tag + "_norm"), eps)
                return mx.fast.rope(
                    y, d, traditional=False, base=float(cfg["rope_theta"]), scale=1.0, offset=0
                )

            y = mx.fast.scaled_dot_product_attention(
                project("q"), project("k"), project("v"), scale=d**-0.5, mask=mask
            )
            x = x + y.transpose(0, 2, 1, 3).reshape(batch, n, -1) @ weight("self_attn.o_proj").T
            h = mx.fast.rms_norm(x, weight("post_attention_layernorm"), eps)
            g = h @ weight("mlp.gate_proj").T
            x = x + ((g * mx.sigmoid(g)) * (h @ weight("mlp.up_proj").T)) @ weight("mlp.down_proj").T
        x = mx.fast.rms_norm(x, self.w["model.norm.weight"], eps)
        pooled = mx.sum((x @ self.w["linear.weight"].T).astype(mx.float32) * keep[:, :, None], axis=1)
        vectors = pooled / mx.linalg.norm(pooled, axis=1, keepdims=True)
        out = np.asarray(vectors)
        if out.shape != (batch, 2048) or not np.isfinite(out).all():
            raise ValueError("Invalid vector")
        return out

    def verify(self):
        import torch
        from transformers import AutoModel, AutoTokenizer

        model = AutoModel.from_pretrained(
            str(self.model),
            trust_remote_code=True,
            local_files_only=True,
            attn_implementation="sdpa",
            dtype=torch.float32,
        ).eval()
        tokenizer = AutoTokenizer.from_pretrained(str(self.model), local_files_only=True)
        labels = [
            "Delivery schedule",
            "工程驗收記錄，第六項。",
            "測試 invoice_32 2025/01/01 " * 18,
            "A3 | B4 | 600.22\n" * 28,
        ]
        texts = [(role, t) for role in self.prompts for t in labels]
        tokens = [self.tokens(*r) for r in texts]
        inp = tokenizer([self.prompts[r] + t for r, t in texts], padding=True, return_tensors="pt")
        assert all(
            row == v[m.bool()].tolist()
            for row, v, m in zip(tokens, inp.input_ids, inp.attention_mask, strict=True)
        )
        with torch.inference_mode():
            ref = model(**inp, use_cache=False).last_hidden_state
            pooled = (ref * inp.attention_mask.unsqueeze(-1)).sum(1)
            ref = torch.nn.functional.normalize(pooled, dim=1).numpy()
        actual = self.encode(tokens)
        cos = (ref * actual).sum(axis=1)
        print("Parity cosine", cos, flush=True)
        if not np.all(cos > 0.995):
            raise ValueError("Encoder parity failed")


def connect(path):
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE IF NOT EXISTS vectors (key BLOB PRIMARY KEY, n INTEGER, vec BLOB)")
    return db


def run(encoder, db, inputs):
    existing = {r[0] for r in db.execute("SELECT key FROM vectors")}
    work = {}
    for p in sorted(inputs.glob("*.json")):
        doc = json.loads(p.read_text())
        for role, strings in (
            ("document", (t for c in doc["chunks"] for _, t in c["layers"])),
            ("query", (q["query"] for q in doc["questions"])),
        ):
            for text in strings:
                key = identity(role, text)
                if key not in existing and key not in work:
                    work[key] = encoder.tokens(role, text)
    print("encode", len(work), "texts", sum(map(len, work.values())), "tokens", flush=True)
    pending = sorted(work, key=lambda k: (len(work[k]), k))
    start = time.perf_counter()
    total = 0
    i = 0
    batches = 0
    while i < len(pending):
        j = i + 1
        while j < len(pending) and j - i < 128 and (j + 1 - i) * len(work[pending[j]]) <= 8192:
            j += 1
        keys = pending[i:j]
        mat = encoder.encode([work[k] for k in keys])
        db.executemany(
            "INSERT INTO vectors VALUES (?,?,?)",
            [(k, len(work[k]), v.tobytes()) for k, v in zip(keys, mat, strict=True)],
        )
        total += sum(len(work[k]) for k in keys)
        batches += 1
        i = j
        if batches % 40 == 0 or i == len(pending):
            db.commit()
            print(i, total, round(time.perf_counter() - start, 2), "s", flush=True)
    db.commit()


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("model", type=Path)
    cli.add_argument("--fetch", action="store_true")
    cli.add_argument("--verify", action="store_true")
    cli.add_argument("--inputs", type=Path)
    cli.add_argument("--cache", type=Path)
    args = cli.parse_args()
    check(args.model, args.fetch)
    encoder = Encoder(args.model)
    if args.verify:
        encoder.verify()
    if args.inputs:
        if not args.cache:
            cli.error("--inputs requires --cache")
        with connect(args.cache) as db:
            run(encoder, db, args.inputs)
