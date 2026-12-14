"""Check literal preservation and citations on a local doc2mark eval/layout corpus."""

import json
import re
import sys
from pathlib import Path

import doctwill

root = Path(sys.argv[1])
documents = {path.name: doctwill.load(path) for path in (root / "files").glob("*")}
assert "TEST-VOID" not in documents["sales.xlsx"].content
assert "Draft only:" not in documents["review.pptx"].content
for name, doc in documents.items():
    assert doc.blocks and doc.content.strip(), name
    data = doc.content.encode()
    for block in doc.blocks:
        assert data[block["start"] : block["end"]].decode().strip() and block["source"], name

for question_file in ("questions.json", "cross_file.json"):
    probes = json.loads((root / question_file).read_text())
    misses = []
    for name, question, value, _ in probes:
        text = re.sub(r"\s+", " ", documents[name].content.replace(",", ""))
        if not re.search(r"(?<!\d)" + re.escape(value.replace(",", "")) + r"(?!\d)", text):
            misses.append((name, question, value))
    print(f"{question_file}: {len(probes) - len(misses)}/{len(probes)} answer literals present")
    assert not misses, misses
