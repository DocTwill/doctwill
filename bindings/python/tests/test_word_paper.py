"""Letters of DOCX files in the colour of what lies under them: nobody who looks at the page sees them."""

import doctwill
import pytest
from test_office_text import listed, paragraph, read, reference, run, table, word
from test_word_margins import docx, sect

WHITE = '<w:color w:val="FFFFFF"/>'
BLUE = '<w:color w:val="203864"/>'
TITLE = '<w:outlineLvl w:val="0"/>'


def fill(colour, pattern="clear"):
    return f'<w:shd w:val="{pattern}" w:color="auto" w:fill="{colour}"/>'


def cell(colour, content):
    return f"<w:tcPr>{fill(colour)}</w:tcPr>{content}"


def style(kind, name, more):
    return f'<w:style w:type="{kind}" w:styleId="{name}"><w:name w:val="{name}"/>{more}</w:style>'


STYLES = style("character", "Pale", f"<w:rPr>{WHITE}</w:rPr>") + style(
    "paragraph", "White", f"<w:rPr>{WHITE}</w:rPr>"
)
STYLES += style("paragraph", "Bar", f"<w:pPr>{fill('203864')}</w:pPr><w:rPr>{WHITE}</w:rPr>")
SEEN = paragraph("SEEN")


def test_white_letters_between_words_are_read_as_a_blank():
    small = run(" i", WHITE + '<w:sz w:val="6"/>')
    doc = read(word(paragraph(small.join(map(run, ("The", "bridge ", "was", "closed", "."))))))
    assert doc.content == "The bridge was closed ."
    assert doc.metadata["hidden_content"] == {"text": 4}


NOTE = f'<w:footnote w:id="2">{paragraph(run("SEEN ") + run("LEAK", WHITE))}</w:footnote>'


@pytest.mark.parametrize(
    ("body", "notes"),
    [
        (paragraph(run("SEEN") + run(" LEAK one", WHITE) + run(" LEAK two", f"<w:b/>{WHITE}")), ""),
        (SEEN + paragraph(run("LEAK", WHITE)), ""),
        (SEEN + paragraph(run("LEAK", '<w:color w:val="FDFDFD"/>')), ""),
        (SEEN + paragraph(run("LEAK", '<w:color w:val="FFFFFF" w:themeColor="background1"/>')), ""),
        (SEEN + paragraph(run("LEAK", '<w:rStyle w:val="Pale"/>')), ""),
        (SEEN + paragraph("LEAK", '<w:pStyle w:val="White"/>'), ""),
        (SEEN + paragraph(run("LEAK", WHITE), TITLE), ""),
        (paragraph(run("SEEN") + reference("footnote", 2)), NOTE),
        # What lies under the letters is stated.
        (SEEN + paragraph(run("LEAK", WHITE + '<w:highlight w:val="white"/>')), ""),
        (SEEN + paragraph(run("LEAK", BLUE), fill("203864")), ""),
        (
            table([SEEN, cell("FFFFFF", paragraph(run("LEAK", WHITE)))], [paragraph("Hall"), paragraph("4")]),
            "",
        ),
    ],
)
def test_letters_in_the_colour_of_their_ground_stay_out(tmp_path, body, notes):
    path = tmp_path / "a.docx"
    path.write_bytes(word(body, styles=STYLES, footnotes=notes))
    doc = doctwill.load(path)
    assert "SEEN" in doc.content and "LEAK" not in doc.content and "#" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}
    [result] = doctwill.ingest(path)
    records = str(list(result.records()))
    assert result.hidden_content == {"text": 1} and "SEEN" in records and "LEAK" not in records


def test_white_items_stay_out_where_no_paragraph_has_a_fill():
    leak = run("LEAK", WHITE)
    body = listed("SEEN") + listed(leak) + listed(leak, 1, more=fill("FFFFFF"))
    cells = [cell("FFFFFF", listed(leak)), cell("203864", listed(run("SEEN", WHITE)))]
    doc = read(word(body + table(cells, [paragraph("Hall"), paragraph("4")])))
    assert doc.content.count("SEEN") == 2 and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 3}


def test_white_letters_in_heads_and_feet_stay_out_and_count_once(tmp_path):
    path = tmp_path / "a.docx"
    parts = {
        name: (kind, paragraph(run(f"SEEN {kind} ") + run("LEAK", WHITE)))
        for name, kind in (("h1", "header"), ("f1", "footer"), ("h2", "header"))
    }
    # Both sections show the same parts, and even pages have no head of their own.
    refs = (("header", "default", "h1"), ("header", "even", "h2"), ("footer", "default", "f1"))
    body = paragraph("Yard") + sect(*refs) + paragraph("Hall") + sect(*refs, last=True)
    for even, times in ((False, 2), (True, 3)):
        docx(path, body, parts, even=even)
        doc = doctwill.load(path)
        assert "SEEN header" in doc.content and "SEEN footer" in doc.content and "LEAK" not in doc.content
        assert doc.metadata["hidden_content"] == {"text": times}


