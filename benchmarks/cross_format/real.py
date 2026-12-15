"""Independent probes based on source files, public labels and a second CAD decoder."""

import argparse
import hashlib
import json
import re
import subprocess
import unicodedata
import zlib
from collections import Counter, defaultdict
from email import policy
from email.parser import BytesParser
from pathlib import Path
from zipfile import ZipFile

from capture import HERE, capture, record
from loader import records
from lxml import etree, html


def terms(text):
    return re.findall(r"[^\W_]+", unicodedata.normalize("NFKC", text).casefold())


def prompts(text):
    # Locate a distinctive four-word anchor and withhold the next two tokens.
    # No passage from the system being tested is used to construct labels.
    ts = terms(text)
    n = 4 if len(ts) >= 10 else 2
    seen = Counter(tuple(ts[i : i + n]) for i in range(len(ts) - n))
    rows = []
    for i in range(len(ts) - n - 1):
        a = tuple(ts[i : i + n])
        if seen[a] != 1 or len("".join(a)) < 7 or not any(v.isalpha() for v in a):
            continue
        if ts[i + n] in a or ts[i + n + 1] in a:
            continue
        rows.append({"q": " ".join(a), "answer": ts[i + n : i + n + 2]})
    return [rows[k] for k in sorted({len(rows) * i // 6 for i in [1, 3, 5]})] if rows else []


def alternative(f, root):
    ext = f.suffix
    if ext in (".rtf", ".ppt"):
        return (root / "ref" / ext[1:] / (f.stem + ".txt")).read_text()
    if ext in (".odp", ".odt"):
        with ZipFile(f) as z:
            tree = etree.fromstring(
                z.read("content.xml"), parser=etree.XMLParser(resolve_entities=False, no_network=True)
            )
        return "\n".join(
            "".join(n.itertext())
            for n in tree.iter()
            if etree.QName(n).localname in {"p", "h"}
            and not any(etree.QName(a).localname == "notes" for a in n.iterancestors())
        )
    if ext == ".eml":
        m = BytesParser(policy=policy.default).parsebytes(f.read_bytes())
        body = m.get_body(preferencelist=("plain", "html"))
        if body is None:
            return ""
        return (
            html.fromstring(body.get_content()).text_content()
            if body.get_content_type() == "text/html"
            else body.get_content()
        )
    if ext == ".html":
        tree = html.fromstring(f.read_bytes())
        for node in tree.xpath("//style|//script|//head"):
            node.drop_tree()
        return tree.text_content()
    return f.read_text(encoding="utf-8-sig")


def build(a):
    root = a.root
    out = []
    counts = Counter()
    sources = records(a.corpus / "manifest.jsonl")
    for row in sorted(sources, key=lambda r: r["sha256"]):
        ext = row["ext"]
        if counts[ext] >= 10:
            continue
        f = a.corpus / "files" / row["file"]
        if hashlib.sha256(f.read_bytes()).hexdigest() != row["sha256"]:
            raise ValueError("Source changed")
        witness = a.corpus / "evidence/witness" / (f.name + ".z")
        if not witness.exists():
            continue
        text = zlib.decompress(witness.read_bytes()).decode("utf8")
        if not 500 <= len(text) <= 29000:
            continue
        qs = prompts(text)
        if not qs:
            continue
        counts[ext] += 1
        out.append(record("public", f, qs))
    for path in ("sources.jsonl", "markdown.jsonl"):
        for row in records(HERE / path):
            if row["set"] == "receipt":
                continue
            f = root / "public" / row["set"] / row["file"]
            if hashlib.sha256(f.read_bytes()).hexdigest() != row["sha256"]:
                raise ValueError(f.name)
            qs = prompts(alternative(f, root))
            out.append(record("protocol" if row["set"] in ("markdown", "rfc") else "fixture", f, qs))
    for folder in (a.domain / "frozen", a.domain / "fresh", a.cad / "holdout"):
        sets = defaultdict(list)
        for q in json.loads((folder / "questions.json").read_text()):
            sets[q["file"]].append({"q": q["query"], "scope": q["scope"], "answer": q["answer"]})
        for name, qs in sets.items():
            target = folder / name
            if hashlib.sha256(target.read_bytes()).hexdigest() != target.stem:
                raise ValueError(name)
            out.append(record("workbooks", target, qs))
    counts = Counter()
    for r in sorted(records(HERE.parent / "accuracy/cad-inputs.jsonl"), key=lambda r: r["sha256"]):
        f = a.cad / r["group"] / r["file"]
        if r["sector"] in ("Format fixtures", "Teaching") or counts[r["sector"]] >= 6:
            continue
        if hashlib.sha256(f.read_bytes()).hexdigest() != r["sha256"]:
            raise ValueError(f.name)
        proc = subprocess.run([a.oracle, str(f)], capture_output=True, timeout=30, check=False)
        if proc.returncode:
            continue
        ref = json.loads(proc.stdout)
        if not 5 <= len(ref) <= 2000:
            continue
        questions = []
        for handle, kind, layer, coords in sorted(ref, key=lambda r: r[0]):
            if kind != "LINE":
                continue
            x, y = coords[0][:2]
            questions.append({"q": f"LINE {layer} starting at {x} {y}", "answer": handle})
        if len(questions) < 3:
            continue
        counts[r["sector"]] += 1
        out.append(record("drawings", f, [questions[len(questions) * i // 6] for i in (1, 3, 5)]))
    return out


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--corpus", type=Path, required=True)
    p.add_argument("--cad", type=Path, required=True)
    p.add_argument("--domain", type=Path, required=True)
    p.add_argument("--oracle", default="target/debug/doctwill-cad-oracle")
    p.add_argument("--jobs", type=int, default=3)
    a = p.parse_args()
    items = build(a)
    print(Counter((i["group"], i["format"]) for i in items), flush=True)
    (a.root / "real-inputs.json").write_text(json.dumps(items))
    capture(a.root, items, "real", a.jobs)
