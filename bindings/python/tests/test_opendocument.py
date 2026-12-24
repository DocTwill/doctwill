"""OpenDocument sheets, texts and slides: real tables, exact text, and nothing that is hidden."""

import io
import zipfile

import doctwill
import pytest

PARTS = {"ods": "spreadsheet", "odt": "text", "odp": "presentation"}
NAMES = {
    "draw": "drawing",
    "fo": "xsl-fo-compatible",
    "svg": "svg-compatible",
    **{k: k for k in ("office", "presentation", "style", "table", "text")},
}
SPACES = " ".join(f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"' for k, v in NAMES.items())
SPACES += ' xmlns:dc="http://purl.org/dc/elements/1.1/"'
XLINK = 'xmlns:xlink="http://www.w3.org/1999/xlink"'


def package(fmt, body, styles="", common=None, faces=""):
    root = "office:document-content"
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "content.xml",
            f"<{root} {SPACES}>{faces}<office:automatic-styles>{styles}</office:automatic-styles>"
            f"<office:body><office:{PARTS[fmt]}>{body}</office:{PARTS[fmt]}></office:body></{root}>",
        )
        if common:
            archive.writestr(
                "styles.xml", f"<office:document-styles {SPACES}>{common}</office:document-styles>"
            )
    return data.getvalue()


def load(fmt, body, styles="", common=None, faces="", **options):
    return doctwill.load_bytes(f"file.{fmt}", package(fmt, body, styles, common, faces), **options)


def tag(name, content="", /, **attributes):
    keys = "".join(f' table:{k.replace("_", "-")}="{v}"' for k, v in attributes.items())
    return f"<table:{name}{keys}>{content}</table:{name}>"


def p(text):
    return f"<text:p>{text}</text:p>"


def cell(text="", **attributes):
    return tag("table-cell", p(text) if text else "", **attributes)


def row(*cells, **attributes):
    return tag("table-row", "".join(c if c.startswith("<table:") else cell(c) for c in cells), **attributes)


def table(*rows, **attributes):
    return tag("table", "".join(rows), **{"name": "Data", **attributes})


COVERED = tag("covered-table-cell")


def tables(doc):
    return [[b["text"] for b in doc.blocks[t["start_block"] : t["end_block"]]] for t in doc.tables]


# Text


@pytest.mark.parametrize("fmt", ["ods", "odt"])
def test_cell_text_keeps_its_words_apart(fmt):
    cells = [
        "a<text:s/>b",
        'a <text:s text:c="2"/>b',
        "a<text:tab/>b",
        "a<text:line-break/>b",
        "<text:span>a</text:span> <text:span>\n   b</text:span>",
        '<text:a xmlns:xlink="x" xlink:href="https://example.org/">a link</text:a>',
        'a<text:s text:c="4000000000"/>b',
    ]
    lists = (
        "<text:list><text:list-item><text:p>one</text:p></text:list-item>"
        "<text:list-item><text:p>two</text:p></text:list-item></text:list>"
    )
    doc = load(fmt, table(row(*cells, tag("table-cell", p("list") + lists))), include_table_cells=True)
    (grid,) = doc.tables
    assert [c["text"] for c in grid["cells"]] == [
        "a b",
        "a   b",
        "a\tb",
        "a\nb",
        "a b",
        "a link",
        "a" + " " * 256 + "b",
        "list\n- one\n- two",
    ]


def test_text_document_in_order():
    body = (
        '<text:h text:outline-level="2"><text:number>1.</text:number>Goods<text:line-break/>in</text:h>'
        + p("Before<text:tab/>it")
        + table(row("k", "v"), row("a", "1"))
        + '<text:section text:name="s">'
        + p("After")
        + "</text:section><text:list><text:list-item>"
        + p("point")
        + "</text:list-item></text:list>"
    )
    doc = load("odt", body)
    assert doc.content == (
        "## 1. Goods in\n\nBefore\tit\n\n| k | v |\n| --- | --- |\n| a | 1 |\n\nAfter\n\n- point"
    )
    assert [b["source"]["element"] for b in doc.blocks] == [1, 2, 3, 3, 4, 5]


def entries(*parts, style="", **attributes):
    keys = "".join(f' text:{k.replace("_", "-")}="{v}"' for k, v in attributes.items())
    name = f' text:style-name="{style}"' if style else ""
    return f"<text:list{name}{keys}>{''.join(parts)}</text:list>"


def entry(*parts, **attributes):
    keys = "".join(f' text:{k.replace("_", "-")}="{v}"' for k, v in attributes.items())
    parts = "".join(part if part.startswith("<") else p(part) for part in parts)
    return f"<text:list-item{keys}>{parts}</text:list-item>"


def numbered(level, kind, name="list-level-style-number", **attributes):
    keys = "".join(f' style:{k.replace("_", "-")}="{v}"' for k, v in attributes.items())
    keys = keys.replace("style:display-levels", "text:display-levels")
    keys = keys.replace("style:start-value", "text:start-value")
    return f'<text:{name} text:level="{level}" style:num-format="{kind}"{keys}/>'


LISTS = "".join(
    f'<text:list-style style:name="{name}">{levels}</text:list-style>'
    for name, levels in {
        "Steps": numbered(1, "1", num_suffix=".")
        + numbered(2, "a", num_suffix=")")
        + numbered(3, "i", num_prefix="(", num_suffix=")"),
        "Clauses": numbered(1, "1") + numbered(2, "1", display_levels=2, num_suffix="."),
        "Rules": numbered(1, "1", num_list_format="Rule %1%:") + numbered(2, "A", num_list_format="%1%-%2%"),
        "Late": numbered(1, "1", num_suffix=".", start_value=3),
        "Letters": numbered(1, "a", num_suffix="."),
        "Doubled": numbered(1, "A", num_suffix=".", num_letter_sync="true"),
        "Counted": numbered(1, "一, 二, 三, ...", num_suffix="、"),
        "Dots": "".join(
            f'<text:list-level-style-bullet text:level="{n}" text:bullet-char="{sign}"/>'
            for n, sign in ((1, "•"), (2, "o"))
        ),
        "Dashes": numbered(1, "", num_suffix="–"),
        "Plain": numbered(1, "") + numbered(2, ""),
    }.items()
)


