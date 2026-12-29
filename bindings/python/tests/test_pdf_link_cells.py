"""Addresses of links whose words stand in the cells of a table."""

import re

import doctwill
import pytest

canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas
ADDRESS = "https://example.org/{}"
PORTS = ["Eastport", "Westport", "Northport", "Southport"]


def table(page, xs, top, rows, wide=()):
    """A table with drawn lines. The first cell of the rows in `wide` reaches over two columns. A cell is a
    text, or the lines of a text with an address for each."""
    height = 14 + 12 * max(len(cell) if isinstance(cell, list) else 1 for row in rows for cell in row)
    page.setFont("Helvetica", 9)
    for r, row in enumerate(rows):
        y = top - height * r
        edges = [xs[0], *xs[2:]] if r in wide else xs
        for x, right, cell in zip(edges[:-1], edges[1:], row, strict=True):
            page.rect(x, y - height, right - x, height, stroke=1, fill=0)
            for i, (words, address) in enumerate(cell if isinstance(cell, list) else [(cell, None)]):
                page.drawString(x + 4, y - 14 - 12 * i, words)
                if address:
                    area = (
                        x + 3,
                        y - 17 - 12 * i,
                        x + 5 + page.stringWidth(words, "Helvetica", 9),
                        y - 6 - 12 * i,
                    )
                    page.linkURL(address, area, relative=0, thickness=0)
    return top - height * len(rows)


def line(doc, word):
    (found,) = [line for line in doc.content.split("\n") if word in line]
    return found


@pytest.mark.parametrize("merged", [False, True])
def test_the_cells_of_a_table_keep_their_links(tmp_path, merged):
    path = tmp_path / "ports.pdf"
    page = canvas(str(path))
    head = [["Ports of the coast", "Papers"]] if merged else [["Port", "Office", "Papers"]]
    rows = [
        [
            port,
            [(f"{port.lower()}@example.org", f"mailto:{port.lower()}@example.org")],
            [("Rules", ADDRESS.format(port))],
        ]
        for port in PORTS
    ]
    y = table(page, (72, 180, 330, 500), 700, head + rows, wide=(0,) if merged else ())
    page.drawString(72, y - 40, "The offices are open from eight to four on all days of the week but Sunday.")
    page.save()
    doc = doctwill.load(path)
    assert ("colspan" in doc.content) == merged
    # Each row has its own address for the same word.
    for port in PORTS:
        mail = f"{port.lower()}@example.org"
        if merged:
            for label, href in [(mail, f"mailto:{mail}"), ("Rules", ADDRESS.format(port))]:
                assert f'<a href="{href}" rel="noopener noreferrer nofollow">{label}</a>' in line(doc, port)
        else:
            assert f"[{mail}](mailto:{mail})" in line(doc, port)
            assert f"[Rules]({ADDRESS.format(port)})" in line(doc, port)
    # The values of the cells are what the page shows, and the blocks hold their text.
    (found,) = doc.tables
    assert "](" not in str(found)
    raw = doc.content.encode()
    texts = [raw[block["start"] : block["end"]].decode() for block in doc.blocks]
    assert texts[-1].startswith("The offices are open") and texts[-1].endswith("but Sunday.")
    prefix = "<a href=" if merged else "]("
    assert sum(text.count(prefix) for text in texts) == 8


def test_words_that_also_stand_without_a_link_stay_plain_where_no_neighbour_tells_them_apart(tmp_path):
    path = tmp_path / "papers.pdf"
    page = canvas(str(path))
    rows = [
        ["Port", "Papers"],
        ["", "Rules"],
        ["", [("Rules", ADDRESS.format("rules"))]],
        ["Eastport", "none"],
    ]
    table(page, (72, 180, 330), 700, rows)
    page.save()
    assert "](" not in doctwill.load(path).content


def test_a_link_over_two_lines_of_a_cell(tmp_path):
    path = tmp_path / "lines.pdf"
    page = canvas(str(path))
    long = [
        ("Rules of the harbour for", ADDRESS.format("rules")),
        ("boats with two masts", ADDRESS.format("rules")),
    ]
    rows = [["Port", "Papers"], ["Eastport", long], ["Westport", [("(see there)", ADDRESS.format("there"))]]]
    table(page, (72, 180, 330), 700, rows)
    page.save()
    text = doctwill.load(path).content
    linked = re.findall(r"\[([^\]]*)\]\(([^)]*)\)", text)
    assert " ".join(words for words, address in linked if address.endswith("rules")) == (
        "Rules of the harbour for boats with two masts"
    )
    assert linked[-1] in {("(see there)", ADDRESS.format("there")), ("see there", ADDRESS.format("there"))}


@pytest.mark.parametrize(
    "words",
    [
        "[PDF] Rules of the harbour",
        "Rules of the harbour (see [4] and [5",
        " and ".join(f"rule {n}" for n in range(9, 90)),
    ],
)
def test_a_link_of_the_text_stays_one_link_beside_those_of_a_table(tmp_path, words):
    path = tmp_path / "beside.pdf"
    page = canvas(str(path), pagesize=(3000, 792))
    page.setFont("Helvetica", 9)
    page.drawString(72, 740, "Read " + words + " before you leave.")
    x = 72 + page.stringWidth("Read ", "Helvetica", 9)
    page.linkURL(
        ADDRESS.format("words"), (x, 737, x + page.stringWidth(words, "Helvetica", 9), 749), relative=0
    )
    table(page, (72, 180, 330), 700, [["Port", "Papers"], ["Eastport", [("Fees", ADDRESS.format("fees"))]]])
    page.save()
    text = doctwill.load(path).content
    assert f"[Fees]({ADDRESS.format('fees')})" in text
    assert text.count(f"]({ADDRESS.format('words')})") == 1
    assert "\\[[" not in text and text.count("](") == 2


