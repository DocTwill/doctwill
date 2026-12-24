"""Which table or picture a title belongs to. Between two tables only the habit of the author says it, so all titles of
tables in a document go the same way: to the table below or to the one above. Titles of pictures go their own way."""

import io
import struct
import zipfile
from email.message import EmailMessage

import doctwill
import pytest
from test_header_look import ODF
from test_hidden_pictures import drawing, shown
from test_hidden_pictures import word as pictured
from test_office_text import deck, paragraph, run, shape, table, word
from test_word_binary import BODY, word_97

TOWNS = ("Alba", "Brest", "Corfu")
ALBA, BREST, CORFU = ([["Town", "Boats"], [town, "12"]] for town in TOWNS)
NORTH, SOUTH, WEST = (
    f"Table {i}: Boats in the {side}" for i, side in enumerate(("north", "south", "west"), 1)
)
FIGURE = "Figure 1: The harbour"
TEXT = "The boats were counted in spring, when all of them lay in the harbour and nobody was out at sea."
CAPTION = '<w:pStyle w:val="Caption"/>'
STYLES = '<w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="caption"/></w:style>'
PICTURE = f"<w:r>{drawing(1, '')}</w:r>"


def docx(*parts):
    """A list is a table, a text a paragraph, and a pair a paragraph with its properties."""
    body = []
    for part in parts:
        if isinstance(part, list):
            body.append(table(*([paragraph(cell) for cell in row] for row in part)))
        else:
            body.append(paragraph(*part) if isinstance(part, tuple) else paragraph(part))
    if any("<w:drawing>" in part for part in body):
        return "a.docx", pictured(body, {1: shown()})
    return "a.docx", word("".join(body), styles=STYLES)


IN_TABLE = struct.pack("<HB", 0x2416, 1)
# The end of a row, and the edges of its two columns.
ROW = struct.pack("<HBHHB3h", 0x2417, 1, 0xD608, 8, 2, 0, 1440, 2880)


def doc(*parts):
    """A Word 97 file. Every cell ends with its mark, and every row with one more in a paragraph of its own."""
    marks, text = [], ""
    for part in parts:
        if isinstance(part, list):
            text += "".join(f"{cell}\x07" for cell in part[-1]) + "\x07"
            marks += [(0, IN_TABLE)] * len(part[-1]) + [(0, IN_TABLE + ROW)]
        else:
            text += part + "\r"
            marks.append((0, b""))
    return "a.doc", word_97({BODY: [(text, b"")]}, styles=[(0, "Normal")], marks=marks)