@pytest.mark.parametrize(
    ("body", "content"),
    [
        (
            entries(
                entry("open", entries(entry("seal"), entry("dial", entries(entry("deep"))))),
                entry("start", "and wait"),
                entry("stop"),
                style="Steps",
            ),
            "1. open\n    - a) seal\n    - b) dial\n        - (i) deep\n2. start\n\n    and wait\n\n3. stop",
        ),
        (
            entries(entry("one", entries(entry("two"))), entry("three"), style="Dots"),
            "- one\n    - two\n- three",
        ),
        (entries(entry("one", entries(entry("two")))), "- one\n    - two"),
        (
            entries(
                entry("a", entries(entry("b"), entry("c"))), entry("d", entries(entry("e"))), style="Clauses"
            ),
            "- 1 a\n    - 1.1. b\n    - 1.2. c\n- 2 d\n    - 2.1. e",
        ),
        (
            entries(entry("a", entries(entry("b"))), entry("c"), style="Rules"),
            "- Rule 1: a\n    - 1-A b\n- Rule 2: c",
        ),
        # Levels that hold only a deeper list show no label and count as begun.
        (entries(entry(entries(entry("deep"))), entry("top"), style="Clauses"), "- 1.1. deep\n- 2 top"),
        # A list goes on where another one stopped, if it says so and looks the same.
        (
            entries(entry("a"), entry("b"), style="Steps")
            + p("words")
            + entries(entry("c"), style="Steps", continue_numbering="true")
            + entries(entry("d"), style="Steps")
            + entries(entry("e"), style="Dots", continue_numbering="true")
            + entries(entry("f"), style="Steps", continue_numbering="true"),
            "1. a\n2. b\n\nwords\n\n3. c\n\n1\\. d\n- e\n2. f",
        ),
        (
            entries(entry("a"), style="Steps").replace("<text:list ", '<text:list xml:id="x" ')
            + entries(entry("b"), style="Clauses")
            + entries(entry("c"), style="Steps", continue_list="x"),
            "1. a\n- 1 b\n2. c",
        ),
        (
            entries(entry("a", start_value=5), entry("b"), entry("c", start_value=9), style="Steps")
            + entries(entry("d"), style="Late"),
            "5. a\n6. b\n\n9\\. c\n\n3. d",
        ),
        # The second list of an entry counts from its start, and an empty entry counts too.
        (
            entries(
                entry("a", entries(entry("b"), entry("<text:p/>"), entry("c")), entries(entry("d"))),
                style="Steps",
            ),
            "1. a\n    - a) b\n    - c) c\n    - a) d",
        ),
        (
            entries(entry("y", start_value=26), entry("z"), entry("y"), style="Letters")
            + entries(entry("y", start_value=26), entry("z"), entry("y"), style="Doubled"),
            "- z. y\n- aa. z\n- ab. y\n- Z. y\n- AA. z\n- BB. y",
        ),
        (
            entries(entry("甲方", start_value=11), entry("乙方"), style="Counted"),
            "- 十一、 甲方\n- 十二、 乙方",
        ),
        (entries(entry("a"), entry("b"), style="Dashes"), "- a\n- b"),
        # An entry can have a look of its own. It counts with the others, and a list in it looks as before.
        (
            entries(
                entry("a"),
                entry("b", entries(entry("c")), style_override="Clauses"),
                entry("d"),
                style="Steps",
            ),
            "1. a\n- 2 b\n    - a) c\n3. d",
        ),
        (entries(entry("a", entries(entry("b"))), style="Plain"), "a\n\nb"),
        (
            entries("<text:list-header>" + p("Title") + "</text:list-header>", entry("a"), style="Steps"),
            "Title\n\n1. a",
        ),
        # Impress writes a list for every change of style, with empty levels around its entry.
        (
            entries(entry("a"), style="Dots")
            + entries(entry(entries(entry("b"))), style="Dots")
            + entries(entry(entries(entry(entries(entry("c"))), entry("d"))), entry("e"), style="Dots"),
            "- a\n    - b\n        - c\n    - d\n- e",
        ),
        # A label that the file writes itself is not doubled.
        (entries(entry("<text:p><text:number>7.</text:number>a</text:p>"), style="Steps"), "7. a"),
        # What stands between two entries ends the list, and code would begin four spaces in.
        (
            entries(entry("a", table(row("k")), entries(entry("b")), "c"), entry("d"), style="Steps"),
            "1. a\n\n| k |\n| --- |\n\n- a) b\n\n    c\n\n2. d",
        ),
    ],
)
def test_lists_keep_their_labels_and_depth(body, content):
    assert load("odt", body, LISTS).content == content
    # The styles can also stand with the shared ones.
    assert load("odt", body, common=f"<office:styles>{LISTS}</office:styles>").content == content


def test_a_column_of_automatic_numbers_shows_them():
    def number(text="<text:p/>", **attributes):
        return tag("table-cell", entries(entry(text), style="Steps", **attributes))

    grid = table(
        row("No.", "Part"),
        row(number(), "Valve"),
        row(number(continue_numbering="true"), "Pump"),
        row(number("Tank", continue_numbering="true"), ""),
    )
    lines = load("odt", grid, LISTS).content.splitlines()
    assert lines[2:] == ["| 1. | Valve |", "| 2. | Pump |", "| 3. Tank |  |"]


def test_headings_have_the_numbers_of_the_outline():
    def heading(level, text, style="", **attributes):
        keys = "".join(f' text:{k.replace("_", "-")}="{v}"' for k, v in attributes.items())
        return f'<text:h text:outline-level="{level}" text:style-name="{style}"{keys}>{text}</text:h>'

    outline = "".join(numbered(n, "1", "outline-level-style", display_levels=n) for n in (1, 2))
    common = f"<office:styles><text:outline-style>{outline}</text:outline-style></office:styles>"
    off = '<style:style style:name="Off" style:family="paragraph" style:list-style-name=""/>'
    off += '<style:style style:name="Quiet" style:family="paragraph" style:parent-style-name="Off"/>'
    body = (
        heading(1, "Scope")
        + heading(2, "Parts")
        + heading(2, "Terms")
        + heading(3, "Short")
        + heading(1, "Preface", is_list_header="true")
        + heading(1, "Annex", "Quiet")
        + heading(1, "Rules")
        + heading(2, "First")
        + heading(1, "Later", restart_numbering="true", start_value=7)
        + entries(entry(heading(2, "Listed")), style="Steps")
        + heading(1, "<text:number>9</text:number>Own")
    )
    assert load("odt", body, off + LISTS, common).content.split("\n\n") == [
        "# 1 Scope",
        "## 1.1 Parts",
        "## 1.2 Terms",
        "### Short",
        "# Preface",
        "# Annex",
        "# 2 Rules",
        "## 2.1 First",
        "# 7 Later",
        "## 1. Listed",
        "# 9 Own",
    ]
    assert load("odt", heading(1, "Scope"), common=common.replace('"1"', '""')).content == "# Scope"


def test_passages_keep_the_depth_of_a_list(tmp_path):
    body = entries(entry("one", entries(entry("two", entries(entry("three"))))), entry("four"), style="Steps")
    path = tmp_path / "list.odt"
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr(
            "content.xml",
            f"<office:document-content {SPACES}><office:automatic-styles>{LISTS}</office:automatic-styles>"
            f"<office:body><office:text>{body}</office:text></office:body></office:document-content>",
        )
    (item,) = doctwill.ingest([path])
    assert item.chunks[0]["text"] == "1. one\n    - a) two\n        - (i) three\n2. four"


def test_what_stands_beside_a_paragraph_is_read_once():
    note = (
        "<text:note><text:note-citation>1</text:note-citation><text:note-body>{}</text:note-body></text:note>"
    )
    body = (
        "<text:tracked-changes><text:changed-region><text:deletion>"
        + p("deleted")
        + "</text:deletion></text:changed-region></text:tracked-changes>"
        + p("In 2019" + note.format(p("Source: audit")) + " costs rose")
        + p("Frame<draw:frame><draw:text-box>" + p("boxed") + "</draw:text-box></draw:frame> here")
        + p(
            "Text<office:annotation><dc:creator>Kim</dc:creator><dc:date>2024-01-01</dc:date>"
            + p("check")
            + "</office:annotation> end"
        )
    )
    assert load("odt", body).content == (
        "In 2019[^1] costs rose\n\n[^1]: Source: audit\n\nFrame here\n\nboxed\n\nText end\n\n**Comment (Kim):** check"
    )


@pytest.mark.parametrize("fmt", ["odt", "odp", "ods"])
def test_visible_drawings_keep_written_descriptions_and_their_place(fmt):
    def frame(title, desc, extra=""):
        return (
            f"<draw:frame{extra}><draw:image/><svg:title>{title}</svg:title>"
            f"<svg:desc>{desc}</svg:desc></draw:frame>"
        )

    pictures = (
        frame("河口", "Flood stages &amp; gates")
        + frame("image003", "photo.png")
        + frame("C:\\Archive\\photo.jpg", "Chart. Description automatically generated")
        + frame("private", "secret", ' draw:display="none"')
    )
    body = {
        "odt": p("Here " + pictures + " today") + p("Next"),
        "odp": "<draw:page/>" + f"<draw:page>{pictures}</draw:page>",
        "ods": table(row("First"), row(tag("table-cell", pictures))),
    }[fmt]
    doc = load(fmt, body)
    for text in ["河口", "Flood stages & gates"]:
        assert doc.content.count(text) == 1
        (block,) = [b for b in doc.blocks if text in doc.content.encode()[b["start"] : b["end"]].decode()]
        if fmt == "odp":
            assert block["source"] == {"type": "slide", "slide": 2}
        if fmt == "ods":
            assert block["source"] == {"type": "sheet", "sheet": "Data", "row": 2}
    assert all(
        s not in doc.content for s in ("image003", "photo", "Archive", "generated", "private", "secret")
    )
    if fmt == "odt":
        assert doc.content == "Here today\n\n河口\n\nFlood stages & gates\n\nNext"


@pytest.mark.parametrize("fmt", ["odt", "odp", "ods"])
def test_what_is_said_about_a_text_box_stays_out(fmt):
    """The program that marks a file as secret writes a note for itself there. No page shows it, and DOCX files do not
    give it either."""
    note = "<svg:desc>{&quot;HashCode&quot;:-1264847310,&quot;Height&quot;:841.0}</svg:desc>"

    def frame(inside):
        return f"<draw:frame>{inside}<svg:title>MSIPCM</svg:title>{note}</draw:frame>"

    boxes = frame("<draw:text-box/>") + frame(f"<draw:text-box>{p('Official')}</draw:text-box>")
    # A box can stand for a picture where a program cannot show that.
    both = (
        frame("<draw:image/><draw:text-box/>").replace("HashCode", "Pump").replace("MSIPCM", "The new pump")
    )
    body = {
        "odt": p("Here " + boxes + both) + table(row(tag("table-cell", p("Cell" + boxes)))),
        "odp": f"<draw:page>{boxes}{both}</draw:page>",
        "ods": table(row("First"), row(tag("table-cell", boxes + both))),
    }[fmt]
    content = load(fmt, body).content
    assert "Hash" not in content and "MSIPCM" not in content
    assert content.count("Official") == (2 if fmt == "odt" else 1)
    assert content.count("The new pump") == 1


