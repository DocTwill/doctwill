"""Plain text files have tables that people and programs draw with signs."""

import time

import doctwill
import pytest

FRAME = """\
mysql> SELECT * FROM parts;
+----+-------------+-------+
| id | name        | price |
+----+-------------+-------+
|  1 | Pump | seal | 12.50 |
|  2 | Shaft       |  NULL |
|  3 |             |  7.00 |
+----+-------------+-------+
3 rows in set (0.00 sec)
"""
GRID = """\
Costs of the plant

+------------------+-----------------+
| Item             | Remark          |
+==================+=================+
| Pump with a long | ordered twice   |
| name             |                 |
+------------------+-----------------+
| Seal             | - spare         |
|                  | - R&D <blue>    |
+------------------+-----------------+

End
"""
BOX = """\
┏━━━━━━━┳━━━━━┓
┃ Name  ┃ Age ┃
┡━━━━━━━╇━━━━━┩
│ 王小明│  41 │
│ Bob   │   7 │
└───────┴─────┘
"""
SIMPLE = """\
Versions
========

=======  ==================
Django   Python
=======  ==================
5.2      3.10, 3.11,
         3.12
6.0      3.12, 3.13 (added in 6.0.1)
=======  ==================

End
"""
DASHES = """\
Name       Id Path
----       -- ----
powershell 12 C:\\Program Files\\PowerShell
cmd         7 C:\\Windows
"""
AMOUNTS = """\
Results of the year

                         Three months ended
                        March        March
                         2023         2024
                      ----------   ----------
Net sales             $   12,345   $   13,456
Cost of sales             (7,890)      (8,001)
                      ----------   ----------
Gross profit               4,455        5,455

End
"""
BARS = """\
 key |      effect
-----+-------------------
 c   | nearest entry
 g   | first | last entry
(2 rows)
"""
TYPED = """\
|Part|Steel|
|---|:-:|
|Seal|grade 4|
|Shaft|grade 5|
"""
# Frames that people draw: the line at the top has no corners, or a title stands in the frame.
BOXED = """\
+-------------------+
| Node  |  Software |
+-------+-----------+
| TOR   |  V7.3 of  |
|       |  March    |
+-------+-----------+
| ODIN  |  V8       |
|       |           |
+-------------------+
"""
# Only the first cell of a row takes two lines.
LONG = """\
+--------------------+-----+
|                    | Use |
+--------------------+-----+
| Allows a change of | 301 |
| POST to GET        |     |
| Keeps the method   | 307 |
| (new)              |     |
+--------------------+-----+
"""
TITLED = """\
+-------------------+
|      SYSTEMS      |
| Node  |  Software |
+-------+-----------+
| TOR   |  V7.3     |
| ODIN  |  V8       |
+-------+-----------+
"""


@pytest.mark.parametrize(
    ("text", "rows", "names", "lines"),
    [
        (
            FRAME,
            [
                ["id", "name", "price"],
                ["1", "Pump | seal", "12.50"],
                ["2", "Shaft", "NULL"],
                ["3", "", "7.00"],
            ],
            True,
            [2, 8],
        ),
        (
            GRID,
            [
                ["Item", "Remark"],
                ["Pump with a long name", "ordered twice"],
                ["Seal", "- spare\n- R&D <blue>"],
            ],
            True,
            [3, 11],
        ),
        (BOX, [["Name", "Age"], ["王小明", "41"], ["Bob", "7"]], True, [1, 6]),
        (
            SIMPLE,
            [["Django", "Python"], ["5.2", "3.10, 3.11,\n3.12"], ["6.0", "3.12, 3.13 (added in 6.0.1)"]],
            True,
            [4, 10],
        ),
        (
            DASHES,
            [
                ["Name", "Id", "Path"],
                ["powershell", "12", r"C:\Program Files\PowerShell"],
                ["cmd", "7", r"C:\Windows"],
            ],
            True,
            [1, 4],
        ),
        (
            AMOUNTS,
            [
                ["", "March 2023", "March 2024"],
                ["Net sales", "$ 12,345", "$ 13,456"],
                ["Cost of sales", "(7,890)", "(8,001)"],
                ["Gross profit", "4,455", "5,455"],
            ],
            True,
            [4, 10],
        ),
        (BARS, [["key", "effect"], ["c", "nearest entry"], ["g", "first | last entry"]], True, [1, 4]),
        (TYPED, [["Part", "Steel"], ["Seal", "grade 4"], ["Shaft", "grade 5"]], True, [1, 4]),
        (BOXED, [["Node", "Software"], ["TOR", "V7.3 of March"], ["ODIN", "V8"]], True, [1, 9]),
        (TITLED, [["Node", "Software"], ["TOR", "V7.3"], ["ODIN", "V8"]], True, [3, 7]),
        (
            LONG,
            [
                ["", "Use"],
                ["Allows a change of POST to GET", "301"],
                ["Keeps the method (new)", "307"],
            ],
            True,
            [1, 8],
        ),
        # A line below each row, and numbers in the first one: it holds no names.
        ("+---+---+\n| a | 1 |\n+---+---+\n| b | 2 |\n+---+---+\n", [["a", "1"], ["b", "2"]], False, [1, 5]),
        ("---  ---\na      1\nb      2\n---  ---\n", [["a", "1"], ["b", "2"]], False, [1, 4]),
    ],
)
def test_a_drawn_table_is_a_table(text, rows, names, lines):
    doc = doctwill.load_bytes("note.txt", text.encode(), include_table_cells=True)
    (table,) = doc.tables
    found = [[""] * table["columns"] for _ in range(table["rows"])]
    for cell in table["cells"]:
        found[cell["row"] - 1][cell["column"] - 1] = cell["text"]
    assert found == rows
    assert table["headers"] == (rows[0] if names else [])
    assert table["source"] == {"type": "lines", "first": lines[0], "last": lines[1]}
    # The lines around the table stay, and an empty line parts them from it.
    start, end = doc.blocks[table["start_block"]]["start"], doc.blocks[table["end_block"] - 1]["end"]
    before, after = doc.content[:start], doc.content[end:]
    assert before == "" or before.endswith("\n\n")
    assert after in ("", "\n") or after.startswith("\n\n")
    around = text.split("\n")[: lines[0] - 1] + text.split("\n")[lines[1] :]
    around = [line for line in around if line and set(line) != {"="}]
    assert [line.removeprefix("# ") for line in (before + after).split("\n") if line] == around


