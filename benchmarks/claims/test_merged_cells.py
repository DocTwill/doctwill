"""Rule 15's programs on tables made here: for every way in which a reader writes a merged cell, an output that must pass
and one that must fail; and small files whose merged cells are known."""

import fcntl
import gzip
import hashlib
import importlib
import itertools
import json
import math
import random
import sys
from io import BytesIO
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile

import pytest

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "engines"), str(HERE.parent)]
cells = importlib.import_module("merged_cells")
truth = importlib.import_module("merged_truth")

# The table of the examples:
#
#   Branch      | Spring        | Autumn
#   (2 x 2)     | Sales | Costs | Orders | Refunds
#   North | Oslo   | 101 | 102 | 103 | 104
#         | Bergen | 201 | 202 | 203 | 204
#   South | Rome   | 301 | 302 | 303 | 304
#         | Bari   | 401 | 402 | 403 | 404
HEAD = [(0, 0, 2, 2, "Branch"), (0, 2, 1, 2, "Spring"), (0, 4, 1, 2, "Autumn")]
HEAD += [(1, c, 1, 1, t) for c, t in ((2, "Sales"), (3, "Costs"), (4, "Orders"), (5, "Refunds"))]
ROWS = [("North", "Oslo", 1), (None, "Bergen", 2), ("South", "Rome", 3), (None, "Bari", 4)]
BODY = [(2, 0, 2, 1, "North"), (4, 0, 2, 1, "South")]
BODY += [(2 + i, 1, 1, 1, city) for i, (_, city, _) in enumerate(ROWS)]
BODY += [(2 + i, 2 + j, 1, 1, f"{n}0{j + 1}") for i, (_, _, n) in enumerate(ROWS) for j in range(4)]
TABLE = truth.Table("t", 6, 6, [truth.Cell(*x) for x in HEAD + BODY])
GOOD, BAD = truth.pairs([TABLE])


def names(rows):
    return {(p.way, p.texts[0], p.texts[1], p.texts[2]) for p in rows}


def judge(body, form="markdown", lenient=False):
    """The texts of the pairs kept and of the false pairs shown."""
    kept, false = cells.judged(body, GOOD, BAD, form, lenient=lenient)
    return {f"{p.texts[0]}>{p.texts[1]}" for p, ok in zip(GOOD, kept, strict=True) if ok}, {
        f"{p.texts[0]}>{p.texts[1]}" for p, ok in zip(BAD, false, strict=True) if ok
    }


ACROSS = {"Branch>Oslo", "Spring>Costs", "Autumn>Refunds"}
DOWN = {"Branch>Sales", "North>Bergen", "South>Bari"}
EVERY = ACROSS | DOWN


def test_the_pairs_of_the_example():
    assert names(GOOD) == {
        ("across", "Branch", "Oslo", "North"),
        ("across", "Spring", "Costs", "Sales"),
        ("across", "Autumn", "Refunds", "Orders"),
        ("down", "Branch", "Sales", "Spring"),
        ("down", "North", "Bergen", "Oslo"),
        ("down", "South", "Bari", "Rome"),
    }
    assert {(p.way, *p.texts[:2]) for p in BAD} == {
        ("across", "Branch", "101"),
        ("across", "Spring", "Oslo"),
        ("across", "Spring", "Orders"),
        ("across", "Autumn", "Costs"),
        ("down", "Branch", "101"),
        ("down", "North", "Sales"),
        ("down", "North", "Rome"),
        ("down", "South", "Bergen"),
    }
    assert {p.shape for p in GOOD if p.texts[0] == "Branch"} == {"block"}


# ------------------------------------------------------------------------------------------- the ways of writing it


def markdown(rows, rule_after=1):
    lines = ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join([*lines[:rule_after], "|" + "---|" * len(rows[0]), *lines[rule_after:]])


def values(n):
    return [f"{n}0{j}" for j in range(1, 5)]


SPANS = (
    '<table><tr><th rowspan="2" colspan="2">Branch</th><th colspan="2">Spring</th><th colspan="2">Autumn</th></tr>'
    "<tr><th>Sales</th><th>Costs</th><th>Orders</th><th>Refunds</th></tr>"
    '<tr><td rowspan="2">North</td><td>Oslo</td>{}</tr><tr><td>Bergen</td>{}</tr>'
    '<tr><td rowspan="2">South</td><td>Rome</td>{}</tr><tr><td>Bari</td>{}</tr></table>'
).format(*("".join(f"<td>{v}</td>" for v in values(n)) for n in range(1, 5)))


def test_html_spans():
    assert judge("Some text\n\n" + SPANS + "\n\nmore") == (EVERY, set())
    # Without the spans of the labels the rows below slip to the left: only the heading of the label columns stays right.
    assert judge(SPANS.replace(' rowspan="2"', ""))[0] == {"Branch>Oslo"}
    # A span that ends one column too early loses the pair, one that is too wide shows a false one.
    assert "Spring>Costs" not in judge(SPANS.replace('colspan="2">Spring', 'colspan="1">Spring'))[0]
    assert "Spring>Orders" in judge(SPANS.replace('colspan="2">Spring', 'colspan="3">Spring'))[1]


REPEATED = markdown(
    [
        ["Branch", "Branch", "Spring", "Spring", "Autumn", "Autumn"],
        ["Branch", "Branch", "Sales", "Costs", "Orders", "Refunds"],
        ["North", "Oslo", *values(1)],
        ["North", "Bergen", *values(2)],
        ["South", "Rome", *values(3)],
        ["South", "Bari", *values(4)],
    ]
)


def test_repeated_text():
    assert judge(REPEATED) == (EVERY, set())
    too_far = REPEATED.replace("| Spring | Spring | Autumn |", "| Spring | Spring | Spring |")
    assert judge(too_far)[1] == {"Spring>Orders"}
    # The label repeated once too often, and the cities that move with it.
    label = REPEATED.replace("| South | Rome", "| North | Rome")
    assert judge(label)[1] == {"North>Rome"}
    assert judge(label)[0] == EVERY - {"South>Bari"}


BLANK = markdown(
    [
        ["Branch", "", "Spring", "", "Autumn", ""],
        ["", "", "Sales", "Costs", "Orders", "Refunds"],
        ["North", "Oslo", *values(1)],
        ["", "Bergen", *values(2)],
        ["South", "Rome", *values(3)],
        ["", "Bari", *values(4)],
    ]
)


def test_empty_cells_pass_only_in_the_lenient_count():
    assert judge(BLANK) == (set(), set())
    assert judge(BLANK, lenient=True) == (EVERY, set())
    # Where the next heading is missing as well, the lenient reading reaches too far, and that is counted.
    kept, false = judge(BLANK.replace("Autumn", ""), lenient=True)
    assert "Spring>Orders" in false and "Autumn>Refunds" not in kept


ARROWS = markdown(
    [
        ["Branch", "\u2190", "Spring", "\u2190", "Autumn", "\u2190"],
        ["\u2191", "\u2190", "Sales", "Costs", "Orders", "Refunds"],
        ["North", "Oslo", *values(1)],
        ["\u2191", "Bergen", *values(2)],
        ["South", "Rome", *values(3)],
        ["\u2191", "Bari", *values(4)],
    ]
)


def test_an_arrow_alone_stands_for_the_text_on_its_left_or_above_it():
    assert judge(ARROWS) == judge(REPEATED) == (EVERY, set())
    assert judge(ARROWS.replace("| \u2191 | \u2190 | Sales", "| \u2191 | **\u2191** | Sales")) == (
        EVERY,
        set(),
    )
    # An arrow too many is the same fault as a text that is repeated once too often.
    far = judge(ARROWS.replace("| Autumn | \u2190 |", "| \u2190 | Autumn |"))
    assert far == judge(REPEATED.replace("| Autumn | Autumn |", "| Spring | Autumn |"))
    assert far == (EVERY - {"Autumn>Refunds"}, {"Spring>Orders"})
    # It reads in its own direction only, and says nothing where nothing stands there.
    assert judge(ARROWS.replace("Spring | \u2190", "Spring | \u2191")) == (EVERY - {"Spring>Costs"}, set())
    # An empty cell stays an empty cell, and an arrow beside other words is a part of them.
    assert judge(ARROWS.replace("Spring | \u2190", "Spring | "))[0] == EVERY - {"Spring>Costs"}
    assert judge(ARROWS.replace("Spring | \u2190", "Spring | \u2190 back"))[0] == EVERY - {"Spring>Costs"}


def test_an_arrow_alone_in_html_and_in_the_cells_of_a_converter():
    row = "<tr>" + "<td><p>{}</p></td>" * 6 + "</tr>"
    lines = [[c.strip() for c in x.strip("|").split("|")] for x in ARROWS.split("\n") if "---" not in x]
    assert judge("<table>" + "".join(row.format(*x) for x in lines) + "</table>") == (EVERY, set())
    # The nearest cell on the left can be one that reaches down from a row above.
    spans = SPANS.replace("<td>Bergen</td>", "<td>\u2190</td>").replace("<td>Bari</td>", "<td>\u2191</td>")
    texts = [x[4] for x in cells.grids(spans, "markdown")[0][0].cells]
    assert (
        texts.count("North") == texts.count("Rome") == 2 and "\u2190" not in texts and "\u2191" not in texts
    )
    # The cells of a converter come in any order.
    body = [[r, c, 1, 1, text] for r, line in enumerate(lines) for c, text in enumerate(line)]
    assert judge(json.dumps([[6, 6, body[::-1]]]), "structured") == (EVERY, set())


def test_by_the_rule_of_032_an_arrow_is_a_sign_like_any_other():
    signs = ARROWS.replace("\u2190", "=").replace("\u2191", "=")
    before = judge(cells.without_arrows(ARROWS))
    assert before == judge(signs) and before[0] < EVERY
    for lenient in (False, True):
        for body in (json.dumps([ARROWS]), json.dumps([ARROWS], ensure_ascii=False)):
            assert judge(body, "passages", lenient) == (EVERY, set())
            assert judge(cells.without_arrows(body, "passages"), "passages", lenient)[0] == before[0]
    # Only JSON writes an arrow as an escape; in Markdown these are the words of the file.
    assert cells.without_arrows("a \\u2190 b") == "a \\u2190 b"
    assert cells.without_arrows("nothing to do") == "nothing to do"


def test_an_arrow_before_an_amount_is_that_amount():
    rows = [["Machine", "North", "South", "West"], ["Hammer"], ["Weight", "71", "82", "93"]]
    filled = [(r, c, 1, 1, text) for r, row in enumerate(rows) for c, text in enumerate(row)]
    for amount in ("5,000", "12 %", "$1.2M"):
        good, bad = truth.pairs([table(3, 4, *filled, (1, 1, 1, 3, amount))])
        assert [p.texts[:2] for p in good] == [[amount, "82"], [amount, "93"]]
        for again, right in (
            (f"\u2190{amount}", True),
            ("\u2190", True),
            ("\u21906,111", False),
            ("", False),
        ):
            body = markdown([rows[0], ["Hammer", amount, again, again], rows[2]])
            for text, form in ((body, "markdown"), (passages(body), "passages")):
                kept, false = cells.judged(text, good, bad, form)
                assert kept == [right, right] and not any(false), (amount, again, form)