@pytest.mark.parametrize("times", [0, -3])
@pytest.mark.parametrize("fmt", ["odt", "ods"])
def test_a_span_or_a_repetition_of_nought_or_less_counts_as_one(fmt, times):
    """LibreOffice reads it so. The whole file was refused."""
    first = row(
        cell("Pier", number_columns_spanned=times, number_rows_spanned=times),
        cell("Boats", number_columns_repeated=times),
    )
    rows = first + row("North", "4", number_rows_repeated=times)
    column = tag("table-column", number_columns_repeated=times) * 2
    doc = load(fmt, table(column, rows), include_table_cells=True)
    cells = [(c["row"], c["column"], c["rowspan"], c["colspan"], c["text"]) for c in doc.tables[0]["cells"]]
    assert cells == [(1, 1, 1, 1, "Pier"), (1, 2, 1, 1, "Boats"), (2, 1, 1, 1, "North"), (2, 2, 1, 1, "4")]


@pytest.mark.parametrize("times", [2**40, 10**20 - 1])
def test_a_row_that_is_said_to_come_back_without_end_is_shown_once(times):
    rows = row("Pier", number_rows_repeated=times) + row("Boats")
    doc = load("ods", table(rows) + table(row("Crew"), name="Last"))
    assert [doc.content.count(word) for word in ("Pier", "Boats", "Crew")] == [1, 1, 1]
    assert any("beyond the supported grid" in warning for warning in doc.warnings)


def test_descriptions_in_a_table_and_title_fields_have_distinct_roles():
    body = p("Field <text:title>Report</text:title>")
    body += table(row(tag("table-cell", "<draw:g><svg:desc>River mouth</svg:desc></draw:g>")))
    doc = load("odt", body, include_table_cells=True)
    assert doc.content.startswith("Field Report")
    assert doc.tables[0]["cells"][0]["text"] == "River mouth"
    with pytest.raises(doctwill.LimitError, match="max_output_bytes"):
        load("odt", "<draw:frame><svg:desc>Longer than allowed</svg:desc></draw:frame>", max_output_bytes=5)


@pytest.mark.parametrize("fmt", ["odt", "odp"])
def test_deep_sections_keep_visible_siblings_and_hide_whole_subtrees(fmt):
    def deep(body):
        return "<text:section>" * 3000 + body + "</text:section>" * 3000

    hidden = '<text:section text:display="none">' + deep(p("private")) + "</text:section>"
    body = p("before") + deep(p("inside") + hidden + p("beside")) + deep(p("also")) + p("after")
    if fmt == "odp":
        body = f"<draw:page>{body}</draw:page>"
    doc = load(fmt, body)
    assert doc.content.split() == ["before", "inside", "beside", "also", "after"]
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert len(doc.warnings) == 1 and "flattened" in doc.warnings[0]


def test_hidden_text_stays_out():
    styles = (
        '<style:style style:name="T9" style:family="text">'
        '<style:text-properties text:display="none"/></style:style>'
        '<style:style style:name="P9" style:family="paragraph" style:parent-style-name="Quiet"/>'
    )
    common = (
        '<office:styles><style:style style:name="Quiet" style:family="paragraph">'
        '<style:text-properties text:display="none"/></style:style></office:styles>'
    )
    body = (
        p('seen<text:span text:style-name="T9"> secret</text:span>')
        + '<text:p text:style-name="P9">secret</text:p>'
        + p('secret<text:hidden-paragraph text:is-hidden="true"/>')
        + p('also <text:hidden-text text:is-hidden="true">secret</text:hidden-text>seen')
        + '<text:section text:display="none">'
        + p("secret")
        + table(row("secret"))
        + '</text:section><text:section text:display="condition" text:is-hidden="true">'
        + p("secret")
        + '</text:section><text:section text:display="condition">'
        + p("shown")
        + "</text:section>"
    )
    assert load("odt", body, styles, common).content == "seen\n\nalso seen\n\nshown"


# Tables in texts and slides


def test_tables_have_merges_and_repeats():
    grid = table(
        tag("table-column", number_columns_repeated=4),
        tag("table-header-rows", row("Item", cell("Costs", number_columns_spanned=2), COVERED, "Note")),
        row(
            cell("A", number_rows_spanned=3),
            cell("1", number_columns_repeated=2),
            cell("x<text:line-break/>y"),
        ),
        row(COVERED, "2", "3", "", number_rows_repeated=2),
    )
    doc = load("odt", grid, include_table_cells=True)
    assert doc.content == (
        "<table>\n"
        '<tr><th>Item</th><th colspan="2">Costs</th><th>Note</th></tr>\n'
        '<tr><td rowspan="3">A</td><td>1</td><td>1</td><td>x<br> y</td></tr>\n'
        "<tr><td>2</td><td>3</td><td></td></tr>\n"
        "<tr><td>2</td><td>3</td><td></td></tr>\n"
        "</table>"
    )
    (found,) = doc.tables
    assert (found["rows"], found["columns"]) == (4, 4)
    assert found["merges"] == [
        {"row": 1, "column": 2, "rowspan": 1, "colspan": 2},
        {"row": 2, "column": 1, "rowspan": 3, "colspan": 1},
    ]


def test_declared_header_rows():
    header = tag(
        "table-header-rows",
        row(cell("Year", number_rows_spanned=2), cell("Share", number_columns_spanned=2), COVERED)
        + row(COVERED, "Men", "Women"),
    )
    lines = load("odt", table(header, row("2024", "1", "2"))).content.splitlines()
    assert lines[2:4] == ["<tr><th>Men</th><th>Women</th></tr>", "<tr><td>2024</td><td>1</td><td>2</td></tr>"]


def test_cells_under_a_merge_may_be_left_out():
    complete = table(
        row(cell("a", number_columns_spanned=2, number_rows_spanned=2), COVERED, "b"),
        row(COVERED, COVERED, "c"),
        row("d", "e", "f"),
    )
    short = table(
        row(cell("a", number_columns_spanned=2, number_rows_spanned=2), "b"), row("c"), row("d", "e", "f")
    )
    doc = load("odt", short)
    assert '<td rowspan="2" colspan="2">a</td><td>b</td>' in doc.content
    assert doc.content == load("odt", complete).content


def test_nested_table_follows_its_own():
    inner = table(row("in", "ner"), row("1", "2"), is_sub_table="true")
    doc = load("odt", table(row("k", "v"), row("a", tag("table-cell", p("text") + inner))) + p("After"))
    tables = "| k | v |\n| --- | --- |\n| a | text |", "| in | ner |\n| --- | --- |\n| 1 | 2 |"
    assert doc.content == "\n\n".join([*tables, "After"])
    assert doc.tables[1]["parent_cell"] == {"table_index": 0, "row": 2, "column": 2}


def test_hidden_rows_and_columns_of_a_text_table():
    grid = table(
        tag("table-column"),
        tag("table-column", visibility="collapse"),
        tag("table-column"),
        row(cell("wide", number_columns_spanned=3), COVERED, COVERED),
        row("a", "secret", "b"),
        row("secret", "secret", "secret", visibility="collapse"),
        row("c", "secret", "d"),
    )
    doc = load("odt", grid)
    assert "secret" not in doc.content
    assert doc.tables[0]["merges"] == [{"row": 1, "column": 1, "rowspan": 1, "colspan": 2}]
    assert (doc.tables[0]["rows"], doc.tables[0]["columns"]) == (3, 2)


def test_captions_have_a_counter():
    counter = '<text:sequence text:name="Table">2</text:sequence>'
    boxed = "<draw:frame><draw:text-box>" + p(f"Figure {counter}") + "</draw:text-box></draw:frame>"
    expected = {
        f"Table {counter}: Sales": ("Table 2: Sales", "caption"),
        f"Rule 7 holds for table {counter} as well": ("Rule 7 holds for table 2 as well", "text"),
        # The number of a formula
        f"({counter})": ("(2)", "text"),
        # The counter of a text box says nothing about the paragraph around it
        f"See {boxed}item": ("See item", "text"),
        "Table 3": ("Table 3", "text"),
    }
    for body, shown in expected.items():
        doc = load("odt", p(body))
        assert (doc.content.split("\n\n")[0], doc.blocks[0]["kind"]) == shown
    doc = load("odt", p(f"See {boxed}item"))
    assert (doc.content, doc.blocks[1]["kind"]) == ("See item\n\nFigure 2", "caption")


