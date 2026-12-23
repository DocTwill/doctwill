"""Headers and footers of RTF files."""

import doctwill
import pytest


def load(body):
    return doctwill.load_bytes("text.rtf", (r"{\rtf1\ansi" + STYLES + body + "}").encode())


STYLES = r"{\stylesheet{\s0 Normal;}{\s1\outlinelevel0 heading 1;}}"


def field(name, result):
    return r"{\field{\*\fldinst { " + name + r" \\* MERGEFORMAT }}{\fldrslt {" + result + "}}}"


def row(*cells):
    edges = "".join(rf"\cellx{2000 * (n + 1)}" for n in range(len(cells)))
    return rf"\trowd{edges}\pard\intbl " + r"\cell ".join(cells) + r"\cell\row\pard "


def test_the_numbers_of_the_pages_stay_out():
    page = field("PAGE", "22")
    bold = r"{\b " + page + "}"
    left = row(bold, "The city") + row("", "Annual plan")
    right = row("The city", page) + row("Annual plan", "")
    first = row(r"Page \chpgn")
    body = (
        rf"{{\header\pard\s1 The plan\par {page}\par}}"
        rf"{{\footer\pard Page {page} of {field('NUMPAGES', '30')}\par}}"
        r"\facingp\pard\s1 Scope\par\pard Page 22\par "
        rf"\sect\titlepg{{\footerf\pard\s1 {page}\par}}"
        rf"{{\footerl {left}\pard\par}}{{\footerr {right}\pard\par}}"
        rf"{{\headerf {first}\pard Edition 7, page {page}\par 2012\par}}"
        r"\pard Text\par"
    )
    assert load(body).content.split("\n\n") == [
        "# Scope",
        "Page 22",
        "Text",
        "The plan",
        "|  | The city |\n| --- | --- |\n|  | Annual plan |",
        "Edition 7, page",
        "2012",
    ]


def told(*sections, facing=False):
    """What the headers and footers of these sections say. The words of each stand in the file as `Kind number`."""
    body = "".join(
        r"\sect\sectd " * (n > 0)
        + (r"\titlepg " if first else "")
        + "".join(rf"{{\{kind}\pard {kind} {n}\par}}" for kind in kinds.split())
        + rf"\pard Text {n}\par"
        for n, (first, kinds) in enumerate(sections)
    )
    lines = load((r"\facingp " if facing else "") + r"\sectd " + body).content.split("\n\n")
    assert lines[: len(sections)] == [f"Text {n}" for n in range(len(sections))]
    return lines[len(sections) :]


EVERY = "headerl headerr headerf footerl footerr footerf"


@pytest.mark.parametrize(
    "sections, facing, shown",
    [
        ([(False, EVERY)], False, ["headerr 0", "footerr 0"]),
        ([(True, EVERY)], False, ["headerr 0", "headerf 0", "footerr 0", "footerf 0"]),
        ([(False, EVERY)], True, ["headerl 0", "headerr 0", "footerl 0", "footerr 0"]),
        ([(True, "header headerf"), (False, "header headerf")], False, ["header 0", "headerf 0", "header 1"]),
        # A section without a header of its own shows that of the section before it.
        ([(False, "headerf"), (False, ""), (True, "footerf")], False, ["headerf 0", "footerf 2"]),
        ([(False, "headerf"), (True, "headerf"), (False, "headerf")], False, ["headerf 1"]),
        ([(False, "headerf"), (False, "headerf")], False, []),
    ],
)
def test_headers_that_no_page_shows_stay_out(sections, facing, shown):
    assert told(*sections, facing=facing) == shown