def test_empty_cells_of_xhtml():
    row = "<tr>" + "<td><p>{}</p></td>" * 6 + "</tr>"
    lines = [[c.strip() for c in x.strip("|").split("|")] for x in BLANK.split("\n") if "---" not in x]
    body = (
        "<html><body><table><tbody>"
        + "".join(row.format(*x) for x in lines)
        + "</tbody></table></body></html>"
    )
    body = body.replace("<td><p></p></td>", "<td />")
    assert judge(body) == (set(), set())
    assert judge(body, lenient=True) == (EVERY, set())
    # Tika's Word tables leave the covered cells out: the rows slip, and the lenient reading is wrong as well.
    slipped = body.replace("Spring</p></td><td />", "Spring</p></td>")
    kept, false = judge(slipped, lenient=True)
    assert "Spring>Costs" not in kept and false == {"Autumn>Costs"}


def test_nan_and_unnamed():
    frame = markdown(
        [
            ["Branch", "Unnamed: 1", "Spring", "Unnamed: 3", "Autumn", "Unnamed: 5"],
            ["NaN", "NaN", "Sales", "Costs", "Orders", "Refunds"],
            ["North", "Oslo", *values(1)],
            ["NaN", "Bergen", *values(2)],
            ["South", "Rome", *values(3)],
            ["NaN", "Bari", *values(4)],
        ]
    )
    assert judge(frame) == (set(), set())
    assert judge(frame, lenient=True) == (EVERY, set())


def test_pandas_numbers_repeated_names():
    frame = REPEATED.replace(
        "| Branch | Branch | Spring | Spring | Autumn | Autumn |",
        "| Branch | Branch.1 | Spring | Spring.1 | Autumn | Autumn.1 |",
        1,
    )
    assert judge(frame) == (EVERY, set())
    # ".1" belongs to the name where the bare name did not come before.
    assert "Spring>Costs" not in judge(frame.replace("| Spring | Spring.1 |", "| Season | Spring.1 |"))[0]
    assert cells.named_once(["Q", "Q.1", "v1.2", "Q.2"]) == ["Q", "Q", "v1.2", "Q"]


@pytest.mark.parametrize("mark", [" / ", " - ", ".", " \u203a ", "<br>", ": ", " > "])
def test_joined_names(mark):
    top = ["Branch", "Branch", *(a + mark + b for a, b in (("Spring", "Sales"), ("Spring", "Costs")))]
    top += [a + mark + b for a, b in (("Autumn", "Orders"), ("Autumn", "Refunds"))]
    rows = [top, ["North", "Oslo", *values(1)], ["North", "Bergen", *values(2)]]
    rows += [["South", "Rome", *values(3)], ["South", "Bari", *values(4)]]
    assert judge(markdown(rows)) == (EVERY, set())
    # Without the upper name nothing says it, and the lower name before the upper one does not either.
    bare = markdown([["Branch", "Branch", "Spring", "Sales", "Costs", "Autumn"], *rows[1:]])
    assert not judge(bare)[0] & {"Spring>Costs", "Autumn>Refunds"}
    turned = [mark.join(reversed(x.split(mark))) if mark in x else x for x in top]
    assert not judge(markdown([turned, *rows[1:]]))[0] & {"Spring>Costs", "Autumn>Refunds"}
    wrong = markdown(
        [[x.replace("Autumn" + mark + "Orders", "Spring" + mark + "Orders") for x in top], *rows[1:]]
    )
    assert judge(wrong)[1] == {"Spring>Orders"}


def test_names_joined_with_spaces():
    top = ["Branch", "Branch", "Spring Sales", "Spring Costs", "Autumn Orders", "Autumn Refunds"]
    rows = [["North", "Oslo", *values(1)], ["North", "Bergen", *values(2)]]
    rows += [["South", "Rome", *values(3)], ["South", "Bari", *values(4)]]
    assert judge(markdown([top, *rows])) == (EVERY, set())
    # Words that the file does not hold, before or after, make another name of it.
    assert (
        "Spring>Costs" not in judge(markdown([[x.replace("Spring", "Early Spring") for x in top], *rows]))[0]
    )
    assert "Spring>Costs" not in judge(markdown([[x.replace("Costs", "Costs paid") for x in top], *rows]))[0]
    assert (
        "Spring>Costs"
        not in judge(markdown([[x.replace("Spring Costs", "Costs Spring") for x in top], *rows]))[0]
    )
    # A date or a year after the heading can be written in many ways.
    found = [
        (0, 0, 1, 2, "Months ended"),
        (0, 2, 1, 1, "Note"),
        (1, 0, 1, 1, "1/1/2024"),
        (1, 1, 1, 1, "1/1/2023"),
    ]
    found += [(1, 2, 1, 1, "n"), (2, 0, 1, 1, "a"), (2, 1, 1, 1, "b"), (2, 2, 1, 1, "c")]
    cells_ = [truth.Cell(*x, "date") if x[4].startswith("1/1") else truth.Cell(*x) for x in found]
    good, bad = truth.pairs([truth.Table("t", 3, 3, cells_)])
    assert [p.texts for p in good] == [["Months ended", "b", "a"]]
    for top, kept in (
        (["Months ended 2024-01-01", "Months ended 2023-01-01", "Note"], [True]),
        (["Months ended early", "Months ended late", "Note"], [False]),
    ):
        assert cells.judged(markdown([top, ["a", "b", "c"]]), good, bad)[0] == kept


def test_columns_that_a_reader_ran_together_show_no_pair():
    texts = [x[4] for x in HEAD + BODY]
    # The whole table in one cell shows nothing: neither a pair nor a false one, whatever the order of its texts.
    for order in (texts, texts[::-1], sorted(texts)):
        assert judge(f"| {'  '.join(order)} |\n|---|") == (set(), set())
        assert judge(json.dumps([[1, 1, [[0, 0, 1, 1, " ".join(order)]]]]), "structured") == (set(), set())
    # Nor a header whose two groups stand in one cell: Spring stands before Orders there as it does before Costs.
    body = [["North", "Oslo", "101 102 103 104"], ["South", "Rome", "301 302 303 304"]]
    kept, false = judge(markdown([["Branch", "Branch", "Spring Autumn Sales Costs Orders Refunds"], *body]))
    assert not {"Spring>Costs", "Autumn>Refunds"} & kept
    assert not {"Spring>Orders", "Autumn>Costs"} & false
    # A cell with one group and nothing from beside it shows what the merged cell covers.
    body = [["North", "Oslo", "101 102", "103 104"], ["South", "Rome", "301 302", "303 304"]]
    kept, false = judge(
        markdown([["Branch", "Branch", "Spring Sales Costs", "Autumn Orders Refunds"], *body])
    )
    assert {"Spring>Costs", "Autumn>Refunds"} <= kept
    assert not {"Spring>Orders", "Autumn>Costs"} & false
    # A value from beside the merged cell alone with its text is a false pair, as before.
    body = [["North", "Oslo", *values(1)], ["South", "Rome", *values(3)]]
    slipped = ["Branch", "Branch", "Sales", "Spring Costs", "Spring Orders", "Autumn Refunds"]
    assert judge(markdown([slipped, *body]))[1] == {"Spring>Orders"}


@pytest.mark.parametrize("mark", [" / ", " - ", ".", " "])
def test_a_heading_between_the_two_is_a_part_of_the_name(mark):
    # Year stands over First and Second, First over b1 and b2: `Year / First / b2` ties b2 to both.
    rows = [(0, 0, 1, 4, "Year"), (0, 4, 1, 1, "Note"), (1, 0, 1, 2, "First"), (1, 2, 1, 2, "Second")]
    rows += [(1, 4, 1, 1, "more")] + [(2, c, 1, 1, t) for c, t in enumerate(("b1", "b2", "c1", "c2", "d1"))]
    rows += [(3, c, 1, 1, str(n)) for c, n in enumerate((11, 12, 13, 14, 15))]
    found = truth.Table("t", 4, 5, [truth.Cell(*x) for x in rows])
    good, bad = truth.pairs([found])
    assert [p.texts[:2] for p in good] == [
        ["Year", "b2"],
        ["Year", "Second"],
        ["First", "b2"],
        ["Second", "c2"],
    ]
    top = [
        ["Year", "First", "b1"],
        ["Year", "First", "b2"],
        ["Year", "Second", "c1"],
        ["Year", "Second", "c2"],
    ]
    top = [mark.join(x) for x in (*top, ["Note", "more", "d1"])]
    assert cells.judged(markdown([top, ["11", "12", "13", "14", "15"]]), good, bad) == (
        [True] * 4,
        [False] * len(bad),
    )


def test_a_name_is_not_a_part_of_a_longer_word():
    body = REPEATED.replace("| Spring | Spring |", "| Springfield | Offspring Spring |")
    assert "Spring>Costs" not in judge(body)[0]


def test_a_row_of_dashes_belongs_to_the_table():
    # Excel files write "-" for nothing. Such a row does not open a new table below it.
    dashes = REPEATED.replace("| North | Oslo", "| - | - | - | - | - | - |\n| North | Oslo")
    assert judge(dashes) == (EVERY - {"Branch>Oslo"} | {"Branch>Oslo"}, set())
    # A real rule does: the heading of the first table is not above the values of the second.
    second = REPEATED.replace(
        "| Branch | Branch | Sales",
        "| x | x | x | x | x | x |\n|---|---|---|---|---|---|\n| Branch | Branch | Sales",
    )
    assert "Spring>Costs" not in judge(second)[0]


# --------------------------------------------------------------------------------------------- passages of ingest()


def passages(*texts):
    return json.dumps(texts)


ADDRESSED = "\n".join(  # noqa: FLY002 - one row of the passage in each line
    [
        "R1C1:R2C2=Branch | R1C3:R1C4=Spring | R1C5:R1C6=Autumn",
        "R2C3=Sales | R2C4=Costs | R2C5=Orders | R2C6=Refunds",
        "R3C1:R4C1=North | R3C2=Oslo | R3C3=101 | R3C4=102 | R3C5=103 | R3C6=104",
        "R4C2=Bergen | R4C3=201 | R4C4=202 | R4C5=203 | R4C6=204",
        "R5C1:R6C1=South | R5C2=Rome | R5C3=301 | R5C4=302 | R5C5=303 | R5C6=304",
        "R6C2=Bari | R6C3=401 | R6C4=402 | R6C5=403 | R6C6=404",
    ]
)


def test_cell_addresses():
    assert judge(passages(ADDRESSED), "passages") == (EVERY, set())
    short = ADDRESSED.replace("R1C3:R1C4=Spring", "R1C3=Spring").replace("R5C1:R6C1=South", "R5C1=South")
    assert judge(passages(short), "passages") == (EVERY - {"Spring>Costs", "South>Bari"}, set())
    assert judge(passages(ADDRESSED.replace("R1C3:R1C4", "R1C3:R1C5")), "passages")[1] == {"Spring>Orders"}


def test_a_tie_needs_one_passage():
    lines = ADDRESSED.split("\n")
    assert judge(passages("\n".join(lines[:1]), "\n".join(lines[1:])), "passages")[0] == {
        "North>Bergen",
        "South>Bari",
    }
    # With the headings again in the second passage, everything is there.
    assert judge(passages("\n".join(lines[:3]), "\n".join(lines[:2] + lines[2:])), "passages")[0] == EVERY


def test_names_before_an_address():
    line = "Branch R{0}C1={1} | Branch R{0}C2={2} | Spring / Sales R{0}C3={3}01 | Spring / Costs R{0}C4={3}02"
    line += " | Autumn / Orders R{0}C5={3}03 | Autumn / Refunds R{0}C6={3}04"
    text = "\n".join(
        line.format(i + 3, a, b, n)
        for i, (a, b, n) in enumerate((("North", *ROWS[0][1:]), ("North", *ROWS[1][1:])))
    )
    kept, false = judge(passages(text), "passages")
    assert kept == {"Branch>Oslo", "Spring>Costs", "Autumn>Refunds", "North>Bergen"} and not false
    assert "Spring>Costs" not in judge(passages(text.replace("Spring / Costs", "Costs")), "passages")[0]
    assert (
        "Spring>Orders" in judge(passages(text.replace("Autumn / Orders", "Spring / Orders")), "passages")[1]
    )