def test_slide_tables_and_hidden_slides():
    styles = (
        '<style:style style:name="dp2" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:visibility="hidden"/></style:style>'
    )
    frame = "<draw:frame>{}<draw:image/></draw:frame>"
    slide = '<draw:page draw:style-name="{}">{}<presentation:notes>{}</presentation:notes></draw:page>'
    grid = frame.format(table(row(cell("head", number_columns_spanned=2), COVERED), row("a", "b")))
    body = (
        slide.format("dp1", p("One") + grid, p("notes"))
        + slide.format("dp2", p("secret") + grid, "")
        + slide.format("dp1", p("Three"), "")
    )
    doc = load("odp", body, styles, location_markers=True)
    assert "secret" not in doc.content and "notes" not in doc.content
    assert [b["source"] for b in doc.blocks] == [{"type": "slide", "slide": n} for n in (1, 1, 1, 3)]
    assert len(doc.tables) == 1 and doc.metadata["slide_count"] == 3
    assert "<!-- slide 3 -->\n\nThree" in doc.content


def test_the_title_of_a_slide_heads_it():
    def frame(text, kind="", extra=""):
        keys = f' presentation:class="{kind}"' if kind else ""
        return f"<draw:frame{keys}{extra}><draw:text-box>{text}</draw:text-box></draw:frame>"

    bullets = entries(entry("Two pumps", entries(entry("Pump A"))))
    slides = [
        frame(p("Pumps"), "title") + frame(bullets, "outline"),
        # The title can stand last in the file, in lines, or in a list of its own.
        frame(p("Shown below"), "outline") + frame(p("Late") + p("title"), "title"),
        frame(entries(entry("Old<text:line-break/>way")), "title") + frame(p("Text")),
        frame(p("Free text")),
        # What the file hides or leaves empty is no title.
        frame(p("secret"), "title", ' draw:layer="off"') + frame("<text:p/>", "title") + frame(p("Rest")),
        frame(p("One"), "title") + frame(p("Two"), "title"),
        frame(p(f'See <text:a {XLINK} xlink:href="https://example.org/">the plan</text:a>'), "title"),
    ]
    layers = (
        '<office:master-styles><draw:layer-set><draw:layer draw:name="off" draw:display="none"/>'
        "</draw:layer-set></office:master-styles>"
    )
    body = "".join(f"<draw:page>{slide}</draw:page>" for slide in slides)
    doc = load("odp", body, common=layers)
    assert doc.content.split("\n\n") == [
        "## Pumps",
        "- Two pumps\n    - Pump A",
        "## Late title",
        "Shown below",
        "## Old way",
        "Text",
        "Free text",
        "Rest",
        "## One",
        "Two",
        "## See [the plan](https://example.org/)",
    ]
    headings = [b for b in doc.blocks if b["kind"] == "heading"]
    assert [(doc.content[b["start"] : b["end"]], b["level"], b["source"]["slide"]) for b in headings] == [
        ("## Pumps", 2, 1),
        ("## Late title", 2, 2),
        ("## Old way", 2, 3),
        ("## One", 2, 6),
        ("## See [the plan](https://example.org/)", 2, 7),
    ]


def test_notes_have_a_mark_where_the_text_names_them():
    def note(text, mark="", kind="footnote"):
        return (
            f'<text:note text:note-class="{kind}"><text:note-citation>{mark}</text:note-citation>'
            f"<text:note-body>{text}</text:note-body></text:note>"
        )

    comment = "<office:annotation>" + p("check") + "</office:annotation>"
    off = (
        '<style:style style:name="Off" style:family="paragraph"><style:text-properties text:display="none"/>'
    )
    hidden = '<text:p text:style-name="Off">secret</text:p>'
    body = (
        p(
            "Steel"
            + note(p("Grade A") + p("or better"), "1")
            + ", <text:span>wood"
            + note(p("Oak"), "*")
            + "</text:span>"
        )
        + p("Empty" + note("<text:p/>", "2") + " note, hidden" + note(hidden, "3") + " note")
        + f'<text:p text:style-name="Off">secret{note(p("secret"), "4")}</text:p>'
        + p(
            f'See <text:a {XLINK} xlink:href="https://example.org/">the {note(p("Draft"), "5")}plan</text:a>.'
        )
        # Lists stay whole. Their notes and comments follow them.
        + entries(
            entry("one" + note(entries(entry("First")), "*"), entries(entry("two" + comment))), style="Steps"
        )
        + "<text:soft-page-break/>"
        + entries(entry("three" + note(p("Third"), "[ iv ]")), style="Dots")
        + table(row("k", "v"), row("a", "1" + note(p("Rounded"), kind="endnote")))
        + entries(entry("last" + note(p("End"), "*")))
    )
    doc = load("odt", body, LISTS + off + "</style:style>")
    assert doc.content.split("\n\n") == [
        "Steel[^1], wood[^*]",
        "[^1]: Grade A",
        "or better",
        "[^*]: Oak",
        "Empty note, hidden[^3] note",
        "See [the plan](https://example.org/)[^5].",
        "[^5]: Draft",
        "1. one[^*-2]\n    - a) two\n- three[^iv]",
        "[^*-2]: - First",
        "**Comment:** check",
        "[^iv]: Third",
        "| k | v |\n| --- | --- |\n| a | 1[^7] |",
        "[^7]: Rounded",
        "- last[^*-3]",
        "[^*-3]: End",
    ]


# Worksheets


def test_repeated_rows_and_cells_of_a_sheet():
    grid = table(
        tag("table-column", number_columns_repeated=16384),
        row("k", cell("v", number_columns_repeated=2), cell(number_columns_repeated=16381)),
        row("a", "1", "2", number_rows_repeated=2),
        row(cell(number_columns_repeated=16384), number_rows_repeated=1048573),
    )
    doc = load("ods", grid)
    assert doc.content == "# Data\n\n| k | v | v |\n| --- | --- | --- |\n| a | 1 | 2 |\n| a | 1 | 2 |"
    assert doc.tables[0]["range"] == "A1:C3"
    assert [b["source"]["row"] for b in doc.blocks[1:]] == [1, 2, 3]


def test_sheets_rows_and_columns_that_do_not_show():
    styles = (
        '<style:style style:name="ta1" style:family="table"><style:table-properties table:display="true"/>'
        '</style:style><style:style style:name="ta2" style:family="table">'
        '<style:table-properties table:display="false"/></style:style>'
    )
    grid = table(
        tag("table-column"),
        tag("table-column", visibility="collapse"),
        tag("table-column-group", tag("table-column"), display="false"),
        tag("table-column"),
        tag("table-header-rows", row("k", "secret", "secret", "v")),
        row("a", "secret", "secret", "1"),
        row("secret", number_rows_repeated=3, visibility="filter"),
        tag("table-row-group", row("secret", "secret"), display="false"),
        row("b", "secret", "secret", "2"),
        style_name="ta1",
    )
    doc = load("ods", grid + table(row("secret"), name="Gone", style_name="ta2"), styles)
    assert doc.content == "# Data\n\n| k | v |\n| --- | --- |\n| a | 1 |\n| b | 2 |"
    assert doc.metadata["sheet_names"] == ["Data"]
    assert [b["source"]["row"] for b in doc.blocks[1:]] == [1, 2, 7]
    assert doc.tables[0]["range"] == "A1:D7"


def test_stored_copies_of_linked_data_are_not_sheets():
    link = "<table:dde-links><table:dde-link><office:dde-source/>{}</table:dde-link></table:dde-links>"
    doc = load("ods", table(row("a")) + link.format(tag("table", row("copy"))))
    assert "copy" not in doc.content and doc.metadata["sheet_names"] == ["Data"]


def test_hidden_styles_do_not_depend_on_prefixes():
    common = (
        '<office:styles><style:style style:name="Off" style:family="{}" '
        'xmlns:q="urn:oasis:names:tc:opendocument:xmlns:{}:1.0"><style:{}-properties q:display="{}"/>'
        "</style:style></office:styles>"
    )
    hidden = table(row("secret"), name="Gone", style_name="Off")
    doc = load("ods", table(row("a")) + hidden, common=common.format("table", "table", "table", "false"))
    assert doc.content == "# Data\n\n| a |\n| --- |"
    styles = '<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Off"/>'
    body = p("a") + '<text:p text:style-name="P1">secret</text:p>'
    common = common.format("paragraph", "text", "text", "none")
    assert load("odt", body, styles, common).content == "a"


