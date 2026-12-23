"""Formulas of a PDF as LaTeX, for those who ask for it with math="latex".

The reader takes the page as it does without formulas. Then it looks up the signs of each formula in the
finished text and writes only them again. So the words, the headings and the tables stay the same, and a
sign that the page hides stays hidden.
"""

import json
import re
import time

import doctwill
import pytest
from made_formulas import LEFT, WIDE, Sheet, pdf

LINES = (
    "Let $x_i^2 = a + b$ be a sum of two terms that we look at in this part of the text, which goes on for a",
    "while, and take the ring with $\\alpha \\in A$ and $\\beta \\leq \\gamma_{n+1}$ as before. Here $f(x) = \\sin x$ is a function",
    "of one variable, and $\\frac{a}{b} \\geq \\sqrt{x + 1}$ holds for all of these cases that we know of at this time. The",
)
BEHIND = (
    "last of them is the one that we need. The first of the two is the sum of all that has been found so far in",
    "this text, and nothing else is said about the other one in what comes after the end of this short section.",
)
INLINE = (
    "x_i^2 = a + b",
    "\\alpha \\in A",
    "\\beta \\leq \\gamma_{n+1}",
    "f(x) = \\sin x",
    "\\frac{a}{b} \\geq \\sqrt{x+1}",
)
SUM = "S_n = \\sum_{i=1}^{n} \\frac{x_i}{y_i + 1} - \\hat{x}"
SUM_TEXT = "S_n = \\sum_{i=1}^n\\frac{x_i}{y_i+1} - \\hat{x}"


def page(display=SUM, number="1", lines=LINES, behind=BEHIND):
    sheet = Sheet()
    for at, line in enumerate(lines):
        sheet.lines(700 - 16 * at, line)
    if display:
        sheet.display(620, display, number)
    return sheet.lines(580, *behind)


def load(tmp_path, *sheets, math="latex", **options):
    return doctwill.load(pdf(tmp_path / "math.pdf", *sheets), math=math, **options)


def words(text):
    """The words of a text without formulas and marks."""
    text = re.sub(r"\$\$?.*?\$\$?", " ", text, flags=re.DOTALL)
    return re.findall(r"[A-Za-z]{2,}", re.sub(r"</?\w+>", "", text))


def texts(doc):
    raw = doc.content.encode()
    return [raw[block["start"] : block["end"]].decode() for block in doc.blocks]


def test_formulas_come_as_latex_where_the_reader_is_sure(tmp_path):
    doc = load(tmp_path, page())
    for formula in INLINE:
        assert f"${formula}$" in doc.content
    assert f"$${SUM_TEXT} \\tag{{1}}$$" in texts(doc)
    assert doc.metadata["math"] == {"latex": 6, "text": 0}
    # What stands between the formulas is the text of the page.
    plain = " ".join(re.sub(r"\$.*?\$", "", line) for line in LINES)
    assert words(doc.content)[: len(words(plain))] == words(plain)


@pytest.mark.parametrize(
    ("tex", "wanted"),
    [
        (r"a^{b^c} + x_{n_1}", r"a^{b^c} + x_{n_1}"),
        (r"\sqrt{a^2 + b^2} \geq a", r"\sqrt{a^2+b^2} \geq a"),
        (r"f^{'}(x) = 2 x + 1", r"f'(x) = 2x + 1"),
        (r"\hat{x} \in [0, 1]", r"\hat{x} \in [0, 1]"),
        # Markdown has a meaning of its own for a backslash before a sign.
        (r"A = \{ x, y \}", r"A = \lbrace x, y\rbrace"),
        (r"x := - y", r"x := -y"),
        (
            r"\alpha - \beta \cdot \gamma \rightarrow \infty",
            r"\alpha - \beta \cdot \gamma \rightarrow \infty",
        ),
        (r"\log n < \max S_n", r"\log n < \max S_n"),
        (r"\sum_i x_i = 1", r"\sum_ix_i = 1"),
    ],
)
def test_the_parts_of_a_formula_find_their_places(tmp_path, tex, wanted):
    line = f"Among the numbers that we have here the ones with ${tex}$ are left, and all of them are used in"
    doc = load(tmp_path, page(display=None, lines=(line, *LINES)))
    assert f"the ones with ${wanted}$ are left" in doc.content
    doc = load(tmp_path, page(display=tex))
    assert f"$${wanted} \\tag{{1}}$$" in texts(doc)