DRAWING = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
ANCHOR = f'<w:r><w:drawing><wp:anchor xmlns:wp="{DRAWING}" behindDoc="{{}}"/></w:drawing></w:r>'
SHAPE = '<w:r><w:pict><v:rect xmlns:v="urn:schemas-microsoft-com:vml" style="position:absolute;{}"/></w:pict></w:r>'
BOX = '<w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" fillcolor="#203864"><v:textbox><w:txbxContent>{}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>'
FRAME = '<w:framePr w:wrap="around" w:vAnchor="text" w:hAnchor="margin" w:xAlign="right" w:y="1"/>'
PALE_RUN = run("SEEN", WHITE)
PALE = paragraph(PALE_RUN)
BAR = paragraph("Hall", '<w:pStyle w:val="Bar"/>')


@pytest.mark.parametrize(
    "body",
    [
        paragraph(ANCHOR.format(0)),
        paragraph(SHAPE.format("width:90pt;z-index:251658240")),
        paragraph("4", FRAME),
    ],
)
def test_what_lies_before_or_beside_the_text_shows_no_white_letters(body):
    doc = read(word(paragraph("SEEN") + paragraph(run("LEAK", WHITE)) + body))
    assert "SEEN" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


@pytest.mark.parametrize(
    "body",
    [
        # A ground of another colour
        paragraph(run("SEEN", WHITE + fill("203864"))),
        paragraph(run("SEEN", WHITE + fill("auto", "solid"))),
        paragraph(run("SEEN", WHITE + fill("FFFFFF", "solid"))),
        paragraph(run("SEEN", WHITE + '<w:highlight w:val="black"/>')),
        paragraph(run("SEEN", WHITE + '<w:highlight w:val="black"/>' + fill("FFFFFF"))),
        paragraph(run("SEEN", WHITE), fill("203864")),
        paragraph("SEEN", '<w:pStyle w:val="Bar"/>'),
        table([cell("203864", PALE), cell("FFFFFF", SEEN)], [paragraph("Mainz"), paragraph("4")]),
        # Something may lie under them, or nobody knows what does.
        PALE + paragraph(ANCHOR.format(1)),
        PALE + paragraph(SHAPE.format("width:90pt;z-index:-1")),
        PALE + paragraph(SHAPE.format("width:90pt")),
        paragraph(BOX.format(PALE)),
        table([PALE, paragraph("Hall")], [paragraph("Mainz"), paragraph("4")]),
        BAR + paragraph(run("SEEN", WHITE), FRAME),
        # Their edges are drawn, or they are not white.
        paragraph(run("SEEN", WHITE + "<w:outline/>")),
        paragraph(run("SEEN", WHITE + "<w:outline/>"), fill("FFFFFF")),
        paragraph(run("SEEN", '<w:color w:val="F2F2F2"/>')),
        paragraph(run("SEEN", '<w:color w:val="auto"/>')),
        # The colour of the theme goes before the number.
        paragraph(run("SEEN", '<w:color w:val="FFFFFF" w:themeColor="text1"/>')),
        paragraph(run("SEEN", '<w:color w:val="FFFFFF" w:themeColor="accent1"/>')),
        paragraph(run("SEEN", '<w:color w:val="FFFFFF" w:themeColor="lt1"/>')),
        paragraph(run("SEEN", '<w:color w:val="FFFFFF" w:themeColor="background1" w:themeShade="80"/>')),
        paragraph(run("SEEN", '<w:color w:val="000000" w:themeColor="background1"/>'), fill("000000")),
        table([cell('FFFFFF" w:themeFill="text1', PALE), paragraph("4")]),
    ],
)
def test_pale_letters_that_may_show_are_read(body):
    doc = read(word(paragraph("Yards") + body, styles=STYLES))
    assert doc.content.count("SEEN") == body.count("SEEN")
    assert "hidden_content" not in doc.metadata


DARK = fill("203864")
LEVEL = f'<w:lvl w:ilvl="0"><w:pPr>{DARK}</w:pPr></w:lvl>'
LISTS = f'<w:abstractNum w:abstractNumId="0">{LEVEL}</w:abstractNum>'
LISTS += '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>'
LOW = '<w:spacing w:line="20" w:lineRule="exact"/>'
BACK = '<w:color w:val="FFFFFF" w:themeColor="background1"/>'
ORANGE = '<w:color w:val="F79646" w:themeColor="accent6" w:themeTint="{}"/>'
THEME = '<a:clrScheme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Night">'
THEME += '<a:lt1><a:srgbClr val="1F1F1F"/></a:lt1></a:clrScheme>'