def test_merges_of_a_sheet():
    grid = table(
        row(cell("Report", number_columns_spanned=3), COVERED, COVERED),
        row(cell("Area", number_rows_spanned=2), "Costs", "Units"),
        row(tag("covered-table-cell", p("stale")), "1", "2"),
    )
    doc = load("ods", grid)
    assert '<th colspan="3">Report</th>' in doc.content and "stale" not in doc.content
    assert '<th rowspan="2">Area</th>' in doc.content
    assert [len(t["merges"]) for t in doc.tables] == [2]
    assert any("merge" in warning for warning in doc.warnings)


def test_tables_of_a_sheet_end_at_blank_rows():
    grid = table(
        row("Name", "Units"),
        row("a", cell("1", value_type="float")),
        row(cell(), number_rows_repeated=2),
        row("Code", "City"),
        row("x", "Rome"),
    )
    doc = load("ods", grid.replace("table:value-type", "office:value-type"))
    assert [t["range"] for t in doc.tables] == ["A1:B2", "A5:B6"]
    assert [t["headers"] for t in doc.tables] == [["Name", "Units"], ["Code", "City"]]


@pytest.mark.parametrize("bold", ["cell", "row", "column", "common", None])
def test_bold_header_after_one_blank_row_starts_a_table(bold):
    style = {"cell": "ce1", "row": "ce1", "column": "ce1", "common": "ce2"}.get(bold, "ce3")
    weight = '<style:text-properties fo:font-weight="bold"/>'
    styles = (
        f'<style:style style:name="ce1" style:family="table-cell">{weight}</style:style>'
        '<style:style style:name="ce2" style:family="table-cell" style:parent-style-name="Heading"/>'
        '<style:style style:name="ce3" style:family="table-cell"/>'
    )
    common = (
        f'<office:styles><style:style style:name="Heading" style:family="table-cell">{weight}'
        "</style:style></office:styles>"
    )

    def head(*names):
        where = {"default_cell_style_name": style} if bold == "row" else {}
        own = {} if bold in ("row", "column") else {"style_name": style}
        return row(*(cell(name, **own) for name in names), **where)

    def line(*values):
        return row(*(cell(value, style_name="ce3") for value in values))

    column = {"default_cell_style_name": style} if bold == "column" else {}
    grid = table(
        tag("table-column", number_columns_repeated=2, **column),
        head("Name", "City"),
        line("a", "Rome"),
        line("b", "Oslo"),
        row(cell()),
        head("Team", "Lead"),
        line("c", "Ann"),
    )
    ranges = [t["range"] for t in load("ods", grid, styles, common).tables]
    assert ranges == (["A1:B6"] if bold is None else ["A1:B3", "A5:B6"])


def test_empty_columns_of_a_sheet():
    # A column for space does not take the labels from their values
    near = table(row("Month", "", "Rejected"), row("May", "", "5"), row("June", "", "7"))
    doc = load("ods", near)
    assert doc.content.splitlines()[2:] == [
        "| Month |  | Rejected |",
        "| --- | --- | --- |",
        "| May |  | 5 |",
        "| June |  | 7 |",
    ]
    # What lies far away does not make every row as wide as the sheet
    far = table(*(row("a", "1", cell(number_columns_repeated=5000), "x") for _ in range(50)))
    doc = load("ods", far)
    assert [t["range"] for t in doc.tables] == ["A1:B50", "GJK1:GJK50"]


def test_comments_and_drawings_of_a_sheet():
    box = "<draw:frame><draw:text-box>" + p("Note: {}") + "</draw:text-box></draw:frame>"
    framed = "<draw:frame><draw:text-box>" + table(row("in", "box")) + "</draw:text-box></draw:frame>"
    note = "<office:annotation><dc:creator>Kim</dc:creator>" + p("comment") + "</office:annotation>"
    grid = table(
        tag("shapes", box.format("in thousands")),
        tag("table-column"),
        tag("table-column", visibility="collapse"),
        row("k", "v"),
        row(
            tag("table-cell", note + p("a") + box.format("estimate") + framed),
            tag("table-cell", box.format("secret")),
        ),
    )
    doc = load("ods", grid)
    assert doc.content == (
        "# Data\n\n| k |\n| --- |\n| a |\n\nNote: in thousands\n\nNote: estimate\n\nin\tbox"
    )
    assert [b["source"]["row"] for b in doc.blocks[-3:]] == [None, 2, 2]


def test_values_without_text():
    def value(kind, key, data, text=""):
        return f'<table:table-cell office:value-type="{kind}" office:{key}="{data}">{text}</table:table-cell>'

    cells = [
        value("float", "value", "0.41199999999999998"),
        value("currency", "value", "12.5"),
        value("percentage", "value", "0.125"),
        value("boolean", "boolean-value", "true"),
        value("date", "date-value", "2024-05-01"),
        value("time", "time-value", "PT8H05M00S"),
        value("string", "string-value", "words"),
        # The format of this one shows nothing
        value("float", "value", "7", "<text:p/>"),
        value("float", "value", "1", p("1.00 kg")),
    ]
    last = load("ods", table(row(*["h"] * 9), row(*cells))).content.splitlines()[-1]
    assert last == "| 0.412 | 12.5 | 12.5% | TRUE | 2024-05-01 | 08:05:00 | words |  | 1.00 kg |"


def test_cells_tell_the_value_behind_their_text():
    def value(kind, key, data, text, columns=1):
        keys = f'office:value-type="{kind}" office:{key}="{data}" table:number-columns-repeated="{columns}"'
        return f"<table:table-cell {keys}>{p(text)}</table:table-cell>"

    given = [
        (value("percentage", "value", "0.12345", "12.3%", columns=2), "0.12345"),
        (value("currency", "value", "1234.5", "£1,234.50"), "1234.5"),
        (value("float", "value", "0", "-"), "0"),
        (value("date", "date-value", "2024-01-31T08:30:00", "31 Jan"), "2024-01-31 08:30:00"),
        (value("date", "date-value", "2022-11-03T00:00:00", "03/11/2022"), "2022-11-03"),
        (value("time", "time-value", "PT36H05M00S", "36:05"), "36:05:00"),
        # The text is the value already, or the format puts words in its place.
        (value("float", "value", "1234.5", " 1234.50"), None),
        (value("date", "date-value", "2024-01-31", "2024-01-31"), None),
        (value("float", "value", "42", "n/a"), None),
        # No date, time or number at all
        (value("date", "date-value", "31 January, " * 9, "31 Jan"), None),
        (value("time", "time-value", "soon", "8:30"), None),
        (value("float", "value", "NaN", "7 kg"), None),
        (value("string", "string-value", "stored", "shown"), None),
    ]
    sheet = table(row(*["h"] * 14), row(*(cell for cell, _ in given)))
    doc = load("ods", sheet, include_table_cells=True)
    shown = [c.get("value") for c in doc.tables[0]["cells"] if c["row"] == 2]
    assert shown == [given[0][1], *(expected for _, expected in given)]
    assert load("ods", sheet).content == doc.content


def test_long_values_of_repeated_cells_stay_within_the_output_limit():
    hours = "9" * 10_000
    keys = (
        f'office:value-type="time" office:time-value="PT{hours}H00M00S" table:number-columns-repeated="9000"'
    )
    sheet = table(row("a"), row(f"<table:table-cell {keys}>{p('1')}</table:table-cell>"))
    doc = load("ods", sheet, include_table_cells=True, max_output_bytes=1 << 20)
    assert doc.warnings == [
        "Left out the rows of sheet Data from row 2 on: max_output_bytes (1048576) is reached."
    ]
    assert doc.content.endswith("| a |\n| --- |") and hours not in str(doc.to_dict())


def test_divided_cell_stays_in_its_cell():
    inner = table(row("a", "b"), row("c", tag("table-cell", table(row("d", "e")))), is_sub_table="true")
    doc = load("ods", table(row("k", "v"), row("x", tag("table-cell", inner))), include_table_cells=True)
    assert doc.metadata["sheet_names"] == ["Data"]
    (grid,) = doc.tables
    assert grid["cells"][-1]["text"] == "a\tb\nc\td\te"


# Damaged and hostile files