def rows_of_links(path, *, center=False, plain=False, reverse=False):
    p = canvas(str(path), pagesize=(612, 792), invariant=1)
    p.setFont("Helvetica", 10)
    edges = [72, 222, 322, 490]
    y = 735
    for x in edges:
        p.line(x, y, x, y - 9 * 24)
    for i in range(10):
        p.line(edges[1] if i % 2 == 0 and 0 < i < 9 else edges[0], y - i * 24, edges[-1], y - i * 24)
    for x, word in zip(edges, ["District", "Period", "Plan"]):
        p.drawString(x + 6, y - 16, word)
    links = []
    for i in range(8):
        top = y - 24 * (i + 1)
        if i % 2 == 0:
            p.drawString(
                edges[0] + 6, top - (28 if center else 16), ["Red", "Blue", "Green", "Yellow"][i // 2]
            )
        p.drawString(edges[1] + 6, top - 16, str(2022 + i % 2))
        p.drawString(edges[2] + 6, top - 16, "Retrieve")
        if not plain or i != 3:
            links.append((f"https://example.org/file/{i}", (edges[2] + 5, top - 18, edges[2] + 48, top - 7)))
    for address, area in reversed(links) if reverse else links:
        p.linkURL(address, area, relative=0, thickness=0)
    p.save()
    return doctwill.load(path, include_table_cells=True)


@pytest.mark.parametrize("center", [False, True])
@pytest.mark.parametrize("reverse", [False, True])
def test_identical_links_in_row_spans_have_their_own_addresses(tmp_path, center, reverse):
    doc = rows_of_links(tmp_path / "links.pdf", center=center, reverse=reverse)
    assert doc.content.count('rowspan="2"') == 4
    rendered = doc.render("html")
    for text in (doc.content, rendered):
        assert re.findall(r'<a href="([^"]+)" rel="noopener noreferrer nofollow">Retrieve</a>', text) == [
            f"https://example.org/file/{i}" for i in range(8)
        ], text
    assert "](" not in str(doc.tables) and "<a href=" not in str(doc.tables)
    assert doctwill.load(tmp_path / "links.pdf").content == doc.content
    raw = doc.content.encode()
    links = [raw[b["start"] : b["end"]].decode() for b in doc.blocks if b["kind"] == "table_row"]
    assert len(links) == 8
    for i, line in enumerate(links):
        assert line.count("<a href=") == 1 and f'file/{i}"' in line


@pytest.mark.parametrize("center", [False, True])
def test_a_plain_label_in_an_ambiguous_column_stays_unlinked(tmp_path, center):
    doc = rows_of_links(tmp_path / "missing.pdf", center=center, plain=True)
    assert doc.content.count("Retrieve") == 8
    assert 'rowspan="2"' in doc.content
    lines = [line for line in doc.content.splitlines() if "Retrieve" in line]
    assert "](" not in lines[3] and "<a href=" not in lines[3]
    for i, line in enumerate(lines):
        if not center and i % 2 == 0:
            assert f'file/{i}"' in line
        if "<a href=" in line:
            assert f'file/{i}"' in line


def test_unaligned_captions_outside_tables_keep_only_their_own_links(tmp_path):
    page = canvas(str(tmp_path / "other.pdf"), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 10)
    page.drawString(100, 700, "Retrieve")
    page.drawString(200, 620, "Retrieve")
    page.drawString(400, 540, "Retrieve")
    page.linkURL("https://example.org/one", (99, 697, 147, 709))
    page.linkURL("https://example.org/two", (199, 617, 245, 629))
    page.save()
    doc = doctwill.load(tmp_path / "other.pdf")
    assert doc.content.count("Retrieve") == 3
    assert re.findall(r"\[Retrieve\]\(([^)]+)\)", doc.content) == [
        "https://example.org/one",
        "https://example.org/two",
    ]
    assert doc.content.rstrip().endswith("Retrieve")


def test_indexing_a_merged_table_keeps_link_labels_without_their_markup(tmp_path):
    doc = rows_of_links(tmp_path / "plans.pdf")
    # A table with the same visible words and no annotations should give the same index.
    unlinked = re.sub(r'<a href="[^"]+" rel="noopener noreferrer nofollow">([^<]+)</a>', r"\1", doc.content)
    original, blocks = doc.content, list(doc.blocks)
    expected = doctwill.index_text(unlinked)
    assert expected.count("Retrieve") == 8 and "<td" not in expected
    assert doctwill.index_text(doc.content) == expected
    assert doc.content == original and doc.blocks == blocks
    assert doc.render("html").count("https://example.org/file/") == 8


def test_indexing_literal_or_incomplete_table_links_preserves_the_input():
    link = '<a href="https://example.org/path" rel="noopener noreferrer nofollow">manual</a>'
    row = f"<tr><td>{link}</td></tr>"
    for literal in (
        link,
        f"```html\n{row}\n```",
        row.replace("</a>", ""),
        row.replace("nofollow", "external"),
        row.replace("</a>", "</td><td></a>"),
    ):
        assert doctwill.index_text(literal) == literal


@pytest.mark.parametrize(
    "address", ["https://host.example/a?b=1&amp;c=4", "mailto:desk@example.org", "#note"]
)
def test_merged_index_preserves_text_on_each_side_of_link_labels(address):
    def row(label):
        return f'<tr><td colspan="2">Before {label} after</td><td>Desk</td></tr>'

    text = "M&amp;M<br>O<sub>2</sub>"
    link = f'<a href="{address}" rel="noopener noreferrer nofollow">{text}</a>'
    assert doctwill.index_text(row(link + link)) == doctwill.index_text(row(text + text))