def test_word_repeats_the_settings_of_a_section():
    """Behind a field, and inside of a header without what the section said about its first page"""
    again = r"\sectd\linex0 "
    page = field("PAGE", "3") + again
    first = rf"{{\headerf\pard First {page}\par}}"
    doc = load(rf"\sectd\titlepg{{\headerr\pard Plan {page}\par}}{first}\pard Text {page}more\par")
    assert doc.content.split("\n\n") == ["Text 3more", "Plan", "First"]
    # Without a new `\sectd`, a section is like the one before it.
    doc = load(rf"\sectd\titlepg\pard One\par\sect {first}\pard Two\par")
    assert doc.content.split("\n\n") == ["One", "Two", "First"]
    doc = load(rf"\sectd\titlepg\pard One\par\sect\sectd {first}\pard Two\par")
    assert doc.content.split("\n\n") == ["One", "Two"]


def test_a_header_that_no_page_shows_names_no_columns():
    names = table([NAMES])
    doc = load(header(names, kind="headerf") + table(VALUES[:2]))
    assert "Patient" not in doc.content and doc.tables[0]["header_rows"] == []
    doc = load(r"\titlepg " + header(names, kind="headerf") + table(VALUES[:2]))
    assert doc.tables[0]["headers"] == list(NAMES)


NAMES = ("Patient", "Visit", "Dose (mg)", "Weight (kg)")
VALUES = [(f"P-{n:03}", f"Week {n % 5}", str(10 + n), str(60 + n)) for n in range(1, 121)]


def table(rows, width=2000, more=""):
    """Rows of cells, each a text or a text with the number of columns it takes."""
    text = ""
    for cells in rows:
        cells = [cell if isinstance(cell, tuple) else (cell, 1) for cell in cells]
        ends = [sum(cell[1] for cell in cells[: n + 1]) for n in range(len(cells))]
        edges = "".join(rf"\cellx{round(width * end)}" for end in ends)
        text += (
            rf"\trowd{more}{edges}\pard\intbl " + r"\cell ".join(cell[0] for cell in cells) + r"\cell\row "
        )
    return text + r"\pard "


def header(*parts, kind="header"):
    return rf"{{\{kind}\pard " + "".join(parts) + "}"


def lines(*texts):
    return "".join(rf"\pard {text}\par " for text in texts)


def test_names_above_the_page_belong_to_the_table_below(tmp_path):
    """The report of a statistics program repeats the title and the names of the columns on every page."""
    body = (
        header(lines("Table 14.1: Doses by visit"), table([NAMES]), r"\par")
        + header(lines("Source: study 7"), kind="footer")
        + table(VALUES)
        + lines("End of the report")
    )
    doc = load(body)
    assert doc.content.startswith(
        "Table 14.1: Doses by visit\n\n"
        "| Patient | Visit | Dose (mg) | Weight (kg) |\n"
        "| --- | --- | --- | --- |\n"
        "| P-001 | Week 1 | 11 | 61 |\n"
    )
    assert doc.content.endswith("| P-120 | Week 0 | 130 | 180 |\n\nEnd of the report\n\nSource: study 7")
    (one,) = doc.tables
    assert (one["header_rows"], one["headers"], one["rows"]) == ([1], list(NAMES), 121)
    path = tmp_path / "report.rtf"
    path.write_text(r"{\rtf1\ansi" + STYLES + body + "}")
    texts = [chunk["text"] for item in doctwill.ingest(path, chunk_size=700) for chunk in item.chunks]
    values = [text for text in texts if "| P-" in text]
    assert len(values) > 2
    for text in values:
        assert "Table 14.1: Doses by visit" in text and "| " + " | ".join(NAMES) + " |" in text, text


def test_names_in_two_rows_above_the_page():
    """Programs give the two tables widths that differ by a few percent."""
    above = [("", ("Placebo", 2), ("Active", 2)), ("Visit", "n", "Mean", "n", "Mean")]
    rows = [(f"Week {n}", "86", f"{n}.5", "84", f"{n}.1") for n in range(1, 9)]
    doc = load(header(table(above, 2000)) + table(rows, 2140))
    (one,) = doc.tables
    assert one["headers"] == ["Visit", "Placebo / n", "Placebo / Mean", "Active / n", "Active / Mean"]
    assert (one["header_rows"], one["rows"], one["columns"]) == ([1, 2], 10, 5)
    assert [(m["row"], m["column"], m["colspan"]) for m in one["merges"]] == [(1, 2, 2), (1, 4, 2)]


