"""A table with so many columns that their names fill a search unit is written in groups of columns, so that whoever
reads one part of it knows for every value which column and which row it belongs to."""

import doctwill
import pytest

KINDS = ["Weight", "Volume", "Load", "Fuel", "Crew"]
GOODS = ["Steel", "Glass", "Wool"]


def name(c):
    return f"{KINDS[c % 5]} of unit {c}"


def value(r, c):
    return f"{1000 + 100 * r + c}"


def table(rows, columns):
    """Rows below two rows of names, with a name over each two columns and a label over each three rows."""
    out = ["<tr><th rowspan=2>Yard</th><th rowspan=2>Goods</th>"]
    out += [f"<th colspan=2>Half {c // 2 + 1}</th>" for c in range(0, columns, 2)]
    out += ["</tr><tr>", *(f"<th>{name(c)}</th>" for c in range(columns)), "</tr>"]
    for r in range(rows):
        label = "" if r % 3 else f"<td rowspan=3>Yard {r // 3}</td>"
        cells = "".join(f"<td>{value(r, c)}</td>" for c in range(columns))
        out.append(f"<tr>{label}<td>{GOODS[r % 3]}</td>{cells}</tr>")
    return f"<table>{''.join(out)}</table>"


def parts(text, whole=True):
    """The rows of each table in a text, each as {name of its column: cell}. An excerpt may end inside a row."""
    names = None
    lines = text.split("\n")
    for i, line in enumerate(lines):
        if not line.startswith("|"):
            names = None
            continue
        cells = [cell.strip() for cell in line.strip("|").split("|")]
        if names is None:
            names = cells
        elif set("".join(cells)) != {"-"}:
            assert len(cells) == len(names) or (
                not whole and i == len(lines) - 1 and len(cells) < len(names)
            ), line
            yield dict(zip(names, cells, strict=False))


def ingested(tmp_path, columns, rows=12, **options):
    path = tmp_path / "a.html"
    path.write_text(f"<p>Stocks</p>{table(rows, columns)}<p>End</p>")
    (item,) = doctwill.ingest(path, **options)
    return item


def full(c):
    return f"Half {c // 2 + 1} / {name(c)}"


@pytest.mark.parametrize("columns", [40, 90])
@pytest.mark.parametrize("size", [512, 4096])
def test_every_part_of_a_wide_table_says_what_its_values_are(tmp_path, columns, size):
    item = ingested(tmp_path, columns, chunk_size=size)
    facts = {value(r, c): (r, c) for r in range(12) for c in range(columns)}
    tables = [packet for packet in item.chunks if "|" in packet["text"]]
    for whole, texts in (
        (True, [p["text"] for p in tables]),
        (False, [u["excerpt"] for p in tables for u in p.units]),
    ):
        told = set()
        for text in texts:
            for row in parts(text, whole):
                if not any(cell in facts for cell in row.values()):
                    continue
                assert (
                    GOODS[facts[next(cell for cell in row.values() if cell in facts)][0] % 3] == row["Goods"]
                )
                for key, cell in row.items():
                    if cell in facts:
                        r, c = facts[cell]
                        assert row["Yard"] == f"Yard {r // 3}"
                        # An excerpt leaves out the words that a name starts with as the one before it does.
                        assert key == full(c) or key.startswith("…") and full(c).endswith(key.strip("… ")), (
                            key
                        )
                        told.add(cell)
        assert told == set(facts)


def test_a_passage_holds_whole_rows_of_a_wide_table(tmp_path):
    (packet,) = [packet for packet in ingested(tmp_path, 40).chunks if "|" in packet["text"]]
    rows = {}
    for row in parts(packet["text"]):
        rows.setdefault((row["Yard"], row["Goods"]), []).extend(
            cell for cell in row.values() if cell.isdigit()
        )
    assert len(rows) == 12
    assert all(len(cells) == 40 for cells in rows.values())
    # Each name stands once, so the table takes less room than with a name beside every value.
    assert packet["text"].count(full(7)) == 1


def words(text):
    """What each part of a Markdown table says, cell by cell."""
    return {cell.strip() for line in text.split("\n") for cell in line.strip("|").split("|")}


@pytest.mark.parametrize("columns", [40, 90])
@pytest.mark.parametrize("size", [1500, 4096])
def test_a_passage_comes_with_the_cells_of_its_own_columns(tmp_path, columns, size):
    item = ingested(tmp_path, columns, rows=3, chunk_size=size)
    found = set()
    for packet in item.chunks:
        cells = [cell["text"] for cell in packet.get("data", {}).get("cells", ())]
        assert {cell for cell in cells if cell.isdigit()} <= words(packet["text"])
        found.update(cells)
    if size == 4096:
        assert found >= {value(r, c) for r in range(3) for c in range(columns)}


