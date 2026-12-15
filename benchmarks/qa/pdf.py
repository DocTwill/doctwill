"""Independent PDF evidence builder. Inputs are the bytes named in a SHA-256 manifest."""

from __future__ import annotations

import argparse
import csv
import gzip
import json
import re
import subprocess
import unicodedata
import zlib
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory


def raw(task):
    root, filename, cache = task
    path = root / "files" / filename
    data = path.read_bytes()
    if filename != sha256(data).hexdigest() + ".pdf":
        raise ValueError(f"File digest mismatch: {filename}")

    def extract(flags):
        result = subprocess.run(
            ["pdftotext", "-enc", "UTF-8", *flags, "-", "-"],
            input=data,
            capture_output=True,
            timeout=90,
            check=False,
        )
        if result.returncode:
            raise ValueError(f"Poppler could not read {filename} ({result.returncode})")
        pages = result.stdout.decode("utf-8").rstrip("\n").split("\f")
        return pages[:-1] if pages[-1] == "" else pages

    layout = extract(["-layout"])
    body = extract([]) if layout else []
    if not layout or len(layout) != len(body):
        raise ValueError(f"Page count mismatch: {filename}")
    encoded = json.dumps([layout, body], ensure_ascii=False).encode("utf-8")
    (cache / (filename + ".z")).write_bytes(zlib.compress(encoded, 1))
    return len(layout), len(encoded)


def files(root):
    entries = [json.loads(r) for r in (root / "manifest.jsonl").read_text().splitlines()]
    names = sorted(r["file"] for r in entries if r["format"] == "pdf")
    if len(set(names)) != len(names) or not all(re.fullmatch(r"[0-9a-f]{64}\.pdf", n) for n in names):
        raise ValueError("Invalid PDF manifest")
    return names


def extract_all(root, cache, jobs=3):
    cache.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(jobs) as pool:
        for i, (pages, size) in enumerate(pool.map(raw, [(root, n, cache) for n in files(root)])):
            if not pages or i % 100 == 0:
                print(i, pages, size, flush=True)


def clean(s):
    return " ".join(unicodedata.normalize("NFKC", s).replace("\xad", "").split())


def key(s):
    return clean(s).casefold()


def proof(text):
    return sha256(clean(text).encode()).hexdigest()


# Don't produce procedural questions about hazardous subject matter. Do not
# put contact details, credentials, or running page footers into prompts.
SKIP = re.compile(
    r"(?i)\b(?:[μµu]l|ml|agar|rpm|reagents?|primers?|pcr|plasmid|dilution|assays?|strains?|centrifug(?:e|ed|ation)|dna|rna|purifi(?:ed|cation)|peptone|stepwise|elut(?:e|ion)|wash(?:ed)?|recombinant|inoculat\w*|lysate|filtered|buffer|fluorescen\w*|phage\w*|autoclave|pipette|supernatant|staining|spectrometry|microscopy|enzym\w*)\b|[°˚]C|\d+\s*(?:[μµu]l|ml)\b|"
    r"SARS|HIV|mycobacter|infectious|biosecurity|toxic|vaccin|bacteri|weapons?|missile|warhead|explosive|firearms?|rifle|ammunition|grenade|detonat|tactical|"
    r"malware|ransomware|phishing|password|exploit code|"
    r"synthesis|synthesi[sz]|pathogen|bacterial|virus|viral|culture medium|transfect|plasmid|"
    r"incubat|sequenc(?:ed|ing)|primers?|amplification|genom|protein|cell lines?|molecular|laborator|"
    r"polymerase|CRISPR|reagents?|antibod|thermocycler|nucleotide|toxins?|biosafety|"
    r"dosage|dosing|mg/kg|μg/|mg/|mmol|μmol|µL|"
    r"@|https?://|www\.|copyright|all rights reserved|creative commons|open access|"
    r"page \d+ of \d+|social security|fax number|(?:telephone|phone) number|"
    r"武器|槍枝|病毒|基因|培養|病原|毒素|爆炸|炸藥|彈藥|密碼"
)


