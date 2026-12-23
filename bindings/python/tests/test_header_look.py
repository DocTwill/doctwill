"""Whether the first row of a table names its columns: how it looks beside the rows below it tells."""

import zipfile

import doctwill
import pytest

KINDS = ["odt", "rtf", "html", "docx"]
ODF = " ".join(
    [
        f'xmlns:{n}="urn:oasis:names:tc:opendocument:xmlns:{n}:1.0"'
        for n in ("office", "table", "text", "style")
    ]
    + ['xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"']
)
WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"

PEOPLE = [
    ["Anna Berg", "Bergen", "Choir"],
    ["Jonas Vik", "Oslo", "Chess club"],
    ["Mari Dahl", "Narvik", "Board of the choir"],
    ["Per Lund", "Hamar", "Rowing"],
    ["Tuva Moe", "Bod", "Chess club"],
]
NAMES = ["Person", "Town", "Group"]
PLAIN, BOLD, GREY = (False, None), (True, None), (False, "CCCCCC")


def odt(path, rows, looks):
    styles = body = ""
    for i, bold in enumerate((False, True)):
        weight = "bold" if bold else "normal"
        styles += f'<style:style style:name="P{i}" style:family="paragraph">'
        styles += f'<style:text-properties fo:font-weight="{weight}"/></style:style>'
    for colour in {fill for _, fill in looks if fill}:
        styles += f'<style:style style:name="C{colour}" style:family="table-cell">'
        styles += f'<style:table-cell-properties fo:background-color="#{colour}"/></style:style>'
    for row, (bold, fill) in zip(rows, looks, strict=True):
        style = f' table:style-name="C{fill}"' if fill else ""
        body += "<table:table-row>"
        for cell in row:
            body += f'<table:table-cell{style}><text:p text:style-name="P{int(bold)}">{cell}</text:p>'
            body += "</table:table-cell>"
        body += "</table:table-row>"
    columns = f'<table:table-column table:number-columns-repeated="{len(rows[0])}"/>'
    with zipfile.ZipFile(path, "w") as file:
        file.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        file.writestr(
            "content.xml",
            f"<office:document-content {ODF}><office:automatic-styles>{styles}</office:automatic-styles>"
            f"<office:body><office:text><table:table>{columns}{body}</table:table>"
            "</office:text></office:body></office:document-content>",
        )


def rtf(path, rows, looks):
    body = r"{\rtf1\ansi{\colortbl;\red204\green204\blue204;}"
    for row, (bold, fill) in zip(rows, looks, strict=True):
        shade = r"\clcbpat1" if fill else ""
        body += r"\trowd" + "".join(rf"{shade}\cellx{2500 * (n + 1)}" for n in range(len(row)))
        cells = (rf"{{\b {cell}}}" if bold else cell for cell in row)
        body += r"\pard\intbl " + "".join(rf"{cell}\cell " for cell in cells) + r"\row" + "\n"
    path.write_text("".join(c if c.isascii() else rf"\u{ord(c)}?" for c in body) + r"\pard\par}")


def html(path, rows, looks):
    body = ""
    for row, (bold, fill) in zip(rows, looks, strict=True):
        colour = f' bgcolor="#{fill}"' if fill else ""
        cells = (f"<b>{cell}</b>" if bold else cell for cell in row)
        body += f"<tr{colour}>" + "".join(f"<td>{cell}</td>" for cell in cells) + "</tr>"
    path.write_text(f"<meta charset=utf-8><table>{body}</table>", encoding="utf-8")