def test_each_section_has_the_names_above_its_pages():
    second = ("Site", "Opened", "Closed", "Patients")
    sites = [("Bergen", "2019", "2021", "14"), ("Oslo", "2020", "2022", "31")]
    names = table([NAMES])
    doc = load(
        header(lines("Study 7", "Doses"), names, kind="headerf")
        + header(lines("Study 7", "Doses"), names)
        + table(VALUES[:2])
        + r"\sect\sectd "
        + header(lines("Study 7", "Sites"), table([second]))
        + table(sites)
        + lines("End")
    )
    doses = "| P-001 | Week 1 | 11 | 61 |\n| P-002 | Week 2 | 12 | 62 |"
    rule = "\n| --- | --- | --- | --- |\n"
    assert doc.content.split("\n\n") == [
        "Study 7",
        "Doses",
        "| Patient | Visit | Dose (mg) | Weight (kg) |" + rule + doses,
        "Sites",
        "| Site | Opened | Closed | Patients |"
        + rule
        + "| Bergen | 2019 | 2021 | 14 |\n| Oslo | 2020 | 2022 | 31 |",
        "End",
    ]


@pytest.mark.parametrize("end", [r"\sect\sectd ", r"{\pard\par}\sect\sectd ", r"\pard\par\sect\sectd "])
@pytest.mark.parametrize("above", ["other names", "a line", "the same names", "the same names and title"])
def test_a_section_begins_right_behind_a_row(end, above):
    """The rows of both sections are one table only where the same header stands above both."""
    title = lines("Table 1")
    second = {
        "other names": lines("Table 2") + table([("Yard", "City", "Boats", "Cars")]),
        "a line": lines("Yards"),
        "the same names": lines("Table 2") + table([NAMES]),
        "the same names and title": title + table([NAMES]),
    }[above]
    doses = table(VALUES[:3]).removesuffix(r"\pard ")
    yards = [("Y1", "Lund", "4", "7"), ("Y2", "Molde", "5", "9")]
    doc = load(header(title, table([NAMES])) + doses + end + header(second) + table(yards) + lines("End"))
    first, *more = doc.tables
    assert first["headers"] == list(NAMES)
    if above == "the same names and title" and end.startswith(r"\sect"):
        assert first["rows"] == 6 and not more
        return
    assert first["rows"] == 4 and len(more) == 1
    names = {"other names": ["Yard", "City", "Boats", "Cars"], "a line": list(yards[0])}.get(
        above, list(NAMES)
    )
    assert (more[0]["headers"], more[0]["header_rows"]) == (names, [] if above == "a line" else [1])
    assert more[0]["rows"] == (2 if above == "a line" else 3)
    assert doc.content.count("Patient") == 1 + above.startswith("the same")


def test_other_tables_above_the_page_stay_there():
    names, values = table([NAMES]), table(VALUES[:3])
    three = [cells[:3] for cells in VALUES[:3]]
    own = table([("Person", "Date", "Milligrams", "Kilograms")], more=r"\trhdr")
    for above, below in (
        # The left, the middle and the right part of a letterhead.
        (table([("Fjord Ltd", "Annual plan", "Edition 7")]), table(three)),
        # Columns of other widths, or another number of them.
        (table([NAMES], 1500), values),
        (names, table(three)),
        # The names stand above this text, not above the table.
        (names, lines("All doses were taken.") + values),
        # The table has names of its own, or the same ones.
        (names, own[: -len(r"\pard ")] + values),
        (names, table([NAMES, *VALUES[:3]])),
        # A form with a single word in its header.
        (table([("Doses", "", "", "")]), values),
    ):
        doc = load(header(above) + below)
        last = doc.tables[-1]
        assert len(doc.tables) == 2 and doc.content.endswith(
            doc.content[doc.blocks[last["start_block"]]["start"] :]
        )
        assert last["rows"] == 1, doc.content
    # What stands below the page names nothing.
    assert load(header(names, kind="footer") + values).tables[-1]["rows"] == 1
