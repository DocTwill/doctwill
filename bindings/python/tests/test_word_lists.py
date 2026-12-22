"""How items of Word lists stand to each other, on packages built here."""

import doctwill
from test_office_text import level, numbering, paragraph, read, run, table, text_box, word

NUMBERS, DOTS, DASHES = 1, 2, 3


def indent(left, hanging=360):
    return f'<w:ind w:left="{left}" w:hanging="{hanging}"/>'


def template(name, *levels):
    levels = "".join(
        level(i, text, kind, more=f"<w:pPr>{indent(left)}</w:pPr>")
        for i, (text, kind, left) in enumerate(levels)
    )
    return (
        f'<w:abstractNum w:abstractNumId="{name}">{levels}</w:abstractNum>',
        f'<w:num w:numId="{name}"><w:abstractNumId w:val="{name}"/></w:num>',
    )


# Numbers with letters under them, and two lists of bullets, all with the steps of Word.
PARTS = [
    template(NUMBERS, ("%1.", "decimal", 720), ("%2)", "lowerLetter", 1440)),
    template(DOTS, ("•", "bullet", 720), ("o", "bullet", 1440), ("•", "bullet", 2160)),
    template(DASHES, ("-", "bullet", 720), ("-", "bullet", 1440)),
]
LISTS = "".join(part[0] for part in PARTS) + "".join(part[1] for part in PARTS)


def item(text, number, depth=0, more=""):
    place = f'<w:numPr><w:ilvl w:val="{depth}"/><w:numId w:val="{number}"/></w:numPr>'
    return paragraph(text, place + more)


def lines(*body, **parts):
    return read(word("".join(body), numbering=LISTS, **parts)).content.splitlines()


def test_bullets_under_a_number_stay_under_it(tmp_path):
    body = (
        item("Prepare the pump", NUMBERS)
        + item("Close the valve", DOTS, 1)
        + item("Drain the housing", DOTS, 1)
        + item("Open the flange", NUMBERS)
        + item("Six bolts", DOTS, 1)
        + item("Two of them long", DASHES, 0, indent(2160))
        + item("Clean it", NUMBERS)
    )
    data = word(body, numbering=LISTS)
    expected = [
        "1. Prepare the pump",
        "   - Close the valve",
        "   - Drain the housing",
        "2. Open the flange",
        "   - Six bolts",
        "     - Two of them long",
        "3. Clean it",
    ]
    assert read(data).content.splitlines() == expected
    # A passage holds a step together with its points.
    path = tmp_path / "steps.docx"
    path.write_bytes(data)
    (result,) = doctwill.ingest(path)
    assert [chunk["text"].splitlines() for chunk in result.chunks] == [expected]


def test_the_place_on_the_page_decides_between_two_lists():
    # The first level of another list, moved in by hand.
    assert lines(item("One", NUMBERS), item("moved in", DOTS, 0, indent(1080)), item("Two", NUMBERS)) == [
        "1. One",
        "   - moved in",
        "2. Two",
    ]
    for strict in ('w:start="54pt" w:hanging="18pt"', 'w:start="1.9cm" w:hanging="6.35mm"'):
        moved = item("moved in", DOTS, 0, f"<w:ind {strict}/>")
        assert lines(item("One", NUMBERS), moved) == ["1. One", "   - moved in"]
    # At the same place it is a list of its own, also on another level.
    apart = ["1. One", "", "- beside", "", "2. Two"]
    assert lines(item("One", NUMBERS), item("beside", DOTS), item("Two", NUMBERS)) == apart
    shifted = item("beside", DOTS, 1, indent(720))
    assert lines(item("One", NUMBERS), shifted, item("Two", NUMBERS)) == apart
    # A difference that nobody sees is none.
    near = item("beside", DOTS, 0, indent(820))
    assert lines(item("One", NUMBERS), near, item("Two", NUMBERS)) == apart
    # The first line holds the bullet. The text may begin further in or out.
    hung = item("hung", DOTS, 0, indent(1440, 1080))
    assert lines(item("One", NUMBERS), hung) == ["1. One", "", "- hung"]


def test_items_of_two_lists_can_share_a_place_under_one_item():
    # An outer list goes on at its own level, also where its item stands further in.
    assert lines(
        item("One", NUMBERS),
        item("lettered", NUMBERS, 1),
        item("dotted", DOTS, 1),
        item("lettered again", NUMBERS, 1),
        item("dotted again", DOTS, 1),
        item("Two", NUMBERS, 0, indent(2160)),
        item("Bullet", DASHES),
        item("Three", DOTS, 1),
        item("Four", DOTS, 2),
        item("Bullet", DASHES),
    ) == [
        "1. One",
        "   - a) lettered",
        "   - dotted",
        "   - b) lettered again",
        "   - dotted again",
        "2. Two",
        "",
        "- Bullet",
        "  - Three",
        "    - Four",
        "- Bullet",
    ]