@pytest.mark.parametrize(
    ("tex", "wanted"),
    [
        (r"\frac{1}{1 + \frac{x}{y}} < 3", r"\frac{1}{1+\frac{x}{y}} < 3"),
        (r"\sum_{i=1}^n x_i^2 \leq 1", r"\sum_{i=1}^nx_i^2 \leq 1"),
        (r"\frac{a + b}{\sqrt{c}} = \frac{x^2}{y_1}", r"\frac{a+b}{\sqrt{c}} = \frac{x^2}{y_1}"),
        (r"x = 1, \quad y = 2", r"x = 1, \quad y = 2"),
    ],
)
def test_a_display_has_its_limits_and_gaps(tmp_path, tex, wanted):
    assert f"$${wanted}$$" in texts(load(tmp_path, page(display=tex, number=None)))


def test_without_the_option_formulas_are_text(tmp_path):
    path = pdf(tmp_path / "math.pdf", page())
    doc = doctwill.load(path)
    assert "$" not in doc.content and "\\" not in doc.content
    assert "x<sub>i</sub><sup>2</sup> = a + b" in doc.content
    assert "math" not in doc.metadata
    assert doc.content == doctwill.load(path, math="text").content
    (found,) = doctwill.ingest(path)
    assert "$" not in json.dumps(found.chunks) and "\\\\" not in json.dumps(found.chunks)
    assert "α ∈ A" in found.chunks[0]["text"]
    for to in ("markdown", "chunks", "text", "html", "xml", "json"):
        assert doctwill.convert(path, to) == doctwill.convert(path, to, math="text")
        assert "\\frac" not in str(doctwill.convert(path, to))


def test_a_doubtful_formula_stays_text(tmp_path):
    # The two halves stand too far apart to be one formula without doubt.
    doc = load(tmp_path, page(display="x_i = a \\quad\\quad\\quad b", number=None))
    assert "$$" not in doc.content
    assert doc.metadata["math"] == {"latex": 5, "text": 1}


def test_passages_have_the_formulas_as_latex_too(tmp_path):
    path = pdf(tmp_path / "math.pdf", page())
    (found,) = doctwill.ingest(path, math="latex")
    (chunk,) = found.chunks
    chunks = [chunk["text"] for chunk in doctwill.convert(path, "chunks", math="latex")]
    passages = [passage["text"] for passage in load(tmp_path, page()).passages()]
    for text in (chunk["text"], "\n".join(chunks), "\n".join(passages)):
        for formula in INLINE:
            assert f"${formula}$" in text
        assert f"$${SUM_TEXT} \\tag{{1}}$$" in text
        assert words(" ".join(BEHIND)) == words(text)[-len(words(" ".join(BEHIND))) :]


def test_no_passage_ends_within_a_formula(tmp_path):
    names = [
        "river",
        "ocean",
        "island",
        "forest",
        "meadow",
        "desert",
        "valley",
        "summit",
        "harbor",
        "garden",
        "market",
        "castle",
    ]
    line = "In the {} we take $x_i + y$ and $a_1 = b$ with $S_n \\leq 3$ or $\\alpha - \\beta$ for this {} and $f(x) = 1$ too"
    path = pdf(tmp_path / "math.pdf", Sheet().lines(700, *(line.format(name, name[::-1]) for name in names)))
    assert doctwill.load(path, math="latex").content.count("$") == 12 * 10
    for size in (30, 41, 57):
        (found,) = doctwill.ingest(path, math="latex", chunk_size=size)
        parts = [chunk["text"] for chunk in found.chunks]
        parts += [part["text"] for part in doctwill.load(path, math="latex").passages(max_chars=4 * size)]
        assert len(parts) > 12
        assert all(part.count("$") % 2 == 0 for part in parts)


@pytest.mark.parametrize("to", ["text", "html", "xml", "json"])
def test_other_outputs_have_no_latex(tmp_path, to):
    path = pdf(tmp_path / "math.pdf", page())
    with pytest.raises(ValueError, match="needs to='markdown' or to='chunks'"):
        doctwill.convert(path, to, math="latex")
    with pytest.raises(ValueError, match="needs to='markdown' or to='chunks'"):
        next(doctwill.convert_all([path], to, math="latex"))


def test_markdown_takes_the_setting(tmp_path):
    path = pdf(tmp_path / "math.pdf", page())
    assert doctwill.convert(path, math="latex") == load(tmp_path, page()).content
    (item,) = doctwill.convert_all([path], math="latex")
    assert item.output == doctwill.convert(path, math="latex")
    with pytest.raises(ValueError, match="math must be 'text' or 'latex'"):
        doctwill.load(path, math="mathml")


