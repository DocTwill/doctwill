"""Source-only questions for records, markup, plain text and mail. No evaluated reader is imported."""

import argparse
import gzip
import hashlib
import json
import re
import sys
from collections import Counter
from email import policy
from email.parser import BytesParser
from pathlib import Path

from lxml import etree, html

sys.path.insert(0, str(Path(__file__).resolve().parent))
from review import reviewed

FORMATS = {"txt", "md", "eml", "json", "jsonl", "xml", "html", "xhtml"}


def candidates(src, fmt):
    records = []
    questions = set()

    def add(kind, loc, q, value):
        if value is None or isinstance(value, (list, dict)):
            return
        ans = " ".join(str(value).split())
        if not ans or len(ans) > 130 or q in questions or len(q) > 300:
            return
        if re.search(r"(?<!\w)" + re.escape(ans) + r"(?!\w)", q, re.IGNORECASE):
            return
        if re.search(r"password|api.key|bearer token|private key", q, re.IGNORECASE):
            return
        questions.add(q)
        records.append(
            {"file": src.name, "question": q, "answer": ans, "kind": kind, "locator": loc, "origin": "rule"}
        )

    def visit(obj, loc):
        if len(records) >= 800:
            return
        if isinstance(obj, list):
            for i, v in enumerate(obj):
                visit(v, loc + f"[{i}]")
                if len(records) >= 800:
                    return
        elif isinstance(obj, dict):
            if all(k in obj for k in ("Section", "Field", "Value")):
                add(
                    "field",
                    loc + ".Value",
                    f"What value belongs to {obj['Field']} under {obj['Section']}?",
                    obj["Value"],
                )
                return
            labels = [(k, v) for k, v in obj.items() if isinstance(v, str) and 2 <= len(v) <= 40]
            for k, v in obj.items():
                if isinstance(v, (list, dict)):
                    visit(v, loc + "." + k)
                else:
                    anchor = next((f" ({a} = {b})" for a, b in labels if a != k and b != v), "")
                    add("field", loc + "." + k, f"Which value is stored for {k} in {loc}{anchor}?", v)
        else:
            add("element", loc, f"What is the element at {loc}?", obj)

    def prose(text, base):
        topic = ""
        for n, line in enumerate(text.splitlines(), 1):
            loc = base + f"/line/{n}"
            line = line.strip()
            if line.startswith(("Chapter ", "#")):
                topic = line.lstrip("# ").strip()[:75]
                continue
            m = re.fullmatch(r"[-* ]*([\w /.-]{2,52})\s*[:=]?\s+([-+]?\d[\d,.%_-]*)", line)
            if m:
                add(
                    "field",
                    loc,
                    ("Under " + topic + ", " if topic else "") + "what value is given for " + m[1] + "?",
                    m[2],
                )
            for m in re.finditer(r"\[([^\]]{3,60})\]\((https?://[^)]+)\)", line):
                add("link", loc, "What is the URL of the link labelled " + m[1] + "?", m[2])
        # Separate literal reconstruction controls from semantic field questions.
        for i, s in enumerate(re.split(r"(?<=[.?!])\s+|\n\n+", text)):
            if len(records) >= 600:
                break
            s = " ".join(s.split())
            if not 50 <= len(s) <= 220 or re.search(r"https?://|[<>]", s):
                continue
            match = re.search(
                r"(?<!\w)(?:\d{2,}(?:[.,:/-]\d+)*%?|[A-Z][A-Z_]{2,}|[A-Z][a-z]{4,})(?!\w)", s[12:]
            )
            if not match:
                continue
            a = 12 + match.start()
            b = 12 + match.end()
            add(
                "cloze",
                base + f"/segment/{i + 1}",
                "Which source term fills the gap? " + s[:a] + "[... ]" + s[b:],
                s[a:b],
            )

    raw = src.read_bytes()
    if fmt == "json":
        visit(json.loads(raw), "$")
    elif fmt == "jsonl":
        for n, line in enumerate(raw.decode("utf-8-sig").splitlines(), 1):
            if line.strip():
                visit(json.loads(line), f"line {n}")
    elif fmt == "eml":
        mail = BytesParser(policy=policy.default).parsebytes(raw)
        for field in ("Subject", "Date", "Content-Type"):
            if mail[field]:
                add("header", "header/" + field, f"What is the message's {field} header?", mail[field])
        part = mail.get_body(preferencelist=("plain", "html"))
        if part:
            body = part.get_content()
            if part.get_content_type() == "text/html":
                dom = html.fromstring(body)
                for x in dom.xpath("//script|//style|//head"):
                    x.drop_tree()
                body = dom.text_content()
            prose(body, "MIME/" + part.get_content_type())
    elif fmt in ("html", "xhtml"):
        tree = html.fromstring(raw, parser=html.HTMLParser(encoding="utf-8", no_network=True))
        for e in tree.xpath("//head|//style|//script|//template"):
            e.drop_tree()
        for i, t in enumerate(tree.xpath("//table"), 1):
            for j, row in enumerate(t.xpath("./tr|./thead/tr|./tbody/tr|./tfoot/tr"), 1):
                cells = row.xpath("./td|./th")
                for n, cell in enumerate(cells, 1):
                    loc = f"table/{i}/row/{j}/anchor/{n}"
                    label = " ".join(cell.text_content().split())
                    if n == 2 and len(cells) == 2:
                        add(
                            "field",
                            loc,
                            f"In table {i}, authored row {j}, what is paired with {cells[0].text_content()[:50]}?",
                            label,
                        )
                    else:
                        add(
                            "anchor",
                            loc,
                            f"In table {i}, row {j}, what text is stored in the {n}th authored anchor cell?",
                            label,
                        )
                    for key in ("rowspan", "colspan"):
                        if cell.get(key):
                            add(
                                "span",
                                loc,
                                f"For table {i}, authored row {j}, anchor {n}, what is its explicit {key}?",
                                cell.get(key),
                            )
        for i, tag in enumerate(tree.iter(), 1):
            if tag.tag in ("ix:nonfraction", "ix:nonnumeric") and tag.get("contextref") and tag.get("name"):
                if any(t.tag == "ix:hidden" for t in tag.iterancestors()):
                    continue
                add(
                    "reported_fact",
                    f"element {i}/{tag.get('contextref')}",
                    f"At element {i} in context {tag.get('contextref')}, what value is shown for {tag.get('name')}?",
                    tag.text_content(),
                )
        for n, pre in enumerate(tree.xpath("//pre"), 1):
            text = pre.text_content()
            for k, line in enumerate(text.splitlines(), 1):
                m = re.match(r"^([0-9]+(?:[.][0-9]+)*[.])\s+([A-Z].{3,79})$", line)
                if m and "..." not in line:
                    add("section", f"pre {n} line {k}", f"Which heading starts section {m[1]}?", m[2])
            prose(text, f"pre/{n}")
        prose("\n".join(s.text_content() for s in tree.xpath("//h1|//h2|//p|//li")), "HTML")
    elif fmt == "xml":
        try:
            root = etree.fromstring(raw, etree.XMLParser(resolve_entities=False, no_network=True))
        except etree.XMLSyntaxError:
            # Preserve spelling, including invalid quote characters. Require a
            # matched pair on one original line, not a repaired XML tree.
            data = raw.decode("utf-8-sig")
            for n, line in enumerate(data.splitlines(), 1):
                m = re.fullmatch(r"<([^<>]{1,90})>([^<>]{1,120})</\1>", line.strip())
                if m:
                    add(
                        "literal_pair",
                        f"source line {n}",
                        f"Which literal appears between the matching {m[1]} tags on raw line {n}?",
                        m[2],
                    )
            if len(records) > 40:
                return [records[i * len(records) // 40] for i in range(40)]
            return records
        tree = root.getroottree()
        for node in root.iter():
            if len(records) >= 1000:
                break
            if not isinstance(node.tag, str) or len(node) > 0 or not node.text:
                continue
            parent = node.getparent()
            loc = tree.getpath(node)
            key = etree.QName(node).localname
            label = ""
            if (
                parent is not None
                and len(parent)
                and parent[0] is not node
                and parent[0].text
                and not len(parent[0])
            ):
                label = " in the record for " + parent[0].text.strip()[:44]
            add("element", loc, f"Which value is stored for {key}{label} at {loc}?", node.text)
        if len(records) < 25:
            prose(
                "\n\n".join(
                    "".join(n.itertext()) for n in root.xpath('.//*[local-name()="p" or local-name()="t"]')
                ),
                "XML",
            )
    else:
        prose(raw.decode("utf-8-sig"), "text")
    if len(records) > 40:
        records = [records[(i * len(records)) // 40] for i in range(40)]
    return records


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("out", type=Path)
    a = p.parse_args()
    total = Counter()
    with gzip.open(a.out / "records.jsonl.gz", "wt") as f, (a.out / "records-audit.jsonl").open("w") as audit:
        for entry in map(json.loads, (a.root / "manifest.jsonl").read_text().splitlines()):
            fmt = entry["format"]
            if fmt not in FORMATS:
                continue
            path = a.root / "files" / entry["file"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != entry["sha256"]:
                raise ValueError(path)
            status = "ok"
            try:
                records = reviewed(path) or candidates(path, fmt)
            except (ValueError, etree.XMLSyntaxError, UnicodeError) as exc:
                status = type(exc).__name__
                records = []
            for r in records:
                print(json.dumps(r, ensure_ascii=False), file=f)
            total[fmt, status, len(records) >= 30] += 1
            print(json.dumps({"file": path.name, "status": status, "count": len(records)}), file=audit)
    print(total)
