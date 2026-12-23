"""The shortcuts of the passage graph find what the plain reading of each rule finds."""

import itertools
import random
import re
from statistics import median

from doctwill import _contents, _index, _join, _row_units, ingest, ingestion, structure
from doctwill._title import title
from doctwill.layout import _NUMERIC_FIELD, DocumentGraph, _field_runs


def _fields(blocks):
    """Three or more fields with different names in a run of one place."""
    found, runs, before = set(), [[]], None
    for i, kind, _, source, text in blocks:
        place = [source.get(k) for k in ("sheet", "page", "slide", "layout", "table_index")]
        pair = _NUMERIC_FIELD.fullmatch(text.strip()) if kind == "text" else None
        if place != before or not pair:
            runs.append([])
        if pair:
            runs[-1].append((i, pair[1].casefold()))
        before = place
    for members in runs:
        if len({name for _, name in members}) >= 3:
            found.update(i for i, _ in members)
    return found


def test_runs_of_fields_are_found_by_their_last_character():
    rng = random.Random(3)
    texts = [
        "Flow rate 12",
        " level 3, ",
        "Pressure -4.5%",
        "Head +1,200.50",
        "Total ٣",
        "Pump",
        "",
        "7",
        "a 1 2",
    ]
    texts += [
        "Flow\n5",
        "Flow 5 bar",
        "x_1 2",
        "Speed 3.",
        "Speed 3²",
        "FLOW RATE 9\n",
        "Depth 1.2.3",
        "Größe 4",
    ]
    held = 0
    for _ in range(3000):
        blocks = [
            (
                i,
                rng.choice(["text"] * 9 + ["heading"]),
                1,
                {"page": rng.choice((1, 1, 1, 1, 2))},
                rng.choice(texts),
            )
            for i in range(rng.randrange(14))
        ]
        found = _field_runs(blocks)
        assert found == _fields(blocks), blocks
        held += bool(found)
    assert held > 500


def _headings(graph):
    """What `_candidates` says of itself, every question asked of every block."""
    body = [b for b in graph.blocks if b.kind in structure._TEXT]
    heights = [structure._height(b) for b in body if len(b.text) > 45 and b.source.get("bbox_pt")]
    usual = median(heights) if heights else 0
    found = []
    for i, b in enumerate(graph.blocks):
        text = " ".join(re.sub(r"(?:\*\*|__|^#{1,6}\s+)", "", b.text).split())
        level = structure._numbering(text)
        capitals = text.isupper() and sum(c.isalpha() for c in text) >= 5
        large = usual > 0 and structure._height(b) >= usual * 1.25 and "\n" not in b.text
        bold = b.text.strip().startswith("**") and b.text.strip().endswith("**")
        if (
            b in body
            and b.text
            and len(b.text) <= 192
            and 2 <= len(text) <= 150
            and any(c.isalpha() for c in text)
            and "|" not in text
            and not re.search(r"\.{3,}|…{2,}|(?:\d[,\d]*\s+){3}", text)
            and (level or bold or capitals or large or b.kind == "heading")
            and (level or (len(text) <= 112 and text[-1] not in ".,。；;" and len(text.split()) <= 14))
        ):
            found.append((b.id, i, text, level or (2 if large or capitals else 3)))
    return found


def test_headings_are_found_whatever_is_asked_first():
    rng = random.Random(5)
    words = [
        "Pump",
        "VALVE",
        "1.2",
        "Section 4",
        "**",
        "__",
        "#",
        "## ",
        "|",
        "...",
        "…",
        "12 13 14 ",
        "第三章",
        "x.",
    ]
    words += [" ", "\n", "Chapter IV", "maintenance of the pumps", "ALARMS", ";", "3,000", "§ 2", "é"]
    held = 0
    for _ in range(1500):
        graph = DocumentGraph("a.pdf", "d")
        for _ in range(rng.randrange(1, 9)):
            text = "".join(rng.choices(words, k=rng.randrange(1, 9)))
            kind = rng.choice(["text", "text", "text", "heading", "table"])
            size = rng.choice((8, 8, 8, 12))
            graph.add(kind, text, {"page": 1, **({"bbox_pt": [0, 0, 9, size]} if rng.random() < 0.8 else {})})
        found = [(r["id"], r["position"], r["title"], r["level"]) for r in structure._candidates(graph)]
        repeated = {t for t in (r[2].casefold() for r in _headings(graph))}
        many = {t for t in repeated if sum(r[2].casefold() == t for r in _headings(graph)) > 3}
        native = {b.id for b in graph.blocks if b.kind == "heading"}
        assert found == [r for r in _headings(graph) if r[0] in native or r[2].casefold() not in many]
        held += bool(found)
    assert held > 500


