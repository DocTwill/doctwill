"""Extra direct lookups from the printed article, where a short PDF has sparse evidence."""

from __future__ import annotations

import re
from collections import Counter

ENTRY = re.compile(r"^\s*(?:\[(\d{1,3})\]|(\d{1,3})[.)])\s+(\S.+)$")
DOI = re.compile(r"(?<![\w.])10\.\d{4,9}/[a-zA-Z0-9._;()/-]+")
YEAR = re.compile(r"\b(?:19|20)\d{2}\b")
START = re.compile(r"(?i)^references\b|^bibliography\b|^works cited\b|^literature cited\b")
DATE = re.compile(
    r"(?i)\b(Received|Revised|Accepted|Published(?: online)?|Available online|Submitted|Review began|Review ended|First published):?\s+((?:\d{1,2}[/.-]\d{1,2}[/.-](?:19|20)\d\d)|(?:(?:\d{1,2} )?(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*[.,]? (?:\d{1,2},? )?(?:19|20)\d\d))"
)
AUTHOR = re.compile(
    r"^(?:[A-Z]\.\s*){0,4}((?:(?:de|De|van|Van|von|Le|el|Di|La|Al|Da) )?"
    r"[A-ZÀ-Þ][^\W\d_]{1,26}(?:[-’'][^\W\d_]+)?)"
    r"(?=,? [A-Z]{1,6}[.,;: ]|, [A-Z][a-z]{1,20}[,. ]|,| [A-Z][a-z-]{2,20} [A-Z][.:])"
)
CAPTION = re.compile(
    r"^(Figure|Fig\.|Table|Scheme)\s+([A-Za-z]?\d{1,2}[A-Za-z]?|[IVX]{1,5})[.:\s|–—-]+\s*([A-Z][^|]{6,104})$",
    re.IGNORECASE,
)
ELIDE = re.compile(
    r"\b(?:Page|Department|Table|Chapter|See|Section|Figure|Appendix|For|Use|Cureus|Frontiers|Copyright|University|The|From|Guidelines|This|Data|National|World|Supplementary|Author|Fig|Abstract)\b"
)


def article_pages(layout, clean):
    first = clean(layout[0])[:3500]
    return bool(
        DOI.search(first)
        or re.search(r"(?i)\b(?:doi|abstract|keywords|publication history|research article)\b", first)
    )


def citations(pool, page, source, clean, *, body=False, used=None):
    """Require numbered entries and publication syntax. Never synthesize ordinals."""
    rows = source.splitlines()
    if used is None:
        used = set()
    items = []
    for i, t in enumerate(rows):
        m = ENTRY.match(t)
        if body and not m:
            m = re.fullmatch(r"(\d{1,3})()\s+([A-Z].{10,})", t)
        if m:
            items.append((i, int(m[1] or m[2]), m[3]))
    numbers = {n for _, n, _ in items}
    if len(items) < 2 or not any(n + 1 in numbers for _, n, _ in items):
        return
    frequency = Counter(n for _, n, _ in items)
    for j, (start, n, heading) in enumerate(items):
        if frequency[n] != 1 or n == 0 or n in used:
            continue
        end = items[j + 1][0] if j + 1 < len(items) else len(rows)
        group = [heading]
        for t in rows[start + 1 : end]:
            if not t.strip() or len(group) >= 9 or re.search(r"\S {7,}\S", t):
                break
            group.append(t)
        text = clean(" ".join(group))
        author = AUTHOR.match(text)
        if not author or ELIDE.search(author[1]) or len(text) > 730:
            continue
        years = YEAR.findall(text)
        if not years:
            continue
        if not re.search(
            r"(?i)(?:10\.\d{4,}/|\bdoi\b|\b(?:PMID|PubMed|CrossRef)\b|\((?:19|20)\d\d\)|(?:19|20)\d\d[),;:. ]+(?:\d+[(:,;]|\d+[–-]\d+)|\d+:\s*\d+[-–]\d+)",
            text,
        ):
            continue
        used.add(n)
        mode = "body" if body else "layout"
        locus = f"{mode}_line={start + 1}-{start + len(group)};reference={n}"
        doi = DOI.search(text)
        if doi:
            token = doi[0].rstrip(".;")
            # Reject DOI prefixes truncated at line-wrap boundaries.
            if (
                len(token) >= 15
                and token[-1].isalnum()
                and doi.end() >= len(text) - 1
                and not doi[0].endswith(("-", "/"))
                and token in source
            ):
                pool.add(
                    page,
                    locus,
                    text,
                    "citation_doi",
                    f"On page {page}, which DOI accompanies reference {n} beginning with {author[1]}?",
                    token,
                )
                continue
        if len(author[1]) < 3:
            continue
        pool.add(
            page,
            locus,
            text,
            "citation_author",
            f"On page {page}, which surname is listed first in reference {n}?",
            author[1],
        )