def docx(path, rows, looks):
    body = ""
    for row, (bold, fill) in zip(rows, looks, strict=True):
        weight = "<w:rPr><w:b/></w:rPr>" if bold else ""
        shade = f'<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>' if fill else ""
        body += "<w:tr>"
        for cell in row:
            body += f'<w:tc><w:tcPr><w:tcW w:w="2500" w:type="dxa"/>{shade}</w:tcPr>'
            body += f"<w:p><w:r>{weight}<w:t>{cell}</w:t></w:r></w:p></w:tc>"
        body += "</w:tr>"
    grid = '<w:gridCol w:w="2500"/>' * len(rows[0])
    office = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
    package = "http://schemas.openxmlformats.org/package/2006"
    relation = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"
    with zipfile.ZipFile(path, "w") as file:
        file.writestr(
            "[Content_Types].xml",
            f'<Types xmlns="{package}/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            f'<Override PartName="/word/document.xml" ContentType="{office}"/></Types>',
        )
        file.writestr(
            "_rels/.rels",
            f'<Relationships xmlns="{package}/relationships">'
            f'<Relationship Id="rId1" Type="{relation}" Target="word/document.xml"/></Relationships>',
        )
        file.writestr(
            "word/document.xml",
            f'<w:document xmlns:w="{WORD}"><w:body><w:tbl><w:tblPr/><w:tblGrid>{grid}</w:tblGrid>{body}'
            "</w:tbl><w:p/></w:body></w:document>",
        )


def write(path, rows, looks=None):
    looks = looks or [PLAIN] * len(rows)
    {"odt": odt, "rtf": rtf, "html": html, "docx": docx}[path.suffix[1:]](path, rows, looks)
    return path


def change(path, replace):
    """Changes the text of a file, or that of the main part of a package."""
    if not zipfile.is_zipfile(path):
        path.write_text(replace(path.read_text(encoding="utf-8")), encoding="utf-8")
        return
    with zipfile.ZipFile(path) as file:
        parts = {name: file.read(name).decode() for name in file.namelist()}
    main = "content.xml" if "content.xml" in parts else "word/document.xml"
    parts[main] = replace(parts[main])
    with zipfile.ZipFile(path, "w") as file:
        for name, text in parts.items():
            file.writestr(name, text)


def header(path):
    (table,) = doctwill.load(path).tables
    return table["header_rows"]


@pytest.mark.parametrize("kind", KINDS)
def test_a_row_like_all_others_names_no_columns(tmp_path, kind):
    path = tmp_path / f"t.{kind}"
    assert header(write(path, PEOPLE)) == []
    # Each second row has a colour: the first is like the third.
    assert header(write(path, PEOPLE, [GREY, PLAIN, GREY, PLAIN, GREY])) == []
    # All of them are bold.
    assert header(write(path, PEOPLE, [BOLD] * 5)) == []
    # Dashes stand where a word is missing.
    assert header(write(path, [[name, "---", group] for name, _, group in PEOPLE])) == []