class Pool:
    """One pool per PDF. Reject duplicates, answer leaks and absent source spans."""

    def __init__(self, name):
        self.file = name
        self.items = []
        self.agent = []
        self.questions = set()

    def add(self, page, locator, evidence, kind, q, a, *, agent=False, visual=None):
        q, a = clean(q), clean(a)
        if not a or (visual is None and a not in clean(evidence)):
            if agent:
                raise ValueError(f"Source mismatch: {self.file} {locator}")
            return
        # Conservative substring comparison, including numbers and punctuation.
        if (
            key(a) in key(q)
            or key(q) in self.questions
            or not 1 <= len(a) <= 115
            or re.search(r"[\uFFFD\x00-\x08]", q + a)
            or not any(x.isalnum() for x in a)
        ):
            if agent:
                raise ValueError(f"Invalid review row: {self.file} {q}")
            return
        if not agent and (SKIP.search(q + " " + a) or len(q) > 255):
            return
        self.questions.add(key(q))
        doc = {
            "file": self.file,
            "raw_sha256": self.file[:-4],
            "page": page,
            "locator": f"page={page};{locator}",
            "kind": kind,
            "question": q,
            "answer": a,
            "origin": "agent" if agent else "rule",
            "evidence_sha256": proof(evidence),
        }
        if visual is not None:
            if not agent:
                raise ValueError("Only reviewed image questions are supported")
            doc["evidence_mode"] = "visual"
            doc["evidence_sha256"] = visual
        else:
            doc["evidence_mode"] = "text"
        (self.agent if agent else self.items).append(doc)

    def finish(self):
        # Prefer direct queries and distribute them over physical pages.
        records = self.agent[:]
        answers = {key(a["answer"]) for a in records}
        seen = {x["evidence_sha256"] for x in records}
        by_kind = Counter()
        by_page = Counter()
        caps = {"reference": 5, "masked_year": 4, "masked_reference": 6, "masked_entity": 10}

        def rank(s):
            return (
                s["kind"].startswith("masked_"),
                by_page[s["page"]],
                by_kind[s["kind"]],
                s["page"],
                s["locator"],
            )

        while len(records) < 50:
            options = [
                x
                for x in self.items
                if key(x["answer"]) not in answers
                and x["evidence_sha256"] not in seen
                and by_kind[x["kind"]] < caps.get(x["kind"], 50)
            ]
            if not options:
                break
            chosen = min(options, key=rank)
            records.append(chosen)
            answers.add(key(chosen["answer"]))
            seen.add(chosen["evidence_sha256"])
            by_page[chosen["page"]] += 1
            by_kind[chosen["kind"]] += 1
        return records


def grids(pool, path, page):
    """Read grid extents from PDF strokes, never from the cell identifier."""
    import pymupdf

    with pymupdf.open(path) as pdf:
        items = [item for d in pdf[0].get_drawings() for item in d["items"]]
        words = pdf[0].get_text("words")
    # A single page may draw cells using rectangles or four separate rules.
    # For the latter take the closest crossing edge on each side of a glyph.
    horizontal = []
    vertical = []
    for item in items:
        if item[0] == "re":
            b = item[1]
            horizontal.extend((y, b.x0, b.x1) for y in (b.y0, b.y1))
            vertical.extend((x, b.y0, b.y1) for x in (b.x0, b.x1))
        elif item[0] == "l":
            a, z = item[1:3]
            if a.x == z.x:
                vertical.append((a.x, min(a.y, z.y), max(a.y, z.y)))
            if a.y == z.y:
                horizontal.append((a.y, min(a.x, z.x), max(a.x, z.x)))
    xs = sorted({x for x, _, _ in vertical})
    ys = sorted({y for y, _, _ in horizontal})
    if len(xs) < 3 or len(ys) < 3:
        return
    occupied = {}
    cells = []
    for x0, y0, x1, y1, word, *_ in words:
        x, y = (x0 + x1) / 2, (y0 + y1) / 2
        borders = [v for v, start, end in vertical if start < y < end]
        edges = [v for v, start, end in horizontal if start < x < end]
        try:
            r1 = ys.index(max(v for v in edges if v < y)) + 1
            r2 = ys.index(min(v for v in edges if v > y))
            c1 = xs.index(max(v for v in borders if v < x)) + 1
            c2 = xs.index(min(v for v in borders if v > x))
        except ValueError:
            return
        for r in range(r1, r2 + 1):
            for c in range(c1, c2 + 1):
                if (r, c) in occupied:
                    return
                occupied[r, c] = word
        cells.append((r1, r2, c1, c2, word))
    if Counter(page.split()) != Counter(c[-1] for c in cells):
        return
    for r1, r2, c1, c2, word in cells:
        merged = (r1, c1) != (r2, c2)
        loc = f"r{r1}c{c1}:r{r2}c{c2}"
        # Anchor a relative lookup using a neighbouring cell to avoid giving
        # away a row/column-encoded identifier in the question.
        if (left := occupied.get((r2, c1 - 1))) and occupied.get((r2 - 1, c1 - 1)) != left:
            q = f"At the top edge of cell {left}, which identifier is immediately to its right?"
        elif (above := occupied.get((r1 - 1, c2))) and occupied.get((r1 - 1, c2 - 1)) != above:
            q = f"At the left edge of cell {above}, which identifier is directly below it?"
        else:
            q = f"Which identifier occupies row {r2}, column {c2} of the grid, counting spanning cells?"
        pool.add(1, loc, f"{loc} {word}", "spanning_cell" if merged else "grid_cell", q, word)