@pytest.mark.parametrize("fmt", ["ods", "odt"])
def test_overlapping_merges_keep_the_document(fmt):
    grid = table(
        row(cell("a", number_columns_spanned=3, number_rows_spanned=3), cell("b", number_rows_spanned=9)),
        row(cell("c", number_columns_spanned=9, number_rows_spanned=9), "d"),
        row(cell("e", number_columns_spanned=4)),
    )
    doc = load(fmt, grid)
    assert ' rowspan="3" colspan="3">a</t' in doc.content and len(doc.tables) == 1


@pytest.mark.parametrize("fmt", ["ods", "odt"])
@pytest.mark.parametrize(
    "grid",
    [
        table(row(cell("x", number_columns_repeated=100), number_rows_repeated=1000000)),
        table(row(cell(number_columns_repeated=2**64 - 1), cell(number_columns_repeated=9), "x")),
        table(row(cell("x" * 100000, number_columns_repeated=9000))),
        table(*[row(cell("x", number_columns_spanned=16384))] * 2000),
        tag("table", "<table:table-row><table:table-cell><table:table>" * 300 + p("x")).replace(
            p("x"), p("x") + "</table:table></table:table-cell></table:table-row>" * 300
        ),
        table(
            row("<table:table-cell>" + p("<text:span>" * 300 + "</text:span>" * 300) + "</table:table-cell>")
        ),
    ],
)
def test_huge_claims_fail_cleanly(fmt, grid):
    try:
        doc = load(fmt, grid)
    except doctwill.LimitError:
        return
    # The rows of a worksheet are told up to the limit.
    assert fmt == "ods" and doc.metadata["incomplete"] and any("is reached" in w for w in doc.warnings)


def test_excess_sheet_repeats_leave_the_stored_values_and_next_rows():
    rows = table(
        row("first", cell("second", number_columns_repeated=10**12), "past columns"),
        row("next", number_rows_repeated=2000000),
        row("past rows"),
        row("hidden", visibility="collapse"),
    )
    doc = load("ods", rows, include_table_cells=True)
    assert len(doc.warnings) == 1 and "once" in doc.warnings[0]
    for text in ("first", "second", "next", "past columns", "past rows"):
        assert doc.content.count(text) == 1
    assert "hidden" not in doc.content
    assert "Row 2000002, column 1: past rows" in doc.content
    assert "Row 1, column 1000000000002: past columns" in doc.content
    assert doc.tables[0]["range"] == "A1:B2"
    for claim in [
        table(row("x", number_rows_repeated=2000000)),
        table(row(cell("x", number_columns_repeated=10**12))),
    ]:
        with pytest.raises(doctwill.LimitError):
            load("odt", claim)
        partial = load("ods", claim)
        assert partial.content.count("x") == 1 and len(partial.warnings) == 1


def test_a_populated_repeat_beyond_the_default_block_budget_keeps_its_neighbors():
    data = table(row("start"), row("filled", number_rows_repeated=1048500), row("end"))
    doc = load("ods", data)
    assert doc.content.count("filled") == 1 and "end" in doc.content
    assert doc.tables[-1]["range"].startswith("A1048502")
    assert len(doc.warnings) == 1
    assert not load("ods", table(row("same", number_rows_repeated=4))).warnings


def test_ods_consolidation_and_blank_runs_do_not_take_the_tree_budget():
    def packaged(extra, cells=""):
        body = table(row("First", "Second"), row("Here", "There"), row(tag("table-cell", p("Last")) + cells))
        xml = (
            f"<office:document-content {SPACES}><office:body><office:spreadsheet>{body}{extra}"
            "</office:spreadsheet></office:body></office:document-content>"
        )
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("content.xml", xml)
        return data.getvalue()

    ranges = "&apos;Table A&apos;.B3:B4 " * 200_000
    setting = f'<table:consolidation table:source-cell-range-addresses="{ranges}"/>'
    # Packed once: an archive holds the time, and with it another hash.
    data = packaged(setting)
    doc = doctwill.load_bytes("range.ods", data)
    assert "There" in doc.content and "Last" in doc.content
    assert "Table A" not in doc.content
    # Nobody reads the ranges, so they do not count.
    short = doctwill.load_bytes("range.ods", data, max_archive_bytes=2 << 20)
    assert short.to_dict() == doc.to_dict() and not doc.warnings
    with pytest.raises(doctwill.LimitError, match="xml_part_bytes"):
        doctwill.load_bytes("range.ods", packaged(setting.replace("consolidation", "other")))
    doc = doctwill.load_bytes("blank.ods", packaged("", "<table:table-cell/>" * 260_000))
    assert "There" in doc.content and "Last" in doc.content


def test_empty_repeats_keep_their_position_and_populated_repeats_are_bounded():
    empty = row(cell(number_columns_repeated=8000), number_rows_repeated=700000)
    doc = load("ods", table(empty, row("Anchor")), max_blocks=3, max_cells=2)
    assert "Anchor" in doc.content
    assert doc.tables[0]["range"].startswith("A700001")
    grid = table(row(cell("real", number_columns_repeated=3), number_rows_repeated=50))
    doc = load("ods", grid, max_blocks=10)
    assert doc.warnings == ["Left out the rows of sheet Data from row 10 on: max_blocks (10) is reached."]
    assert doc.tables[0]["range"] == "A1:C9" and len(doc.blocks) == 10


def test_empty_claims_cost_nothing():
    blank = row(cell(number_columns_repeated=16384), number_rows_repeated=1048000)
    merged = row(cell(number_columns_spanned=3), COVERED, COVERED, number_rows_repeated=500)
    for fmt in ("ods", "odt"):
        doc = load(fmt, table(row("a", cell(number_columns_repeated=16383)), blank, merged), max_cells=20000)
        assert doc.content.endswith("| a |\n| --- |")


# What is hidden


def test_what_a_file_hides_is_counted_without_names_or_values():
    styles = (
        '<style:style style:name="ta2" style:family="table"><style:table-properties table:display="false"/>'
        '</style:style><style:style style:name="T9" style:family="text">'
        '<style:text-properties text:display="none"/></style:style>'
        '<style:style style:name="dp2" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:visibility="hidden"/></style:style>'
    )
    hidden = '<text:span text:style-name="T9">secret</text:span>'
    sheet = table(
        tag("table-column"),
        tag("table-column", visibility="collapse"),
        tag("table-column"),
        row("k", cell(f"secret{hidden}"), "v"),
        row(cell(f"a{hidden}"), "secret", "1"),
        row(cell(f"secret{hidden}"), number_rows_repeated=2, visibility="filter"),
        row("", "", "", visibility="collapse"),
        row("b", "secret", "2"),
    )
    doc = load("ods", sheet + table(row("secret"), name="Gone", style_name="ta2"), styles)
    # What a hidden row or column holds counts with it.
    assert doc.metadata["hidden_content"] == {"sheets": 1, "rows": 2, "columns": 1, "text": 1}
    text = (
        p(f"seen{hidden} and{hidden}{hidden} more")
        + '<text:section text:display="none">'
        + p("secret")
        + p("secret")
        + "</text:section>"
        + table(row("secret"), style_name="ta2")
        + table(row(cell(f"cell{hidden}")))
        + table(
            tag("table-column"),
            tag("table-column", visibility="collapse"),
            row("a", "secret"),
            row(cell(f"secret{hidden}"), "secret", visibility="collapse"),
            row("b", ""),
        )
    )
    doc = load("odt", text, styles)
    # Two hidden spans side by side are one stretch.
    assert doc.metadata["hidden_content"] == {"text": 4, "tables": 1, "rows": 1, "columns": 1}
    frame = '<draw:frame draw:display="none"><draw:text-box>' + p("secret") + "</draw:text-box></draw:frame>"
    slide = '<draw:page draw:style-name="{}">{}</draw:page>'
    slides = slide.format("dp1", p("One") + frame) + slide.format("dp2", p("secret") + frame)
    doc = load("odp", slides, styles)
    assert doc.metadata["hidden_content"] == {"slides": 1, "shapes": 1}
    for fmt, body in (("ods", table(row("a"))), ("odt", p("a")), ("odp", slide.format("dp1", p("a")))):
        doc = load(fmt, body, styles)
        assert "hidden_content" not in doc.metadata and "secret" not in doc.content and not doc.warnings