def test_the_first_characters_tell_which_texts_have_no_number():
    def plain(text):
        if structure._SCOPE.match(text):
            return 1
        if structure._SUB.match(text):
            return 2
        found = structure._NUM.match(text)
        return min(6, 1 + found[1].count(".")) if found else None

    # Without regard to case, i and s also match a letter outside ASCII, and a digit can be of any script.
    names = ["chapter", "part", "appendix", "annex", "book", "volume"]
    names += ["section", "article", "claim", "note", "item"]
    names += [name.upper() for name in names] + [
        "\u017fection",
        "\u0131tem",
        "\u0130tem",
        "\uff30art",
        "Tank",
    ]
    texts = [f"{name} {number}" for name in names for number in ("4", "IV", "B", "\u0664", "")]
    texts += [
        "§ 2",
        "§§2",
        "第三章",
        "第3條",
        "壹、",
        "三、",
        "1.2 x",
        "\u0661.\u0662 x",
        "\uff11.\uff12 x",
        "1.2",
        "12",
    ]
    texts += [mark + text for mark in ("", " ", "(", "-", "x") for text in texts]
    texts += ["", *map(chr, range(0x250)), *(chr(n) + "ection 4" for n in range(0x250))]
    texts += ["s" + chr(n) + "ction 4" for n in range(0x250)]
    assert [structure._numbering(text) for text in texts] == [plain(text) for text in texts]
    assert sum(structure._numbering(text) is not None for text in texts) > 100