def test_the_line_right_above_an_addressed_row():
    text = "R3C1:R4C1=North | R3C2=Oslo\n\nR5C1:R6C1=South | R5C2=Rome\nNorth\nR4C2=Bergen | R4C3=201"
    split = "R3C1=North | R3C2=Oslo\nNorth\nR4C2=Bergen | R4C3=201"
    assert "North>Bergen" in judge(passages(text), "passages")[0]
    assert "North>Bergen" in judge(passages(split), "passages")[0]
    # Two lines above says nothing about this row.
    far = split.replace("North\nR4C2", "North\nR9C9=x\nR4C2")
    assert "North>Bergen" not in judge(passages(far), "passages")[0]


SHEET = "\n".join(  # noqa: FLY002 - one row of the passage in each line
    [
        "Report!A1:F6",
        "Branch | Branch | Spring | Spring | Autumn | Autumn",
        "Branch | | Sales | Costs | Orders | Refunds",
        "North | Oslo | 101 | 102 | 103 | 104",
        "North | Bergen | 201 | 202 | 203 | 204",
        "South | Rome | 301 | 302 | 303 | 304",
        "South | Bari | 401 | 402 | 403 | 404",
    ]
)


def test_rows_of_a_worksheet_passage():
    assert judge(passages(SHEET), "passages") == (EVERY, set())
    assert judge(passages(SHEET.replace("Report!A1:F6", "'My report'!A1:F6 \u203a Title")), "passages") == (
        EVERY,
        set(),
    )
    kept, _ = judge(
        passages(SHEET.replace("Spring | Spring", "Spring | ").replace("North | Bergen", " | Bergen")),
        "passages",
    )
    assert kept == EVERY - {"Spring>Costs", "North>Bergen"}
    # Two tables in one passage stay two tables.
    halves = SHEET.replace("\nNorth | Oslo", "\n\nReport!A3:F6\nNorth | Oslo")
    assert judge(passages(halves), "passages")[0] == {
        "Spring>Costs",
        "Autumn>Refunds",
        "North>Bergen",
        "South>Bari",
        "Branch>Sales",
    }


def test_arrows_in_the_passages_of_a_worksheet():
    rows = [line.strip("|").strip() for line in ARROWS.split("\n") if "---" not in line]
    assert judge(passages("\n".join(["Report!A1:F6", *rows])), "passages") == (EVERY, set())
    # An arrow stands for a text of its own passage.
    parts = passages("\n".join(["Report!A1:F2", *rows[:2]]), "\n".join(["Report!A4:F4", rows[3]]))
    assert judge(parts, "passages")[0] == {"Branch>Sales", "Spring>Costs", "Autumn>Refunds"}
    # An arrow among the names of the columns gives the name to its own column too.
    named = "Branch | City | Sales | \u2190\nBranch: North | City: Oslo | Sales: 5 | Sales: 7\nBranch: \u2191 | Sales: \u2190"
    (grid,) = cells.grids(passages("Report!A1:D3\n" + named), "passages")[0]
    assert [(x[0], x[1], x[4].strip()) for x in grid.cells[2:]] == [
        *((0, 2, "Sales"), (0, 3, "Sales")),
        *((1, 0, "North"), (1, 1, "Oslo"), (1, 2, "5"), (1, 3, "7")),
        *((2, 0, "North"), (2, 2, "North")),
    ]


def test_name_and_value():
    head = "Branch | Branch | Spring Sales | Spring Costs | Autumn Orders | Autumn Refunds"
    line = "Branch: {} | Spring Sales: {}01 | Spring Costs: {}02 | Autumn Orders: {}03 | Autumn Refunds: {}04"
    rows = [head, "North | Oslo | 101 | 102 | 103 | 104", "North | Bergen | 201 | 202 | 203 | 204"]
    rows += [line.format("South | Branch: Rome", 3, 3, 3, 3), line.format("South | Branch: Bari", 4, 4, 4, 4)]
    kept, false = judge(passages("Report!A1:F6\n" + "\n".join(rows)), "passages")
    # The names are no labels: nothing stands beside "South" but its own row.
    assert {"Spring>Costs", "Autumn>Refunds", "North>Bergen", "South>Bari"} <= kept and not false
    # The name says the column, also where empty cells are left out.
    grid = cells.sheet_rows(
        [
            cells.BAR.split("Branch | City | Costs"),
            cells.BAR.split("Costs: 7"),
            cells.BAR.split("City: Oslo | Costs: 8"),
        ]
    )
    assert [(x[0], x[1], x[4], x[5]) for x in grid[0].cells[3:]] == [
        (1, 2, "7", "Costs"),
        (2, 1, "Oslo", "City"),
        (2, 2, "8", "Costs"),
    ]
    grid = cells.sheet_rows(
        [cells.BAR.split("A long heading of | Costs"), cells.BAR.split("A long head\u2026: 5 | Costs: 6")]
    )
    assert [(x[1], x[4]) for x in grid[0].cells[2:]] == [(0, "5"), (1, "6")]
    # Without a line of names each row stands for itself, and only its own names and values are tied.
    alone = "\n".join(x for x in (rows[3], rows[4]))
    kept, false = judge(passages("Report!A5:F6\n" + alone.replace("Branch: Bari", "City: Bari")), "passages")
    assert kept == {"South>Bari", "Spring>Costs", "Autumn>Refunds"} and not false
    kept, _ = judge(passages("Report!A1:F6\n" + "Spring / Costs: 102 | Spring / Sales: 101"), "passages")
    assert kept == {"Spring>Costs"}


def test_a_label_before_each_of_its_values():
    # A label with one column beside it: ingest() writes it before every value.
    rows = ["North: Oslo", "North: Bergen", "South: Rome", "South: Bari"]
    assert judge(passages("Report!A3:B6\n" + "\n".join(rows)), "passages") == (
        {"North>Bergen", "South>Bari"},
        set(),
    )
    # Only once, it says nothing about the second row; before a value of the next label, it is wrong.
    once = [rows[0], "Bergen", *rows[2:]]
    assert judge(passages("Report!A3:B6\n" + "\n".join(once)), "passages") == ({"South>Bari"}, set())
    far = [*rows[:2], "North: Rome", rows[3]]
    assert judge(passages("Report!A3:B6\n" + "\n".join(far)), "passages")[1] == {"North>Rome"}
    # The same words in the cells of any other output count in the same way.
    table = markdown([["Place"], *([row] for row in rows)])
    assert judge(table) == ({"North>Bergen", "South>Bari"}, set())
    assert judge(table.replace("South: Rome", "North: Rome"))[1] == {"North>Rome"}


def test_structured_cells():
    grid = [6, 6, [[r, c, h, w, t] for r, c, h, w, t in HEAD + BODY]]
    assert judge(json.dumps([grid]), "structured") == (EVERY, set())
    flat = [6, 6, [[r, c, 1, 1, t] for r, c, h, w, t in HEAD + BODY]]
    assert judge(json.dumps([flat]), "structured") == (set(), set())
    assert judge(json.dumps([flat]), "structured", lenient=True) == (set(), set())


# --------------------------------------------------------------------------------------------- how texts are compared


def test_words_about_a_workbook_are_no_table():
    told = "Spring Costs (D3:D6) = 2 x\nSpring\nCosts\nBranch | Oslo"
    assert judge(json.dumps([["formula", told]]), "passages") == (set(), set())
    assert judge(json.dumps([["row", SHEET]]), "passages") == (EVERY, set())
    assert judge(json.dumps([["table", ADDRESSED], ["text", "Spring | Costs"]]), "passages") == (EVERY, set())


def test_rows_with_bars_at_both_ends_are_a_table_without_a_rule():
    rows = "\n".join(line for line in REPEATED.split("\n") if "---" not in line)
    assert rows.count("\n") == REPEATED.count("\n") - 1
    assert judge(json.dumps([["table", rows]]), "passages") == (EVERY, set()) == judge(rows)
    # Below a line without a bar, as ingest() writes the title of a slide.
    assert judge(json.dumps([["table", "A title\n" + rows]]), "passages") == (EVERY, set())
    # Other lines with bars are no table, and neither are the words about a workbook.
    assert judge(rows.replace("\n| ", "\n")) == (set(), set())
    assert judge("\n".join(line.strip("| ") for line in rows.split("\n"))) == (set(), set())
    # In a worksheet the bars at the ends stand for an empty first and an empty last column.
    lines = [" | " + " | ".join(line.split(" | ")) + " | " for line in SHEET.split("\n")[1:]]
    assert all(line.strip()[0] == line.strip()[-1] == "|" for line in lines)
    aside = "Report!A1:H6\n" + "\n".join(lines) + "\n\nReport!A9:B10\nTotal | 1\nRest | 2"
    assert judge(json.dumps([["row", aside]]), "passages") == (EVERY, set())


# ------------------------------------------------------------------------- a heading in a line of its own above a table

merged_titles = importlib.import_module("merged_titles")
CITIES = [["North", "Oslo"], ["North", "Bergen"], ["South", "Rome"], ["South", "Bari"]]
# The table without its first row: what stands above it says nothing about its columns.
LOW = [["Branch", "Branch", "Sales", "Costs", "Orders", "Refunds"]]
LOW += [[*city, *values(n)] for n, city in enumerate(CITIES, 1)]
STRICT = {"Branch>Oslo", "North>Bergen", "South>Bari"}
WIDE = (
    STRICT | {"Spring>Costs"},
    {"Spring>Oslo", "Spring>Orders"},
)  # a title over every column shows false pairs too


def generously(body, form="markdown"):
    return judge(merged_titles.generous(body, form), form)


def as_html(rows):
    return (
        "<table>" + "".join("<tr>" + "".join(f"<td>{x}</td>" for x in r) + "</tr>" for r in rows) + "</table>"
    )


@pytest.mark.parametrize("table", [markdown(LOW), as_html(LOW)], ids=["pipes", "html"])
def test_a_line_above_a_table_covers_its_columns_only_in_the_generous_reading(table):
    for above in (
        "Spring",
        "## Spring\n",
        "**Spring**\n\n<!-- image -->\n\n![](a.png)\n",
        "Spring\n\nSecond\n\nThird\n",
        "| x |\n|---|\n| y |\n\nSpring",
        "<table><tr><td>x</td><td>y</td></tr></table>\n\nSpring",
        "<table><tr><td>Spring</td></tr></table>\n",
    ):
        assert judge(f"{above}\n{table}") == (STRICT, set()), above
        assert generously(f"{above}\n{table}") == WIDE, above
    for above in (
        "Spring\n\nSecond\n\nThird\n\nFourth\n",
        "Spring\n\na | b\n",
        "Spring\n\n| x |\n|---|\n| y |\n",
        "Spring\n\n<table><tr><td>x</td><td>y</td></tr></table>\n",
        "Spring " + "and more words " * 40 + "\n",
    ):
        assert generously(f"{above}\n{table}") == (STRICT, set()), above
    assert generously(f"{table}\n\nSpring") == (STRICT, set())