def test_a_merged_cell_belongs_to_each_group_of_columns_that_it_reaches_into():
    from doctwill.agent import _cells_in

    def cell(row, column, width=1):
        return {"row": row, "column": column, "rowspan": 1, "colspan": width, "text": f"{row}.{column}"}

    cells = [
        cell(1, 1),
        cell(1, 2, 6),
        cell(1, 8),
        cell(2, 1, 9),
        cell(3, 1),
        cell(3, 2),
        cell(3, 5),
        cell(3, 9),
    ]

    def texts(rows, columns, most=99):
        found = _cells_in(cells, rows, columns, most)
        return found and " ".join(cell["text"] for cell in found)

    assert texts((1, 3), [(1, 1), (4, 6)]) == "1.1 1.2 2.1 3.1 3.5"
    assert texts((1, 3), [(8, 9)]) == "1.8 2.1 3.9"
    assert texts((2, 3), None) == "2.1 3.1 3.2 3.5 3.9"
    assert texts((3, 3), [(3, 4)]) == []
    assert texts((1, 3), None, 7) is None and texts((1, 3), [(1, 9)], 7) is None
    # Rows without any of these cells are not walked through one by one.
    assert texts((1, 10**12), [(4, 5)]) is None


@pytest.mark.parametrize("names", [True, False])
def test_the_work_for_a_table_grows_with_its_columns_and_not_faster(tmp_path, names):
    def work(columns):
        """The letters of all packets that are written out to see whether they fit."""
        rows = [[f"<td>{c}</td>" for c in range(columns)]]
        if names:
            rows.insert(0, [f"<th>c{c}</th>" for c in range(columns)])
        path = tmp_path / f"{columns}.html"
        path.write_text(f"<table>{''.join(f'<tr>{chr(10).join(row)}</tr>' for row in rows)}</table>")
        written = [0]

        def measure(text):
            written[0] += len(text)
            return len(text)

        assert len(list(doctwill.read_agent(path).chunks(12000, measure=measure))) > 3
        return written[0]

    assert work(4000) < 3 * work(2000)


def test_a_table_of_a_few_columns_with_long_names_stays_whole(tmp_path):
    names = [f"Question {c}: {'how many of the pumps were seen at work in the yard ' * 3}" for c in range(9)]
    rows = "".join(f"<tr>{''.join(f'<td>{value(r, c)}</td>' for c in range(9))}</tr>" for r in range(12))
    path = tmp_path / "a.html"
    path.write_text(f"<table><tr>{''.join(f'<th>{n}</th>' for n in names)}</tr>{rows}</table>")
    (item,) = doctwill.ingest(path)
    (packet,) = item.chunks
    assert "| " + " | ".join(value(3, c) for c in range(9)) + " |" in packet["text"]


def test_chunks_of_a_layout_keep_the_whole_width(tmp_path):
    # Whoever cuts a layout alone decides on the size of its parts, which nothing cuts further.
    path = tmp_path / "a.html"
    path.write_text(table(6, 40))
    (chunk,) = doctwill.read_layout(path).chunks(4096 * 4)
    assert "\n\n" not in chunk.text


@pytest.mark.parametrize("above", ["<p>Goods</p>", ""])
def test_the_line_below_a_long_first_row_is_no_unit(tmp_path, above):
    for length in range(50, 90, 4):
        cell = f"<td>{'river stone copper quiet harbour ' * length}</td>"
        (tmp_path / "a.html").write_text(f"<h1>Yard</h1>{above}<table><tr>{cell}{cell}</tr></table>")
        (item,) = doctwill.ingest(tmp_path / "a.html")
        parts = [p["text"][slice(*unit["span"])] for p in item.chunks for unit in p.units]
        assert len(parts) > 1 and all(any(c.isalpha() for c in part) for part in parts), length


def test_no_unit_begins_with_the_line_below_a_long_first_row(tmp_path):
    cells = f"<td>{'river stone copper quiet harbour ' * 60}</td><td>{'slate peat ' * 60}</td>"
    rows = "".join(
        f"<tr><td>{word} kept in the yard</td><td>{word} by the lane</td></tr>" for word in ("hay", "oats")
    )
    (tmp_path / "a.html").write_text(f"<h1>Yard</h1><p>Goods</p><table><tr>{cells}</tr>{rows}</table>")
    assert doctwill.load(tmp_path / "a.html").tables[0]["header_rows"] == []
    (item,) = doctwill.ingest(tmp_path / "a.html")
    parts = [p["text"][slice(*unit["span"])] for p in item.chunks for unit in p.units]
    assert any("oats" in part for part in parts)
    assert not any(part.lstrip().startswith("| ---") for part in parts), parts


@pytest.mark.parametrize("size", [60, 70, 90])
def test_a_group_of_columns_does_not_repeat_a_row(tmp_path, size):
    # Each group of columns has passages of its own here. The cells of a group can cover several rows, and then a row
    # that begins in another group says nothing new in this one.
    def words(name):
        return " ".join(f"{name}{i}" for i in range(9))

    names = ["Aid", "Programme", words("period"), words("amount"), words("office")]
    path = tmp_path / "a.html"
    path.write_text(
        f"<table><tr>{''.join(f'<th>{n}</th>' for n in names)}</tr>"
        "<tr><td rowspan=4>Restaurants</td><td rowspan=4>Closing money</td><td>spring</td>"
        "<td rowspan=2>north</td><td rowspan=4>nine to five</td></tr><tr><td>summer</td></tr>"
        "<tr><td>autumn</td><td rowspan=2>south</td></tr><tr><td>winter</td></tr></table>"
    )
    (item,) = doctwill.ingest(path, chunk_size=size)
    lines = [line for packet in item.chunks for line in packet["text"].split("\n") if "Restaurants |" in line]
    ends = [line.strip("| ").split(" | ")[-1] for line in lines]
    assert sorted(ends) == sorted(["spring", "summer", "autumn", "winter", "north", "south", "nine to five"])
