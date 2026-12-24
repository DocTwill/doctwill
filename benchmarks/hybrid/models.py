"""The encoder and the reranker, used with Transformers as their model pages say, for many texts at once.

Encoder: harrier-oss-v1 (Qwen3-Embedding has the same form): the model's own instruction in front of a question, nothing
in front of a passage, the state of the last token, normalized. Reranker: Qwen3-Reranker, whose page asks the model
whether a passage answers the question and compares its logits for "yes" and "no".

Texts of like length go into one batch, padded on the right. Attention is causal, so no token sees the padding behind
it: no mask is needed and the fast kernel runs. In 32 bits this gives the vectors of the page's own code to the last
digit; in 16 bits, as the pages load the models, the cosine to those is 0.9999.

A text over LIMIT tokens is read in parts, none of it is cut; it counts with its best part.
"""

import json
import os
from pathlib import Path

import numpy as np

LIMIT = 8192  # tokens
TASK = (
    "Given a web search query, retrieve relevant passages that answer the query"  # the default of both pages
)
HEAD = (
    "<|im_start|>system\nJudge whether the Document meets the requirements based on the Query and the Instruct "
    'provided. Note that the answer can only be "yes" or "no".<|im_end|>\n<|im_start|>user\n'
)
TAIL = "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"


def tokenizer(folder):
    from tokenizers import Tokenizer

    found = Tokenizer.from_file(str(Path(folder) / "tokenizer.json"))
    found.no_padding()
    found.no_truncation()
    return found


def instruction(folder):
    """What the encoder's own configuration puts in front of a question."""
    prompts = json.loads((Path(folder) / "config_sentence_transformers.json").read_text())["prompts"]
    form = prompts.get("web_search_query") or prompts["query"]
    if TASK not in form:
        raise SystemExit(f"The encoder in {folder} has another instruction than expected: {form!r}")
    return form


def pair(tok, question, passage):
    """The token ids of a question and a passage in the form of the reranker's page: one list, or for a long passage
    several, each with the question in front, that together hold all of it."""
    head = f"{HEAD}<Instruct>: {TASK}\n<Query>: {question}\n<Document>: "
    tail = tok.encode(TAIL, add_special_tokens=False).ids
    whole = tok.encode(head + passage, add_special_tokens=False)
    room = LIMIT - len(tail)
    if len(whole.ids) <= room:
        return [whole.ids + tail]
    start = next(i for i, (_, end) in enumerate(whole.offsets) if end > len(head))
    step = room - start
    if step < LIMIT // 8:
        raise SystemExit("A question leaves no room for a passage")
    front, rest = whole.ids[:start], whole.ids[start:]
    return [front + rest[a : a + step] + tail for a in range(0, len(rest), step)]


def batches(lengths, tokens, rows):
    """Places of the texts, longest first, in batches of at most `tokens` tokens with their padding and `rows` texts."""
    order = np.argsort(-np.asarray(lengths), kind="stable")
    start = 0
    while start < len(order):
        n = max(1, min(rows, tokens // max(1, int(lengths[order[start]]))))
        yield order[start : start + n]
        start += n


class Model:
    """One of the two models, on the graphics card if there is one, else on the processor."""

    def __init__(self, folder, reranker=False, dtype=None, tokens=None, rows=512):
        os.environ["USE_HUB_KERNELS"] = "NO"  # Transformers would fetch code for the model from outside
        import torch
        from transformers import AutoModel, AutoModelForCausalLM

        self.torch = torch
        self.device = "cuda" if torch.cuda.is_available() else "cpu"
        kind = AutoModelForCausalLM if reranker else AutoModel
        whole = kind.from_pretrained(str(folder), dtype=dtype or torch.bfloat16, attn_implementation="sdpa")
        whole = whole.to(self.device).eval()
        self.body, self.head = (whole.model, whole.lm_head.weight) if reranker else (whole, None)
        self.tokens, self.rows = tokens or (8192 if reranker else 16384), rows

    def last(self, ids, each):
        """each(states of the last tokens of a batch) for all texts, in the order of `ids`."""
        torch, found, lengths = self.torch, None, [len(i) for i in ids]
        with torch.inference_mode():
            for pick in batches(lengths, self.tokens, self.rows):
                grid = np.zeros((len(pick), lengths[pick[0]]), np.int64)
                for row, p in enumerate(pick):
                    grid[row, : lengths[p]] = ids[p]
                grid = torch.from_numpy(grid).to(self.device)
                states = self.body(input_ids=grid, attention_mask=None, use_cache=False).last_hidden_state
                ends = torch.as_tensor([lengths[p] - 1 for p in pick], device=self.device)
                values = each(states[torch.arange(len(pick), device=self.device), ends]).cpu().numpy()
                if found is None:
                    found = np.zeros((len(ids), *values.shape[1:]), values.dtype)
                found[pick] = values
        return found

    def vectors(self, ids):
        return self.last(ids, lambda h: self.torch.nn.functional.normalize(h.float(), dim=1))

    def scores(self, ids, yes, no):
        """logit(yes) - logit(no) of every pair, the score that the page's CrossEncoder gives."""
        two = self.head[self.torch.tensor([yes, no], device=self.device)].float()
        return self.last(
            ids, lambda h: (h.float() @ two.T) @ self.torch.tensor([1.0, -1.0], device=self.device)
        )