def test_the_title_of_a_passage_in_the_generous_reading():
    rows = "\n".join(" | ".join(r) for r in LOW)
    for text in (
        f"Report!A2:F6 \u203a Spring\n{rows}",
        f"Report!A2:F6 \u203a The year \u203a Spring\n{rows}",
        f"Report!A2:F6\nSpring\n{rows}",
        f"Report!A1:B1 \u203a No\nTotal | 5\n\nReport!A2:F6 \u203a Spring\n{rows}",
    ):
        for body in (passages(text), json.dumps([["row", text]])):
            assert judge(body, "passages") == (STRICT, set()), text
            assert generously(body, "passages") == WIDE, text
    # The title of another block of the same passage is not its title.
    apart = f"Report!A1:B1 \u203a Spring\nTotal | 5\n\nReport!A2:F6\n{rows}"
    assert generously(passages(apart), "passages") == (STRICT, set())
    slide = json.dumps([["table", "Spring\n" + markdown(LOW)]])
    assert judge(slide, "passages") == (STRICT, set()) and generously(slide, "passages") == WIDE
    words = json.dumps([["workbook", f"Report!A2:F6 \u203a Spring\n{rows}"]])
    assert json.loads(merged_titles.generous(words, "passages")) == json.loads(words)
    assert merged_titles.generous("[[1, 1, []]]", "structured") == "[[1, 1, []]]"


def test_what_the_strict_reading_keeps_is_kept_in_the_generous_one():
    for body, form in (
        (SPANS, "markdown"),
        (REPEATED, "markdown"),
        ("Words\n\n" + REPEATED, "markdown"),
        (passages(ADDRESSED), "passages"),
        (passages(SHEET), "passages"),
        (passages(SHEET.replace("F6", "F6 \u203a Words")), "passages"),
        (json.dumps([["table", "Words\n" + ADDRESSED]]), "passages"),
    ):
        assert judge(body, form) == (EVERY, set()) == generously(body, form), body


def test_only_the_outer_one_of_nested_tables_takes_a_title():
    text = "a <table>b<table>c</table>d<table/></table> e </table> <TABLE x='1'>f</TABLE> <table>g"
    found = [text[i:j] for i, j in merged_titles.outermost(text)]
    assert found == ["<table>b<table>c</table>d<table/></table>", "<TABLE x='1'>f</TABLE>"]
    inner = "<table><tr><td>x<table><tr><td>y</td><td>z</td></tr></table></td></tr></table>"
    assert merged_titles.generous("Spring\n" + inner).count("<td>Spring</td>") == 1


def test_cells_filled_up_with_spaces():
    # Docling fills the cells of a column up to one width.
    wide = "\n".join(
        "|".join(x.ljust(90) if x.strip() and "---" not in x else x for x in line.split("|"))
        for line in REPEATED.split("\n")
    )
    assert judge(wide) == (EVERY, set())
    assert truth.number_keys("605", "General")[0] & truth.forms(" 605" + " " * 80)


def test_signs_spaces_and_markup_do_not_count():
    body = REPEATED.replace("Spring | Spring", "**Spring** | [Spring](http://x.y/z_(1))").replace(
        "Costs", "*Cos&#116;s*<br>"
    )
    assert judge(body.replace("Bergen", "Ber\\-gen").replace("South | Bari", "SOUTH | b a r i")) == (
        EVERY,
        set(),
    )


def test_the_escaped_line_break_of_a_workbook():
    # Excel stores a line break as _x000D_; one reader prints that, the others do not.
    assert truth.key("Net_x000D_\nsales") == truth.key("Net sales") == truth.key("Net_x000d_ sales")
    assert truth.key("a_x1_b") == "ax1b" and truth.key("max_xyz") == "maxxyz"


def test_a_code_that_looks_like_a_huge_number():
    for text in ("12E4567890", "Part 12E4567890", "3E1234567", "1e-999999999"):
        assert truth.forms(text) == {"t:" + truth.key(text)}
        assert truth.number_keys(text, "General")[0] is None
    assert judge(REPEATED.replace("101", "12E4567890"))[0] == EVERY


def test_numbers_are_compared_as_stored_and_as_shown():
    keys, shown, why = truth.number_keys("1234.5678901234567", "#,##0.0")
    assert (shown, why) == ("1,234.6", "")
    for text in ("1,234.6", "1234.5678901234567", "1234.567890", "1.234568e+03", "1 234.6"):
        assert keys & truth.forms(text), text
    # Docling and MarkItDown print the number that Python makes of it.
    assert truth.number_keys("733978.55325336236", "General")[0] & truth.forms("733978.5532533624")
    assert truth.number_keys("0.1", "0.0")[0] & truth.forms("0.1")
    for text in ("1234.7", "12345.678", "123.46", "1235"):
        assert not keys & truth.forms(text), text
    assert truth.number_keys("0.1234", "0.0%")[0] & truth.forms("12.3%")
    assert truth.number_keys("0.1234", "0.0%")[0] & truth.forms("0.1234")
    assert truth.number_keys("7", '0" kg"')[0] & truth.forms("7 kg")
    assert not truth.number_keys("7", '0" kg"')[0] & truth.forms("7 lb")
    for raw, code, why in (
        ("45000", "yyyy-mm-dd", "date"),
        ("0", "0.0", "zero"),
        ("0.001", "0.0", "zero"),
        ("5", ";;;", "hidden"),
        ("5000", "0,", "scaled"),
    ):
        assert truth.number_keys(raw, code)[0] is None and truth.number_keys(raw, code)[2] == why
    assert truth.key("1.23") != truth.key("12.3") and truth.key("1,234") == truth.key("1234")


PHONE = r"[<=9999999]###\-####;\(###\)\ ###\-####"


@pytest.mark.parametrize(
    ("raw", "code", "text", "wrong"),
    [
        ("8809", '0#"-"0#', "88-09", "88-90"),
        ("2125551234", PHONE, "(212) 555-1234", "212555-1234"),
        ("5551234", PHONE, "555-1234", "55-51234"),
        ("31122024", '00"."00"."0000" г."', "31.12.2024 г.", "31.12.2024"),
        ("12345", r"00000\-0000", "00001-2345", "12345-0000"),
        ("123", '0" "#" "#', "1 2 3", "1 23"),
        ("12", '0#" "##" "##', "0  12", "0 0 12"),
        ("12345", r"_(* ###0\,0_);_(* \(###0\,0\)", "1234,5", "123,45"),
        ("5", '"Q1 "0', "Q1 5", "Q2 5"),
        ("5", '"Q1 "General', "Q1 5", "Q2 5"),
        ("1234567", '"No. 3: "#,##0', "No. 3: 1,234,567", "No. 4: 1,234,567"),
        ("0.0165", '"40 to 64 ("0.00%")"', "40 to 64 (1.65%)", "40 to 64 (0.0165)"),
        ("20.5", '0.0" of 100"', "20.5 of 100", "20.5 of 10"),
        ("20.25", '0.0#0" of 100"', "20.250 of 100", "20.25 100"),
        ("1234.5", '0"."0', "123.5", "1.235"),
        ("1500", '0"h"00', "15h00", "1h500"),
    ],
)
def test_a_number_also_counts_with_the_signs_that_its_format_puts_between_the_digits(raw, code, text, wrong):
    # LibreOffice's output of 400 workbooks showed that this was missing; readers that write 8809 are right as well.
    keys, shown, why = truth.number_keys(raw, code)
    assert why == "" and truth.key(shown) == truth.key(text)
    assert keys & truth.forms(text) and keys & truth.forms(raw)
    assert not keys & truth.forms(wrong)


def test_a_number_is_also_rounded_as_a_spreadsheet_program_does_it():
    # 76.35 is stored as 76.349999999999994: Excel shows 76.4, a program that rounds the stored number itself 76.3.
    for raw, code, texts, wrong in (
        ("76.349999999999994", "0.0", ("76.4", "76.3"), "76.5"),
        ("0.28499999999999998", "0%", ("29%", "28%"), "30%"),
        ("27253.294999999998", "#,##0.00", ("27,253.30", "27,253.29"), "27,253.31"),
        ("0.49999999999999994", "0", ("1",), "0"),
    ):
        keys = truth.number_keys(raw, code)[0]
        assert all(keys & truth.forms(text) for text in texts), raw
        assert not keys & truth.forms(wrong), raw


def test_the_section_of_a_format_that_shows_a_number():
    scale = '[>=1000000]0.0,,"M";[>=1000]0.0,"K";0.0'
    assert [truth.number_keys(raw, scale)[2] for raw in ("2500000", "2500", "250")] == [
        "scaled",
        "scaled",
        "",
    ]
    assert truth.number_keys("-1.26", "0.0;@")[1] == "1.3"  # the last section is for texts
    assert truth.number_keys("-5", "dd/mm/yyyy;@")[2] == "date"
    assert (
        truth.number_keys("-1.26", "0.0;0.00")[1] == "1.26"
        and truth.number_keys("1.26", "0.0;0.00")[1] == "1.3"
    )
    assert truth.number_keys("5", '[=1]"yes";[=2]"no";0')[1] == "5"


# ----------------------------------------------------------------------------------------------- which pairs count


def table(rows, cols, *found):
    return truth.Table("t", rows, cols, [truth.Cell(*x) for x in found])


def test_a_title_over_the_whole_table_does_not_count():
    found = table(3, 3, (0, 0, 1, 3, "Title"), *((r, c, 1, 1, f"v{r}{c}") for r in (1, 2) for c in range(3)))
    assert truth.pairs([found]) == ([], [])
    beside = table(3, 4, (0, 0, 1, 3, "Title"), *((r, c, 1, 1, f"v{r}{c}") for r in (1, 2) for c in range(4)))
    assert [p.texts for p in truth.pairs([beside])[0]] == [["Title", "v11", "v10"], ["Title", "v12", "v10"]]


def test_the_value_stands_once_and_the_search_ends_at_an_empty_row():
    rows = [
        (0, 0, 1, 2, "Head"),
        (0, 2, 1, 1, "Next"),
        (1, 0, 1, 1, "a"),
        (1, 1, 1, 1, "same"),
        (1, 2, 1, 1, "same"),
    ]
    rows += [(2, 0, 1, 1, "b"), (2, 1, 1, 1, "own"), (2, 2, 1, 1, "c")]
    # The witness of the first column is the value nearest to the pair's own.
    assert [p.texts for p in truth.pairs([table(3, 3, *rows)])[0]] == [["Head", "own", "b"]]
    gap = [(r + (r > 1), *x) for r, *x in rows]
    assert truth.pairs([table(4, 3, *gap)])[0] == []


def test_a_value_over_several_columns_counts_once():
    rows = [
        (0, 0, 1, 4, "Year"),
        (0, 4, 1, 1, "Note"),
        (1, 0, 1, 2, "First"),
        (1, 2, 1, 2, "Second"),
        (1, 4, 1, 1, "n"),
    ]
    rows += [(2, c, 1, 1, t) for c, t in enumerate(("a", "b", "c", "d", "e"))]
    good, _ = truth.pairs([table(3, 5, *rows)])
    assert [p.texts[:2] for p in good] == [["Year", "b"], ["Year", "Second"], ["First", "b"], ["Second", "d"]]


def test_a_pair_that_passes_in_a_wrong_copy_is_left_out():
    # The heading's words stand below it a second time, in its second column.
    rows = [
        (0, 0, 1, 2, "Total"),
        (0, 2, 1, 1, "Rest"),
        (1, 0, 1, 1, "x"),
        (1, 1, 1, 1, "Total"),
        (1, 2, 1, 1, "z"),
    ]
    rows += [(2, 0, 1, 1, "x1"), (2, 1, 1, 1, "y1"), (2, 2, 1, 1, "z1")]
    found = table(3, 3, *rows)
    good, bad = truth.pairs([found])
    assert [p.texts[:2] for p in good] == [["Total", "y1"]]
    assert cells.countable(good, bad, cells.copied_files([found]))[0] == []