@pytest.mark.parametrize(
    "text",
    [
        # A packet with a ruler for its bits, and cells that take several columns
        "+-+-+-+-+-+-+-+-+\n|Version|  IHL  |\n+-+-+-+-+-+-+-+-+\n|  TTL  | Prot. |\n+-+-+-+-+-+-+-+-+",
        "+-----+-----+-----+\n| Wrd | 31  | 15  |\n+-----+-----+-----+\n|  0  |   D_ID    |\n+-----+-----+-----+",
        "+---+---+\n| a | b |\n+---+---+\n| c | d |\n|   +---+\n|   | e |\n+---+---+\n| f | g |\n+---+---+",
        # Boxes, one with two parts, and arrows between two names
        "+-----+     +-----+\n| CNC |     | PNC |\n+-----+     +-----+\n   |           |\n   +-----------+",
        "+-----+-----+\n| CNC | PNC |\n+-----+-----+\n   |     |",
        "Client          Server\n------          ------\nHello    ---->\n        <----    Hello",
        "  |        |\n  |--------|--------\n  |  text  |",
        # A frame that nothing closes, and one without a value
        "+----+----+\n| a  | b  |\n+----+----+\n| c  | d  |\n\nText",
        "+----+----+\n|    |    |\n+----+----+\n|    |    |\n+----+----+",
        # Titles, parts of a text, a list, options, and words that do not keep to the columns
        "First title\n-----------\n\nText",
        "Before\n- - - - - - - -\nAfter",
        "- one\n- two\n--  ---",
        "Usage: tool [a|b]\n--all | --none\n  shows a | b",
        "Name    Value\n----    -----\nThese words run through both of the columns.\n",
        "Name    Value\n----    -----\n\nText",
    ],
)
def test_other_drawings_stay_as_they_are(text):
    doc = doctwill.load_bytes("note.txt", text.encode())
    assert not doc.tables
    lines = [line for line in text.split("\n") if set(line) != {"-"}]
    assert doc.content.replace("# ", "").split("\n") == lines


def test_a_table_of_a_text_names_its_columns_in_each_passage():
    rows = "\n".join(f"| part {n:<4} | steel grade {n:<3} |" for n in range(60))
    rule = "+-----------+-----------------+"
    text = f"Stock\n\n{rule}\n| Part      | Material        |\n{rule}\n{rows}\n{rule}\n\nEnd"
    doc = doctwill.load_bytes("stock.txt", text.encode())
    tables = [p["text"] for p in doc.passages(max_chars=300) if "steel" in p["text"]]
    assert len(tables) > 5
    assert all(
        text.startswith(("| Part | Material |\n| --- | --- |\n", "Part | Material\n")) for text in tables
    )
    row = next(block for block in doc.blocks if "part 7 " in doc.content[block["start"] : block["end"]])
    assert (row["kind"], row["source"]) == ("table_row", {"type": "lines", "first": 13, "last": 13})


def test_tables_after_each_other_and_a_page_break_in_one():
    rule = "+-----+-----+"
    text = f"{rule}\n| a   | b   |\n{rule}\n| 1   | 2   |\n\n\x0c\n\n| 3   | 4   |\n{rule}\n\n{rule}\n| c   | d   |\n{rule}\n| 5   | 6   |\n{rule}\nEnd"
    doc = doctwill.load_bytes("pages.txt", text.encode())
    assert [(t["headers"], t["rows"]) for t in doc.tables] == [(["a", "b"], 3), (["c", "d"], 2)]
    assert doc.content.endswith("| 5 | 6 |\n\nEnd")


@pytest.mark.parametrize(
    "unit",
    [
        "+---+---+\n| a | b |\n",
        "+---+---+\n|   |   |\n",
        "+---+---+\n| a | b |\n\n",
        "+---+---+\n| a |   |\n+---+   +\n",
        "==  ===\na   b\n",
        "a   b\n--  ---\n",
        "a | b\n--|---\n",
        "|" * 9 + "\n" + "-|" * 9 + "\n",
    ],
)
def test_long_drawings_take_no_more_than_their_length(unit):
    text = unit * (400_000 // len(unit)) + "This line keeps to no column at all, and ends it."
    start = time.perf_counter()
    doctwill.load_bytes("long.txt", text.encode())
    assert time.perf_counter() - start < 5
