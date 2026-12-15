"""Check recovered content against source values, not just non-empty HTML or text."""

import argparse
import json
import re
from pathlib import Path

import doctwill
from loader import records


def run(a):
    # Compare the original unquoted field/value sequence independently.
    xml = next(
        r
        for r in records(a.corpus / "manifest.jsonl")
        if r["sha256"] == "2855abcfb7b8c61359ca5c8f62eecb1e48353807b3f08bb3c05e9a37ab2014c2"
    )
    file = a.corpus / "files" / xml["file"]
    raw = file.read_text()
    expected = [(m[1].strip('"'), m[2]) for m in re.finditer(r"<([^<>/]+)>([^<>]+)</\1>", raw)]
    doc = doctwill.load(file)
    actual = re.findall(r"^\*\*(.*?)\*\*: (.*)$", doc.content, re.MULTILINE)
    assert doc.metadata["xml_repaired_elements"] > 0 and expected and expected == actual
    print("ordered XML field pairs", len(actual))
    files = list(a.cad.glob("*-r1.4-entities.*"))
    assert len(files) == 2
    for path in files:
        doc = doctwill.load(path)
        assert "FOO" in doc.content and doc.cad["partial"] and doc.metadata["incomplete"]
        segments = [q["world"] for q in doc.cad["occurrences"] if q["kind"] == "LINE"]
        assert any(q["start"] == [2, 3, 0] and q["end"] == [3, 4, 0] for q in segments)
    for path in a.cad.glob("*-r2.10-block.*"):
        doc = doctwill.load(path)
        assert not doc.cad["occurrences"]
        pairs = [json.loads(doc.content.encode()[b["start"] : b["end"]]) for b in doc.blocks]
        assert {v["name"] for v in pairs} == {"ABCDEFGHIJKLMNOPQRSTUVWXYZ12345", "BLOCK"}
    for path in a.cad.glob("*-geoloc*.*"):
        doc = doctwill.load(path)
        row = json.loads(doc.content)
        assert row["kind"] == "geodata" and not doc.cad["occurrences"]
        assert abs(row["design_point"][0] - 11.2475181194) < 1e-7
    blank = doctwill.load(next(a.cad.glob("*sample_base-empty.dwg")))
    assert not blank.content.strip() and blank.warnings
    assert "Master footer is here" in doctwill.load(a.root / "public/tika/testMasterFooter.odp").content
    print("Legacy primitive, definition, geographic metadata, blank file and footer checks passed")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--cad", type=Path, required=True)
    p.add_argument("--corpus", type=Path, required=True)
    run(p.parse_args())