def test_a_row_that_joins_several_rows_is_no_fault():
    # A title over the columns, then "Branch" merged down the two rows of the header.
    found = table(
        4,
        4,
        *((0, 1, 1, 2, "Year 2023"), (0, 3, 1, 1, "Place")),
        *((1, 0, 2, 1, "Branch"), (1, 1, 1, 1, "Spring"), (1, 2, 1, 1, "Autumn"), (1, 3, 1, 1, "Street")),
        *((2, 1, 1, 1, "Sales"), (2, 2, 1, 1, "Costs"), (2, 3, 1, 1, "Town")),
        *((3, 0, 1, 1, "North"), (3, 1, 1, 1, "101"), (3, 2, 1, 1, "102"), (3, 3, 1, 1, "Oslo")),
    )
    good, bad = truth.pairs([found])
    down = [p for p in bad if p.way == "down"]
    assert ("Branch", "Year 2023") in {tuple(p.texts[:2]) for p in down}
    joined = "| Branch | Year 2023 Spring Sales | Year 2023 Autumn Costs | Place Street Town |\n|---|---|---|---|\n"
    kept, false = cells.judged(joined + "| North | 101 | 102 | Oslo |", good, down)
    assert all(kept) and not any(false)
    # The label beside the title in rows of their own: there it is a fault.
    apart = "| Branch | Year 2023 | Year 2023 | Place |\n|---|---|---|---|\n| Branch | Spring | Autumn | Street |\n"
    _, false = cells.judged(
        apart + "| Branch | Sales | Costs | Town |\n| North | 101 | 102 | Oslo |", good, down
    )
    assert [p.texts[1] for p, wrong in zip(down, false, strict=True) if wrong] == ["Year 2023"]


def test_a_value_below_a_later_heading_belongs_to_that_one():
    def headings(*rows):
        cells_ = [(r, c, 1, w, text) for r, row in enumerate(rows) for c, w, text in row]
        return [str(p).removeprefix("across across ") for p in truth.pairs([table(len(rows), 4, *cells_)])[0]]

    head, row = (
        [(0, 1, "Name"), (1, 2, "Spring"), (3, 1, "Sum")],
        [(0, 1, "n"), (1, 1, "a"), (2, 1, "b"), (3, 1, "s")],
    )
    assert headings(head, row) == ["'Spring' -> 'b' (first: 'a')"]
    # Another heading over the same columns, or over more, stands between: "b" belongs to that one.
    same, wide = [(0, 1, "Next"), (1, 2, "Autumn")], [(0, 4, "Part two")]
    assert headings(head, same, row) == ["'Spring' -> 'b' (first: 'a')", "'Autumn' -> 'b' (first: 'a')"]
    bare = [(0, 1, "n"), (2, 1, "b"), (3, 1, "s")]
    assert headings(head, same, bare) == ["'Autumn' -> 'b'"]
    assert headings(head, wide, bare) == []
    # The title of a part of the table: with "a" beside it, "b" still belongs to the heading of the columns.
    assert headings(head, wide, row) == ["'Spring' -> 'b' (first: 'a')"]


def test_the_nearest_of_several_equal_headings_counts():
    # "Costs" stands over the columns twice; a reader that starts a new table at the second one is right.
    found = table(
        5,
        4,
        *((0, 0, 1, 1, "Name"), (0, 1, 1, 2, "Costs"), (0, 3, 1, 1, "Sum")),
        *((1, 0, 1, 1, "n"), (1, 1, 1, 1, "a"), (1, 3, 1, 1, "s")),
        *((2, 0, 1, 1, "Next"), (2, 1, 1, 2, "Costs"), (2, 3, 1, 1, "Total")),
        *((3, 0, 1, 1, "m"), (3, 2, 1, 1, "b"), (3, 3, 1, 1, "t")),
        *((4, 0, 1, 1, "k"), (4, 1, 1, 1, "c"), (4, 2, 1, 1, "d")),
    )
    good, bad = truth.pairs([found])
    assert [str(p) for p in good] == ["across across 'Costs' -> 'b'"]
    apart = "| Name | Costs | Costs | Sum |\n|---|---|---|---|\n| n | a | | s |\n\nmore\n\n"
    apart += "| Next | Costs | Costs | Total |\n|---|---|---|---|\n| m | | b | t |\n| k | c | d | |"
    assert cells.judged(apart, good, bad) == ([True], [False] * len(bad))


def test_a_text_that_covers_the_value_the_other_way_makes_no_false_pair():
    # "Unit" is merged down in column 0. Where it stands over the columns 1 and 2 as well, "Unit Costs" is right.
    for over, known in (("Unit", False), ("Group", True)):
        found = table(
            4,
            4,
            *((0, 0, 2, 1, "Unit"), (0, 1, 1, 2, over), (0, 3, 1, 1, "Place")),
            *((1, 1, 1, 1, "x"), (1, 2, 1, 1, "y"), (1, 3, 1, 1, "z")),
            *((2, 1, 1, 1, "Costs"), (2, 2, 1, 1, "Sales"), (3, 0, 1, 1, "North"), (3, 1, 1, 1, "101")),
        )
        good, bad = truth.pairs([found])
        assert ("down", "Unit", "Costs") in {(p.way, *p.texts[:2]) for p in bad}
        left = cells.countable(good, bad, cells.copied_files([found]))[1]
        assert (("down", "Unit", "Costs") in {(p.way, *p.texts[:2]) for p in left}) == known


def test_numbers_in_joined_names():
    find = cells.Finder(truth.forms("8") | truth.forms("2023") | truth.forms("Costs"), truth.forms("Spring"))

    def names(text):
        return {k for k, *_ in find(text)}

    assert names("2023 Costs") == truth.forms("2023") | truth.forms("Costs") == names("2023 Spring Costs")
    assert (
        not names("8 000,0") and not names("8 000 000") and not names("8 June 2015") and not names("8 to 9")
    )
    assert names("Costs June 30, 2015") == truth.forms("Costs") and not names("Costs of June")


def test_lines_above_the_rule_belong_to_the_table():
    first, second, *rest = REPEATED.strip().split("\n")[:1] + REPEATED.strip().split("\n")[2:]
    rule = REPEATED.strip().split("\n")[1]
    moved = "\n".join([first, second, rule, *rest])
    assert judge(json.dumps([["table", moved]]), "passages") == (EVERY, set()) == judge(moved)


def test_a_pair_that_another_table_of_the_file_shows_is_left_out():
    # In a second table, without a merged cell, the same words stand below each other: there every reader is right.
    found = table(
        2,
        3,
        (0, 0, 1, 2, "Name"),
        (0, 2, 1, 1, "Next"),
        (1, 0, 1, 1, "a"),
        (1, 1, 1, 1, "Town"),
        (1, 2, 1, 1, "Street"),
    )
    good, bad = truth.pairs([found])
    assert ([p.texts[:2] for p in good], [p.texts[:2] for p in bad]) == (
        [["Name", "Town"]],
        [["Name", "Street"]],
    )
    for word, left in (("Town", (0, 0)), ("Street", (1, 0))):  # without a pair there is nothing to count
        other = table(2, 1, (0, 0, 1, 1, "Name"), (1, 0, 1, 1, word))
        kept = cells.countable(good, bad, cells.copied_files([found, other]))
        assert tuple(map(len, kept[:2])) == left


def test_the_copies_of_a_table():
    texts = cells.copied_files([TABLE])
    good, bad, seen = cells.countable(GOOD, BAD, texts)
    assert (len(good), len(bad)) == (len(GOOD), len(BAD))
    assert {name: sum(kept) for name, (kept, _) in seen.items()} == dict(
        zip(cells.COPIES, (6, 6, 0, 0), strict=True)
    )
    for name, share in (("spans", 6), ("repeated", 6), ("blank", 0), ("short", 0)):
        kept, false = cells.judged(texts[name], good, bad)
        assert sum(kept) == share, name
        assert name == "short" or not any(false)


# ------------------------------------------------------------------------------------------------ files made here

W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'


def package(tmp_path, name, **parts):
    path = tmp_path / name
    with ZipFile(path, "w") as z:
        for part, text in parts.items():
            z.writestr(part, text)
    return path


def tc(text, properties="", inside=""):
    return f"<w:tc><w:tcPr>{properties}</w:tcPr><w:p>{inside}<w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"


def places(found):
    return {(x.r, x.c, x.h, x.w, x.shown) for x in found.cells if x.keys}


def test_names_with_backslashes(tmp_path):
    grid = "<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Spring</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"
    path = tmp_path / "a.docx"
    with ZipFile(path, "w") as z:
        z.writestr("word\\document.xml", f"<w:document {W}><w:body>{grid}</w:body></w:document>")
    (found,) = truth.tables(path, "docx")
    assert [x.text for x in found.cells] == ["Spring"]


def test_word(tmp_path):
    go, on = '<w:vMerge w:val="restart"/>', "<w:vMerge/>"
    rows = [
        tc("Label", go) + tc("Head", '<w:gridSpan w:val="2"/>') + tc("Last"),
        tc("", on) + tc("a") + "<w:sdt><w:sdtContent>" + tc("b") + "</w:sdtContent></w:sdt>" + tc("c"),
        '<w:trPr><w:gridBefore w:val="1"/></w:trPr>' + tc("d") + tc("e") + tc("f"),
        "<w:trPr><w:del/></w:trPr>" + tc("gone") * 4,
        "<w:trPr><w:hidden/></w:trPr>" + tc("unseen") * 4,
        tc("g")
        + tc("h", inside="<w:r><w:rPr><w:vanish/></w:rPr><w:t>secret</w:t></w:r>")
        + tc("i")
        + tc("j"),
    ]
    inner = "<w:tbl><w:tr>" + tc("in") + "</w:tr></w:tbl>"
    box = f"<w:p><w:r><w:pict><w:txbxContent>{inner}</w:txbxContent></w:pict></w:r></w:p>"
    body = "<w:tbl>" + "".join(f"<w:tr>{r}</w:tr>" for r in rows) + "</w:tbl>" + box
    path = package(
        tmp_path, "a.docx", **{"word/document.xml": f"<w:document {W}><w:body>{body}</w:body></w:document>"}
    )
    found, box = truth.tables(path, "docx")
    # A table in a text box is known, but nothing is asked about it.
    assert found.counted and not box.counted and places(box) == {(0, 0, 1, 1, "in")}
    assert (found.rows, found.cols) == (4, 4)
    assert places(found) == {
        (0, 0, 2, 1, "Label"),
        (0, 1, 1, 2, "Head"),
        (0, 3, 1, 1, "Last"),
        *((1, c, 1, 1, t) for c, t in ((1, "a"), (2, "b"), (3, "c"))),
        *((2, c, 1, 1, t) for c, t in ((1, "d"), (2, "e"), (3, "f"))),
        *((3, c, 1, 1, t) for c, t in ((0, "g"), (2, "i"), (3, "j"))),
    }


A = 'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
P = 'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"'
R = 'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
RELATIONS = (
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>'
)
KIND = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"


def relation(n, kind, target):
    return f'<Relationship Id="rId{n}" Type="{KIND}{kind}" Target="{target}"/>'