def extras(pool, layout, body, clean):
    if not layout or not (article_pages(layout, clean) or re.search(r"(?im)^references\s*$", body[-1])):
        return
    first = layout[0]
    contributors(pool, body[0], clean)
    for line, t in enumerate(first.splitlines(), 1):
        for m in DATE.finditer(clean(t)):
            label, day = m.groups()
            if label.lower().startswith("review"):
                q = f"The first page gives which date for “{label}”?"
            else:
                q = f"Which date does the article history list for “{label}”?"
            pool.add(1, f"layout_line={line}", t, "article_date", q, day)
    ids = {m[0].rstrip(".;") for m in DOI.finditer(first)}
    if len(ids) == 1:
        ident = ids.pop()
        if len(ident) > 14 and ident[-1].isalnum():
            pool.add(
                1,
                "title_page",
                first,
                "article_doi",
                "Which DOI appears on the title page of this article?",
                ident,
            )
    for p, source in enumerate(layout, 1):
        lines = source.splitlines()
        for i, t in enumerate(lines, 1):
            if re.search(r"\S {5,}\S", t.strip()):
                continue
            m = CAPTION.match(clean(t))
            if not m:
                continue
            label, number, topic = m.groups()
            if not (topic[:1].isupper() and len(topic.split()) >= 4 and topic.endswith(".")):
                continue
            if re.search(
                r"(?i)^(?:show|illustrate|list|present|summari|display|describ|represent|continue|compares)",
                topic,
            ):
                continue
            pool.add(
                p,
                f"layout_line={i}",
                t,
                "caption_topic",
                f"On page {p}, what is the caption of {label} {number}?",
                topic[:-1],
            )
        if p >= max(1, len(layout) // 2) or any(START.match(t.strip()) for t in lines):
            used = set()
            citations(pool, p, body[p - 1], clean, body=True, used=used)
            citations(pool, p, source, clean, used=used)


PERSON = re.compile(r"([A-ZÀ-Þ][a-zA-ZÀ-ž’'-]+(?: [A-ZÀ-Þ](?:[a-zA-ZÀ-ž’'-]+|[.])?){1,4}),?")
ORGANIZATION = re.compile(
    r"(?i)university|hospital|institute|ministry|foundation|college|department|service|school|centre|center|clinic"
)


def contributors(pool, first, clean):
    """Use named editorial roles and affiliations. No contact details."""
    role = ""
    lines = first.splitlines()
    for i, t in enumerate(lines):
        t = clean(t)
        if not t:
            continue
        if t in {"EDITED BY", "REVIEWED BY", "*CORRESPONDENCE", "CORRESPONDENCE"}:
            role = t
            continue
        if t.isupper():
            role = ""
        if m := re.fullmatch(r"TYPE ([A-Z][A-Za-z ]{3,55})", t):
            pool.add(
                1,
                f"body_line={i + 1}",
                t,
                "article_type",
                "What article type is explicitly printed on the title page?",
                m[1],
            )
        if not role:
            continue
        if not (name := PERSON.fullmatch(t)) or ORGANIZATION.search(t):
            continue
        if "CORRESPONDENCE" in role:
            if i + 1 < len(lines) and "@" in lines[i + 1]:
                pool.add(
                    1,
                    f"body_line={i + 1}",
                    t,
                    "correspondence",
                    "Who is listed first under correspondence on the title page?",
                    name[1],
                )
                role = ""
            continue
        if not t.endswith(",") or i + 1 >= len(lines):
            continue
        detail = clean(lines[i + 1])
        if not ORGANIZATION.search(detail):
            continue
        if "," not in detail and i + 2 < len(lines) and not lines[i + 2].isupper():
            detail = clean(detail + " " + lines[i + 2])
        if "," not in detail or not detail[-1].isalpha() or len(detail) > 110:
            continue
        job = "editor" if role == "EDITED BY" else "reviewer"
        pool.add(
            1,
            f"body_line={i + 1}",
            t,
            f"article_{job}",
            f"Which {job} on the title page is affiliated with {detail}?",
            name[1],
        )