def test_odt_master_page_headers_and_footers():
    common = (
        '<office:automatic-styles><style:style style:name="MT1" style:family="text">'
        '<style:text-properties text:display="none"/></style:style></office:automatic-styles>'
        "<office:master-styles>"
        '<style:master-page style:name="First_20_Page" style:next-style-name="Standard">'
        '<style:header><text:h text:outline-level="1">Title Banner</text:h></style:header>'
        "<style:footer><text:p>First Footer</text:p></style:footer>"
        "</style:master-page>"
        '<style:master-page style:name="Standard">'
        "<style:header>"
        + table(row("HeaderLeft", "HeaderRight"))
        + '<text:p>Shown<text:span text:style-name="MT1"> HiddenHeader</text:span></text:p>'
        + "</style:header>"
        # Duplicate text in header-left is read once; display="false" is skipped
        "<style:header-left>"
        + table(row("HeaderLeft", "HeaderRight"))
        + "<text:p>Shown</text:p>"
        + "</style:header-left>"
        '<style:header-first style:display="false"><text:p>DisabledFirstHeader</text:p></style:header-first>'
        "<style:footer>"
        "<text:p>Page <text:page-number>1</text:page-number> of <text:page-count>2</text:page-count></text:p>"
        "<text:p>FooterNotice</text:p>"
        "</style:footer>"
        "</style:master-page>"
        '<style:master-page style:name="Unused_20_Page">'
        "<style:header><text:p>UnusedHeader</text:p></style:header>"
        "<style:footer><text:p>UnusedFooter</text:p></style:footer>"
        "</style:master-page>"
        "</office:master-styles>"
    )
    styles = '<style:style style:name="P1" style:family="paragraph" style:master-page-name="First_20_Page"/>'
    body = '<text:p text:style-name="P1">Body paragraph.</text:p>'
    doc = load("odt", body, styles=styles, common=common)
    # Active headers appear before body; active footers appear after body; headings in headers become plain text
    assert "Title Banner" in doc.content and "# Title Banner" not in doc.content
    assert "HeaderLeft" in doc.content and doc.content.count("HeaderLeft") == 1
    assert "Shown" in doc.content and doc.content.count("Shown") == 1
    assert "First Footer" in doc.content and "FooterNotice" in doc.content
    assert doc.content.index("Title Banner") < doc.content.index("Body paragraph.")
    assert doc.content.index("Body paragraph.") < doc.content.index("First Footer")
    # Excluded: unused master page, display="false", hidden span, page-number-only line
    for absent in ("UnusedHeader", "UnusedFooter", "DisabledFirstHeader", "HiddenHeader", "Page 1 of 2"):
        assert absent not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert any(b["source"]["type"] == "header" for b in doc.blocks)
    assert any(b["source"]["type"] == "footer" for b in doc.blocks)


def test_odf_prose_hyperlinks_render_external_targets():
    xlink = 'xmlns:xlink="http://www.w3.org/1999/xlink"'
    styles = (
        '<style:style style:name="H1" style:family="text">'
        '<style:text-properties text:display="none"/></style:style>'
    )
    body = (
        p(
            f'Read <text:a {xlink} xlink:href="https://example.org/spec (v1)">the [spec]</text:a> '
            f'or <text:a {xlink} xlink:href="mailto:help@example.org">Email support</text:a>.'
        )
        + p(
            f'Raw <text:a {xlink} xlink:href="https://example.org/same/">https://example.org/same</text:a> '
            f'and <text:a {xlink} xlink:href="mailto:a@b.org">a@b.org</text:a>.'
        )
        + p(
            f'Skip <text:a {xlink} xlink:href="#sec1">Jump</text:a>, '
            f'<text:a {xlink} xlink:href="javascript:alert(1)">Script</text:a>, '
            f'<text:a {xlink} xlink:href="../local.odt">Relative</text:a>, '
            f'<text:a {xlink} xlink:href="https://example.org/hid">'
            '<text:span text:style-name="H1">Secret</text:span></text:a>.'
        )
    )
    doc = load("odt", body, styles=styles)
    assert "[the \\[spec\\]](https://example.org/spec%20%28v1%29)" in doc.content
    assert "[Email support](mailto:help@example.org)" in doc.content
    assert "Raw https://example.org/same and a@b.org." in doc.content
    assert "Skip Jump, Script, Relative, ." in doc.content
    assert (
        "#sec1" not in doc.content and "javascript:" not in doc.content and "../local.odt" not in doc.content
    )
    assert "Secret" not in doc.content and "https://example.org/hid" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}

    slide = (
        '<draw:page draw:name="s1"><draw:frame><draw:text-box>'
        + p(f'<text:a {xlink} xlink:href="https://example.org/deck">Deck link</text:a>')
        + "</draw:text-box></draw:frame></draw:page>"
    )
    deck = load("odp", slide)
    assert "[Deck link](https://example.org/deck)" in deck.content


def test_ods_cell_annotations_are_counted_as_hidden_notes():
    styles = (
        '<style:style style:name="ta_hid" style:family="table">'
        '<style:table-properties table:display="false"/></style:style>'
    )

    def note(body):
        return f"<office:annotation><dc:creator>Kim</dc:creator>{p(body)}</office:annotation>"

    empty_note = "<office:annotation><dc:creator>Kim</dc:creator><text:p/></office:annotation>"
    shown = table(
        tag("table-column"),
        tag("table-column"),
        tag("table-column", visibility="collapse"),
        row("Name", "Value", "HiddenCol"),
        row(
            tag("table-cell", note("Visible note") + p("Pump")),
            tag("table-cell", note("Blank cell note")),
            tag("table-cell", note("Hidden col note") + p("SecretCol")),
        ),
        row(tag("table-cell", empty_note + p("Plain"))),
        row(tag("table-cell", note("Hidden row note") + p("SecretRow")), visibility="collapse"),
    )
    hidden_sheet = table(
        row(tag("table-cell", note("Hidden sheet note") + p("Away"))),
        name="Secret",
        style_name="ta_hid",
    )
    doc = load("ods", shown + hidden_sheet, styles=styles)
    assert doc.metadata["hidden_content"]["notes"] == 4
    assert doc.metadata["hidden_content"]["sheets"] == 1
    assert "note" not in doc.content.lower() and "Pump" in doc.content and "Plain" in doc.content


def test_odf_embedded_mathml_formulas_are_read_and_hidden_ones_stay_out():
    xlink = 'xmlns:xlink="http://www.w3.org/1999/xlink"'
    math_emc = (
        '<math xmlns="http://www.w3.org/1998/Math/MathML">'
        "<semantics><mrow><mi>E</mi><mo>=</mo><mi>m</mi><msup><mi>c</mi><mn>2</mn></msup></mrow>"
        '<annotation encoding="StarMath 5.0">E = m c^2</annotation></semantics></math>'
    )
    math_frac = (
        '<math xmlns="http://www.w3.org/1998/Math/MathML">'
        "<semantics><mfrac><mi>a</mi><mi>b</mi></mfrac>"
        '<annotation encoding="StarMath 5.0">a over b</annotation></semantics></math>'
    )
    math_hid = (
        '<math xmlns="http://www.w3.org/1998/Math/MathML">'
        "<semantics><mi>SecretFormula</mi></semantics></math>"
    )

    def pack(fmt, body, extra):
        root = "office:document-content"
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z:
            z.writestr(
                "content.xml",
                f"<{root} {SPACES} {xlink}><office:body>"
                f"<office:{PARTS[fmt]}>{body}</office:{PARTS[fmt]}></office:body></{root}>",
            )
            for name, xml in extra.items():
                z.writestr(name, xml)
        return doctwill.load_bytes(f"math.{fmt}", buf.getvalue())

    odt_body = p(
        'Energy <draw:frame><draw:object xlink:href="./Object 1"/></draw:frame>.'
        '<draw:frame draw:display="none"><draw:object xlink:href="./Object 2"/></draw:frame>'
    )
    doc = pack("odt", odt_body, {"Object 1/content.xml": math_emc, "Object 2/content.xml": math_hid})
    assert "Energy E=mc^{2}." in doc.content
    assert "SecretFormula" not in doc.content and not doc.warnings
    assert "embedded_packages_omitted" not in doc.metadata
    mixed = pack("odt", odt_body, {"Object 1/content.xml": math_emc, "Object 2/content.xml": "<chart/>"})
    assert mixed.metadata["embedded_package_types"] == {"OpenDocument object": 1}

    odp_body = (
        '<draw:page draw:name="s1"><draw:frame>'
        '<draw:object xlink:href="Formula-1/"/></draw:frame></draw:page>'
    )
    deck = pack("odp", odp_body, {"Formula-1/content.xml": math_frac})
    assert "(a)/(b)" in deck.content and not deck.warnings
    assert deck.blocks[0]["source"] == {"type": "slide", "slide": 1}


