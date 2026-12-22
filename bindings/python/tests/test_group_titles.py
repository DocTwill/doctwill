"""A cell over the whole width of a table with merged cells names the rows below it. Each passage, search unit and
excerpt says once to which group its rows belong, and a title stands where it changes and nowhere else."""

import re

import doctwill
import pytest
from doctwill._native import count_tokens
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


def html(path, groups):
    """The same table on a page."""
    rows = [f"<tr>{''.join(f'<th>{name}</th>' for name in NAMES)}</tr>"]
    for titles, body in groups:
        rows += [f'<tr><td colspan="{len(NAMES)}">{title}</td></tr>' for title in titles]
        rows += [f"<tr>{''.join(f'<td>{text}</td>' for text in row)}</tr>" for row in body]
    path.write_text(f"<p>Stocks</p><table>{''.join(rows)}</table>")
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
@pytest.mark.parametrize("write", [word, html])
def test_a_table_says_the_group_of_its_rows_once(tmp_path, write, size, titles):
    groups = [group(n, 15, titles) for n in range(12)]
    passages, index, excerpts = texts(write(tmp_path / f"a.{write.__name__}", groups), size)
    assert len(passages) > (size < 1000) and len(excerpts) > 4
    check(groups, passages, index, excerpts)


@pytest.mark.parametrize("size", [4096, 200])
def test_a_label_without_values_stands_below_the_titles_of_its_rows(tmp_path, size):
    """An empty cell behind it tells it from a title as wide as the table, also for rows that go on with it."""
    lines, own = [], {}
    for n in range(6):
        lines += [f'<td colspan="3">Yard {n}</td>', "<td></td><td>tons</td><td>crowns</td>"]
        for part in ("Pumps", "Valves"):
            lines.append(f"<td>{part}</td><td></td><td></td>")
            for k in range(9):
                own[row := f"| {part[0]}{n}{k} | {n} | {k}.5 |"] = [f"| Yard {n} |", f"| {part} |  |"]
                lines.append("".join(f"<td>{cell}</td>" for cell in row.strip("| ").split(" | ")))
    names = "".join(f"<th>{name}</th>" for name in NAMES)
    path = tmp_path / "a.html"
    path.write_text(f"<table>{''.join(f'<tr>{line}</tr>' for line in (names, *lines))}</table>")
    passages, _, excerpts = texts(path, size)
    assert len(passages) > (size < 1000) and len(excerpts) > 2
    for kind in (passages, excerpts):
        shown = set()
        for text in kind:
            above = {}
            for line in text.split("\n"):
                if line.startswith("| Yard"):
                    above = {0: line}
                elif line.endswith("|  |"):
                    above[1] = line
                elif line in own:
                    assert [above.get(0), above.get(1)] == own[line], text
                    shown.add(line)
        assert shown == own.keys()


def test_many_rows_as_wide_as_the_table_are_a_list(tmp_path):
    """A few of them can be the levels of one title. A passage repeats no more of a list than its last line."""
    steps = [f"step {n}: count the stock by hand" for n in range(40)]
    groups = [(steps, group(0, 40)[1])]
    for size in (4096, 300):
        passages, index, excerpts = texts(html(tmp_path / "a.html", groups), size)
        for kind in (passages, index):
            assert len(kind) > (size < 1000)
            assert all("\n".join(kind).count(step) == 1 for step in steps[:-1])
        for kind in (passages, index, excerpts):
            assert all(steps[-1] in text for text in kind if "part 00x" in text)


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


def test_the_names_of_the_columns_stand_above_the_rows_once(tmp_path):
    groups = [group(n, 15) for n in range(5)]
    for path in (word(tmp_path / "a.docx", groups), html(tmp_path / "a.html", groups)):
        passages, index, excerpts = texts(path, 300)
        for kind, names, form in (
            (passages, f"| {' | '.join(NAMES)} |", "| {} | {} | {} |"),
            (excerpts, f"| {' | '.join(NAMES)} |", "| {} | {} | {} |"),
            (index, "  ".join(NAMES), "{}"),
        ):
            assert len(kind) > 1 and all(text.count(names) == 1 for text in kind)
            for row in (row for _, body in groups for row in body):
                found = [text for text in kind if f"\n{form.format(*row)}" in text]
                assert found and all(text.index(names) < text.index(row[0]) for text in found)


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
    for size in (4096, 500):
        passages, index, excerpts = texts(path, size)
        check(groups, passages, index, excerpts)
        for text in [*passages, *index, *excerpts]:
            assert -1 < text.find(above[0]) < text.find(above[1]) < text.index("part "), text
            assert all(text.count(title) == 1 for title in above), text