NUMERIC = re.compile(r"[-+−<>$€£~≤≥(]*\s*\d[\d,.]*[%)]?(?:\s*\([0-9–−.,% -]+\))?")
ID = re.compile(r"([A-Z][a-zA-Z -]{1,40})\s+(\d{3,10})")
NUMBERED = re.compile(
    r"(?i)((?:table|figure|fig\.|chapter|section|article|part|item|appendix|schedule|exhibit)\s+[a-z]?\d+(?:\.\d+)*[a-z]?)\b[.: —–-]*(.*)"
)
FORM = re.compile(r"(\d{1,3}[a-z]?)\s+([A-Z][^.]{4,95}?)\s*(?:\.\s*){3,}\1\s*(?:\$)?")
TWO = re.compile(r"([A-Za-z][^|]{3,90}?)\s{3,}([-+€£$]?\d[\d.,]*(?:\s*%)?(?:\s+\([\d%.,– -]+\))?)")
CODE = re.compile(r"(\d{4,12})\s{2,}([A-Z][a-zA-Z -]{3,55})\s{2,}\d[\d.,]*\s{2,}\d[\d.,]*.*")


def fields(pool, p, layout):
    lines = [(i, t.strip()) for i, t in enumerate(layout.splitlines(), 1) if t.strip()]
    if len(lines) < 2:
        return
    # Simple stacked field/value controls and chapter-scoped records.
    title = clean(lines[0][1]) if re.match(r"Chapter \d+ ", lines[0][1]) else ""
    field_rows = lines[1:] if title else lines
    if all(ID.fullmatch(t) for i, t in field_rows):
        for i, t in field_rows:
            label, value = ID.fullmatch(t).groups()
            scope = f"in {title}" if title else f"on page {p}"
            pool.add(p, f"layout_line={i}", t, "field", f"What is the value of {label} {scope}?", value)
        return
    for n, (i, t) in enumerate(lines):
        loc = f"layout_line={i}"
        if not 4 < len(t) < 320:
            continue
        if m := re.fullmatch(
            r"中華民國\s*(\d{2,3}\s*年\s*\d{1,2}\s*月\s*\d{1,2}\s*日)\s*(.{2,9}字第\s*\d{6,14}\s*號)函(訂定|修正|實施).*",
            t,
        ):
            date, number, action = m.groups()
            pool.add(p, loc, t, "reference", f"第 {p} 頁記載民國{date}的{action}函文，文號為何？", number)
            continue
        if m := re.fullmatch(
            r"(?:[（(][一二三四五六七八九十]+[）)])?([\u3400-\u9fff]{2,12})：([^：。]{3,57})。", t
        ):
            term, definition = m.groups()
            pool.add(p, loc, t, "definition", f"第 {p} 頁如何說明「{term}」？", definition)
            continue
        if m := NUMBERED.fullmatch(clean(t)):
            label, topic = m.groups()
            if not topic and n + 1 < len(lines):
                topic = clean(lines[n + 1][1])
                loc += f"-{lines[n + 1][0]}"
                t = t + " " + topic
            if (
                4 <= len(topic) <= 94
                and topic[0].isupper()
                and topic[-1] not in ",;:-"
                and not re.search(r"(?:\s|\.)\d+$", topic)
                and not NUMBERED.fullmatch(topic)
            ):
                pool.add(
                    p, loc, t, "section", f"On page {p}, what heading or caption follows {label}?", topic
                )
        elif m := FORM.fullmatch(t):
            number, subject = m.groups()
            pool.add(
                p,
                loc,
                t,
                "form",
                f"Which field is printed on line {number} of the form on page {p}?",
                subject,
            )
        elif m := CODE.fullmatch(t):
            code, subject = m.groups()
            pool.add(
                p,
                loc,
                t,
                "row_code",
                f"Which label appears beside code {code} in the table on page {p}?",
                subject,
            )
        elif m := TWO.fullmatch(t):
            label, value = m.groups()
            if (
                not re.search(r"\s{2,}|\.{2}|(?:Page|[a-z][,.])$", label)
                and len(label.strip()) >= 5
                and len(value) >= 2
                and len(label.split()) <= 10
                and label[0].isupper()
                and "." not in label
                and len(label) <= 68
            ):
                pool.add(p, loc, t, "row", f"On page {p}, what figure is printed beside “{label}”?", value)
    tabular(pool, p, lines)
    dictionaries(pool, p, lines)