@pytest.mark.parametrize("kind", KINDS)
def test_names_look_another_way(tmp_path, kind):
    path = tmp_path / f"t.{kind}"
    for look in (BOLD, GREY):
        assert header(write(path, [NAMES, *PEOPLE], [look] + [PLAIN] * 5)) == [1]
    # Also above bold labels at the left, and above rows whose colour changes.
    assert header(write(path, [NAMES, *PEOPLE], [BOLD, *[GREY, PLAIN] * 2, GREY])) == [1]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(
    "rows",
    [
        # Numbers, dates and codes below words, and amounts below the names of quarters
        [["Town", "Ships"], ["Bergen", "41"], ["Oslo", "38"], ["Narvik", "12"]],
        [["Town", "Since"], ["Bergen", "3 May 1901"], ["Oslo", "4 June 1911"], ["Narvik", "5 July 1921"]],
        [["Part", "Place"], ["Bolt", "Shelf B12"], ["Nut", "Shelf B14"], ["Washer", "Box 7"]],
        [["Town", "Q1 2024"], ["Bergen", "41"], ["Oslo", "38"], ["Narvik", "12"]],
        # Dashes in the place of an amount
        [
            ["Town", "Ships", "Ferries"],
            ["Bergen", "41", "---"],
            ["Oslo", "---", "7"],
            ["Narvik", "---", "---"],
            ["Bod", "---", "3"],
            ["Hamar", "12", "---"],
        ],
        # Long texts below short words
        [
            ["Term", "Meaning"],
            ["Bollard", "a short post on a quay to which the lines of a ship are made fast"],
            ["Hawser", "a thick rope with which a ship is moored or towed by another one"],
            ["Fender", "a cushion that keeps the side of a ship from the stones of the quay"],
        ],
    ],
)
def test_what_stands_below_tells_names_as_well(tmp_path, kind, rows):
    assert header(write(tmp_path / f"t.{kind}", rows)) == [1]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize(
    "rows",
    [
        # Names of measuring points, above more numbers than codes
        [
            ["Point", "MP6", "MP7"],
            ["Device", "LH 31", "LH 31"],
            ["Grains", "2129", "2327"],
            ["Rate", "7", "5"],
        ],
        # Nothing at the left of the names
        [["", "Asked", "Agreed"], ["Harbour", "yes", "no"], ["School", "no", "no"], ["Church", "yes", "yes"]],
        # The names come again above the second part.
        [
            ["From", "Gift", "Outcome"],
            ["The opera", "Two seats", "Taken"],
            ["A choir", "A book", "Sent back"],
            ["From", "Gift", "Outcome"],
            ["A club", "A scarf", "Taken"],
        ],
        # Each column has texts of one kind, and another name. A blank more or less is no difference.
        [["Upper", "Lower"], ["Cell 1", "Cell 2"], ["Cell3", "Cell 4"]],
        [["Upper", "Lower"], ["free", "taken"], ["free", "taken"]],
        [
            ["Side", "Upper", "Lower"],
            ["East", "9ch / part", "8ch /part"],
            ["West", "7ch /part", "6ch / part"],
        ],
        # The names count.
        [["Step 1", "Step 2", "Step 3"], ["Wash", "Peel", "Cut"], ["Boil", "Drain", "Serve"]],
        [["Hall", "Day1", "Day2"], ["East", "Choir", "Chess club"], ["West", "Rowing", "Board"]],
    ],
)
def test_the_place_of_names_tells_as_well(tmp_path, kind, rows):
    assert header(write(tmp_path / f"t.{kind}", rows)) == [1]


@pytest.mark.parametrize("kind", KINDS)
def test_the_first_of_several_labels_and_values_names_nothing(tmp_path, kind):
    rows = [["Owner", "Head of stores"], ["Version", "7"], ["Approved", "3 May 2021"], ["Next", "1 May 2024"]]
    assert header(write(tmp_path / f"t.{kind}", rows)) == []
    # Labels with boxes to tick
    rows = [["Telephone", "☐", "Number", "none"], ["Guest room", "☐", "", ""], ["Kitchen", "☒", "", ""]]
    assert header(write(tmp_path / f"t.{kind}", rows)) == []


@pytest.mark.parametrize("kind", KINDS)
def test_places_that_count_as_those_below_them_are_no_names(tmp_path, kind):
    rows = [["Room 1", "Room 2"], ["Room 3", "Room 4"], ["Room 5", "Hall"], ["Room 7", "Room 8"]]
    assert header(write(tmp_path / f"t.{kind}", rows)) == []