def test_odp_slide_footer_declarations_and_static_master_frames():
    common = (
        "<office:master-styles>"
        '<style:master-page style:name="Corp">'
        '<draw:frame presentation:class="header"><draw:text-box>'
        "<text:p>MasterHeader</text:p></draw:text-box></draw:frame>"
        '<draw:frame presentation:class="date-time"><draw:text-box>'
        "<text:p>FOSDEM 2026</text:p></draw:text-box></draw:frame>"
        "<draw:frame><draw:text-box><text:p>StaticBrandBanner</text:p></draw:text-box></draw:frame>"
        '<draw:frame presentation:class="title"><draw:text-box>'
        "<text:p>Click to edit Master title style</text:p></draw:text-box></draw:frame>"
        '<draw:frame presentation:class="footer" presentation:placeholder="true"><draw:text-box>'
        "<text:p>PlaceholderFooter</text:p></draw:text-box></draw:frame>"
        "</style:master-page></office:master-styles>"
    )
    styles = (
        '<style:style style:name="dp_show" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:display-header="true" '
        'presentation:display-footer="true" presentation:display-date-time="true"/></style:style>'
        '<style:style style:name="dp_noftr" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:display-footer="false" '
        'presentation:display-date-time="false"/></style:style>'
        '<style:style style:name="dp_nobg" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:background-objects-visible="false"/></style:style>'
    )
    body = (
        '<presentation:footer-decl presentation:name="ftr1">Confidential Deck</presentation:footer-decl>'
        '<presentation:date-time-decl presentation:name="dtd1" presentation:source="fixed">'
        "Q4 Review</presentation:date-time-decl>"
        '<draw:page draw:name="s1" draw:style-name="dp_show" draw:master-page-name="Corp" '
        'presentation:use-footer-name="ftr1" presentation:use-date-time-name="dtd1">'
        "<draw:frame><draw:text-box><text:p>SlideOne</text:p></draw:text-box></draw:frame></draw:page>"
        '<draw:page draw:name="s2" draw:style-name="dp_noftr" draw:master-page-name="Corp" '
        'presentation:use-footer-name="ftr1" presentation:use-date-time-name="dtd1">'
        "<draw:frame><draw:text-box><text:p>SlideTwo</text:p></draw:text-box></draw:frame></draw:page>"
        '<draw:page draw:name="s3" draw:style-name="dp_nobg" draw:master-page-name="Corp" '
        'presentation:use-footer-name="ftr1">'
        "<draw:frame><draw:text-box><text:p>SlideThree</text:p></draw:text-box></draw:frame></draw:page>"
    )
    doc = load("odp", body, styles=styles, common=common)
    by_slide = {
        n: [
            doc.content[b["start"] : b["end"]]
            for b in doc.blocks
            if b["source"] == {"type": "slide", "slide": n}
        ]
        for n in (1, 2, 3)
    }
    assert "Confidential Deck" in by_slide[1] and "Q4 Review" in by_slide[1]
    assert "MasterHeader" in by_slide[1] and "FOSDEM 2026" in by_slide[1]
    assert "StaticBrandBanner" in by_slide[1]
    assert "Confidential Deck" not in by_slide[2] and "Q4 Review" not in by_slide[2]
    # What stands at the edge of a slide comes behind its text. Passages leave out what the first slide has said.
    assert by_slide[1][0] == "SlideOne"
    assert by_slide[2] == ["SlideTwo", "MasterHeader", "StaticBrandBanner"]
    first = len(by_slide[1]) + 1
    assert doc.metadata["page_furniture"] == [
        {"slide": 2, "place": place, "text": text, "start_block": block, "end_block": block + 1}
        for block, place, text in [
            (first, "header", "MasterHeader"),
            (first + 1, "footer", "StaticBrandBanner"),
        ]
    ]
    assert by_slide[3] == ["SlideThree"]
    assert "Click to edit Master title style" not in doc.content
    assert "PlaceholderFooter" not in doc.content


def test_odp_master_page_respects_hidden_layers_styles_and_sections():
    common = (
        "<office:automatic-styles>"
        '<style:style style:name="MP_Hid" style:family="paragraph">'
        '<style:text-properties text:display="none"/></style:style>'
        '<style:style style:name="MT_Hid" style:family="text">'
        '<style:text-properties text:display="none"/></style:style>'
        '<style:style style:name="dp_nobg_shared" style:family="drawing-page">'
        '<style:drawing-page-properties presentation:background-objects-visible="false"/>'
        "</style:style>"
        "</office:automatic-styles>"
        "<office:master-styles>"
        "<draw:layer-set>"
        '<draw:layer draw:name="layout"/>'
        '<draw:layer draw:name="SecretLayer" draw:display="none"/>'
        "</draw:layer-set>"
        '<style:master-page style:name="M1">'
        '<draw:frame draw:layer="SecretLayer"><draw:text-box>'
        "<text:p>LEAKmasterlayer</text:p></draw:text-box></draw:frame>"
        '<draw:frame draw:layer="layout"><draw:text-box>'
        '<text:p text:style-name="MP_Hid">LEAKmasterpara</text:p>'
        '<text:p>SEENmaster <text:span text:style-name="MT_Hid">LEAKmasterspan</text:span></text:p>'
        '<text:section text:display="none"><text:p>LEAKmastersec</text:p></text:section>'
        "</draw:text-box></draw:frame>"
        "</style:master-page></office:master-styles>"
    )
    body = (
        '<draw:page draw:name="s1" draw:master-page-name="M1">'
        "<draw:frame><draw:text-box><text:p>SEENslide1</text:p></draw:text-box></draw:frame></draw:page>"
        '<draw:page draw:name="s2" draw:style-name="dp_nobg_shared" draw:master-page-name="M1">'
        "<draw:frame><draw:text-box><text:p>SEENslide2</text:p></draw:text-box></draw:frame></draw:page>"
    )
    doc = load("odp", body, common=common)
    by_slide = {
        n: [
            doc.content[b["start"] : b["end"]]
            for b in doc.blocks
            if b["source"] == {"type": "slide", "slide": n}
        ]
        for n in (1, 2)
    }
    assert "SEENslide1" in by_slide[1] and "SEENmaster" in by_slide[1]
    assert by_slide[2] == ["SEENslide2"]
    assert "LEAK" not in doc.content


def test_letters_of_symbol_fonts_are_the_signs_that_the_page_shows():
    names = {"W": "Wingdings", "W2": "'Wingdings 2'", "S": "Symbol", "Own": "Own", "A": "Arial, Symbol"}
    names["list"] = "Wingdings, Symbol"
    sets = {"Own": ' style:font-charset="x-symbol"'}
    faces = "".join(
        f'<style:font-face style:name="{name}" svg:font-family="{family}"{sets.get(name, "")}/>'
        for name, family in names.items()
    )
    faces = f"<office:font-face-decls>{faces}</office:font-face-decls>"

    def style(name, family="text", more=""):
        letters = f'<style:text-properties style:font-name="{name}"/>'
        return f'<style:style style:name="{name}{more}" style:family="{family}">{letters}</style:style>'

    styles = "".join(map(style, names)) + style("S", "paragraph", "p")
    # A style takes the font of its parent.
    styles += '<style:style style:name="child" style:family="text" style:parent-style-name="W"/>'

    def span(name, text):
        return f'<text:span text:style-name="{name}">{text}</text:span>'

    lines = {
        span("W", "\uf0fc") + " done, " + span("child", "ü") + " too": "✓ done, ✓ too",
        span("W2", "\uf0a3") + " no " + span("W2", "\uf052") + " yes": "□ no ☑ yes",
        "5 " + span("S", "m") + "g and " + span("S", "\uf061\uf020\uf062"): "5 μg and α β",
        # No text stands in a font that nobody has listed or named.
        span("Own", "\uf0fc") + " x " + span("A", "\uf0fc") + " y \uf0fc": "\uf0fc x \uf0fc y \uf0fc",
        span("W", "ü" + span("A", " for ") + "ü"): "✓ for ✓",
        span("list", "(") + " work": "☎ work",
    }
    body = "".join(map(p, lines)) + f'<text:p text:style-name="Sp">a {span("A", "for")} b</text:p>'
    doc = load("odt", body, styles, faces=faces)
    assert doc.content.split("\n\n") == [*lines.values(), "α for β"]
    # The style can stand among those that all parts of the file share.
    shared = f"{faces}<office:styles>{styles}</office:styles>"
    assert load("odt", p(span("W", "\uf0fc") + " done"), common=shared).content == "✓ done"
