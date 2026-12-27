"""Headings of OpenDocument texts that no style names, and styles for headings that serve for text. The files are made here."""

import io
import zipfile

import doctwill
import pytest

TEXT = "The quay was measured in spring, and two of its piles were found to be broken."
MORE = "The harbour master closes the road to the quay on the day before the new piles come in."
NAMES = {
    "draw": "drawing",
    "fo": "xsl-fo-compatible",
    **{k: k for k in ("office", "style", "table", "text")},
}
SPACES = " ".join(f'xmlns:{k}="urn:oasis:names:tc:opendocument:xmlns:{v}:1.0"' for k, v in NAMES.items())
SPACES += ' xmlns:xlink="http://www.w3.org/1999/xlink"'
BOLD = 'fo:font-weight="bold"'
LARGE = 'fo:font-size="18pt"'
OFF = 'text:display="none"'
CENTRE = 'fo:text-align="center"'


def style(name, looks="", *, family="paragraph", parent="Standard", place=""):
    return (
        f'<style:style style:name="{name}" style:family="{family}" style:parent-style-name="{parent}">'
        f"<style:paragraph-properties {place}/><style:text-properties {looks}/></style:style>"
    )


def p(text, name="Standard", kind="p", keys=""):
    return f'<text:{kind} text:style-name="{name}"{keys}>{text}</text:{kind}>'


def h(text, name="Standard", level=1):
    return p(text, name, "h", f' text:outline-level="{level}"')


def entries(*rows, name="L1"):
    return (
        f'<text:list text:style-name="{name}">'
        + "".join(f"<text:list-item>{row}</text:list-item>" for row in rows)
        + "</text:list>"
    )


#: The usual styles: the shared ones, and those that the text brings along
COMMON = (
    '<style:default-style style:family="paragraph"><style:text-properties fo:font-size="12pt"/></style:default-style>'
    + '<style:style style:name="Standard" style:family="paragraph"/>'
    + style("Title")
    + style("Caption")
    + style("Table", parent="Caption")
    + style("Loud", BOLD)
)
OWN = (
    style("B", BOLD)
    + style("T", f"{BOLD} {LARGE}", place=CENTRE)
    + style("C", place=CENTRE)
    + style("K", BOLD, parent="Table")
    + style("N", parent="Title")
    + style("X", f"{BOLD} {OFF}")
    + style("b", BOLD, family="text")
    + style("x", OFF, family="text")
    + style("up", 'style:text-position="super 58%"', family="text")
    + '<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" '
    + 'style:num-suffix="."/></text:list-style>'
)


def package(*rows, own="", common=COMMON, rest=""):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "content.xml",
            f"<office:document-content {SPACES}><office:automatic-styles>{OWN}{own}</office:automatic-styles>"
            f"<office:body><office:text>{''.join(rows)}</office:text></office:body></office:document-content>",
        )
        archive.writestr(
            "styles.xml",
            f"<office:document-styles {SPACES}><office:styles>{common}</office:styles>{rest}</office:document-styles>",
        )
    return data.getvalue()


def read(*rows, **options):
    """Rows are elements of the text. One without a tag is a plain paragraph."""
    rows = [row if row.startswith("<") else p(row) for row in rows]
    return doctwill.load_bytes("quay.odt", package(*rows, **options))


def headings(*rows, **options):
    return [line for line in read(*rows, **options).content.split("\n") if line.startswith("#")]


def test_a_title_and_headings_set_apart_by_hand():
    doc = read(p("Repair of the quay", "T"), p("Survey", "B"), TEXT, p("Roads", "B"), MORE)
    assert doc.content.split("\n\n") == ["# Repair of the quay", "## Survey", TEXT, "## Roads", MORE]
    kinds = [(block["kind"], block.get("level")) for block in doc.blocks]
    assert kinds == [("heading", 1), ("heading", 2), ("text", None), ("heading", 2), ("text", None)]