def usual(more):
    return f'<w:style w:type="paragraph" w:default="1" w:styleId="N">{more}</w:style>'


def tables(more):
    return f'<w:style w:type="table" w:styleId="T"><w:tblStylePr w:type="firstRow">{more}</w:tblStylePr></w:style>'


@pytest.mark.parametrize(
    ("body", "parts"),
    [
        # The number is not that of the theme.
        (paragraph(run("SEEN", BACK)), {"theme": THEME}),
        (table([cell('FFFFFF" w:themeFill="background1', PALE), paragraph("4")]), {"theme": THEME}),
        # The tree does not tell the fill of an item, ...
        (listed(PALE_RUN, more=DARK), {}),
        (listed("Hall") + listed(PALE_RUN, 1, more=DARK) + listed("Yard"), {}),
        (listed(PALE_RUN, more='<w:pStyle w:val="Bar"/>'), {}),
        (listed(PALE_RUN), {"numbering": LISTS}),
        (table([cell("FFFFFF", listed(PALE_RUN, more=DARK)), paragraph("4")]), {}),
        # ... that of the usual style, that which a style gives to the text of a table, ...
        (PALE, {"styles": usual(f"<w:pPr>{DARK}</w:pPr>")}),
        (PALE, {"styles": usual(f"<w:rPr>{DARK}</w:rPr>")}),
        (
            PALE,
            {"styles": f"<w:docDefaults><w:pPrDefault><w:pPr>{DARK}</w:pPr></w:pPrDefault></w:docDefaults>"},
        ),
        (table([cell("FFFFFF", PALE), paragraph("4")]), {"styles": tables(f"<w:pPr>{DARK}</w:pPr>")}),
        (table([cell("FFFFFF", PALE), paragraph("4")]), {"styles": tables(f"<w:rPr>{DARK}</w:rPr>")}),
        # ... that of the letters of the style of a heading, ...
        (
            paragraph(PALE_RUN, f'<w:pStyle w:val="Dark"/>{TITLE}'),
            {"styles": style("paragraph", "Dark", f"<w:rPr>{DARK}</w:rPr>")},
        ),
        # ... or one that is no number.
        (paragraph(PALE_RUN, fill("black")), {}),
        (paragraph(run("SEEN", WHITE + fill("black"))), {}),
        # The tree turns the tint of a colour round: it tells white here, and the colour of the fill.
        (paragraph(run("SEEN", ORANGE.format("FF"))), {}),
        (paragraph(run("SEEN", ORANGE.format("99")), fill("FCD5B5")), {}),
        # Letters that are taller than their line lie on the bar before it.
        (BAR + paragraph(PALE_RUN, LOW), {}),
        (BAR + paragraph(run("SEEN", WHITE + '<w:position w:val="24"/>')), {}),
    ],
)
def test_white_letters_are_read_where_nobody_tells_what_lies_under_them(body, parts):
    doc = read(word(paragraph("Yards") + body, **({"styles": STYLES} | parts)))
    assert "SEEN" in doc.content and "hidden_content" not in doc.metadata


COLOURS = THEME.replace("lt1", "accent6").replace("1F1F1F", "F79646")
COLOURS += '<a:fontScheme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Night">'
COLOURS += '<a:majorFont><a:latin typeface="Cambria"/></a:majorFont>'
COLOURS += '<a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme>'


@pytest.mark.parametrize("parts", [{}, {"theme": COLOURS}])
def test_white_words_stay_out_beside_letters_with_a_tint_of_the_theme(parts):
    body = SEEN
    for tint, number in ((0x33, "FDE9D9"), (0x66, "FBD4B4"), (0x99, "FABF8F")):
        look = f'<w:color w:val="{number}" w:themeColor="accent6" w:themeTint="{tint:02X}"/>'
        # The colour that the tree tells for these letters.
        told = bytes(round(part + (255 - part) * tint / 255) for part in bytes.fromhex("F79646"))
        body += paragraph(run("SEEN", look)) + paragraph(run("SEEN", look), fill(told.hex().upper()))
    doc = read(word(body + paragraph(run("LEAK", WHITE)), styles=STYLES, **parts))
    assert doc.content.count("SEEN") == 7 and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_white_letters_over_a_picture_of_the_head_are_read(tmp_path):
    path = tmp_path / "a.docx"
    head = {"h1": ("header", paragraph(ANCHOR.format(0)))}
    docx(path, PALE + sect(("header", "default", "h1"), last=True), head)
    assert "SEEN" in doctwill.load(path).content