def test_titles_without_room_do_not_come_back_inside_a_passage(tmp_path):
    """Long titles do not all fit above the rows of a small passage. The same ones stand above every group."""
    above = ["All yards of the northern coast and the islands before it", "in crowns of the year 1931"]
    groups = [group(n, 5) for n in range(5)]
    groups[1][0][0] += " that lie between the river and the old road to the harbour"
    path = pdf(tmp_path / "a.pdf", groups, above)
    for size in range(240, 700, 20):
        for kind in texts(path, size):
            for text in kind:
                assert all(
                    text.count(title) <= 1 for title in [*above, *(t for own, _ in groups for t in own)]
                ), text
                first = text.find("part ")
                assert all(text.find(title) < first for title in above), (size, text)


def test_a_row_is_not_cut_for_the_titles_above_it(tmp_path):
    """Titles above the names give the table a header of several rows, whose lines are kept short. The titles, which a
    passage says once, take nothing from that length."""
    above = [
        "All yards of the northern coast and of the islands before it",
        "in crowns of the year 1931, without the toll",
    ]
    groups = [group(n, 8, 2) for n in range(3)]
    for titles, body in groups:
        titles[:] = [title + " and compared with the books of the year before" for title in titles]
        for row in body:
            row[1] += " tons of coal, of which one half came by the river"
    passages, _, excerpts = texts(pdf(tmp_path / "a.pdf", groups, above))
    for item, weight, price in (row for _, body in groups for row in body):
        line = rf"^Item R\d+C1={item} \| Weight R\d+C2={weight} \| Price R\d+C3={price}$"
        for kind in (passages, excerpts):
            assert any(re.search(line, text, re.MULTILINE) for text in kind), (item, kind)


def test_a_long_value_keeps_the_label_of_its_row_where_the_title_has_no_room():
    title, note = (
        "Stocks of the northern depots, " + "counted twice " * 4,
        "fair weather and a dry store " * 6,
    )
    table = [
        "<table>",
        "<tr><th>Item</th><th>Part</th><th>Note</th></tr>",
        f'<tr><td colspan="3">{title.strip()}</td></tr>',
        '<tr><td rowspan="2">Pump</td><td>axle</td><td>none</td></tr>',
        f"<tr><td>valve</td><td>{note.strip()}</td></tr>",
        "</table>",
    ]
    passages = doctwill.split_table_text(
        "\n".join(table), max_size=260, measure=len, split_text=lambda text: [text]
    )
    assert any(f"Pump\nNote R4C3={note.strip()}" in text for text in passages), passages


def test_the_title_of_the_document_does_not_take_a_search_unit_beyond_its_size(tmp_path):
    """The index text has the title of the document, which the passage lacks, and no addresses, which the passage has."""
    docx = pytest.importorskip("docx")
    title = " ".join(f"harbour{n}" for n in range(26))
    sizes = []
    for many in range(150, 180, 6):
        document = docx.Document()
        document.add_heading(title, 0)
        document.add_paragraph("The book of the harbour office, kept by hand since the year 1931. " * 4)
        document.add_heading("Stocks", 1)
        document.add_paragraph("What lies in the yards. " * 30)
        table = document.add_table(rows=4, cols=2)
        table.cell(1, 0).merge(table.cell(1, 1)).text = "Northern depots"
        for r, row in (
            (0, NAMES[:2]),
            (2, ["Pump", " ".join(["fair weather"] * many)]),
            (3, ["Valve", "dry"]),
        ):
            for c, text in enumerate(row):
                table.cell(r, c).text = text
        document.save(tmp_path / "a.docx")
        _, index, _ = texts(tmp_path / "a.docx")
        assert any(title in text and "Pump" in text for text in index)
        sizes += map(count_tokens, index)
    assert max(sizes) <= 384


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