LOOKS = [
    (BOLD, 'fo:font-weight="normal"'),
    ('fo:font-weight="700"', 'fo:font-weight="400"'),
    (LARGE, 'fo:font-size="12pt"'),
    ('fo:font-size="150%"', 'fo:font-size="12pt"'),
    ('fo:text-transform="uppercase"', 'fo:text-transform="none"'),
    ('style:text-underline-style="solid"', 'style:text-underline-style="none"'),
]


@pytest.mark.parametrize(("look", "none"), LOOKS)
def test_each_look_that_sets_a_line_apart_wherever_the_file_says_it(look, none):
    line = p("Piles", "Q")
    own = style("Q", look)
    assert headings(MORE, line, TEXT, own=own) == ["# Piles"]
    # In a shared style, by its own name or as the parent of another one
    shared = COMMON + style("Q", look) + style("R", parent="Q")
    assert headings(MORE, line, TEXT, common=shared) == ["# Piles"]
    assert headings(MORE, p("Piles", "S"), TEXT, common=shared, own=style("S", parent="R")) == ["# Piles"]
    # Of the words themselves
    words = p('<text:span text:style-name="q">Pi</text:span><text:span text:style-name="q">les</text:span>')
    assert headings(MORE, words, TEXT, own=style("q", look, family="text")) == ["# Piles"]
    # What is nearer to the words takes it back.
    assert not headings(MORE, line, TEXT, common=shared, own=style("Q", none))
    back = p('<text:span text:style-name="q">Piles</text:span>', "Q")
    assert not headings(MORE, back, TEXT, own=own + style("q", none, family="text"))


def test_shared_styles_read_as_text_or_as_a_whole_say_the_same():
    rows = [p("Repair of the quay", "N"), p("Survey", "Loud"), TEXT, p("Roads", "Loud"), MORE]
    # A foot with words, for which the file with the shared styles is read as a whole
    rest = (
        '<office:master-styles><style:master-page style:name="Standard"><style:footer>'
        + p("Harbour office", "Loud") * 9
        + "</style:footer></style:master-page></office:master-styles>"
    )
    alone, with_foot = read(*rows), read(*rows, rest=rest)
    assert alone.content.split("\n\n") == ["# Repair of the quay", "## Survey", TEXT, "## Roads", MORE]
    assert with_foot.content.startswith(alone.content)
    # Its paragraphs have the same numbers in their file as those of the text have in theirs.
    assert with_foot.content.count("Harbour office") == 9
    assert with_foot.content.count("#") == alone.content.count("#")


def test_a_circle_of_styles_ends():
    shared = COMMON + style("Q", BOLD, parent="R") + style("R", parent="Q")
    assert headings(MORE, p("Piles", "R"), TEXT, common=shared) == ["# Piles"]


@pytest.mark.parametrize("look", ["", 'fo:font-style="italic"', 'fo:color="#1f4e79"'])
def test_a_faint_look_is_one_of_headings_only_if_it_comes_back(look):
    own = style("Q", look, place="" if look else CENTRE)
    for times in (2, 3):
        rows = [row for name in ("Piles", "Cranes", "Roads")[:times] for row in (p(name, "Q"), TEXT)]
        assert len(headings(MORE, *rows, own=own)) == (3 if times == 3 else 0)


def test_what_a_heading_keeps():
    note = (
        '<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation>'
        f"<text:note-body>{p('Of wood')}</text:note-body></text:note>"
    )
    line = (
        '<text:a xlink:href="https://example.org/piles">Piles</text:a> of the<text:s/>old '
        f'quay<text:span text:style-name="up">2</text:span>{note}'
    )
    assert read(MORE, p(line, "B"), TEXT).content.split("\n\n") == [
        MORE,
        "# [Piles](https://example.org/piles) of the old quay<sup>2</sup>[^1]",
        "[^1]: Of wood",
        TEXT,
    ]