def test_slides(tmp_path):
    def cell(text, attributes=""):
        return f"<a:tc {attributes}><a:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></a:txBody></a:tc>"

    rows = [
        cell("Label", 'rowSpan="2"')
        + cell("Head", 'gridSpan="2"')
        + cell("old", 'hMerge="1"')
        + cell("Last"),
        cell("", 'vMerge="1"') + cell("a") + cell("b") + cell("c"),
    ]
    grid = "<a:tbl>" + "".join(f"<a:tr>{r}</a:tr>" for r in rows) + "</a:tbl>"
    slide = f"<p:sld {A} {P} {{}}><p:graphicFrame>{grid}</p:graphicFrame></p:sld>"
    path = package(
        tmp_path,
        "a.pptx",
        **{
            "ppt/presentation.xml": f'<p:presentation {P} {R}><p:sldIdLst><p:sldId id="1" r:id="rId1"/>'
            '<p:sldId id="2" r:id="rId2"/></p:sldIdLst></p:presentation>',
            "ppt/_rels/presentation.xml.rels": RELATIONS.format(
                relation(1, "slide", "slides/slide1.xml") + relation(2, "slide", "slides/slide2.xml")
            ),
            "ppt/slides/slide1.xml": slide.format(""),
            "ppt/slides/slide2.xml": slide.format('show="0"'),
        },
    )
    found, hidden = truth.tables(path, "pptx")
    assert found.counted and not hidden.counted and places(hidden) == places(found)
    assert places(found) == {
        (0, 0, 2, 1, "Label"),
        (0, 1, 1, 2, "Head"),
        (0, 3, 1, 1, "Last"),
        *((1, c, 1, 1, t) for c, t in ((1, "a"), (2, "b"), (3, "c"))),
    }


def test_a_table_wholly_outside_its_slide_is_not_counted(tmp_path):
    def xfrm(x, y, w, h, tag="p:xfrm", more=""):
        return f'<{tag}><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/>{more}</{tag}>'

    def frame(place, height=50):
        text = "<a:txBody><a:p><a:r><a:t>{}</a:t></a:r></a:p></a:txBody>"
        row = f'<a:tr h="{height}"><a:tc gridSpan="2">{text.format("Head")}</a:tc><a:tc hMerge="1"/>'
        row += f"<a:tc>{text.format('Next')}</a:tc></a:tr>"
        row += f'<a:tr h="{height}">' + "".join(f"<a:tc>{text.format(t)}</a:tc>" for t in "abc") + "</a:tr>"
        grid = "<a:tblGrid>" + '<a:gridCol w="60"/>' * 3 + "</a:tblGrid>"
        return f"<p:graphicFrame>{place}<a:tbl>{grid}{row}</a:tbl></p:graphicFrame>"

    def group(inner, x, y, turned=""):
        inside = '<a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/>'
        place = xfrm(x, y, 200, 200, "a:xfrm", inside).replace("<a:xfrm>", f"<a:xfrm{turned}>")
        return f"<p:grpSp><p:grpSpPr>{place}</p:grpSpPr>{inner}</p:grpSp>"

    # The slide is 1000 wide and 500 high, each table 200 wide and 100 high. (what the slide holds, is it counted)
    made = [
        (frame(xfrm(100, 100, 200, 100)), True),
        (frame(xfrm(100, -400, 200, 100)), False),
        (frame(xfrm(100, -100, 200, 100)), False),
        (frame(xfrm(100, -99, 200, 100)), True),
        (frame(xfrm(100, 500, 200, 100)), False),
        (frame(xfrm(-200, 100, 200, 100)), False),
        (frame(xfrm(1000, 100, 200, 100)), False),
        # The rows are higher than the frame says, and reach into the slide.
        (frame(xfrm(100, -110, 200, 100), height=60), True),
        # Without a place it stands where its layout says.
        (frame(""), True),
        # A group moves and scales what it holds; a turned one is taken for seen.
        (group(frame(xfrm(0, 0, 200, 100)), 100, -400), False),
        (group(frame(xfrm(0, 0, 200, 100)), 100, -150), True),
        (group(frame(xfrm(0, 0, 200, 100)), 100, -400, ' rot="5400000"'), True),
    ]
    path = package(
        tmp_path,
        "a.pptx",
        **{
            "ppt/presentation.xml": f'<p:presentation {P} {R}><p:sldIdLst><p:sldId id="1" r:id="rId1"/>'
            '</p:sldIdLst><p:sldSz cx="1000" cy="500"/></p:presentation>',
            "ppt/_rels/presentation.xml.rels": RELATIONS.format(relation(1, "slide", "slides/slide1.xml")),
            "ppt/slides/slide1.xml": f"<p:sld {A} {P}>{''.join(x for x, _ in made)}</p:sld>",
        },
    )
    found = truth.tables(path, "pptx")
    assert [t.counted for t in found] == [seen for _, seen in made]
    assert len(truth.pairs(found)[0]) == sum(seen for _, seen in made)


def workbook(tmp_path, rows, merges, before="", sheets='<sheet name="One" r:id="rId1"/>', **more):
    main = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
    sheet = f"<worksheet {main}>{before}<sheetData>{rows}</sheetData><mergeCells>"
    sheet += "".join(f'<mergeCell ref="{m}"/>' for m in merges) + "</mergeCells></worksheet>"
    strings = "".join(f"<si>{s}</si>" for s in more.get("strings", ()))
    styles = '<numFmts><numFmt numFmtId="164" formatCode="0.0%"/></numFmts>'
    styles += '<cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="14"/></cellXfs>'
    return package(
        tmp_path,
        "a.xlsx",
        **{
            "_rels/.rels": RELATIONS.format(relation(1, "officeDocument", "xl/workbook.xml")),
            "xl/workbook.xml": f"<workbook {main} {R}><sheets>{sheets}</sheets></workbook>",
            "xl/_rels/workbook.xml.rels": RELATIONS.format(
                relation(1, "worksheet", "/xl/worksheets/sheet1.xml")
                + relation(2, "worksheet", "worksheets/sheet1.xml")
                + relation(8, "styles", "styles.xml")
                + relation(9, "sharedStrings", "sharedStrings.xml")
            ),
            "xl/worksheets/sheet1.xml": sheet,
            "xl/sharedStrings.xml": f"<sst {main}>{strings}</sst>",
            "xl/styles.xml": f"<styleSheet {main}>{styles}</styleSheet>",
        },
    )


def text(ref, value):
    return f'<c {ref} t="inlineStr"><is><t>{value}</t></is></c>'


def test_cells_without_an_address(tmp_path):
    # A cell without an address stands after the one before it, also after an empty one.
    rows = '<row r="1">' + text('r="A1"', "Head") + '<c r="B1" s="1"/><c/>' + text("", "Next") + "</row>"
    rows += '<row r="2"><c/>' + text("", "b") + '<c r="E2" s="1"/>' + text("", "f") + "</row>"
    (found,) = truth.tables(workbook(tmp_path, rows, ["A1:B1"]), "xlsx")
    assert {(x.r, x.c, x.text) for x in found.cells} == {
        (0, 0, "Head"),
        (0, 3, "Next"),
        (1, 1, "b"),
        (1, 5, "f"),
    }


def test_sheets(tmp_path):
    # Row 1 and its cells carry no address; B1 is covered and holds another text; row 3 and column E are hidden; the
    # second sheet is hidden; the phonetic text of a string is not its text.
    rows = "<row>" + text("", "Head") + text("", "left over") + text("", "Next") + "</row>"
    rows += '<row r="2"><c r="A2" t="s"><v>0</v></c><c r="B2" s="1"><v>0.125</v></c><c r="C2" s="2"><v>45000</v></c>'
    rows += text('r="D2"', "d") + text('r="E2"', "e") + text('r="F2"', "f") + "</row>"
    rows += '<row r="3" hidden="1">' + text('r="A3"', "gone") + "</row>"
    rows += '<row r="4">' + text('r="A4"', "g") + text('r="F4"', "side") + "</row>"
    path = workbook(
        tmp_path,
        rows,
        ["A1:B1", "D2:F2", "A4:A6"],
        before='<cols><col min="5" max="5" hidden="1"/></cols>',
        sheets='<sheet name="One" r:id="rId1"/><sheet name="Two" state="hidden" r:id="rId2"/>',
        strings=["<t>Ta</t><rPh><t>yomi</t></rPh>"],
    )
    found, hidden = truth.tables(path, "xlsx")
    assert found.counted and not hidden.counted
    assert places(found) == {
        (0, 0, 1, 2, "Head"),
        (0, 2, 1, 1, "Next"),
        (1, 0, 1, 1, "Ta"),
        (1, 1, 1, 1, "12.5%"),
        (1, 3, 1, 2, "d"),
        (2, 0, 3, 1, "g"),
        (2, 4, 1, 1, "side"),
    }
    assert [x.why for x in found.cells if not x.keys] == ["date"]
    assert set(found.unseen) == {"left over", "gone", "e", "f"}
    assert not any(x.copied for x in found.cells)


def test_a_sheet_whose_covered_cells_hold_the_text(tmp_path):
    rows = '<row r="1">' + text('r="A1"', "Head") + text('r="B1"', "Head") + text('r="C1"', "Next") + "</row>"
    rows += '<row r="2">' + text('r="A2"', "a") + text('r="B2"', "b") + text('r="C2"', "c") + "</row>"
    path = workbook(tmp_path, rows, ["A1:B1"])
    good, bad, _, _ = cells.file_pairs(path, "xlsx")
    assert [(p.texts, p.copied) for p in good] == [(["Head", "b", "a"], True)]
    assert [p.texts[:2] for p in bad] == [["Head", "c"]]


def test_a_hidden_twin_of_a_value(tmp_path):
    rows = '<row r="1">' + text('r="A1"', "Head") + text('r="C1"', "Next") + "</row>"
    rows += '<row r="2">' + text('r="A2"', "a") + text('r="B2"', "b") + text('r="C2"', "c") + "</row>"
    rows += '<row r="3" hidden="1">' + text('r="C3"', "b") + "</row>"
    assert cells.file_pairs(workbook(tmp_path, rows, ["A1:B1"]), "xlsx")[0] == []


def test_scitsr(tmp_path):
    label = [
        (0, 0, 0, 1, ["Head"]),
        (0, 0, 2, 2, ["Next"]),
        (1, 1, 0, 0, ["a"]),
        (1, 1, 1, 1, ["b", "1"]),
        (1, 1, 2, 2, ["$x$"]),
    ]
    data = [
        {"id": i, "tex": "", "content": t, "start_row": a, "end_row": b, "start_col": c, "end_col": d}
        for i, (a, b, c, d, t) in enumerate(label)
    ]
    path = tmp_path / "x.json"
    path.write_text(json.dumps({"cells": data}))
    (found,) = truth.tables(path, "scitsr")
    assert places(found) == {
        (0, 0, 1, 2, "Head"),
        (0, 2, 1, 1, "Next"),
        (1, 0, 1, 1, "a"),
        (1, 1, 1, 1, "b 1"),
    }


@pytest.mark.parametrize("fmt", ["docx", "pptx", "xlsx"])
@pytest.mark.parametrize("kind", ["dense", "ledger"])
def test_the_programs_read_what_the_generator_wrote(tmp_path, fmt, kind):
    inputs = importlib.import_module("merged_inputs")
    for seed in (3, 4):
        data = getattr(inputs, kind)(seed)
        path = tmp_path / f"{kind}{seed}.{fmt}"
        inputs.render(path, data, seed)
        (found,) = truth.tables(path, fmt)
        want = {(r, c, h, w, t) for r, c, h, w, t in data[2] if t}
        assert {(x.r, x.c, x.h, x.w, x.shown) for x in found.cells} == want
        good, bad, _, seen = cells.file_pairs(path, fmt)
        assert len(good) > 10 and len(bad) > 10
        for name, share in (("spans", 1), ("repeated", 1), ("blank", 0), ("short", 0)):
            assert sum(seen[name].get(f"{s} kept", 0) for s in ("across", "down", "block")) == share * len(
                good
            )
            assert name == "short" or seen[name]["false"] == 0