def test_the_value_of_a_cell_is_what_was_typed():
    cells = [item("Pack", NUMBERS) + item("Tape", DOTS, 1), item("", NUMBERS) + item("", DOTS, 1)]
    doc = read(word(table([*cells, item("", DOTS, 1)]), numbering=LISTS), include_table_cells=True)
    assert [cell["text"] for cell in doc.tables[0]["cells"]] == ["Pack\nTape", "2."]


def test_the_place_can_come_from_a_style():
    def style(name, properties, base=""):
        base = f'<w:basedOn w:val="{base}"/>' if base else ""
        return f'<w:style w:type="paragraph" w:styleId="{name}">{base}<w:pPr>{properties}</w:pPr></w:style>'

    number = '<w:numPr><w:numId w:val="{}"/></w:numPr>'
    styles = (
        style("Step", number.format(NUMBERS))
        + style("Dot", number.format(DOTS))
        + style("DotIn", indent(1080), "Dot")
        + style("Far", indent(2880))
    )
    use = '<w:pStyle w:val="{}"/>'
    step, dot, inner = (
        lambda text, name=name: paragraph(text, use.format(name)) for name in ("Step", "Dot", "DotIn")
    )
    assert lines(step("One"), inner("in"), step("Two"), dot("beside"), styles=styles) == [
        "1. One",
        "   - in",
        "2. Two",
        "",
        "- beside",
    ]
    # The indent of a list that the paragraph names itself counts more than that of its style.
    named = item("beside", DOTS, 0, use.format("Far"))
    assert lines(step("One"), named, styles=styles) == ["1. One", "", "- beside"]


def test_a_heading_after_an_item_of_its_list_stays_a_heading():
    def style(name, called, properties):
        name = f'<w:style w:type="paragraph" w:styleId="{name}"><w:name w:val="{called}"/>'
        return f"{name}<w:pPr>{properties}</w:pPr></w:style>"

    number = f'<w:numPr><w:numId w:val="{NUMBERS}"/></w:numPr>'
    outline = '<w:outlineLvl w:val="0"/>'
    styles = style("Article", "Article", number + outline) + style("berschrift1", "heading 1", number)
    use = '<w:pStyle w:val="{}"/>'
    clause = item("The clause.", NUMBERS, 1)
    for heading in (
        paragraph("Delivery", use.format("Article")),
        paragraph("Delivery", use.format("berschrift1")),
        item("Delivery", NUMBERS, 0, outline),
        item("Delivery", NUMBERS, 0, use.format("Heading1")),
    ):
        text = lines(heading, clause, clause, heading, item("A point.", DOTS, 1), heading, styles=styles)
        assert [line for line in text if line] == [
            "# 1. Delivery",
            "- a) The clause.",
            "- b) The clause.",
            "# 2. Delivery",
            "- A point.",
            "# 3. Delivery",
        ]


def test_the_end_of_a_section_alone_has_no_number():
    section = '<w:sectPr><w:type w:val="nextPage"/></w:sectPr>'
    one, two = item("One", NUMBERS), item("Two", NUMBERS)

    def end(content):
        place = f'<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{NUMBERS}"/></w:numPr>'
        return f"<w:p><w:pPr>{place}{section}</w:pPr>{content}</w:p>"

    for nothing in (
        "",
        "<w:r><w:t/></w:r>",
        '<w:bookmarkStart w:id="1" w:name="a"/><w:bookmarkEnd w:id="1"/>',
    ):
        assert lines(one, end(nothing), two) == ["1. One", "", "2. Two"]
        assert lines(end(nothing), one, two) == ["1. One", "2. Two"]
    # A paragraph that holds something more is an item like any other.
    assert lines(one, end(run("Last")), two) == ["1. One", "2. Last", "", "3. Two"]
    sign = '<w:r><w:sym w:font="Symbol" w:char="F061"/></w:r>'
    assert lines(one, end(sign), two) == ["1. One", "2. α", "", "3. Two"]
    # Chapters that begin on a page of their own often follow such a paragraph in their own style.
    styles = (
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr>'
        f'<w:numPr><w:numId w:val="{NUMBERS}"/></w:numPr></w:pPr></w:style>'
    )
    use = '<w:pStyle w:val="Heading1"/>'
    chapters = (
        paragraph("Delivery", use),
        f"<w:p><w:pPr>{use}{section}</w:pPr></w:p>",
        paragraph("Payment", use),
    )
    assert [line for line in lines(*chapters, styles=styles) if line] == ["# 1. Delivery", "# 2. Payment"]