def test_numbers_of_a_list_are_counted_once():
    rows = [entries(p("Survey", "B")), TEXT]
    more = [
        entries(p("Roads", "B")).replace("<text:list ", '<text:list text:continue-numbering="true" ', 1),
        MORE,
    ]
    last = entries("<text:p>wood</text:p>", "<text:p>iron</text:p>")
    assert read(MORE, *rows, *more, last).content.split("\n\n") == [
        MORE,
        "# 1. Survey",
        TEXT,
        "# 2. Roads",
        MORE,
        "1. wood\n2. iron",
    ]
    # The points of a list, one below the other
    points = entries(*(p(name, "B") for name in ("Survey", "Roads", "Piles")))
    assert not headings(MORE, points, TEXT)
    rows = [p("3.1 Wood", "B"), TEXT, p("3.2 Iron", "B"), TEXT, p("4. Gates", "B"), TEXT]
    assert headings(MORE, *rows) == ["## 3.1 Wood", "## 3.2 Iron", "# 4. Gates"]


def test_a_title_in_several_lines_is_one():
    note = '<text:note text:note-class="footnote"><text:note-citation>7</text:note-citation><text:note-body>'
    note += f"{p('Of 1911')}</text:note-body></text:note>"
    rows = [p(f"Repair of the quay{note}", "T"), p("in the northern harbour", "T")]
    doc = read(*rows, TEXT)
    assert doc.content.split("\n\n") == [
        "# Repair of the quay[^7] in the northern harbour",
        "[^7]: Of 1911",
        TEXT,
    ]
    # A hidden line between them is not there, and counts as one.
    doc = read(rows[0], p("of nobody", "X"), rows[1], TEXT)
    assert doc.content.startswith("# Repair of the quay[^7] in the northern harbour\n")
    assert doc.metadata["hidden_content"] == {"text": 1}


def test_cells_captions_and_the_entries_of_contents_are_none():
    cells = "".join(f"<table:table-cell>{p(text, 'B')}</table:table-cell>" for text in ("Piles", "Roads"))
    table = f"<table:table><table:table-column/><table:table-column/><table:table-row>{cells}</table:table-row></table:table>"
    assert not headings(MORE, table, TEXT)
    assert headings(MORE, p("Piles of wood", "B"), TEXT) == ["# Piles of wood"]
    assert not headings(MORE, p("Piles of wood", "K"), TEXT)
    count = '<text:sequence text:name="Table" text:formula="ooow:Table+1">1</text:sequence>'
    assert not headings(MORE, p(f"Piles {count}: of wood", "B"), TEXT)
    entries = p("Piles", "B") + p("Roads", "B")
    title = f"<text:index-title>{p('What is where', 'B')}</text:index-title>"
    contents = (
        f"<text:table-of-content><text:index-body>{title}{entries}</text:index-body></text:table-of-content>"
    )
    rows = [p("Piles", "B"), TEXT, p("Roads", "B"), MORE]
    assert headings(contents, *rows) == ["# What is where", "# Piles", "# Roads"]


def test_the_style_for_the_title_of_a_document():
    assert headings(p("Quay", "N"), TEXT) == ["# Quay"]
    assert len(headings(*[p(f"Quay {n}", "N") for n in range(4)], TEXT)) == 4
    # A longer row is a form, or a poster.
    assert not headings(*[p(f"Quay {n}", "N") for n in range(5)], TEXT)


def test_a_box_beside_the_text_is_not_between_a_heading_and_its_text():
    box = f"<draw:frame><draw:text-box>{p('Mind the gap', 'B')}</draw:text-box></draw:frame>"
    doc = read(MORE, p(f"Piles{box}", "B"), TEXT)
    assert doc.content.split("\n\n") == [MORE, "# Piles", "**Mind the gap**", TEXT]
    assert [block["kind"] for block in doc.blocks] == ["text", "heading", "text", "text"]