@pytest.mark.parametrize("kind", KINDS)
def test_the_first_text_of_a_cell_tells_how_it_looks(tmp_path, kind):
    path = tmp_path / f"t.{kind}"
    # A program can write a sign without width at the end of each cell, which looks like nothing.
    write(path, [NAMES, *PEOPLE], [BOLD] + [PLAIN] * 5)
    marks = {"odt": "</text:p>", "html": "</td>", "docx": "</w:p></w:tc>", "rtf": r"\cell "}
    plain = {
        "odt": '<text:span text:style-name="T1">\u200b</text:span>',
        "html": "<span>\u200b</span>",
        "docx": "<w:r><w:t>\u200b</w:t></w:r>",
        "rtf": r"\u8203?",
    }
    change(path, lambda text: text.replace(marks[kind], plain[kind] + marks[kind]))
    assert header(path) == [1]
    # A bold word at the end of the values makes no names of the first row.
    write(path, PEOPLE)
    bold = {
        "odt": '<text:span text:style-name="P1">!</text:span>',
        "html": " <b>new</b>",
        "docx": "<w:r><w:rPr><w:b/></w:rPr><w:t> new</w:t></w:r>",
        "rtf": r"{\b  new}",
    }
    change(path, lambda text: text.replace(marks[kind], bold[kind] + marks[kind], 3))
    assert header(path) == []


@pytest.mark.parametrize("kind", KINDS)
def test_no_passage_repeats_a_row_of_a_list(tmp_path, kind):
    people = [[f"Person {name}", f"Town {name}", "Choir"] for name in ("one", "two", "three", "four", "five")]
    path = tmp_path / f"t.{kind}"
    for rows, looks, times in (
        (people * 8, [PLAIN] * 40, 8),
        ([NAMES, *people * 8], [BOLD] + [PLAIN] * 40, None),
    ):
        found = [
            c["text"]
            for item in doctwill.ingest(write(path, rows, looks), chunk_size=80)
            for c in item.chunks
        ]
        assert len(found) > 3
        first = " | ".join(rows[0])
        count = sum(text.count(first) for text in found)
        assert count == (times or len(found)), found


def page(tmp_path, *rows):
    path = tmp_path / "t.html"
    path.write_text(f"<table>{''.join(f'<tr>{row}</tr>' for row in rows)}</table>")
    return path


def test_names_below_groups_of_columns_belong_to_the_header(tmp_path):
    names = "<td>Day</td><td>Place</td><td colspan=3>Travel</td><td>Host</td>"
    parts = "<td></td><td></td><td>Rail</td><td>Bus</td><td>Air</td><td></td>"
    trip = "<td>Monday</td><td>Oslo</td><td></td><td>by night</td><td></td><td>The choir</td>"
    assert header(page(tmp_path, names, parts, trip)) == [1, 2]
    # A form that nobody has filled in yet
    assert header(page(tmp_path, names, parts, "<td></td>" * 6, "<td></td>" * 6)) == [1, 2]
    # Labels with their values below a group are no names.
    notes = "<td></td><td></td><td>Rail: 3</td><td>Bus: 2</td><td>Air: 0</td><td></td>"
    assert header(page(tmp_path, names, notes, trip)) != [1, 2]


def test_names_above_rows_of_single_cells_stay(tmp_path):
    names = "".join(f"<td>{name}</td>" for name in ("Adviser", "From", "Gift", "Outcome"))
    rows = [f"<td colspan=3>{name}</td>" for name in ("Anna Berg", "Nil", "Jonas Vik", "Nil")]
    assert header(page(tmp_path, names, *rows)) == [1]


def test_a_row_above_lines_over_the_whole_width_names_nothing(tmp_path):
    names, line = "<td><b>Choir of Bergen</b></td><td><b>Spring 2021</b></td>", "<td colspan=2>{}</td>"
    lines = [line.format(text) for text in ("Leave the list | Change it", "Sent by the office")]
    assert header(page(tmp_path, names, *lines)) == []
    assert "<th" not in doctwill.load(tmp_path / "t.html").content
    # They name the columns of a row below, and those of a form that nobody has filled in yet.
    values = "<td>Mass in D</td><td>Every Monday</td>"
    assert header(page(tmp_path, names, lines[0], values)) == [1]
    assert header(page(tmp_path, names, *["<td></td><td></td>"] * 3)) == [1]