def html(*parts):
    """A pair is the caption of a table and the table."""
    body = ""
    for part in parts:
        title, rows = part if isinstance(part, tuple) else (None, part)
        cells = "".join("<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in rows)
        caption = f"<caption>{title}</caption>" if title else ""
        body += f"<table>{caption}{cells}</table>"
    return "a.html", f"<html><body>{body}</body></html>".encode()


def grid(rows, row, cell):
    return "".join(row.format("".join(cell.format(text) for text in texts)) for texts in rows)


def web(*parts):
    """A list is a table, and a text a paragraph, here and in the formats below."""
    body = (
        f"<p>{part}</p>"
        if isinstance(part, str)
        else f"<table>{grid(part, '<tr>{}</tr>', '<td>{}</td>')}</table>"
        for part in parts
    )
    return "a.html", f"<html><body>{''.join(body)}</body></html>".encode()


def mail(*parts):
    message = EmailMessage()
    message["Subject"] = "The boats"
    message.set_content(web(*parts)[1].decode(), subtype="html")
    return "a.eml", message.as_bytes()


def md(*parts):
    texts = (
        part
        if isinstance(part, str)
        else grid(part[:1], "|{}\n| --- | --- |\n", " {} |") + grid(part[1:], "|{}\n", " {} |").strip()
        for part in parts
    )
    return "a.md", "\n\n".join(texts).encode()


def rtf(*parts):
    body = (
        rf"\pard {part}\par" + "\n"
        if isinstance(part, str)
        else grid(part, r"\trowd\cellx3000\cellx9000\pard\intbl {}\row" + "\n", r"{}\cell ")
        for part in parts
    )
    return "a.rtf", rf"{{\rtf1\ansi {''.join(body)}}}".encode()


def odt(*parts):
    cell = "<table:table-cell><text:p>{}</text:p></table:table-cell>"
    body = (
        f"<text:p>{part}</text:p>"
        if isinstance(part, str)
        else f"<table:table>{grid(part, '<table:table-row>{}</table:table-row>', cell)}</table:table>"
        for part in parts
    )
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w") as package:
        package.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        package.writestr(
            "content.xml",
            f"<office:document-content {ODF}><office:body><office:text>{''.join(body)}</office:text>"
            "</office:body></office:document-content>",
        )
    return "a.odt", file.getvalue()


def titles(tmp_path, file):
    """The title of each table, by the town in it."""
    path = tmp_path / file[0]
    path.write_bytes(file[1])
    graph = doctwill.read_layout(path)
    texts = {block.id: block.text for block in graph.blocks}
    given = [(e["source"], texts[e["target"]]) for e in graph.relations if e["type"] == "caption"]
    assert len(dict(given)) == len(given), "two titles for one table"
    tables = [block for block in graph.blocks if block.kind == "table"]
    return {town: dict(given).get(b.id) for b in tables for town in TOWNS if town in b.text}


@pytest.mark.parametrize("write", [docx, doc, odt, rtf, web, mail, md])
def test_titles_of_tables_that_follow_each_other(tmp_path, write):
    each = {"Alba": NORTH, "Brest": SOUTH, "Corfu": WEST}
    assert titles(tmp_path, write(TEXT, NORTH, ALBA, SOUTH, BREST, WEST, CORFU, TEXT)) == each
    assert titles(tmp_path, write(TEXT, ALBA, NORTH, BREST, SOUTH, CORFU, WEST, TEXT)) == each


@pytest.mark.parametrize("write", [docx, odt, rtf, web, mail, md])
@pytest.mark.parametrize("above", [True, False])
def test_every_passage_of_a_table_shows_its_own_title(tmp_path, write, above):
    def long(side):
        return [
            ["Town", "Boats"],
            *([f"{side} {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(200)),
        ]

    parts = [(NORTH, long("Alba")), (SOUTH, long("Brest"))]
    parts = [part if above else part[::-1] for part in parts]
    name, data = write(TEXT, *parts[0], *parts[1], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=2048)
    for town, own, other in (("Alba", NORTH, SOUTH), ("Brest", SOUTH, NORTH)):
        texts = [chunk["text"] for chunk in result.chunks if f"| {town} " in chunk["text"]]
        assert len(texts) > 1 and all(text.count(own) == 1 and other not in text for text in texts)


@pytest.mark.parametrize("write", [docx, odt, rtf, web, mail, md])
@pytest.mark.parametrize("size", [1024, 4096])
def test_every_passage_of_a_table_shows_the_line_above_it(tmp_path, write, size):
    """The names of the columns can be the same in many tables, and only this line tells the tables apart."""
    line = "Boats of the friends of the harbour"
    rows = ([f"Alba {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(100))
    name, data = write(TEXT, line, [["Town", "Boats"], *rows], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=size)
    parts = [chunk for chunk in result.chunks if "| Alba " in chunk["text"]]
    assert (len(parts) > 1) == (size == 1024)
    assert all(f"\n{line}\n|" in "\n" + part["text"] and line in part["index_text"] for part in parts)
    assert sum(chunk["text"].count(line) for chunk in result.chunks) == len(parts)
    # The first part cites the line and the table, and the text around them where all share a passage.
    assert len(parts[0]["evidence"]) == (2 if size == 1024 else 4)


@pytest.mark.parametrize("write", [docx, web])
def test_the_context_of_a_passage_has_only_the_start_of_an_endless_title(tmp_path, write):
    """Each passage would else cost as much as the whole title."""
    rows = ([f"Alba {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(100))
    name, data = write(TEXT, "Table 1: " + "boats " * 5000, [["Town", "Boats"], *rows], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=1024)
    parts = [chunk for chunk in result.chunks if "| Alba " in chunk["text"]]
    given = [n["title"] for part in parts for n in part["context_nodes"] if n["signal"] == "caption"]
    assert len(parts) > 1 and all("Table 1: boats" in part["text"] for part in parts)
    assert given and max(map(len, given)) == 4000


@pytest.mark.parametrize("write", [odt, rtf, web, mail, md])
def test_the_words_of_a_line_make_it_a_title(tmp_path, write):
    """Only beside a table or a picture. A list of tables and a sentence have no titles."""
    kinds = {}
    for parts in ([NORTH, ALBA, "Table 2 shows the south.", "Table 3: The west ..... 12"], [NORTH, TEXT]):
        name, data = write(*parts)
        doc = doctwill.load_bytes(name, data)
        kinds |= {
            (len(parts), doc.content[b["start"] : b["end"]].split(":")[0]): b["kind"]
            for b in doc.blocks
            if doc.content[b["start"] :].startswith("Table")
        }
    assert kinds == {
        (4, "Table 1"): "caption",
        (4, "Table 2 shows the south."): "text",
        (4, "Table 3"): "text",
        (2, "Table 1"): "text",
    }


def test_the_text_of_a_note_is_no_title(tmp_path):
    note = (
        '<text:note text:id="n1" text:note-class="footnote"><text:note-citation>1</text:note-citation>'
        "<text:note-body><text:p>Without the ferries.</text:p></text:note-body></text:note>"
    )
    rows = ([f"Alba {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(60))
    name, data = odt(TEXT + note, [["Town", "Boats"], *rows])
    (tmp_path / name).write_bytes(data)
    [result] = doctwill.ingest(tmp_path / name, chunk_size=1024)
    assert sum("Without the ferries." in chunk["text"] for chunk in result.chunks) == 1


@pytest.mark.parametrize("write", [docx, doc])
def test_titles_in_other_languages(tmp_path, write):
    croatian, turkish, uzbek = "Tablica 1.: Brodovi", "Çizelge 2. Tekneler", "3-jadval. Qayiqlar"
    found = titles(tmp_path, write(TEXT, croatian, ALBA, turkish, BREST, uzbek, CORFU, TEXT))
    assert found == {"Alba": croatian, "Brest": turkish, "Corfu": uzbek}


def test_no_title_goes_to_two_tables(tmp_path):
    found = titles(tmp_path, docx(TEXT, NORTH, ALBA, BREST, SOUTH, CORFU))
    assert found == {"Alba": NORTH, "Brest": None, "Corfu": SOUTH}


def test_the_caption_of_an_html_table_is_its_own(tmp_path):
    found = titles(tmp_path, html(ALBA, (NORTH, BREST), (SOUTH, CORFU)))
    assert found == {"Alba": None, "Brest": NORTH, "Corfu": SOUTH}


def test_a_sentence_about_a_table_is_no_title(tmp_path):
    told = "Table 1 shows that the north has more boats."
    found = titles(tmp_path, docx(TEXT, NORTH, ALBA, told, BREST, (told, CAPTION), CORFU))
    assert found == {"Alba": NORTH, "Brest": None, "Corfu": None}


@pytest.mark.parametrize("write", [docx, doc])
def test_a_title_can_have_a_second_line(tmp_path, write):
    """The words of the title, or the unit of the values, can stand in the next paragraph."""
    parts = ["Table 1", "Boats in the north", ALBA, "Table 2", "Boats in the south", BREST, TEXT]
    file = write(TEXT, *parts)
    assert titles(tmp_path, file) == {"Alba": "Table 1", "Brest": "Table 2"}
    [result] = doctwill.ingest(tmp_path / file[0])
    texts = "\n".join(chunk["text"] for chunk in result.chunks)
    order = ["Table 1", "Boats in the north", "Alba", "Table 2", "Boats in the south", "Brest"]
    assert [texts.count(part) for part in order] == [1] * len(order), texts
    assert [texts.index(part) for part in order] == sorted(texts.index(part) for part in order)


@pytest.mark.parametrize("write", [docx, doc, odt, rtf, web, mail, md])
@pytest.mark.parametrize(
    "lines", [["Boats in the north"], ["and their nets", "in thousands"], ["a", "b", "c"]]
)
def test_a_few_lines_can_stand_between_a_title_and_its_table(tmp_path, write, lines):
    # A table without a title of its own does not take that of the next one.
    parts = [NORTH, *lines, ALBA, SOUTH, *lines, BREST, WEST, *lines, CORFU]
    for before in ([TEXT], [TEXT, [["Nets", "Ropes"], ["7", "9"]]]):
        found = titles(tmp_path, write(*before, *parts, TEXT))
        assert found == {"Alba": NORTH, "Brest": SOUTH, "Corfu": WEST}


@pytest.mark.parametrize("lines", [["a", "b", "c", "d"], ["a", TEXT], [TEXT, "b"], ["a", "b", TEXT]])
def test_a_sentence_or_many_lines_part_a_title_from_a_table(tmp_path, lines):
    assert titles(tmp_path, docx(TEXT, NORTH, *lines, ALBA, TEXT)) == {"Alba": None}


def test_the_passages_of_a_table_show_the_few_lines_below_its_title(tmp_path):
    lines = ["Boats in the north", "and their nets", "in thousands"]
    rows = ([f"Alba {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(200))
    name, data = docx(TEXT, "Table 1", *lines, [["Town", "Boats"], *rows], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=2048)
    parts = [chunk for chunk in result.chunks if "| Alba " in chunk["text"]]
    title = " ".join(["Table 1", *lines])
    assert len(parts) > 1 and all(part["text"].count(f"{title}\n") == 1 for part in parts)
    assert sum(chunk["text"].count("and their nets") for chunk in result.chunks) == len(parts)
    # The evidence of the first part names the title, the lines and the table.
    assert len(parts[0]["evidence"]) == 5


def test_a_rule_below_a_title_is_no_part_of_it(tmp_path):
    name, data = docx(TEXT, NORTH, "_____", ALBA, TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path)
    assert any(f"{NORTH}\n| Town | Boats |" in chunk["text"] for chunk in result.chunks)


def test_every_passage_of_a_long_table_shows_both_lines_of_its_title(tmp_path):
    rows = ([f"Alba {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(200))
    name, data = docx(TEXT, "Table 1", "Boats in the north", [["Town", "Boats"], *rows], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=2048)
    texts = [chunk["text"] for chunk in result.chunks]
    parts = [text for text in texts if "| Alba " in text]
    assert len(parts) > 1 and all(text.count("Table 1 Boats in the north\n") == 1 for text in parts)
    assert sum(text.count("Boats in the north") for text in texts) == len(parts)
    # The evidence of the first part names both lines.
    cited = [s for chunk in result.chunks if "| Alba 0 " in chunk["text"] for s in chunk["evidence"]]
    assert len(cited) == 3


@pytest.mark.parametrize("write", [docx, doc])
@pytest.mark.parametrize("above", [True, False])
def test_the_title_of_a_table_without_text_stays_in_the_text(tmp_path, write, above):
    """Such a table is the frame of a picture. It has no passage, and its title does not cut the text."""
    parts = [FIGURE, [["", ""]]]
    name, data = write(TEXT, *(parts if above else parts[::-1]), TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    graph = doctwill.read_layout(path)
    assert [e["type"] for e in graph.relations].count("caption") == 1
    [result] = doctwill.ingest(path)
    assert [chunk["text"] for chunk in result.chunks] == [f"{TEXT}\n{FIGURE}\n{TEXT}"]


def test_the_note_of_a_table_stands_before_the_title_of_the_next(tmp_path):
    mark = '<w:r><w:footnoteReference w:id="1"/></w:r>'
    note = '<w:footnote w:id="1"><w:p><w:r><w:t>Without the ferries.</w:t></w:r></w:p></w:footnote>'
    body = table([paragraph("Alba"), paragraph(run("12") + mark)])
    for between in ([NORTH], ["Table 2", "Boats in the north"]):
        body += "".join(paragraph(line) for line in between) + table([paragraph("Brest"), paragraph("7")])
        text = doctwill.load_bytes("a.docx", word(body, footnotes=note)).content
        assert text.index("| Alba") < text.index("Without the ferries") < text.index(between[0]), text


def test_a_title_on_the_other_side_than_the_rest(tmp_path):
    parts = [NORTH, ALBA, TEXT, SOUTH, BREST, TEXT, CORFU, WEST, TEXT, TEXT, TEXT]
    assert titles(tmp_path, docx(*parts)) == {"Alba": NORTH, "Brest": SOUTH, "Corfu": WEST}


def test_tables_and_titles_in_turn_say_the_side_themselves(tmp_path):
    nets = [["Nets", "Ropes"], ["7", "9"]]
    above, below = ["Table 4: Nets", nets, TEXT] * 3, [nets, "Table 4: Nets", TEXT] * 3
    first, last = [ALBA, NORTH, BREST, SOUTH], [NORTH, ALBA, SOUTH, BREST]
    found = {"Alba": NORTH, "Brest": SOUTH}
    for rest, turns in ([], first), (above, first), (below, last):
        assert titles(tmp_path, docx(*rest, *turns, WEST, CORFU, TEXT)) == {**found, "Corfu": WEST}
        assert titles(tmp_path, docx(*rest, *turns, TEXT, TEXT, TEXT)) == found
    # The last title may name the table behind the texts.
    unsure = titles(tmp_path, docx(*above, *first, TEXT, TEXT, CORFU, TEXT))
    assert unsure == {"Alba": None, "Brest": NORTH, "Corfu": None}


@pytest.mark.parametrize("write", [docx, doc, odt, rtf, web, mail, md])
def test_a_title_that_touches_the_table_above_it_and_not_the_one_below(tmp_path, write):
    # The last table has no title, so each of the others stands between two tables.
    parts = [TEXT, ALBA, NORTH, TEXT, BREST, SOUTH, TEXT, CORFU]
    assert titles(tmp_path, write(*parts)) == {"Alba": NORTH, "Brest": SOUTH, "Corfu": None}
    # A unit or the words of a title below its number go to the table below them.
    for line in ("in thousands, without the ferries", "(in thousands, without the ferries that lay there.)"):
        parts = [TEXT, ALBA, NORTH, line, BREST, SOUTH, line, CORFU]
        assert titles(tmp_path, write(*parts)) == {"Alba": None, "Brest": NORTH, "Corfu": SOUTH}
    parts = [TEXT, ALBA, "Table 1", TEXT, BREST, "Table 2", TEXT, CORFU]
    assert titles(tmp_path, write(*parts)) == {"Alba": None, "Brest": "Table 1", "Corfu": "Table 2"}
    # What another title says counts more.
    parts = [NORTH, ALBA, SOUTH, TEXT, BREST, WEST, TEXT, CORFU]
    assert titles(tmp_path, write(*parts)) == {"Alba": NORTH, "Brest": SOUTH, "Corfu": WEST}


def test_a_line_in_the_style_of_a_caption_takes_no_title_away(tmp_path):
    found = titles(tmp_path, docx(NORTH, ALBA, ("Conclusion", CAPTION), TEXT, SOUTH, BREST))
    assert found == {"Alba": NORTH, "Brest": SOUTH}


def test_the_title_of_a_picture_goes_to_no_table(tmp_path):
    # The pictures say nothing. One stands in a paragraph of its own, and one in that of its title.
    assert titles(tmp_path, docx(TEXT, ALBA, PICTURE, FIGURE, BREST, TEXT)) == {"Alba": None, "Brest": None}
    assert titles(tmp_path, docx(TEXT, ALBA, run(FIGURE) + PICTURE, BREST)) == {"Alba": None, "Brest": None}


def test_a_table_can_be_the_picture(tmp_path):
    letters = [["Alba", PICTURE], ["(a)", "(b)"]]
    assert titles(tmp_path, docx(TEXT, letters, FIGURE, BREST, TEXT)) == {"Alba": FIGURE, "Brest": None}
    assert titles(tmp_path, docx(TEXT, NORTH, ALBA, TEXT, BREST, FIGURE, TEXT)) == {
        "Alba": NORTH,
        "Brest": FIGURE,
    }


def test_a_table_with_a_title_in_its_first_row_takes_no_other(tmp_path):
    found = titles(tmp_path, docx(TEXT, [[NORTH, ""], *ALBA], SOUTH, BREST))
    assert found == {"Alba": None, "Brest": SOUTH}


def test_a_slide_does_not_say_what_stands_above(tmp_path):
    def grid(town):
        cells = (
            f"<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>{t}</a:t></a:r></a:p></a:txBody></a:tc>"
            for t in (town, "12")
        )
        return (
            '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="t"/><p:cNvGraphicFramePr/><p:nvPr/>'
            '</p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="9" cy="9"/></p:xfrm><a:graphic><a:graphicData '
            'uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid><a:gridCol w="4"/>'
            f'<a:gridCol w="4"/></a:tblGrid><a:tr h="3">{"".join(cells)}</a:tr></a:tbl></a:graphicData></a:graphic>'
            "</p:graphicFrame>"
        )

    # The order of the shapes is the one in which they were drawn.
    slides = grid("Alba") + shape(NORTH), grid("Brest") + grid("Corfu") + shape(WEST) + shape(SOUTH)
    found = titles(tmp_path, ("a.pptx", deck(*slides)))
    assert found == {"Alba": NORTH, "Brest": None, "Corfu": None}
    # Nor does it say that the text drawn between a title and its table belongs to the title.
    path = tmp_path / "b.pptx"
    path.write_bytes(deck(shape(NORTH) + shape("Nobody was there.") + grid("Alba")))
    [result] = doctwill.ingest(path)
    [text] = [chunk["text"] for chunk in result.chunks if "Alba" in chunk["text"]]
    assert f"{NORTH}\n| Alba" in text and f"{NORTH} Nobody" not in text


def boats(town, rows):
    return [["Town", "Boats"], *([f"{town} {n}", str(31 + n)] for n in range(rows))]


def figure_table(rows, title, above):
    body = grid(rows, "<tr>{}</tr>", "<td>{}</td>")
    caption = f"<figcaption>{title}</figcaption>"
    table = f"<table>{body}</table>"
    return f"<figure>{caption + table if above else table + caption}</figure>"


@pytest.mark.parametrize("label", ["Table: ", ": ", "table: "])
def test_markdown_table_captions_below_the_grid_reach_every_passage(tmp_path, label):
    north, south = label + "Ships by harbour", label + "Ships by year"
    file = md(boats("Alba", 62), north, boats("Brest", 62), south)
    assert titles(tmp_path, file) == {"Alba": north, "Brest": south}
    path = tmp_path / file[0]
    (item,) = doctwill.ingest(path, chunk_size=96)
    converted = doctwill.convert(path, to="chunks", size=96)
    assert [p["text"] for p in item.chunks] == [p["text"] for p in converted]
    for town, own, other in [("Alba", north, south), ("Brest", south, north)]:
        pieces = [p for p in item.chunks if f"| {town} " in p["text"]]
        assert len(pieces) > 2
        assert all(p["text"].startswith(own + "\n|") and other not in p["text"] for p in pieces)
        assert all(p["text"].count(own) == 1 for p in pieces)


@pytest.mark.parametrize(
    "suffix",
    [
        "Table:contents",
        ": ",
        "    Table: in code",
        "ordinary notes",
        "~~~\nTable: sample\n~~~",
        "<!--\n: hidden\n-->",
        TEXT + "\n\n: too late",
    ],
)
def test_only_an_explicit_adjacent_line_is_a_markdown_caption(tmp_path, suffix):
    assert titles(tmp_path, md(ALBA, suffix)) == {"Alba": None}


def test_each_figure_has_its_own_caption_even_on_opposite_sides(tmp_path):
    north = figure_table(boats("Alba", 65), "North <b>bay</b>", False)
    south = figure_table(boats("Brest", 65), "South bay", True)
    name, data = "b.html", f"<html><body>{north}{south}</body></html>".encode()
    assert titles(tmp_path, (name, data)) == {"Alba": "North **bay**", "Brest": "South bay"}
    path = tmp_path / name
    doc = doctwill.load(path)
    assert doc.content.index("Alba 64") < doc.content.index("North") < doc.content.index("Brest 0")
    (item,) = doctwill.ingest(path, chunk_size=96)
    for town, own, other in [("Alba", "North **bay**", "South bay"), ("Brest", "South bay", "North **bay**")]:
        pieces = [p for p in item.chunks if f"| {town} " in p["text"]]
        assert len(pieces) > 2 and all(p["text"].startswith(own + "\n|") for p in pieces)
        assert all(other not in p["text"] and p["text"].count(own) == 1 for p in pieces)


def test_html_does_not_use_a_hidden_or_unrelated_caption(tmp_path):
    rows = grid(ALBA, "<tr>{}</tr>", "<td>{}</td>")
    for tail in [
        "<figcaption hidden>secret</figcaption>",
        "</figure><figure><figcaption>Another bay</figcaption>",
    ]:
        data = f"<html><body><figure><table>{rows}</table>{tail}</figure></body></html>".encode()
        assert titles(tmp_path, ("b.html", data)) == {"Alba": None}
        assert "secret" not in doctwill.load(tmp_path / "b.html").content
    own = f"<figure><table><caption>Register</caption>{rows}</table><figcaption>General note</figcaption></figure>"
    assert titles(tmp_path, ("b.html", own.encode())) == {"Alba": "Register"}


def test_a_caption_of_several_tables_is_not_attached_to_just_one(tmp_path):
    body = "".join(f"<table>{grid(rows, '<tr>{}</tr>', '<td>{}</td>')}</table>" for rows in [ALBA, BREST])
    data = f"<figure><div>{body}</div><figcaption>All the boats</figcaption></figure>".encode()
    assert titles(tmp_path, ("c.html", data)) == {"Alba": None, "Brest": None}


@pytest.mark.parametrize("inside", ["", "<span hidden>Not shown</span>"])
def test_an_empty_figure_caption_does_not_take_text_from_the_table_wrapper(tmp_path, inside):
    body = grid(ALBA, "<tr>{}</tr>", "<td>{}</td>")
    wrapper = f"<div><table>{body}</table><p>Independent note.</p></div>"
    data = f"<figure>{wrapper}<figcaption>{inside}</figcaption></figure>".encode()
    assert titles(tmp_path, ("c.html", data)) == {"Alba": None}