def test_hidden_lines_are_not_there():
    words = '<text:span text:style-name="x">secret </text:span>'
    field = '<text:hidden-paragraph text:is-hidden="true"/>'
    gone = [
        p("secret", "X"),
        p(f"secret{field}", "B"),
        f"<text:section {OFF}>{p('secret', 'B')}</text:section>",
    ]
    doc = read(MORE, p(f"{words}Piles", "B"), *gone, TEXT)
    assert doc.content.split("\n\n") == [MORE, "# Piles", TEXT]
    assert doc.metadata["hidden_content"] == {"text": 4}
    # Bold text that nobody sees makes no heading of the rest.
    assert not headings(MORE, p(f'<text:span text:style-name="b">{words}</text:span>Piles'), TEXT)


def test_a_style_for_headings_that_serves_for_text():
    long = f"{TEXT} {MORE}"
    doc = read(h("Quay"), h(long), h("Roads", level=2), MORE)
    assert doc.content.split("\n\n") == ["# Quay", long, "## Roads", MORE]
    outline = (
        '<text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format="1" '
        'style:num-suffix="."/></text:outline-style>'
    )
    doc = read(h("Quay"), h(long), h("Roads"), MORE, common=COMMON + outline)
    assert doc.content.split("\n\n") == ["# 1. Quay", f"2. {long}", "# 3. Roads", MORE]


def test_a_file_that_states_its_headings_gives_the_level_of_the_others():
    own = style("One", f"{BOLD} {LARGE}") + style("Two", f'{BOLD} {LARGE} fo:font-style="italic"')
    rows = [h("Quay", "One"), MORE, p("Piles", "B"), TEXT, h("Roads", "Two", 2), MORE, p("Gates", "B"), TEXT]
    assert headings(*rows, own=own) == ["# Quay", "## Piles", "## Roads", "### Gates"]
    # Headings that look like the text say nothing about what stands above what.
    rows = [h("Quay"), MORE, p("Piles", "B"), TEXT, h("Roads", level=2), MORE, p("Gates", "B"), TEXT]
    assert headings(*rows) == ["# Quay", "# Piles", "## Roads", "# Gates"]


def test_a_line_that_looks_like_the_headings_of_the_file_has_their_level():
    blue = 'fo:color="#1f4e79"'
    own = "".join(
        style(name, f"{BOLD} {look}")
        for name, look in [("One", LARGE), ("Two", blue), ("Copy", f'{LARGE} fo:color="#000000"')]
    )
    rows = [h("Quay", "One"), h("Piles", "Two", 2), p("Cranes", "Two"), p("Roads", "Copy"), p("Gates", "B")]
    rows = [part for row in rows for part in (row, TEXT)]
    # `Gates` is as loud as those of level 2.
    assert headings(*rows, own=own) == ["# Quay", "## Piles", "## Cranes", "# Roads", "## Gates"]
    # The title of the document is none of its headings, whatever else looks like it.
    title = style("Title", f"{BOLD} {LARGE}")
    common = COMMON.replace(style("Title"), title)
    rows = [p("Rules", "N"), p("Quay", "One"), TEXT, p("Roads", "One"), MORE]
    assert headings(*rows, own=own, common=common) == ["# Rules", "## Quay", "## Roads"]


def test_numbers_that_follow_each_other_have_one_level():
    rows = [p("Rules", "T"), p("I. Quay", "T"), TEXT, p("II. Piles", "B"), TEXT, p("III. Roads", "T"), MORE]
    found = headings(*rows)
    assert [line.lstrip("# ") for line in found] == ["Rules", "I. Quay", "II. Piles", "III. Roads"]
    assert len({line.count("#") for line in found[1:]}) == 1


def test_a_flat_file():
    body = p("Repair of the quay", "N") + p("Survey", "Loud") + p(TEXT) + p("Roads", "Loud") + p(MORE)
    data = (
        f'<?xml version="1.0"?><office:document {SPACES} office:mimetype="application/vnd.oasis.opendocument.text">'
        f"<office:styles>{COMMON}</office:styles><office:automatic-styles>{OWN}</office:automatic-styles>"
        f"<office:body><office:text>{body}</office:text></office:body></office:document>"
    )
    doc = doctwill.load_bytes("quay.fodt", data.encode())
    assert doc.content.split("\n\n") == ["# Repair of the quay", "## Survey", TEXT, "## Roads", MORE]
