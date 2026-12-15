"""Offline test of TypeSafe request and decision agreement on doc2mark's labeled inputs.

No model is called. Synthetic probabilities test the entire scale, including
the calibrated boundaries, independent of each example's expected label.
"""

import argparse
import json
from pathlib import Path
from types import SimpleNamespace

from doc2mark.judge import typesafe as original
from doctwill.judge import typesafe as candidate


class Probe:
    def __init__(self, probability):
        self.raw = probability
        self.calls = []

    def system_one(self, state, questions, *, model):
        self.calls.append((model, state, questions))
        (name,) = questions
        return SimpleNamespace(
            nouls={name: {"noul": self.raw}}, usage=SimpleNamespace(input_tokens=13), model=model
        )


def verify(source):
    result = {}
    for hook in candidate.HOOKS:
        data = []
        for folder in (source, source / "external"):
            data.extend(json.loads(s) for s in (folder / f"{hook}.jsonl").read_text().splitlines() if s)
        threshold = candidate.Q.RAW_THRESHOLDS[hook]
        raw = [0.0, 0.1, 0.5, 0.9, threshold - 1e-8, threshold, threshold + 1e-8, 1.0]
        checked = 0
        for p in raw:
            clients = [Probe(p), Probe(p)]
            modules = [original, candidate]
            judges = [
                m.TypeSafeJudge(client=c, cache_dir=False, hooks=(hook,)) for m, c in zip(modules, clients)
            ]
            for r in data:
                args = (r["text"], r["context"]) if hook == "boilerplate" else (r["text"],)
                for j, m in zip(judges, modules):
                    value = getattr(j, hook + "_judge")(*args)
                    if value is None or (value >= m._pipeline_threshold(hook)) != (p >= threshold):
                        raise ValueError((hook, p, "unexpected action"))
                    if getattr(j, hook + "_judge")(*args) != value:
                        raise ValueError("cached action differs")
                checked += 1
            if not clients[0].calls or clients[0].calls != clients[1].calls:
                raise ValueError(hook + " request mismatch")
            for j, c in zip(judges, clients):
                if j.usage()["input_tokens"] != 13 * len(c.calls):
                    raise ValueError("receipt mismatch")
                j.close()
        result[hook] = {"inputs": len(data), "probabilities": len(raw), "decisions": checked}
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("reference", type=Path)
    print(json.dumps(verify(parser.parse_args().reference / "tests/data/judge"), indent=2))