def test_a_stopped_run_goes_on_and_a_second_one_does_not_start(tmp_path):
    run = importlib.import_module("merged_run")
    options = SimpleNamespace(out=str(tmp_path / "rows"), shard="0/1", seconds=5)
    names, seen = [c * 64 for c in "0123"], []
    jobs = [(name, "xlsx", lambda row, name=name: (seen.append(name), row.update(n=1))) for name in names]
    run.rows_of(options, jobs[:2])
    path = tmp_path / "rows.0-1"
    with path.open("a") as f:
        f.write('{"sha256": "2222')  # killed while it wrote
    run.rows_of(options, jobs)
    assert seen == names and [json.loads(x)["sha256"] for x in path.read_text().splitlines()] == names
    with path.open("a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        with pytest.raises(SystemExit, match="another run"):
            run.rows_of(options, jobs)


def test_what_is_left_passes_in_right_copies_and_in_no_wrong_one():
    """Small random tables whose texts share their words, so that names seem joined and stand there twice."""
    words, counted, again = ["Costs", "Sales", "North", "South", "2023", "Unit"], 0, 0
    for seed in range(400):
        rng, taken, rows = random.Random(seed), set(), []
        for r in range(7):
            for c in range(5):
                h, w = rng.choice([(1, 1), (1, 1), (1, 1), (1, 2), (1, 3), (2, 1), (3, 1), (2, 2)])
                tile = {(i, j) for i in range(r, r + h) for j in range(c, c + w)}
                if tile & taken or r + h > 7 or c + w > 5:
                    tile, h, w = {(r, c)}, 1, 1
                if tile & taken:
                    continue
                taken |= tile
                name = " ".join(rng.sample(words, rng.choice([1, 1, 2, 2, 3])))
                rows.append((r, c, h, w, name if rng.random() < 0.7 else f"{rng.randrange(100, 999)}"))
        found = [table(7, 5, *rows)]
        good, bad = truth.pairs(found)
        texts = cells.copied_files(found)
        first = cells.checked(good, bad, texts)
        good, bad, seen = cells.countable(good, bad, texts)
        counted += len(good)
        again += (len(first[0]), len(first[1])) != (len(good), len(bad))
        for name in cells.COPIES if good else ():
            kept, false = cells.judged(texts[name], good, bad)
            assert (kept, false) == seen[name]
            assert all(kept) if name in ("spans", "repeated") else not any(kept), (seed, name)
            assert name == "short" or not any(false), (seed, name)
    assert counted > 500 and again  # some needed the second look


def test_a_made_up_table_is_right_only_with_every_text_in_its_place(tmp_path):
    made = importlib.import_module("merged_made")
    assert made.layout(0)[1] != made.layout(1)[1]
    for n in (0, 99):
        data, _ = made.layout(n)
        (tmp_path / f"{n:02d}.json").write_text(json.dumps(made.label(data)), encoding="utf-8")
        good, bad, table = made.truth(tmp_path, n, "pdf")
        texts = cells.copied_files([table])
        want = {
            "spans": (True, True),
            "repeated": (True, True),
            "blank": (False, True),
            "short": (False, False),
        }
        for name, (whole, placed) in want.items():
            marks = made.right(good, bad, *cells.judged(texts[name], good, bad))
            assert len(marks) > 5 and all(marks.values()) == whole
            assert made.in_place(cells.grids(texts[name], "markdown"), table) == placed
        # Two texts have changed places: the merged cells may still be right, the table is not.
        first, second = (x.shown for x in table.cells[:2])
        turned = texts["repeated"].replace(first, "@").replace(second, first).replace("@", second)
        assert not made.in_place(cells.grids(turned, "markdown"), table)
        # A text too many, or one row more between the others.
        more = texts["repeated"] + "\n| " + " | ".join(["", "X1"] + [""] * (table.cols - 2)) + " |"
        assert not made.in_place(cells.grids(more, "markdown"), table)
        lines = texts["repeated"].split("\n")
        lines.insert(4, "| " + " | ".join([""] * table.cols) + " |")
        assert not made.in_place(cells.grids("\n".join(lines), "markdown"), table)


def test_the_made_up_tables_of_a_format_are_counted_all_or_not_at_all(tmp_path, monkeypatch):
    made = importlib.import_module("merged_made")
    monkeypatch.setattr(made, "LAYOUTS", (0, 99))
    monkeypatch.setattr(made, "FORMATS", ("docx", "pdf"))
    ledger = []
    for n, name in ((0, "blank"), (99, "spans")):
        (tmp_path / f"{n:02d}.json").write_text(json.dumps(made.label(made.layout(n)[0])), encoding="utf-8")
        for fmt in made.FORMATS:
            (tmp_path / f"{n:02d}.{fmt}").write_text(f"{fmt} {n}")
        body = cells.copied_files([made.truth(tmp_path, n, "pdf")[2]])[name].encode()
        sha = hashlib.sha256(body).hexdigest()
        (tmp_path / "texts" / sha[:2]).mkdir(parents=True, exist_ok=True)
        (tmp_path / "texts" / sha[:2] / f"{sha}.gz").write_bytes(gzip.compress(body))
        file = hashlib.sha256(f"pdf {n}".encode()).hexdigest()
        ledger.append(json.dumps({"sha256": file, "status": "ok", "text_sha": sha}))

    def counted(lines):
        (tmp_path / "ledger").write_text("\n".join(lines))
        made.count(tmp_path, "a", "markdown", tmp_path / "ledger", tmp_path / "texts", tmp_path / "out")
        return [json.loads(x) for x in (tmp_path / "out").read_text().splitlines()]

    first, second = counted(ledger)  # the reader never got the DOCX files: no zeros for them
    assert (first["format"], first["layout"], first["right"], first["table"]) == ("pdf", 0, 0, False)
    assert (second["layout"], second["right"], second["table"]) == (99, second["cells"], True)
    with pytest.raises(ValueError, match="1 of 2 files in pdf"):
        counted(ledger[:1])

    # An arrow in every covered cell: the table is right, but not by the rule of 0.3.2.
    table = made.truth(tmp_path, 99, "pdf")[2]
    rows = [[""] * table.cols for _ in range(max(x.r + x.h for x in table.cells))]
    for x in table.cells:
        for r, c in itertools.product(range(x.r, x.r + x.h), range(x.c, x.c + x.w)):
            rows[r][c] = "\u2190" if c > x.c else "\u2191" if r > x.r else x.shown
    lines = ["| " + " | ".join(row) + " |" for row in rows]
    body = "\n".join([lines[0], "|" + "---|" * table.cols, *lines[1:]]).encode()
    (tmp_path / "texts/ar").mkdir()
    (tmp_path / "texts/ar/arrows.gz").write_bytes(gzip.compress(body))
    row = json.loads(ledger[1]) | {"text_sha": "arrows"}
    (tmp_path / "ledger").write_text(f"{ledger[0]}\n{json.dumps(row)}")
    order = ["count", tmp_path, "a", "markdown", *(tmp_path / x for x in ("ledger", "texts", "out"))]
    for more, whole in (([], True), (["--without-arrows"], False)):
        monkeypatch.setattr(sys, "argv", ["merged_made.py", *map(str, order), *more])
        made.main()
        last = json.loads((tmp_path / "out").read_text().splitlines()[1])
        assert last["table"] == whole and (last["right"] == last["cells"]) == whole


def test_the_run_counts_a_partial_reading_and_says_where_it_failed(tmp_path, monkeypatch):
    run = importlib.import_module("merged_run")
    rows = '<row r="1">' + text('r="A1"', "Head") + text('r="C1"', "Next") + "</row>"
    rows += '<row r="2">' + text('r="A2"', "a") + text('r="B2"', "b") + text('r="C2"', "c") + "</row>"
    path = workbook(tmp_path, rows, ["A1:B1"])
    names = [c * 64 for c in "0123"]
    broken = tmp_path / "broken.xlsx"
    broken.write_bytes(b"no zip")
    files = [path, path, path, broken]
    (tmp_path / "list").write_text("".join(f"{n}\txlsx\t{f}\n" for n, f in zip(names, files, strict=True)))
    monkeypatch.setattr(
        sys, "argv", ["merged_run.py", "pairs", str(tmp_path / "list"), str(tmp_path / "pairs")]
    )
    run.main()
    run.main()  # nothing is made twice
    made = [json.loads(x) for x in (tmp_path / "pairs.0-1").read_text().splitlines()]
    assert [len(x.get("pairs", ())) for x in made] == [1, 1, 1, 0]
    assert made[3]["error"].startswith("BadZipFile") and "pairs" not in made[3]
    assert made[0]["copies"]["spans"]["across kept"] == 1 and made[0]["copies"]["blank"]["across kept"] == 0

    body = (
        "<table><tr><td colspan=2>Head</td><td>Next</td></tr><tr><td>a</td><td>b</td><td>c</td></tr></table>"
    )
    (tmp_path / "texts/ab").mkdir(parents=True)
    (tmp_path / "texts/ab/ab1.gz").write_bytes(gzip.compress(body.encode()))
    states = [("ok", "ab1"), ("partial", "ab1"), ("error", None)]
    ledger = [{"sha256": n, "status": s, "text_sha": t} for n, (s, t) in zip(names, states, strict=False)]
    (tmp_path / "ledger").write_text("".join(json.dumps(x) + "\n" for x in ledger))
    order = [
        tmp_path / "pairs.0-1",
        tmp_path / "scores",
        "tika",
        "markdown",
        tmp_path / "ledger",
        tmp_path / "texts",
    ]
    monkeypatch.setattr(sys, "argv", ["merged_run.py", "score", *map(str, order)])
    run.main()
    made = [json.loads(x) for x in (tmp_path / "scores.0-1").read_text().splitlines()]
    assert [(x["status"], x["kept"], x["false"]) for x in made] == [
        ("ok", "1", "0"),
        ("partial", "1", "0"),
        ("error", "0", "0"),
    ]

    # The heading in a line above the table counts only in the generous reading, and there for the third column too.
    above = "Head\n\n<table><tr><td>a</td><td>b</td><td>c</td></tr></table>"
    (tmp_path / "texts/ab/ab2.gz").write_bytes(gzip.compress(above.encode()))
    (tmp_path / "ledger").write_text(
        json.dumps({"sha256": names[0], "status": "ok", "text_sha": "ab2"}) + "\n"
    )
    for out, more, marks in (("strict", [], ("0", "0")), ("titles", ["--titles"], ("1", "1"))):
        order[1] = tmp_path / out
        monkeypatch.setattr(sys, "argv", ["merged_run.py", "score", *map(str, order), *more])
        run.main()
        made = json.loads((tmp_path / f"{out}.0-1").read_text().splitlines()[0])
        assert (made["kept"], made["false"]) == marks

    # An arrow in the covered cell counts, but not by the rule of 0.3.2.
    arrow = "| Head | \u2190 | Next |\n|---|---|---|\n| a | b | c |\n"
    (tmp_path / "texts/ab/ab2.gz").write_bytes(gzip.compress(arrow.encode()))
    for out, more, kept in (("arrows", [], "1"), ("signs", ["--without-arrows"], "0")):
        order[1] = tmp_path / out
        monkeypatch.setattr(sys, "argv", ["merged_run.py", "score", *map(str, order), *more])
        run.main()
        assert json.loads((tmp_path / f"{out}.0-1").read_text().splitlines()[0])["kept"] == kept


def test_a_number_with_more_digits_than_decimal_keeps():
    keys, shown, why = truth.number_keys("1234567890123456", "0." + "0" * 14)
    assert "n::1234567890123456" in keys and shown == "1,234,567,890,123,460." + "0" * 14 and not why


def test_a_broken_file_is_an_error():
    with pytest.raises(Exception, match="zip"):
        truth.tables(BytesIO(b"nothing"), "docx")


def test_the_tables_that_hold_pairs_are_counted():
    head = truth.Cell(0, 0, 1, 2, "Head")
    body = [truth.Cell(0, 2, 1, 1, "Next"), *(truth.Cell(1, c, 1, 1, x) for c, x in enumerate("abc"))]
    whole, other = truth.Table("one", 2, 3, [head, *body]), truth.Table("two", 2, 3, body)
    title = truth.Table("three", 2, 3, [truth.Cell(0, 0, 1, 3, "Title"), *body[1:]])
    again = truth.Table("four", 2, 3, [head, *body])
    found = [whole, other, title, again]
    good, _ = truth.pairs(found)
    assert len(good) == 2 and len({p.merge for p in good}) == 2
    assert truth.holding(found, {p.merge for p in good}) == 2
    assert truth.holding(found, {good[0].merge}) == 1 and truth.holding(found, set()) == 0


def summed(tmp_path, files):
    """merged_sums.sums() of files (sha256, maker, pairs, {reader: kept}); one false pair each, shown by Tika only."""
    pytest.importorskip("numpy")
    module = importlib.import_module("merged_sums")
    names = module.readers("docx")
    (tmp_path / "pairs").mkdir()
    (tmp_path / "scores").mkdir()
    pair = ["across", "across", ["t"], ["v"], None, 0, False, ["t", "v", None], []]
    false = [pair]
    with (tmp_path / "pairs/docx.jsonl.0-1").open("w") as f:
        for sha, _, shapes, _ in files:
            pairs = [
                [*pair[:1], shape, *pair[2:5], i, shape == "block", *pair[7:]]
                for i, shape in enumerate(shapes)
            ]
            f.write(json.dumps({"sha256": sha, "pairs": pairs, "false": false}) + "\n")
        f.write(json.dumps({"sha256": "0" * 64, "pairs": [], "false": []}) + "\n")
        f.write(json.dumps({"sha256": "1" * 64, "error": "BadZipFile: no zip"}) + "\n")
    for name in names:
        with (tmp_path / f"scores/docx.{name}.jsonl.0-1").open("w") as f:
            for sha, _, shapes, marks in files:
                kept = marks.get(name, "0" * len(shapes))
                row = {"sha256": sha, "status": "ok", "kept": kept, "false": str(int(name == "tika"))}
                row |= {"lenient kept": "1" * len(shapes), "lenient false": "0"}
                f.write(
                    json.dumps({"sha256": sha, "error": "TimeoutError: over"} if kept == "late" else row)
                    + "\n"
                )
    (tmp_path / "makers.tsv").write_text("".join(f"{sha}\t{maker}\n" for sha, maker, *_ in files))
    (tmp_path / "opened.txt").write_text(files[-1][0] + "\n")
    return module, module.sums(tmp_path)["main"]["docx"]


def test_the_sums_are_means_over_files_with_intervals_over_makers(tmp_path):
    names = [c * 63 + d for c, d in ("a0", "b1", "c9", "df", "ef")]
    files = [
        (names[0], "one", ["across", "down"], {"doctwill": "11", "doctwill-ingest": "10", "xberg": "01"}),
        (names[1], "one", ["across"] * 4, {"doctwill": "1100", "doctwill-ingest": "1111", "xberg": "0000"}),
        (names[2], "two", ["block"], {"doctwill": "1", "doctwill-ingest": "1", "xberg": "1"}),
        (names[3], "two", ["across"], {"doctwill": "1", "doctwill-ingest": "1", "docling": "late"}),
        (names[4], "three", ["down"], {"doctwill": "0", "doctwill-ingest": "1", "docling": "1"}),
    ]
    module, made = summed(tmp_path, files)
    # A file on which the program fails for one reader is left out for all of them.
    assert (made["files"], made["makers"], made["pairs"], made["cells"]) == (4, 3, 8, 8)
    assert made["left out"] == {"docling": {"TimeoutError": 1}} and made["not readable"] == {"BadZipFile": 1}
    assert made["copied"] == 1 and made["looked at"] == 7 and made["left out in all"] == 2
    value = {m: {r: round(x["value"], 6) for r, x in made["all"][m].items()} for m in made["all"]}
    assert value["both"]["doctwill"] == round((1 + 0.5 + 1 + 0) / 4, 6)
    assert value["both"]["doctwill-ingest"] == round((0.5 + 1 + 1 + 1) / 4, 6)
    assert (
        value["across"]["doctwill"] == 0.75
        and value["down"]["doctwill"] == 0.5
        and value["block"]["xberg"] == 1
    )
    assert value["false"] == {r: float(r == "tika") for r in module.readers("docx")}
    # The other row of DocTwill is no other reader for DocTwill; for all others both are.
    gap = made["all"]["gap"]
    assert gap["doctwill"]["other"] == "xberg" == gap["doctwill-ingest"]["other"]
    assert gap["xberg"]["other"] == "doctwill-ingest"
    assert round(gap["doctwill"]["value"], 6) == round(value["both"]["doctwill"] - value["both"]["xberg"], 6)
    # Halves by the last digit of the hash; the last file counts as open.
    assert (made["files open"], made["files closed"]) == (3, 1)
    assert made["closed"]["both"]["xberg"]["value"] == 1 and made["open"]["both"]["docling"]["value"] == 1 / 3


def test_the_readers_whose_tables_are_counted_as_data():
    pytest.importorskip("numpy")
    module = importlib.import_module("merged_sums")
    assert module.readers("pdf", module.OFFERS_TABLES) == ["doctwill", "docling", "xberg", "pymupdf4llm"]
    assert module.readers("docx", module.OFFERS_TABLES) == ["doctwill", "docling", "xberg"]


def test_html_of_pymupdf4llm_differs_from_its_markdown_only_in_the_tables(monkeypatch):
    calls = []
    fake = SimpleNamespace(to_markdown=lambda path, **options: calls.append((path, options)))
    monkeypatch.setitem(sys.modules, "pymupdf4llm", fake)
    monkeypatch.syspath_prepend(Path(__file__).resolve().parents[1] / "engines")
    monkeypatch.delenv("DOCTWILL_BENCH_ORT_THREADS", raising=False)
    importlib.import_module("worker").converter("pymupdf4llm")(Path("a.pdf"))
    importlib.import_module("merged_read").html()(Path("a.pdf"))
    (path, usual), (again, asked) = calls
    assert path == again == "a.pdf" and asked == usual | {"table_output": "html"}


def test_precision_and_f1_of_a_file():
    """Rule 27: of the pairs that an output ties together, right and false ones, the share that is right; F1 with the recall."""
    module = importlib.import_module("merged_sums")
    precision, f1 = module.balance({"kept": "1100", "false": "010"})
    assert precision == pytest.approx(2 / 3) and f1 == pytest.approx(2 * (2 / 3) * 0.5 / (2 / 3 + 0.5))
    assert module.balance({"kept": "11", "false": "0"}) == (1.0, 1.0)
    assert module.balance({"kept": "00", "false": "1"}) == (0.0, 0.0)
    precision, f1 = module.balance({"kept": "00", "false": "0"})
    assert math.isnan(precision) and f1 == 0.0  # no pair tied: no precision, and F1 counts as 0


def test_a_file_that_a_reader_never_got_stops_the_sums(tmp_path):
    files = [("a" * 63 + d, "one", ["across"], {"doctwill": "1"}) for d in "01"]
    module, _ = summed(tmp_path, files)
    path = tmp_path / "scores/docx.xberg.jsonl.0-1"
    rows = path.read_text().splitlines()
    for hole in (rows[:1], [rows[0], rows[1].replace('"ok"', '"missing"')]):
        path.write_text("\n".join(hole) + "\n")
        with pytest.raises(ValueError, match="'xberg': 1"):
            module.sums(tmp_path)


def test_the_generous_reading_is_summed_for_the_readers_that_were_counted_so(tmp_path):
    files = [("a" * 63 + d, "one", ["across"], {"doctwill": "1"}) for d in "90"]
    module, _ = summed(tmp_path, files)
    assert module.sums(tmp_path)["titles"] == {}
    (tmp_path / "titles").mkdir()
    for name in ("doctwill-ingest", "docling"):
        rows = (tmp_path / f"scores/docx.{name}.jsonl.0-1").read_text().replace('"kept": "0"', '"kept": "1"')
        (tmp_path / f"titles/docx.{name}.jsonl.0-1").write_text(rows)
    made = module.sums(tmp_path)["titles"]["docx"]
    assert {r: x["value"] for r, x in made["all"]["both"].items()} == {"doctwill-ingest": 1, "docling": 1}
    assert made["all"]["gap"]["doctwill-ingest"]["other"] == "docling"
    assert made["closed"]["both"]["docling"]["value"] == 1 == made["files open"]


def test_the_calls_of_doctwill_are_set_against_the_tables_that_others_offer(tmp_path):
    marks = {"doctwill": "11", "doctwill-ingest": "10", "docling": "00"}
    files = [("a" * 63 + d, "one", ["across", "down"], marks) for d in "90"]
    module, main = summed(tmp_path, files)
    assert module.sums(tmp_path)["against data"] == {} == module.sums(tmp_path)["structured"]
    (tmp_path / "structured").mkdir()
    for name, kept in (("doctwill", "00"), ("docling", "10"), ("xberg", "00")):
        rows = [{"sha256": sha, "status": "ok", "kept": kept, "false": "0"} for sha, *_ in files]
        rows = [row | {"lenient kept": kept, "lenient false": "0"} for row in rows]
        (tmp_path / f"structured/docx.{name}.jsonl.0-1").write_text(
            "".join(json.dumps(r) + "\n" for r in rows)
        )
    made = module.sums(tmp_path)
    # The calls keep the marks of the column, the other readers get those of their tables.
    both = made["against data"]["docx"]["all"]["both"]
    assert {r: x["value"] for r, x in both.items()} == {
        "doctwill": 1,
        "doctwill-ingest": 0.5,
        "docling": 0.5,
        "xberg": 0,
    }
    gap = made["against data"]["docx"]["all"]["gap"]
    assert (gap["doctwill"]["value"], gap["doctwill"]["other"]) == (0.5, "docling")
    assert (gap["doctwill-ingest"]["value"], gap["doctwill-ingest"]["other"]) == (0, "docling")
    assert made["structured"]["docx"]["all"]["gap"]["doctwill"]["value"] == -0.5
    assert made["main"]["docx"] == main


def test_the_interval_is_that_of_makers_drawn_one_by_one():
    np = pytest.importorskip("numpy")
    module = importlib.import_module("merged_sums")
    rng = np.random.default_rng(5)
    makers = [f"m{i}" for i in rng.integers(0, 12, 60)]
    values = np.column_stack([rng.random(60), rng.random(60)])
    values[rng.random(60) < 0.3, 1] = np.nan
    fast = module.drawn(values, makers)
    assert fast.shape == (module.DRAWS, 2)
    names, slow = sorted(set(makers)), []
    for _ in range(4000):
        chosen = [i for m in rng.choice(names, len(names)) for i, x in enumerate(makers) if x == m]
        slow.append(np.nanmean(values[chosen], axis=0))
    for q in (2.5, 50, 97.5):
        assert np.allclose(np.percentile(fast, q, axis=0), np.percentile(slow, q, axis=0), atol=0.012)
    assert module.interval(0.5, np.full(5, np.nan)) is None