def test_a_line_that_goes_on_joins_its_passage_as_any_other_block():
    rng = random.Random(7)
    texts = [
        "Pump",
        "",
        "The valve opens at 4 bar.\nIt closes at 2.",
        "Größe",
        "|a|b|\n|---|---|\n|1|2|",
        "x" * 90,
    ]
    kinds = ["text"] * 20 + ["heading", "table", "header", "note", "code", "image", "sheet"]
    places = [{"page": 1}] * 12 + [{"page_hint": 1}, {"page": 2}, {"slide": 1}, {"layer": "A"}]
    together = 0
    for _ in range(1500):
        rows = [
            (rng.choice(kinds), rng.choice(texts), rng.choice(places), rng.randrange(20))
            for _ in range(rng.randrange(2, 16))
        ]
        room = rng.choice((30, 60, 120, 400))

        def passages(plain, rows=rows, room=room):
            graph, parent = DocumentGraph("a.docx", "d"), None
            for kind, text, place, chance in rows:
                source = {"type": "sheet", "sheet": "S", **place}
                named = plain if kind == "text" else kind
                node = graph.add(named, text, source, parent, **({"level": 2} if chance == 0 else {}))
                if kind == "heading":
                    parent = node
                elif chance == 1:
                    graph.link(node, "caption", graph.blocks[len(graph.blocks) // 2].id)
            return [
                (c.text, c.block_ids, c.sources, c.parent, c.index) for c in graph.chunks(room, measure=len)
            ]

        # No rule names the second kind, so each question is asked of such a block.
        found = passages("text")
        assert found == passages("normal") == passages("paragraph"), rows
        together += any(len(ids) > 2 for _, ids, *_ in found)
    assert together > 300


def test_the_heading_path_of_a_section_is_measured_once():
    graph = DocumentGraph("a.docx", "d")
    parent = None
    for name in ("Pumps of the river station", "Maintenance"):
        parent = graph.add("heading", name, {"page": 1}, parent)
    for n in range(300):
        graph.add("text", f"Step {n} of the yearly check of the pumps.", {"page": 1}, parent)
    asked = []
    chunks = graph.chunks(max_size=400, measure=lambda text: asked.append(text) or len(text))
    path = "Pumps of the river station › Maintenance"
    assert all(c.text.startswith(path + "\n") for c in chunks) and len(chunks) > 20
    assert asked.count(path + "\n") == 1


def test_the_lines_of_a_document_are_listed_when_somebody_asks():
    texts = ("The report names every pump of the plant and says", "when it was looked at.", "PUMPS", "Ann")
    asked = []

    def blocks():
        asked.append(True)
        for number, text in enumerate(texts, 1):
            yield "text", {"type": "lines", "first": number, "last": number}, text

    lines = structure.Lines(blocks())
    assert not asked
    told = [lines.joined(at) for at in (1, 0, 2, 3)]
    assert asked == [True]
    whole = structure.Lines(list(blocks()))
    assert told == [whole.joined(at) for at in (1, 0, 2, 3)] and True in told


def test_links_are_looked_for_only_where_one_can_be_left():
    def plain(text):
        lines, code = text.split("\n"), False
        for i, line in enumerate(lines):
            if _index._FENCE.match(line):
                code = not code
            elif not code:
                line = _index._LINK.sub(_index._label, _index._LINK.sub(_index._label, line))
                lines[i] = _index._AFTER.sub(
                    lambda target: _index._title("", target[2]) + _index._apart(target), line
                )
        return "\n".join(lines)

    parts = ["[", "]", "(", ")", "](", "![", "a b", "https://a.b/c", "/x", ' "T"', " ", "\n", "\n```\n", "|"]
    parts += ["[a](/b)", '[![p](/q "P")](https://r.s)', "[[1]](/c)", "[](mailto:a@b.c)", "[x](y)"]
    draw = random.Random(11)
    texts = ["".join(draw.choices(parts, k=draw.randint(1, 12))) for _ in range(6000)]
    left = [_index.unlinked(text) for text in texts]
    assert left == [plain(text) for text in texts]
    assert _index.unlinked('[![p](/q "Q")](https://r.s) [[1]](/c)') == 'p "Q" [[1]]'
    assert sum(a != b for a, b in zip(texts, left, strict=True)) > 1000


def test_running_heads_are_looked_for_from_the_third_page_on(monkeypatch):
    def document(pages):
        graph = DocumentGraph("a.pdf", "d")
        for page in range(1, pages + 1):
            for text in (f"**Annual report**  {page} of 9", f"Body {page * 7}", "Foot"):
                graph.add("text", text, {"page": page})
        return graph

    assert structure._furniture(document(3)) == {("Annual report ", " of ", ""), ("Foot",)}
    cleaned, clean = [], structure._clean
    monkeypatch.setattr(structure, "_clean", lambda text: cleaned.append(text) or clean(text))
    assert structure._furniture(document(2)) == set() and not cleaned
    # One look at a text gives its words and its numbers, and a text between two others needs none.
    assert structure._furniture(document(4)) and len(cleaned) == 8


def test_a_document_of_one_passage_is_not_joined_and_its_only_table_is_not_compared(tmp_path, monkeypatch):
    """Most small files. What is left out for them says the same in full."""
    page = "<h1>Pumps</h1><p>Two of them run.</p><table><tr><th>Name<th>Flow<tr><td>P1<td>4<tr><td>P2<td>5</table>"
    path = tmp_path / "a.html"
    join, separate = _join.join, _row_units.separate_tables
    # Tables that are too long to be compared.
    long = [{"kind": "table", "text": "x" * (_row_units._SHORT + 1)}] * 2

    class Two(list):
        def __len__(self):
            return max(2, super().__len__())

    def passages():
        [item] = ingest(path)
        return [(p["text"], p.get("index_text"), p["document"], p["evidence"], p.units) for p in item.chunks]

    for text in (page, "<p>Pumps</p>", "<h1>Pumps</h1>" + "<p>word and word</p>" * 3000, page * 3):
        path.write_text(text)
        short = passages()
        with monkeypatch.context() as patch:
            patch.setattr(_join, "join", lambda graph, chunks, *more: join(graph, Two(chunks), *more))
            patch.setattr(ingestion, "separate_tables", lambda packets: separate([*packets, *long]))
            assert passages() == short
        assert (len(short) > 1) is (len(text) > 1000 or text == page * 3)
        assert short[0][0].startswith("# Pumps") is text.startswith("<h1>")


def test_one_look_at_the_metadata_is_enough_for_a_document(tmp_path, monkeypatch):
    path, looks = tmp_path / "a.html", []
    path.write_text("<title>Pumps</title><h1>Pumps</h1><p>Two of them run.</p>")
    monkeypatch.setattr(ingestion, "title", lambda *given: looks.append(given[2]) or title(*given))
    [item] = ingest(path)
    assert [p["document"]["title"] for p in item.chunks] == ["Pumps"]
    assert [meta["format"] for meta in looks] == ["html"]


def test_running_heads_are_those_of_a_look_at_all_texts():
    def plain(graph):
        pages, seen, out = {}, {}, set()
        for b in graph.blocks:
            pages.setdefault(b.source["page"], []).append(b.text)
        for page, texts in pages.items():
            lettered = [i for i, text in enumerate(texts) if any(c.isalpha() for c in text)]
            for i, text in enumerate(texts):
                if len(text) > 200:
                    continue
                above, below = bool(lettered) and lettered[0] < i, bool(lettered) and lettered[-1] > i
                place = "head" if below and not above else "foot" if above and not below else ""
                parts = re.split(r"(\d+)", structure._clean(text))
                numbers = [int(n) for n in parts[1::2]]
                seen.setdefault(tuple(parts[::2]), {}).setdefault(page, (numbers, place))
        for shape, found in seen.items():
            rows = sorted(found.items())
            steps = [b[0] - a[0] for a, b in itertools.pairwise(rows)]
            if len(rows) < 3 or 2 * sum(step <= 2 for step in steps) < len(steps):
                continue
            numbers = [n for _, (n, _) in rows]
            varying = [i for i in range(len(numbers[0])) if len({n[i] for n in numbers}) > 1]
            if len(varying) > 1 or varying and len({n[varying[0]] - page for page, (n, _) in rows}) > 1:
                continue
            counted = varying and set(steps) == {1} and len(numbers[0]) == 1
            framing = {"foot"} if counted else {"head", "foot"}
            if 4 * sum(place in framing for _, (_, place) in rows) >= 3 * len(rows):
                out.add(shape)
        return out

    draw, found = random.Random(5), 0
    texts = [
        "Annual report",
        "**Annual report**",
        "# Annual report",
        " Annual report",
        "Page {p}",
        "{p}",
        "٣",
    ]
    texts += ["{p} of 9", "Part {n}", "Body {n} text", "__A__ {p}", "–", "{p} – {p}", "Foot", "7"]
    texts.append("Body " * 50)
    for _ in range(3000):
        graph, usual = DocumentGraph("a.pdf", "d"), draw.sample(texts, 3)
        for page in range(1, draw.randint(3, 7)):
            page *= draw.choice((1, 1, 1, 2))
            for _ in range(draw.randint(0, 5)):
                text = draw.choice(usual if draw.random() < 0.7 else texts)
                graph.add("text", text.format(p=page, n=draw.randint(1, 9)), {"page": page})
        expected = plain(graph)
        assert structure._furniture(graph) == expected
        found += len(expected)
    assert found > 300


def test_a_passage_is_asked_only_for_lines_with_the_sign_of_a_heading():
    class Headings(set):
        asked = 0

        def __contains__(self, line):
            self.asked += 1
            return super().__contains__(line)

    draw, changed = random.Random(6), 0
    own = ["# One", "## Two words", "### Three  "]
    lines = [*own, "# 3 of 4", "#5", "plain", "", "a # b", " # One", "## Two words\r"]
    for _ in range(4000):
        text = "\n".join(draw.choices(lines, k=draw.randrange(9)))
        known = draw.sample(own, draw.randrange(4))
        plain = "\n".join(_index.heading_text(x) if x in known else x for x in text.split("\n"))
        headings = Headings(known)
        assert _index.unsigned(text, headings) == plain
        assert headings.asked <= 1 + text.count("\n#")
        changed += plain != text
    assert changed > 1000


def test_only_a_line_with_a_digit_at_its_end_is_read_for_an_index(monkeypatch):
    read, word = [], _contents._word
    monkeypatch.setattr(_contents, "_word", lambda text: read.append(text) or word(text))
    graph = DocumentGraph("a.docx", "d")
    for n in range(40):
        graph.add("text", f"In {n} cases it stands beside the name (see there).", {})
    assert not _contents.listed(graph.blocks) and not read
    graph.add("text", "It stands there (see 12).", {})
    assert not _contents.listed(graph.blocks) and len(read) == 1

    class Line:
        text = "Pumps, 12"

    # Contents have more lines: nothing else is asked about these.
    assert not _contents.listed([Line(), Line()])