def test_white_letters_that_begin_on_the_head_are_read(tmp_path):
    path = tmp_path / "a.docx"
    head = {"h1": ("header", paragraph("Hall", DARK))}
    margin = '<w:pgMar w:top="-900" w:right="900" w:bottom="900" w:left="900" w:header="700"/>'
    end = sect(("header", "default", "h1"), last=True).replace("</w:sectPr>", f"{margin}</w:sectPr>")
    docx(path, PALE + end, head)
    assert "SEEN" in doctwill.load(path).content


@pytest.mark.parametrize(
    "look",
    [
        f"<w:pPr>{DARK}</w:pPr>",
        f"<w:rPr>{DARK}</w:rPr>",
        '<w:rPr><w:highlight w:val="black"/></w:rPr>',
        '<w:pPr><w:shd w:themeFill="accent1"/></w:pPr>',
    ],
)
def test_table_style_only_covers_words_in_the_table(tmp_path, look):
    # Word can draw a band behind the first row's words even on a white cell.
    grid = table([cell("FFFFFF", PALE), paragraph("Hall")], [paragraph("Mainz"), paragraph("4")])
    grid = grid.replace(
        "<w:tbl>", '<w:tbl><w:tblPr><w:tblStyle w:val="T"/><w:tblLook w:firstRow="1"/></w:tblPr>'
    )
    leak = run("LEAK", WHITE)
    body = (
        paragraph(leak) + grid + paragraph(run("SEEN", WHITE), DARK) + listed(leak) + paragraph(leak, TITLE)
    )
    path = tmp_path / "table.docx"
    path.write_bytes(word(body, styles=tables(look)))
    doc = doctwill.load(path)
    assert doc.content.count("SEEN") == 2 and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 3}
    [result] = doctwill.ingest(path)
    records = str(list(result.records()))
    assert result.hidden_content == {"text": 3} and "SEEN" in records and "LEAK" not in records


def test_table_style_does_not_move_or_colour_text_where_there_is_no_table():
    body = paragraph("Hall") + paragraph(run("LEAK", WHITE), LOW)
    doc = read(word(body, styles=tables(f"<w:tcPr>{DARK}</w:tcPr>")))
    assert "Hall" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_overlapping_text_can_still_show_on_a_table_and_on_a_default_fill():
    look = tables(f"<w:pPr>{DARK}</w:pPr>")
    grid = table([paragraph("Hall"), paragraph("Mainz")])
    for body, styles in [
        (grid + paragraph(PALE_RUN, LOW), look),
        (PALE, look + usual(f"<w:pPr>{DARK}</w:pPr>")),
    ]:
        doc = read(word(body, styles=styles))
        assert "SEEN" in doc.content and "hidden_content" not in doc.metadata


@pytest.mark.parametrize("colour", ['FFFFFF" w:themeFill="text1', 'auto" w:themeFill="accent1', "black"])
def test_uncertain_cell_colour_does_not_cover_the_next_paragraph(colour):
    grid = table([cell(colour, PALE), paragraph("Hall")])
    doc = read(word(grid + paragraph(run("LEAK", WHITE))))
    assert "SEEN" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_a_colour_band_outside_the_list_does_not_cover_plain_items():
    body = paragraph(PALE_RUN, DARK) + listed(run("LEAK", WHITE)) + BAR
    doc = read(word(body, styles=STYLES))
    assert "SEEN" in doc.content and "Hall" in doc.content and "LEAK" not in doc.content
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_numbered_paragraphs_can_have_a_band_in_either_order_or_by_style():
    number = '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'
    styles = style("paragraph", "Count", f"<w:pPr>{number}</w:pPr>")
    for props in (number + DARK, DARK + number, '<w:pStyle w:val="Count"/>' + DARK):
        doc = read(word(paragraph("Hall") + paragraph(PALE_RUN, props), styles=styles))
        assert "SEEN" in doc.content and "hidden_content" not in doc.metadata


def test_list_level_can_name_a_style_that_paints_the_item():
    linked = '<w:styleLink w:val="Band"/><w:lvl w:ilvl="0"/>'
    numbering = LISTS.replace(LEVEL, linked)
    styles = style("numbering", "Band", f"<w:pPr>{DARK}</w:pPr>")
    doc = read(word(listed(PALE_RUN) + paragraph("Hall"), styles=styles, numbering=numbering))
    assert "SEEN" in doc.content and "hidden_content" not in doc.metadata
