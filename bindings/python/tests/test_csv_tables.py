"""A CSV file with several tables, each below an empty line, and one table that empty lines part."""

import doctwill
import pytest


def load(lines, end="\n", name="report.csv"):
    return doctwill.load_bytes(name, end.join([*lines, ""]).encode())


def tables(doc):
    return [
        (
            t["headers"],
            t["rows"],
            [doc.content[b["start"] : b["end"]] for b in doc.blocks[t["start_block"] : t["end_block"]]],
        )
        for t in doc.tables
    ]


FIRST = ["Part,Weight,Price", "Seal,12,3.50", "Shaft,840,61.00"]


@pytest.mark.parametrize("end", ["\n", "\r\n", "\r"])
@pytest.mark.parametrize("empty", [[""], ["", ""], [",,"], [",,", ""], [" , ,"]])
def test_a_second_table_has_names_of_its_own(end, empty):
    doc = load([*FIRST, *empty, "Town,Pumps,Hours", "Leeds,4,310", "York,2,95"], end)
    first, second = tables(doc)
    assert first[0] == ["Part", "Weight", "Price"]
    assert first[2][:3] == [
        "| Part | Weight | Price |\n| --- | --- | --- |",
        "| Seal | 12 | 3.50 |",
        "| Shaft | 840 | 61.00 |",
    ]
    assert second[0] == ["Town", "Pumps", "Hours"]
    assert second[2] == [
        "| Town | Pumps | Hours |\n| --- | --- | --- |",
        "| Leeds | 4 | 310 |",
        "| York | 2 | 95 |",
    ]
    assert "\n\n| Town | Pumps | Hours |\n| --- |" in doc.content
    # The rows keep their numbers in the file.
    rows = [b["source"]["row"] for b in doc.blocks]
    assert rows == list(range(1, len(rows) + 1)) and doc.metadata["row_count"] == len(rows)
    assert doc.tables[1]["source"] == {"type": "row", "row": rows[-3]}


@pytest.mark.parametrize(
    ("lines", "names"),
    [
        # A title above the names, also with an empty line below it
        (["Pumps by town,,", "Town,Pumps,Hours", "Leeds,4,n/a"], ["Town", "Pumps", "Hours"]),
        (["Pumps by town", "", "Town,Pumps", "Leeds,4", "York,2"], ["Town", "Pumps"]),
        # The same names once more, above words
        (["2025", "Part,Weight,Price", "Seal,unknown,unknown"], ["Part", "Weight", "Price"]),
        # A narrower table needs one column of numbers.
        (["Town,Pumps", "Leeds,4", "York,2"], ["Town", "Pumps"]),
        # Years above amounts
        (["Town,2024,2025", "Leeds,4,5"], ["Town", "2024", "2025"]),
    ],
)
def test_what_begins_a_table(lines, names):
    first, second = tables(load([*FIRST, "", *lines]))
    assert (first[0], second[0]) == (["Part", "Weight", "Price"], names)
    assert first[1] == 3


@pytest.mark.parametrize(
    "lines",
    [
        # More rows, a group of rows with a label, a sum, notes, and words without a number
        ["Bolt,5,0.20", "Nut,2,0.10"],
        ["Small parts,,", "Bolt,5,0.20", "Nut,2,0.10"],
        ["Total,852,64.50"],
        ["Total,852,64.50", "", "Source: stock list"],
        ["Bolt,steel,no price", "Nut,brass,no price"],
        ["Bolt,M5,none", "Nut,5,none"],
        ["Prices are in pounds", "Weights are in grams"],
        # Names without a row
        ["Town,Pumps,Hours"],
    ],
)
def test_an_empty_line_can_part_the_rows_of_one_table(lines):
    doc = load([*FIRST, "", *lines])
    ((names, rows, texts),) = tables(doc)
    assert names == ["Part", "Weight", "Price"]
    assert rows == len(texts) == 3 + len([line for line in lines if line])
    assert "\n\n" not in doc.content


def test_a_table_can_follow_the_last_rows_of_another():
    lines = [
        *FIRST,
        "",
        "Total,852,64.50",
        "",
        "Town,Pumps",
        "Leeds,4",
        "",
        "Depot,Vans,Drivers",
        "North,3,5",
    ]
    assert [(names, rows) for names, rows, _ in tables(load(lines))] == [
        (["Part", "Weight", "Price"], 4),
        (["Town", "Pumps"], 2),
        (["Depot", "Vans", "Drivers"], 2),
    ]


@pytest.mark.parametrize(
    "title", [["Stock list", ""], ["Stock list,,", ",,"], ["Stock list,,", "Depot North,,", ",,", ""]]
)
def test_a_title_stays_with_its_table(title):
    ((names, rows, texts),) = tables(load([*title, *FIRST]))
    assert names == ["Part", "Weight", "Price"]
    assert rows == len(texts) and texts[-1] == "| Shaft | 840 | 61.00 |"


def test_quotes_hold_empty_lines():
    ((_, rows, _),) = tables(load([*FIRST, '"a', "", 'Town,Pumps",4,5', "Bolt,2,3"]))
    assert rows == 5


def test_each_passage_names_the_columns_of_its_table(tmp_path):
    path = tmp_path / "report.csv"
    first = "".join(f"Part {i},{i},{i}.5\n" for i in range(400))
    second = "".join(f"Town {i},{i},{i}\n" for i in range(400))
    path.write_text(f"Part,Weight,Price\n{first}\nTown,Pumps,Hours\n{second}", encoding="utf-8")
    (item,) = doctwill.ingest([path], chunk_size=512)
    assert len(item.chunks) > 4
    for chunk in item.chunks:
        text = chunk["text"]
        assert ("Part | Weight | Price" in text) == ("| Part " in text)
        assert ("Town | Pumps | Hours" in text) == ("| Town " in text)
        assert not ("| Part " in text and "| Town " in text)


def test_cells_count_the_rows_of_their_table():
    doc = doctwill.load_bytes(
        "report.csv",
        "\n".join([*FIRST, "", "Town,Pumps,Hours", "Leeds,4,310"]).encode(),
        include_table_cells=True,
    )
    cells = [[(c["row"], c["column"], c["text"]) for c in t["cells"]] for t in doc.tables]
    assert cells[0][0] == (1, 1, "Part") and cells[0][-1] == (3, 3, "61.00")
    assert cells[1] == [
        (1, 1, "Town"),
        (1, 2, "Pumps"),
        (1, 3, "Hours"),
        (2, 1, "Leeds"),
        (2, 2, "4"),
        (2, 3, "310"),
    ]


def test_other_outputs_have_both_tables(tmp_path):
    path = tmp_path / "report.csv"
    path.write_text(
        "\n".join(["Stock list", "", *FIRST, "", "Town,Pumps,Hours", "Leeds,4,310"]), encoding="utf-8"
    )
    html = doctwill.convert(path, to="html")
    assert html.count("<table") == 2
    for name in ("Part", "Weight", "Price", "Town", "Pumps", "Hours", "Leeds", "310"):
        assert html.count(f">{name}<") == 1