def test_a_level_below_the_last_one_is_body_text():
    one, two = item("One", NUMBERS), item("Two", NUMBERS)
    for depth in (9, 12):
        assert lines(one, item("Body text", NUMBERS, depth), two) == ["1. One", "", "Body text", "", "2. Two"]
    place = f'<w:numPr><w:ilvl w:val="9"/><w:numId w:val="{NUMBERS}"/></w:numPr>'
    styles = (
        f'<w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body"/><w:pPr>{place}</w:pPr></w:style>'
    )
    use = '<w:pStyle w:val="Body"/>'
    assert lines(one, paragraph("Body text", use), two, styles=styles) == [
        "1. One",
        "",
        "Body text",
        "",
        "2. Two",
    ]
    # The level of the paragraph counts more than that of its style.
    assert lines(one, item("Two", NUMBERS, 0, use), styles=styles) == ["1. One", "2. Two"]


def test_legal_numbers_are_digits_and_keep_a_leading_zero():
    levels = [
        level(0, "Article %1", "upperRoman"),
        level(1, "Section %1.%2", "decimalZero", more="<w:isLgl/>"),
        level(2, "%1.%2.%3", "lowerRoman", more="<w:isLgl/>"),
        level(3, "%1.%2.%4", "lowerRoman"),
    ]
    body = "".join(item("", 1, depth) for depth in (0, 0, 1, 2, 2, 3))
    text = read(word(body, numbering=numbering(*levels))).content
    assert [line.strip(" -") for line in text.splitlines()] == [
        "Article I",
        "Article II",
        "Section 2.01",
        "2.01.1",
        "2.01.2",
        "II.01.i",
    ]


def test_other_text_ends_the_items_that_belong_together():
    under = item("dot", DOTS, 1)
    assert lines(item("One", NUMBERS), paragraph("Text"), under) == ["1. One", "", "Text", "", "- dot"]
    cells = table([item("In a cell", NUMBERS) + under, under])
    assert lines(item("One", NUMBERS), cells, under)[-1] == "- dot"
    assert "| 2. In a cell<br>  - dot | - dot |" in lines(item("One", NUMBERS), cells, under)
    box = item(run("One") + text_box("Aside"), NUMBERS)
    assert "Aside" in "".join(lines(box, under))
    inside = "".join((item("Boxed", NUMBERS), under, item("Boxed too", NUMBERS)))
    boxed = paragraph(f"<w:r><w:pict><w:txbxContent>{inside}</w:txbxContent></w:pict></w:r>")
    assert lines(boxed) == ["1. Boxed", "   - dot", "2. Boxed too"]
    # Text that is deleted or hidden does not stand between two items.
    for gone, words in (
        ('<w:rPr><w:del w:id="1" w:author="a"/></w:rPr>', run("deleted").replace("w:t", "w:delText")),
        ("<w:rPr><w:vanish/></w:rPr>", run("hidden", "<w:vanish/>")),
    ):
        assert lines(item("One", NUMBERS), paragraph(words, gone), under) == ["1. One", "   - dot"]


def test_the_end_of_a_page_inside_an_item_or_a_cell_ends_a_line():
    for kind in ("page", "column"):
        end = f'<w:r><w:br w:type="{kind}"/></w:r>'
        for around in (end, f'<w:r><w:br w:type="{kind}"></w:br></w:r>', end + end):
            body = run("This sentence.") + around + run("The same item.")
            text = "\n".join(lines(item(body, NUMBERS), item("Two", NUMBERS)))
            assert text == "\n".join(
                lines(item(body.replace(around, "<w:r><w:br/></w:r>"), NUMBERS), item("Two", NUMBERS))
            )
            assert text.startswith("1. This sentence.") and text.endswith("2. Two")
        # Without text on both sides of the break there is no other line.
        for body in (end + run("One"), run("One") + end, end + run("One") + end):
            assert lines(item(body, NUMBERS), item("Two", NUMBERS)) == ["1. One", "2. Two"]

        cell = paragraph(run("describe the") + end + run("feeling"))
        for inside in (cell, paragraph(run("describe the") + end) + paragraph("feeling")):
            doc = read(word(table([inside, paragraph("now")])))
            assert doc.content.splitlines()[0] == "| describe the<br>feeling | now |"

    # A line that is drawn across a cell.
    line = '<w:r><w:pict><v:rect xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" style="width:0;height:1.5pt" o:hralign="center" o:hrstd="t" o:hr="t"/></w:pict></w:r>'
    cell = paragraph("Above") + paragraph(line) + paragraph("Below")
    assert read(word(table([cell, paragraph("now")]))).content.splitlines()[0] == "| Above<br>Below | now |"