def dictionaries(pool, p, lines):
    headers = {
        "field name",
        "field title",
        "name",
        "attribut",
        "champ",
        "data input",
        "key",
        "variable",
        "code",
        "field",
        "column name",
    }
    values = {
        "description",
        "field name",
        "nom",
        "data type",
        "source",
        "type",
        "format",
        "definition",
        "label",
        "example",
        "exemple",
        "meaning",
        "value",
    }
    for i, (num, t) in enumerate(lines):
        parts = re.split(r"\s{2,}", t)
        if len(parts) < 2 or key(parts[0]) not in headers:
            continue
        for line, entry in lines[i + 1 :]:
            row = re.split(r"\s{2,}", entry)
            if len(row) < 2 or not 2 <= len(row[0]) <= 70 or key(row[0]) in headers:
                break
            if len(row) > len(parts):
                break
            for k, h in enumerate(parts[1:], 1):
                if key(h) not in values or k >= len(row) or not 2 <= len(row[k]) <= 76:
                    continue
                if re.search(r"(?i) (a|is|an|of|the|and|in|or)$", row[k]):
                    continue
                q = f"Which {h.lower()} is assigned to “{row[0]}” in the {parts[0]} table on page {p}?"
                pool.add(p, f"layout_line={line};header={num};column={k + 1}", entry, "dictionary", q, row[k])


