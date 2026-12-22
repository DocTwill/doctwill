"""How items of Word lists stand to each other, on packages built here."""

from test_office_text import level, paragraph, read, word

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
