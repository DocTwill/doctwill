"""A link inside of a link field of a Word file. A click follows the inner one, and its letters keep their looks: hidden
words stay out."""

import re

import pytest
from test_office_text import paragraph, read, run, table, word

OUTER, INNER = "https://example.org/outer", "https://example.org/inner"
LEAKS = (
    run("LEAK ", "<w:vanish/>")
    + run("LEAK ", '<w:rStyle w:val="Unseen"/>')
    + '<w:del w:id="5" w:author="A"><w:r><w:delText>LEAK </w:delText></w:r></w:del>'
)
SEEN = run("two ") + LEAKS + run("three ", "<w:b/>")
STYLES = '<w:style w:type="character" w:styleId="Unseen"><w:name w:val="Unseen"/><w:rPr><w:vanish/></w:rPr></w:style>'


def mark(kind):
    return f'<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>'


def code(*texts):
    """The code of a field. Markup in it stands beside its words."""
    words = '<w:r><w:instrText xml:space="preserve">{}</w:instrText></w:r>'.format
    return "".join(text if text.startswith("<") else words(text) for text in texts)


def field(instructions, result, look=""):
    texts = instructions if isinstance(instructions, tuple) else (instructions,)
    return mark("begin") + code(*texts) + mark("separate") + result + mark("end")


def link(result, target=INNER, name="HYPERLINK"):
    return field(f' {name} "{target}" ', result)


INSIDE = {
    "a field": link(SEEN),
    "a field with a small name": link(SEEN, name="Hyperlink"),
    "an element": f'<w:hyperlink r:id="i">{SEEN}</w:hyperlink>',
    "a short field": f'<w:fldSimple w:instr=" HYPERLINK &quot;{INNER}&quot; ">{SEEN}</w:fldSimple>',
    "a field in a control": f"<w:sdt><w:sdtContent>{link(SEEN)}</w:sdtContent></w:sdt>",
    "a link in a reference": field(" REF b \\h ", link(SEEN)),
}


@pytest.mark.parametrize("inside", ["an element", "a short field"])
@pytest.mark.parametrize("instruction", ["HYPERLINK", "Hyperlink", "&#72;YPERLINK"])
def test_simple_link_field_keeps_the_inner_link_runs(inside, instruction):
    start = f'<w:fldSimple w:instr=" {instruction} &quot;{OUTER}&quot; ">'
    field = start + run("before ") + INSIDE[inside] + run("after") + "</w:fldSimple>"
    body = paragraph(run("See ") + field + run(" here."))
    text = read(word(body, links=[("i", INNER)], styles=STYLES)).content
    words = re.sub(r"\]\([^)]*\)|[\[*]", "", text).split()
    assert words == ["See", "before", "two", "three", "after", "here."]
    assert INNER in text and OUTER not in text and "**three**" in text


def test_ordinary_simple_link_next_to_a_nested_one_keeps_its_address():
    start = f'<w:fldSimple w:instr=" HYPERLINK &quot;{OUTER}&quot; ">'
    ordinary = start + run("first") + "</w:fldSimple>"
    nested = start + '<w:hyperlink r:id="i">' + run("second") + "</w:hyperlink></w:fldSimple>"
    line = ordinary + run(" and ") + nested
    text = read(word(paragraph(line), links=[("i", INNER)])).content
    assert text == f"[first]({OUTER}) and [second]({INNER})"


@pytest.mark.parametrize("inside", INSIDE)
@pytest.mark.parametrize(
    "outside",
    [
        f' HYPERLINK "{OUTER}" ',
        f' hyperlink "{OUTER}" ',
        # Word breaks a code anywhere, and any sign can stand there by its number.
        (" HYPER", f'LINK "{OUTER}', '" '),
        f' &#72;YPERLINK "{OUTER}" ',
        ' HYPERLINK \\l "place" ',
        # The word stands behind another field in the code.
        (" ", f"{mark('begin')}{mark('separate')}{mark('end')}", f'HYPERLINK "{OUTER}" '),
    ],
)
def test_hidden_words_in_a_link_inside_of_a_link_stay_out(outside, inside):
    line = run("one ") + field(outside, run("four ") + INSIDE[inside] + run("five ")) + run("six")
    file = word(paragraph(line), links=[("i", INNER)], styles=STYLES)
    text = read(file).content
    assert re.sub(r"\]\([^)]*\)|[\[*]", "", text).split() == ["one", "four", "two", "three", "five", "six"]
    assert INNER in text and OUTER not in text and "**three**" in text


@pytest.mark.parametrize("depth", [2, 3, 40])
def test_of_many_links_inside_of_each_other_the_innermost_counts(depth):
    line = SEEN
    for i in range(depth):
        line = link(run(f"a{i} ") + line + run(f"b{i} "), INNER if i == 0 else f"{OUTER}{i}")
    text = read(word(paragraph(line), styles=STYLES)).content
    assert "LEAK" not in text and text.count(OUTER) == 0 and INNER in text
    words = [f"a{i}" for i in reversed(range(depth))] + ["two", "three"] + [f"b{i}" for i in range(depth)]
    assert re.sub(r"\]\([^)]*\)|[\[*]", "", text).split() == words


def test_links_side_by_side_and_in_other_fields_stay_links():
    contents = field(
        ' TOC \\o "1-3" \\h ', link(run("Contents "), f"{INNER}/1") + link(run("Index"), f"{INNER}/2")
    )
    line = link(run("first"), f"{INNER}/3") + run(" and ") + link(run("second"), f"{INNER}/4")
    text = read(word(paragraph(contents) + paragraph(line))).content
    assert [text.count(f"{INNER}/{i})") for i in (1, 2, 3, 4)] == [1] * 4


def test_links_inside_of_links_in_a_table_and_in_a_note():
    line = link(link(SEEN), OUTER)
    note = f'<w:footnote w:id="2">{paragraph(line)}</w:footnote>'
    body = paragraph(run("Text") + '<w:r><w:footnoteReference w:id="2"/></w:r>')
    body += table([paragraph("Town"), paragraph("Link")], [paragraph("Alba"), paragraph(line)])
    text = read(word(body, styles=STYLES, footnotes=note)).content
    # A cell shows no bold letters.
    assert "LEAK" not in text and text.count(INNER) == 2 and OUTER not in text


def test_very_many_fields_inside_of_each_other_or_without_an_end():
    many = 10_000
    begin = mark("begin") + code(f' HYPERLINK "{OUTER}" ')
    begins, ends = (begin + mark("separate")) * many, mark("end") * many
    # Each stands in the code of the one before.
    codes = begin * (many // 2) + (mark("separate") + INSIDE["an element"] + mark("end")) * 9
    for line in (begins + SEEN + ends, begins + SEEN, link(run("x"), OUTER) * many, codes):
        assert "LEAK" not in read(word(paragraph(line), styles=STYLES)).content