def tabular(pool, p, lines):
    """Associate columns only for runs with consistent arity and unique headers."""
    rows = [re.split(r"\s{2,}", line) for _, line in lines]

    def data(row):
        return (
            3 <= len(row) <= 16
            and 2 <= len(row[0]) <= 62
            and any(c.isalpha() for c in row[0])
            and all(NUMERIC.fullmatch(x) for x in row[1:])
        )

    for n, row in enumerate(rows):
        if n == 0 or not data(row) or data(rows[n - 1]):
            continue
        size = len(row)
        end = n + 1
        while end < len(rows) and len(rows[end]) == size and data(rows[end]):
            end += 1
        if end - n < 2:
            continue
        columns = rows[n - 1]
        if len(columns) == size:
            columns = columns[1:]
        if len(columns) != size - 1 or not all(
            1 <= len(x) <= 42 and (x[0].isalpha() or re.fullmatch(r"20\d\d", x)) for x in columns
        ):
            continue
        k = n - 1
        if len(set(columns)) < len(columns):
            if (
                n < 2
                or len(rows[n - 2]) * 2 != len(columns)
                or columns[::2] != [columns[0]] * (len(columns) // 2)
                or columns[1::2] != [columns[1]] * (len(columns) // 2)
            ):
                continue
            columns = [f"{rows[n - 2][j // 2]} / {h}" for j, h in enumerate(columns)]
            k = n - 2
        if len(set(columns)) != len(columns):
            continue
        names = Counter(r[0] for r in rows[n:end])
        for j in range(n, end):
            label = rows[j][0]
            if names[label] != 1:
                continue
            for c, (h, value) in enumerate(zip(columns, rows[j][1:], strict=True), 2):
                evidence = " ".join([lines[x][1] for x in range(k, n)] + [label, value])
                loc = f"layout_line={lines[j][0]};header={lines[k][0]}-{lines[n - 1][0]};column={c}"
                pool.add(
                    p,
                    loc,
                    evidence,
                    "table",
                    f"On page {p}, which value is listed for “{label}” under “{h}”?",
                    value,
                )


EXPANSION = re.compile(r"\b((?:[a-zA-Z][a-zA-Z-]* ){2,9})\(([A-Z]{2,8})\)")
PROPER = re.compile(r"\b(?:[A-Z][A-Za-z-]{2,}\s+(?:(?:of|the|for|and|in)\s+){0,2}){1,5}[A-Z][A-Za-z-]{2,}\b")
MEASURE = re.compile(
    r"(?<![\w/#\[\-–.,])(?:[$£€] ?)?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?"
    r"(?:[–-]\d+(?:\.\d+)?)?(?:\s*%|\s+(?:million|billion|trillion|thousand))?(?![,\.:]\d|[\w/\]–-])"
)
LINK = re.compile(
    r"(?i)\b(?:section|appendix|table|fig(?:ure)?\.?|item|article|chapter|part|schedule|exhibit|form|note|paragraph|directive|regulation)\s+[a-z]?\d+(?:\.\d+)*[a-z]?(?:\([a-z0-9]+\))*\b"
)
COUNT = re.compile(
    r"(?i)^(?:a total of |overall,? |in total,? )?([\d,]+) ((?:[\w-]+ ){0,5}(?:participants|people|patients|cases|women|men|studies|children|reports|responses|records|articles|observations|samples|students|households|staff|applications|projects|respondents|employees|customers|companies|schools|sites|visits|families|countries|persons|entries) (?:were |had |completed |participated |received |took |reported |met |responded |returned |attended |provided |answered |included ).{3,115})$"
)
FACT = re.compile(
    r"^(?:The |Our )?([A-Z]?[a-z][A-Za-z ,'\-()]{5,75}?) (is|was|were|are|totaled|totalled|reached|averaged|amounted to|increased to|decreased to|fell to|rose to|stood at) ([$€£]?\d[\d.,%-]*(?: (?:million|billion|years?|months?|weeks?|days?|hours?|minutes?|seconds?|times|times higher))?)$"
)
MONTHS = "January|February|March|April|May|June|July|August|September|October|November|December"
DATE = re.compile(r"\b(?:(?:\d{1,2} )?(?:" + MONTHS + r") (?:\d{1,2}, )?(?:19|20)\d{2})\b")
CJK = re.compile("[\u3400-\u9fff]")
CJKVALUE = re.compile(
    r"(?<![\d.])\d+(?:,\d{3})*(?:\.\d+)?\s*(?:%|％|人次|億元|萬元|元|萬|個月|小時|公里|公尺|公頃|公斤|件|次|歲|天|所|筆|份|戶|名|家|處|個|人|項|年)"
)
FORBIDDEN = re.compile(
    r"(?i)\bdoi\b|how to cite|downloaded from|last updated|peer review|scheduled for publication|\bpage \d+|\b\d+ of \d+ |et al\.|(?:[\d,.]+\s+){4,}|\d{3,}[-.]\d{3,}[-.]\d{3,}|[|•·�]|\.\s*\.\s*\."
)
CITATION = re.compile(
    r"^\s*\[?(\d{1,3})[.)\]]\s+([A-Z][^\d]{2,76}?)\.\s+([A-Z].{15,105}?)\.\s+.{1,60}?\b((?:19|20)\d{2})\b"
)
DEFINITION = re.compile(
    r"^['“\"]?([A-Z][\w ,'-]{3,60})['”\"]? (?:is defined as|refers to|stands for) (.{8,110})$",
    re.IGNORECASE,
)


def acronym(pool, p, text):
    for m in EXPANSION.finditer(text):
        words = m[1].split()
        code = m[2]
        for i in range(len(words) - 1):
            initials = "".join(
                x[0].upper() for x in words[i:] if x not in {"of", "and", "in", "for", "the", "to"}
            )
            if initials == code and words[i] not in {"of", "and", "in", "for", "the", "to"}:
                answer = " ".join(words[i:])
                if len(answer) > 6:
                    pool.add(
                        p,
                        f"body_char={m.start()}-{m.end()}",
                        m[0],
                        "abbreviation",
                        f"How is {code} expanded in the text on page {p}?",
                        answer,
                    )
                break


def masked(pool, p, loc, s):
    """Explicit extraction probes. Mask only one well-delimited, meaningful fact."""
    if CJK.search(s):
        if 14 <= len(s) <= 90:
            for m in CJKVALUE.finditer(s):
                q = s[: m.start()] + "【缺值】" + s[m.end() :]
                if not q.startswith("【缺值】") and len(m[0]) >= 2:
                    pool.add(p, loc, s, "masked_measure", f"第 {p} 頁的「{q}」所缺的數值與單位是什麼？", m[0])
                    return
        return
    if (
        not s[0].isupper()
        or len(s.split()) < 7
        or len(s.split()) > 31
        or s.count("(") != s.count(")")
        or s.count("[") != s.count("]")
        or s.count(",") > 4
        or re.search(r"(?:[A-Z]$|[A-Z][A-Z]{2,} [A-Z]{2,} [A-Z]{2,}|[.]\(|[:;] *$)", s)
        or not re.search(r"\b(?:[A-Za-zÀ-ž]{3,} ){1,}[a-zà-ž]{2,}", s)
    ):
        return
    for category, pattern in [("date", DATE), ("reference", LINK), ("measure", MEASURE), ("entity", PROPER)]:
        for m in pattern.finditer(s):
            kind = category
            a = m[0]
            if a.endswith("-") or (m.end() < len(s) and (s[m.end()].isalnum() or s[m.end()] == "(")):
                continue
            if kind == "measure":
                if len(a) < 2 or (a.isdigit() and len(a) > 6):
                    continue
                if re.fullmatch("(19|20)[0-9]{2}", a):
                    kind = "year"
                elif re.search(r"(?i)(?:line |p\s*[=<>]\s*|page |[A-Z]\.)$", s[: m.start()]):
                    continue
            elif kind == "entity" and (
                len(a) < 10
                or a.split()[0]
                in {
                    "When",
                    "What",
                    "Who",
                    "How",
                    "While",
                    "Such",
                    "These",
                    "Both",
                    "It",
                    "Use",
                    "See",
                    "With",
                    "Because",
                    "During",
                    "Where",
                    "In",
                    "At",
                    "On",
                    "By",
                    "From",
                    "To",
                    "Under",
                    "This",
                    "Other",
                    "Newly",
                    "For",
                    "And",
                    "Our",
                    "Also",
                    "As",
                    "If",
                    "An",
                    "Of",
                }
            ):
                continue
            prompt = s[: m.start()] + "[…]" + s[m.end() :]
            if len(prompt) < 39 or key(a) in key(prompt):
                continue
            label = {
                "entity": "name or term",
                "reference": "reference",
                "date": "date",
                "year": "year",
                "measure": "value",
            }[kind]
            pool.add(p, loc, s, "masked_" + kind, f"On page {p}, which {label} completes “{prompt}”?", a)
            return


def narrative(pool, p, text):
    text = clean(text)
    if not text:
        return
    acronym(pool, p, text)
    for m in re.finditer(r"[^。！？.!?]+(?:[.](?=[^ .])[^。！？.!?]*)*[。！？.!?]", text):
        s = m[0].strip()[:-1].strip()
        if not (14 <= len(s) <= 186) or FORBIDDEN.search(s) or SKIP.search(s):
            continue
        if not (CJK.search(s) or len(s.split()) >= 5):
            continue
        if re.search(r" [A-Z]$", s):
            continue
        loc = f"body_char={m.start()}-{m.end()}"
        if mt := COUNT.fullmatch(s):
            a, topic = mt.groups()
            if re.search(r"\band \d|\d+%|^Countries", topic):
                continue
            pool.add(p, loc, s, "count", f"According to page {p}, how many {topic}?", a)
        elif mt := FACT.fullmatch(s):
            topic, verb, a = mt.groups()
            if "," in topic or topic.startswith(("After ", "Before ", "In ", "And ", "During ")):
                continue
            if verb in ("was", "is", "are", "were"):
                pool.add(p, loc, s, "fact", f"According to page {p}, what {verb} the {topic}?", a)
            else:
                pool.add(p, loc, s, "fact", f"Which value is reported for “{topic}” on page {p}?", a)
        elif mt := DEFINITION.fullmatch(s):
            topic, a = mt.groups()
            if (
                re.search(r"[a-z][A-Z]|\b(the|a|an)$", topic)
                or len(topic.split()) > 5
                or re.search(r"(?i)and |discussion|findings|results|^[A-Z].* [A-Z].* [A-Z].* [A-Z]", topic)
            ):
                continue
            pool.add(p, loc, s, "definition", f"What does “{topic}” mean in the definition on page {p}?", a)
        else:
            masked(pool, p, loc, s)


def bibliography(pool, p, body):
    for i, line in enumerate(body.splitlines(), 1):
        m = CITATION.match(line[:350])
        if not m:
            continue
        ref, _authors, title, year = m.groups()
        if (
            not SKIP.search(line)
            and len(title.split()) >= 4
            and title.count(",") <= 1
            and not re.search(r"[?!]|\bet al\b", title)
        ):
            pool.add(
                p,
                f"body_line={i}",
                line,
                "reference",
                f"Which publication year appears in reference {ref} for “{title}”?",
                year,
            )


def hierarchical(pool, path, page):
    """Resolve two-tier physical headers and inherited row groups on short reports."""
    import pymupdf

    with pymupdf.open(path) as doc:
        tables = [t.extract() for t in doc[0].find_tables(strategy="lines_strict").tables]
    for number, rows in enumerate(tables, 1):
        if len(rows) < 4 or not (6 <= len(rows[0]) <= 20) or any(len(r) != len(rows[0]) for r in rows):
            continue
        top, second = rows[:2]
        if not top[0] or top[1] or any(second[:2]) or not second[2]:
            continue
        labels = []
        parent = None
        for group, field in zip(top[2:], second[2:], strict=True):
            parent = group or parent
            labels.append((parent, field or ""))
        if not all(group for group, _ in labels) or len(set(labels)) != len(labels):
            continue
        branch = None
        for j, row in enumerate(rows[2:], 3):
            branch = row[0] or branch
            if not branch or not row[1]:
                continue
            for k, ((group, field), v) in enumerate(zip(labels, row[2:], strict=True), 3):
                if (
                    not v
                    or not NUMERIC.fullmatch(v)
                    or not all(s in page for s in [v, branch, row[1], group, field])
                ):
                    continue
                q = f"What is the {field.lower()} shown under {group} for {row[1]} in {branch}?"
                loc = f"grid={number};row={j};column={k}"
                pool.add(1, loc, " ".join((branch, row[1], group, field, v)), "table", q, v)


def build(job):
    path, cache, agent = job
    file = path.name
    layout, body = json.loads(zlib.decompress((cache / (file + ".z")).read_bytes()))
    pool = Pool(file)
    visual = {}
    for r in agent:
        p = int(r["page"])
        if "region" in r:
            if p not in visual:
                with subprocess.Popen(
                    ["pdftoppm", "-singlefile", "-f", str(p), "-scale-to", "900", str(path)],
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                ) as cmd:
                    pixels, _ = cmd.communicate(timeout=45)
                    if cmd.returncode != 0 or not pixels.startswith(b"P6"):
                        raise ValueError(f"Cannot verify page image: {file} {p}")
                    visual[p] = sha256(pixels).hexdigest()
            pool.add(
                p,
                f"region={r['region']}",
                "",
                "visual",
                r["question"],
                r["answer"],
                agent=True,
                visual=visual[p],
            )
            continue
        i = int(r["line"])
        line = layout[p - 1].splitlines()[i - 1]
        pool.add(p, f"layout_line={i}", line, r["kind"], r["question"], r["answer"], agent=True)
    if (
        len(layout) == 1
        and len(layout[0].split()) >= 4
        and all(re.fullmatch(r"[A-Z]\d{4,8}", v) for v in layout[0].split())
    ):
        grids(pool, path, layout[0])
    else:
        for i, (page, prose) in enumerate(zip(layout, body, strict=True), 1):
            if len(pool.items) > 420 and i < len(layout) - 2:
                continue
            fields(pool, i, page)
            bibliography(pool, i, prose)
            narrative(pool, i, prose)
    if (
        len(layout) == 1
        and len(layout[0]) <= 6000
        and re.search(r"\b([A-Za-z]{2,})\s+([A-Za-z]{2,})\s+\1\s+\2\b", layout[0][:400])
    ):
        hierarchical(pool, path, layout[0])
    records = pool.finish()
    if len(records) < 30:
        if __package__:
            from .pdf_scholar import extras
        else:
            from pdf_scholar import extras
        extras(pool, layout, body, clean)
        records = pool.finish()
    layouts = [clean(page) for page in layout]
    bodies = [clean(page) for page in body]
    if len(records) > 50 or any(
        r["answer"] not in layouts[r["page"] - 1] and r["answer"] not in bodies[r["page"] - 1]
        for r in records
        if r["evidence_mode"] == "text"
    ):
        raise ValueError(f"Unverified source text or oversized set: {file}")
    return file, len(layout), records


def write(root, cache, output, jobs, coverage):
    agent = defaultdict(list)
    for ledger_name in ["pdf_review.tsv", "pdf_visual.tsv"]:
        with Path(__file__).with_name(ledger_name).open(encoding="utf-8") as f:
            for row in csv.DictReader(f, delimiter="\t"):
                agent[row["file"]].append(row)
    names = files(root)
    tasks = [(root / "files" / n, cache, agent.get(n, ())) for n in names]
    output.parent.mkdir(parents=True, exist_ok=True)
    coverage.parent.mkdir(parents=True, exist_ok=True)
    counts = Counter()
    with (
        ProcessPoolExecutor(jobs) as executor,
        output.open("wb") as backing,
        gzip.GzipFile(filename="", mode="wb", fileobj=backing, mtime=0) as out,
        coverage.open("w", encoding="utf-8") as ledger,
    ):
        w = csv.writer(ledger, lineterminator="\n")
        w.writerow(["file", "pages", "agent", "rule_direct", "rule_masked", "total"])
        for i, (name, pages, records) in enumerate(executor.map(build, tasks, chunksize=2)):
            if i % 100 == 0:
                print(i, name[:8], len(records), flush=True)
            manual = sum(r["origin"] == "agent" for r in records)
            masked_n = sum(r["kind"].startswith("masked_") for r in records)
            w.writerow([name, pages, manual, len(records) - manual - masked_n, masked_n, len(records)])
            for r in records:
                counts[r["kind"]] += 1
                out.write((json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n").encode())
    print(counts)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path, help="Directory containing manifest.jsonl and files/")
    cli.add_argument("output", type=Path)
    cli.add_argument("--coverage", required=True, type=Path)
    cli.add_argument("--jobs", type=int, default=3)
    args = cli.parse_args()
    with TemporaryDirectory() as temporary:
        directory = Path(temporary)
        extract_all(args.root, directory, args.jobs)
        write(args.root, directory, args.output, args.jobs, args.coverage)
