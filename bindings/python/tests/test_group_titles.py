"""A cell over the whole width of a table with merged cells names the rows below it. Each passage, search unit and
excerpt says once to which group its rows belong, and a title stands where it changes and nowhere else."""

import re

import doctwill
import pytest
from test_pdf_table_spans import tagged

NAMES = ["Item", "Weight", "Price"]


def group(number, rows, titles=1):
    """The titles of a group of rows, and its rows. Every title and first cell is unlike all others."""
    told = [f"Zebra stocks of yard {number:02}", f"counted in month {number:02} by hand"][:titles]
    return told, [[f"part {number:02}x{n:02}", f"{number}{n:02}", f"{n}.50"] for n in range(rows)]


def word(path, groups):
    """A Word table: the names of its columns, then each group below its titles."""
    docx = pytest.importorskip("docx")
    document = docx.Document()
    rows = [NAMES, *(row for titles, body in groups for row in [*titles, *body])]
    table = document.add_table(rows=len(rows), cols=len(NAMES))
    for r, row in enumerate(rows):
        if isinstance(row, str):
            table.cell(r, 0).merge(table.cell(r, len(NAMES) - 1)).text = row
        else:
            for c, text in enumerate(row):
                table.cell(r, c).text = text
    document.save(path)
    return path


def pdf(path, groups, above=()):
    """The same table in a tagged PDF of one page. The titles `above` the names are a part of its header."""
    span = f"/ColSpan {len(NAMES)}"
    rows = [[("TD", 0, title, span)] for title in above]
    rows.append([("TH", c, name, "") for c, name in enumerate(NAMES)])
    for titles, body in groups:
        rows += [[("TD", 0, title, span)] for title in titles]
        rows += [[("TD", c, text, "") for c, text in enumerate(row)] for row in body]
    return tagged(path, [rows], head=len(above) + 1)


def texts(path, size=4096):
    """The passages, the index texts of the search units and their excerpts."""
    (item,) = doctwill.ingest(path, chunk_size=size)
    packets = [packet for packet in item.chunks if packet["kind"] == "table"]
    units = [unit for packet in packets for unit in packet.units]
    return (
        [packet["text"] for packet in packets],
        [unit["text"] for unit in units],
        [unit["excerpt"] for unit in units],
    )


def told(text, groups):
    """The rows that a text shows, each with the titles that it reads above it."""
    titles = {title for own, _ in groups for title in own}
    rows = {row[0] for _, body in groups for row in body}
    places = sorted((m.start(), v) for v in titles | rows for m in re.finditer(re.escape(v), text))
    found, above, fresh = [], [], False
    for _, value in places:
        if value in titles:
            above, fresh = [*(above if fresh else []), value], True
        else:
            found.append((value, above))
            fresh = False
    return found


def check(groups, *kinds):
    """Each row of each text stands below the titles of its group, in their order, and no title comes twice."""
    own = {row[0]: titles for titles, body in groups for row in body}
    for kind in kinds:
        shown = {}
        for text in kind:
            found = told(text, groups)
            assert found == [(row, own[row]) for row, _ in found], text
            assert all(text.count(title) <= 1 for titles, _ in groups for title in titles), text
            shown.update(found)
        assert shown.keys() == own.keys()


@pytest.mark.parametrize("titles", [1, 2])
@pytest.mark.parametrize("size", [4096, 700, 300])
def test_a_word_table_says_the_group_of_its_rows_once(tmp_path, size, titles):
    groups = [group(n, 15, titles) for n in range(5)]
    passages, index, excerpts = texts(word(tmp_path / "a.docx", groups), size)
    assert len(passages) > (size < 1000) and len(excerpts) > 4
    check(groups, passages, index, excerpts)


@pytest.mark.parametrize("titles", [1, 2])
@pytest.mark.parametrize("size", [4096, 300])
def test_a_pdf_table_says_the_group_of_its_rows_once(tmp_path, size, titles):
    groups = [group(n, 14, titles) for n in range(2)]
    passages, index, excerpts = texts(pdf(tmp_path / "a.pdf", groups), size)
    assert len(passages) > (size < 1000) and len(excerpts) > 1
    check(groups, passages, index, excerpts)


def test_every_kind_of_passage_says_the_group_of_its_rows_once(tmp_path):
    groups = [group(n, 15, 2) for n in range(5)]
    path = word(tmp_path / "a.docx", groups)
    (item,) = doctwill.ingest(path, chunk_size=700)
    chunks = doctwill.convert(path, to="chunks", size=700)
    layout = doctwill.read_layout(path)
    check(
        groups,
        [text for text, _ in item.records()],
        [chunk["text"] for chunk in chunks],
        [unit["text"] for chunk in chunks for unit in chunk["embed"]],
        [chunk.text for chunk in layout.chunks(700)],
        [chunk.text for chunk in layout.chunks(700, pack_neighbors=True)],
    )


def test_the_names_of_the_columns_stay_with_each_row(tmp_path):
    groups = [group(n, 15) for n in range(3)]
    passages, index, excerpts = texts(word(tmp_path / "a.docx", groups), 700)
    for _, body in groups:
        for item, weight, price in body:
            line = rf"^Item R\d+C1={item} \| Weight R\d+C2={weight} \| Price R\d+C3={price}$"
            assert all(
                any(re.search(line, text, re.MULTILINE) for text in kind) for kind in (passages, excerpts)
            )
            assert any(f"\nItem {item}  Weight {weight}  Price {price}" in text for text in index)


def test_no_search_unit_ends_with_the_title_of_the_rows_behind_it(tmp_path):
    several = 0
    for rows in range(1, 9):
        groups = [group(n, rows, 1 + rows % 2) for n in range(12)]
        _, index, excerpts = texts(word(tmp_path / "a.docx", groups))
        several += len(index) > 1
        for text in index:
            assert "part" in text.split("\n")[-1], (rows, text)
        check(groups, index, excerpts)
    assert several


def test_a_title_above_the_names_is_that_of_the_whole_table(tmp_path):
    groups = [group(n, 14) for n in range(2)]
    above = ["All yards of the northern coast", "in crowns of the year 1931"]
    path = pdf(tmp_path / "a.pdf", groups, above)
    for size in (4096, 400):
        passages, index, excerpts = texts(path, size)
        check(groups, passages, index, excerpts)
        for text in [*passages, *index, *excerpts]:
            assert -1 < text.find(above[0]) < text.find(above[1]) < text.index("part "), text
            assert all(text.count(title) == 1 for title in above), text


def test_a_title_right_below_the_names_names_its_own_group_only():
    """A page can take the first title for a part of the header, which it is not."""
    groups = [group(n, 4) for n in range(3)]
    lines = [f"<tr>{''.join(f'<th>{name}</th>' for name in NAMES)}</tr>"]
    for number, (titles, body) in enumerate(groups):
        lines += [
            f'<tr><t{"dh"[not number]} colspan="3">{title}</t{"dh"[not number]}></tr>' for title in titles
        ]
        lines += [f"<tr>{''.join(f'<td>{text}</td>' for text in row)}</tr>" for row in body]
    saved = "\n".join(["<table>", *lines, "</table>"])
    check(groups, doctwill.split_table_text(saved, max_size=400, measure=len, split_text=lambda s: [s]))