@pytest.mark.parametrize("kind", KINDS)
def test_a_text_that_is_longer_than_any_name_names_nothing(tmp_path, kind):
    path = tmp_path / f"t.{kind}"
    singers, players = ("; ".join(f"{who} {n} of Bergen" for n in range(20)) for who in ("Singer", "Player"))
    rows = [[singers, players], ["On leave", "Nobody"]]
    assert header(write(path, rows, [BOLD, PLAIN])) == []
    # A question can be as long. Short answers stand below it.
    question = "How often did you sing or play with others " + "at home, at school or in a hall " * 6
    answers = [[f"Person {name}", answer] for name, answer in zip("ABCDE", ("Often", "Never") * 3)]
    assert header(write(path, [["Who", question], *answers], [BOLD] + [PLAIN] * 5)) == [1]


def test_a_cell_that_reaches_the_last_row_names_nothing(tmp_path):
    links = "<td rowspan=2>&lt;&lt; Tides</td><td>Up</td><td rowspan=2>Winds &gt;&gt;</td>"
    assert header(page(tmp_path, links, "<td>Home</td>")) == []


def test_what_a_plain_text_says_of_itself_is_no_other_look(tmp_path):
    row = "<td>{}</td><td>{}</td><td>{}</td>"
    plain = "<td style='font-weight:normal;color:#000;background:#fff;text-align:left'>{}</td>" * 3
    dark = "<td style='color:#fff;background:#000'>{}</td>" * 3
    others = [row.format(*person) for person in PEOPLE[1:]]
    assert header(page(tmp_path, plain.format(*PEOPLE[0]), *others)) == []
    assert header(page(tmp_path, dark.format(*NAMES), *others)) == [1]


def test_a_single_row_below_a_title_names_nothing(tmp_path):
    title, row = "<td colspan=2>Opening hours</td>", "<td>Monday to Friday</td><td>all day</td>"
    document = doctwill.load(page(tmp_path, title, row))
    assert document.tables[0]["header_rows"] == []
    assert "<th" not in document.content


def test_a_header_that_the_file_declares_stays(tmp_path):
    path = tmp_path / "t.html"
    rows = "".join("<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in PEOPLE)
    names = "".join(f"<td>{name}</td>" for name in NAMES)
    path.write_text(f"<table><thead><tr>{names}</tr></thead><tbody>{rows}</tbody></table>")
    assert header(path) == [1]


@pytest.mark.parametrize("cell", ["th", "td"])
def test_the_first_label_in_a_box_of_a_web_page_names_nothing(tmp_path, cell):
    # Some of the labels are links. With <th>, only the class of the values changes from row to row.
    colour = {"th": ["odd", "even", "plain", "last"], "td": [""] * 4}[cell]
    texts = [
        ("Ideas", "Loops, fixed points"),
        ("Stories", "In film"),
        ("Physics", "Curves"),
        ("People", "None yet"),
    ]
    rows = "<tr><td colspan=2><b>Journeys in time</b></td></tr>"
    for at, ((label, value), shade) in enumerate(zip(texts, colour, strict=True)):
        label = f'<a href="/{label}">{label}</a>' if at % 3 else label
        rows += f'<tr><{cell}>{label}</{cell}><td class="{shade}">{value}</td></tr>'
    path = tmp_path / "a.html"
    path.write_text(f"<table>{rows}</table>", encoding="utf-8")
    assert doctwill.load(path).tables[0]["header_rows"] == []


def test_a_row_of_a_label_and_values_can_name_the_numbers_below(tmp_path):
    rows = [("Town", "Tons", "Ships"), ("Ulm", 12, 3), ("Hof", 9, 4)]
    body = "".join(f"<tr><th>{a}</th><td>{b}</td><td>{c}</td></tr>" for a, b, c in rows)
    path = tmp_path / "a.html"
    path.write_text(f"<table>{body}</table>", encoding="utf-8")
    assert doctwill.load(path).tables[0]["header_rows"] == [1]