@pytest.mark.parametrize(
    ("text", "wanted"),
    [
        # The point and what follows it come from the font of the text.
        ("$\\phi = 0$.5", "$\\phi = 0.5$"),
        ("$\\lambda \\leq 3$,25", "$\\lambda \\leq 3,25$"),
        ("4.$1 + x$", "$4.1 + x$"),
        # The point behind a formula ends the sentence.
        ("$\\phi = 0$.", "$\\phi = 0$."),
    ],
)
def test_no_number_is_cut_at_the_end_of_a_formula(tmp_path, text, wanted):
    line = f"Among the numbers that we have here the ones with {text} are left, and all of them are used in"
    doc = load(tmp_path, page(display=None, lines=(line, *LINES)))
    assert f"the ones with {wanted} are left" in doc.content


def test_a_formula_that_would_lose_an_accent_stays_text(tmp_path):
    def shown(accent):
        sheet = page(display=None)
        x = sheet.line(LEFT, 540, "We take the largest one of them here, which is ")
        end = sheet.math(x, 540, "\\max S_n")
        sheet.line(end, 540, " as we have seen in the lines above this one")
        if accent:
            sheet.sign("R", "circumflex", x + 8.33, 540)
        return load(tmp_path, sheet).content

    assert "$\\max S_n$" in shown(False)
    assert "$\\max S_n$" not in shown(True)


@pytest.mark.parametrize("to", ["html", "xml", "text"])
def test_a_document_with_latex_is_rendered_with_all_its_signs(tmp_path, to):
    # Between the first and the last star or underscore a reader of Markdown sees an emphasis.
    more = "Take $a_1(b)_2 + c_1(d)_2$ and $(b)_1 = (d)_2$ for the \\$5 that we have at hand in all of these cases, and then"
    doc = load(tmp_path, page(lines=(more, *LINES)))
    out = doc.render(to)
    shown = out if to == "text" else out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
    for formula in (*INLINE, "a_1(b)_2 + c_1(d)_2", "(b)_1 = (d)_2"):
        assert f"${formula}$" in shown
    assert f"$${SUM_TEXT} \\tag{{1}}$$" in shown
    assert "the $5 that" in shown


def test_a_dollar_sign_of_the_page_opens_no_formula(tmp_path):
    prices = "It costs \\$5 for one and \\$25 for all of them, which is not much for $x_i + y$ of these books that we have"
    doc = load(tmp_path, page(lines=(prices, *LINES[1:])))
    assert "costs \\$5 for one and \\$25 for all" in doc.content
    assert "$x_i + y$" in doc.content
    # Without a formula on its pages the text of a file stays as it is.
    bare = Sheet().lines(700, prices.replace("$x_i + y$ of ", ""), *BEHIND)
    assert "costs $5 for one and $25 for all" in load(tmp_path, bare).content


def with_table(merged):
    """The page with a table between lines; the name above two of its columns can reach over both."""
    sheet = page()
    rows = [
        ("name", "$x_i^2$", "price"),
        ("one", "2", "\\$5"),
        ("two", "4", "\\$25"),
        ("three", "1", "u\\$ 1"),
    ]
    if merged:
        rows.insert(0, ("", "all that we have", None))
    top = 534
    for at, row in enumerate(rows):
        y = 520 - 18 * at
        for x, cell in zip((80, 220, 360), row):
            if cell:
                sheet.line(x, y, cell)
        sheet.rule(72, 500, y - 6)
    sheet.rule(72, 500, top)
    foot = 514 - 18 * (len(rows) - 1)
    for x in (72, 210, 350, 499.6):
        high = top - 18 if merged and x == 350 else top
        sheet.ops.append(b"%.1f %.1f 0.4 %.1f re f" % (x, foot, high + 0.4 - foot))
    return sheet


@pytest.mark.parametrize("merged", [False, True])
def test_a_table_keeps_the_text_of_its_cells(tmp_path, merged):
    sheet = with_table(merged)
    new, old = (load(tmp_path, sheet, math=math, include_table_cells=True) for math in ("latex", "text"))
    assert "$x_i^2 = a + b$" in new.content
    tables = []
    for doc in (new, old):
        (table,) = doc.tables
        shown = "\n".join(texts(doc)[table.pop("start_block") : table.pop("end_block")])
        tables.append((table, shown))
    (table, shown), (before, usual) = tables
    assert table == before
    assert [cell["text"] for cell in table["cells"]][-1] == "u$ 1"
    assert ("<td" in shown) == merged and "x<sub>i</sub><sup>2</sup>" in shown
    # An amount opens no formula, in a table as little as in the text. A table in HTML has no backslashes.
    assert "$25" in usual and shown == (usual if merged else usual.replace("$", "\\$"))
    assert [text for *_, text in new._compat_blocks(plain=True)][-1:] == [
        text for *_, text in old._compat_blocks(plain=True)
    ][-1:]
    for to in ("text", "html", "xml"):
        assert "u$ 1" in new.render(to) and "\\$" not in new.render(to)


