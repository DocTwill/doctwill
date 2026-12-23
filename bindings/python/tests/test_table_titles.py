"""Which table or picture a title belongs to. Between two tables only the habit of the author says it, so all titles of
tables in a document go the same way: to the table below or to the one above. Titles of pictures go their own way."""

import struct

import doctwill
import pytest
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


@pytest.mark.parametrize("write", [docx, doc])
def test_titles_of_tables_that_follow_each_other(tmp_path, write):
    each = {"Alba": NORTH, "Brest": SOUTH, "Corfu": WEST}
    assert titles(tmp_path, write(TEXT, NORTH, ALBA, SOUTH, BREST, WEST, CORFU, TEXT)) == each
    assert titles(tmp_path, write(TEXT, ALBA, NORTH, BREST, SOUTH, CORFU, WEST, TEXT)) == each


@pytest.mark.parametrize("above", [True, False])
def test_every_passage_of_a_table_shows_its_own_title(tmp_path, above):
    def long(side):
        return [
            ["Town", "Boats"],
            *([f"{side} {i}", f"{i} boats with {i + 2} sails for the way home"] for i in range(200)),
        ]

    parts = [(NORTH, long("Alba")), (SOUTH, long("Brest"))]
    parts = [part if above else part[::-1] for part in parts]
    name, data = docx(TEXT, *parts[0], *parts[1], TEXT)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path, chunk_size=2048)
    for town, own, other in (("Alba", NORTH, SOUTH), ("Brest", SOUTH, NORTH)):
        texts = [chunk["text"] for chunk in result.chunks if f"| {town} " in chunk["text"]]
        assert len(texts) > 1 and all(text.count(own) == 1 and other not in text for text in texts)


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