@pytest.mark.parametrize("merged", [False, True])
def test_passages_hold_the_table_and_the_amounts_as_before(tmp_path, merged):
    new, old = (load(tmp_path, with_table(merged), math=math).passages() for math in ("latex", "text"))
    # What stands behind the formulas of the page.
    tables = [
        " ".join(passage["text"] for passage in passages).split("name", 1)[1] for passages in (new, old)
    ]
    assert tables[0] == tables[1] and "$25" in tables[0] and "\\$" not in tables[0]


def test_blocks_and_boxes_agree_with_the_new_text(tmp_path):
    options = {"image_references": True}
    new, old = (load(tmp_path, page(), page(), math=math, **options) for math in ("latex", "text"))
    assert len(new.blocks) < len(old.blocks)
    blocks, raw = texts(new), new.content.encode()
    assert "\n\n".join(blocks) == raw.decode().strip()
    for number in (1, 2):
        said = [
            [text for text, block in zip(texts(doc), doc.blocks) if block["source"]["page"] == number]
            for doc in (new, old)
        ]
        old_words = [word for word in words(" ".join(said[1])) if word not in ("sinx", "xi", "Sn", "yi")]
        assert words(" ".join(said[0])) == old_words
    boxes, others = (doc.metadata.get("block_boxes", {}) for doc in (new, old))
    assert set(map(int, boxes)) <= set(range(len(blocks)))
    # The box of the display holds those of all its pieces.
    if boxes:
        display = boxes[str(blocks.index(f"$${SUM_TEXT} \\tag{{1}}$$"))]
        inside = [box for box in others.values() if display[1] <= box[1] and box[3] <= display[3]]
        assert len(inside) > 1


@pytest.mark.parametrize("hide", ["1 1 1 rg", "3 Tr", "0 0 1 1 re W n"])
def test_a_hidden_sign_does_not_come_out(tmp_path, hide):
    sheet = page()
    sheet.ops.append(b"q %s" % hide.encode())
    # Right behind the display, where the page is empty.
    sheet.math(LEFT + (WIDE + sheet.width(SUM, display=True)) / 2 + 2, 620, "+ z")
    sheet.ops.append(b"Q")
    shown = load(tmp_path, sheet, math="text").content
    assert " z" not in shown
    doc = load(tmp_path, sheet)
    assert "z" not in "".join(re.findall(r"\$.*?\$", doc.content))
    assert "$x_i^2 = a + b$ be a sum" in doc.content


def test_an_emphasis_around_a_formula_goes(tmp_path):
    doc = load(tmp_path, page())
    assert "*$" not in doc.content and "$*" not in doc.content


def test_the_cache_keeps_both_forms_apart(tmp_path):
    path = pdf(tmp_path / "math.pdf", page())
    first = [
        doctwill.load(path, math=math, cache_dir=tmp_path / "cache").content for math in ("latex", "text")
    ]
    again = [
        doctwill.load(path, math=math, cache_dir=tmp_path / "cache").content for math in ("latex", "text")
    ]
    assert first == again and first[0] != first[1]


def many(count, tex, wide):
    """Pages full of one formula, `count` in all."""
    sheets = []
    while count > 0:
        sheet = Sheet()
        for line in range(55):
            x = 72.0
            while x < 540 - wide and count > 0:
                x = sheet.math(x, 740 - 12 * line, tex) + 4
                count -= 1
        sheets.append(sheet)
    return sheets


@pytest.mark.parametrize(
    "sheets",
    [
        lambda: many(12_000, "x_i + y^2", 40),
        # One line with a hundred thousand signs, and as many bars.
        lambda: [Sheet().lines(700, *LINES), crowd(50_000, "x", 0.004)],
        lambda: [bars(100_000)],
        lambda: [b"BT /I 10 Tf 72 700 Td " + b"<78> Tj 0 0 Td " * 50_000 + b"ET"],
    ],
    ids=["formulas", "one line", "bars", "one place"],
)
def test_no_page_takes_long(tmp_path, sheets):
    path = pdf(tmp_path / "math.pdf", *sheets())
    took = []
    for math in ("text", "latex"):
        begun = time.perf_counter()
        doctwill.load(path, math=math)
        took.append(time.perf_counter() - begun)
    assert took[1] < 3 * took[0] + 5


def crowd(count, letter, step):
    sheet = Sheet()
    for at in range(count):
        sheet.sign("I" if at % 2 else "S", letter if at % 2 else "minus", 72 + at * step, 700)
    return sheet


def bars(count):
    sheet = Sheet().lines(700, *LINES)
    for at in range(count):
        sheet.rule(72 + at % 400, 80 + at % 400, 100 + 0.005 * at)
    return sheet
