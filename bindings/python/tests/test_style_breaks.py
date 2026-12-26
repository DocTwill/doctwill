"""A paragraph or inline element can owe its line break to its style."""

from email.message import EmailMessage

import doctwill
import pytest
from test_office_text import level, listed, numbering, paragraph, run, word


def style(name):
    return f'<w:pStyle w:val="{name}"/>'


def continued(kind, name="List Continue", before=True):
    styles = f'<w:style w:type="paragraph" w:styleId="Hold"><w:name w:val="{name}"/></w:style>'
    body = listed("Shut the hatch.") if before else paragraph("Introduction.")
    body += paragraph("Pause briefly.", style("Hold"))
    body += paragraph(run("Check the seal.", "<w:i/>"), style("Hold"))
    body += listed("Open the valve.")
    label = "•" if kind == "bullet" else "%1."
    return word(body, numbering=numbering(level(0, label, kind=kind, start=12)), styles=styles)


@pytest.mark.parametrize(("kind", "indent"), [("bullet", "  "), ("decimal", "    ")])
def test_a_list_continuation_has_the_indent_of_the_actual_marker(tmp_path, kind, indent):
    path = tmp_path / "steps.docx"
    path.write_bytes(continued(kind))
    doc = doctwill.load(path)
    assert f"\n\n{indent}Pause briefly.\n\n{indent}*Check the seal.*" in doc.content
    page = doc.render("html")
    assert page.count("<li") == 2
    assert (
        page.index("Shut the hatch")
        < page.index("Pause briefly")
        < page.index("Check the seal")
        < page.index("</li>")
    )
    assert doc.content.count("Pause briefly") == 1
    (item,) = doctwill.ingest(path)
    assert sum("Pause briefly" in packet["text"] for packet in item.chunks) == 1


@pytest.mark.parametrize(
    ("name", "before"), [("List Continue", False), ("List Paragraph", True), ("List continued report", True)]
)
def test_a_style_without_a_preceding_item_or_an_unrelated_style_stays_at_the_margin(name, before):
    doc = doctwill.load_bytes("notes.docx", continued("bullet", name, before))
    assert "\n\nPause briefly." in doc.content


def markup(body, mail=False):
    if not mail:
        return doctwill.load_bytes("lines.html", body.encode()).content
    email = EmailMessage()
    email.set_content(body, subtype="html")
    return doctwill.load_bytes("lines.eml", email.as_bytes()).content


@pytest.mark.parametrize("mail", [False, True])
@pytest.mark.parametrize(
    ("sheet", "attrs"),
    [
        ("", 'style="display:block"'),
        ("", 'style="DISPLAY : Block !important; display:inline"'),
        ("<style>.line {display: block}</style>", 'class="line"'),
        ("<style>div > span { display: block !important }</style>", 'style="display:inline"'),
    ],
)
def test_adjacent_text_runs_with_block_display_have_a_line_each(mail, sheet, attrs):
    body = f"{sheet}<div><span {attrs}>Workshop</span><span {attrs}>Bay 6</span></div>"
    text = markup(body, mail)
    assert [line.strip() for line in text.splitlines() if line.strip()] == ["Workshop", "Bay 6"]


def test_a_block_breaks_on_both_sides_preserving_text_and_hidden_children():
    text = markup(
        'left<span style="display:block">Middle <b>line</b><i style="display:none">secret</i></span>right'
    )
    lines = [line.strip() for line in text.splitlines() if line.strip()]
    assert len(lines) == 3 and lines[0] == "left" and lines[-1] == "right"
    assert "Middle" in lines[1] and "line" in lines[1] and "secret" not in text


@pytest.mark.parametrize(
    ("sheet", "attrs"),
    [
        ("", 'style="display:inline-block"'),
        ("", 'style="display:block;display:inline"'),
        ("<style>@media (max-width:600px){span{display:block}}</style>", ""),
        ("<style>span{display:block}</style>", 'style="display:inline"'),
    ],
)
def test_inline_and_uncertain_elements_keep_the_words_together(sheet, attrs):
    text = markup(f"{sheet}<div><span {attrs}>work</span><span {attrs}>shop</span></div>")
    assert text.strip() == "workshop"


def test_nested_continuation_respects_the_level_and_keeps_its_source():
    from test_word_lists import DOTS, LISTS, NUMBERS, item

    styles = (
        '<w:style w:type="paragraph" w:styleId="Inner"><w:name w:val="List Continue 2"/></w:style>'
        '<w:style w:type="paragraph" w:styleId="Outer"><w:name w:val="List Continue"/></w:style>'
    )
    body = (
        item("Prepare", NUMBERS)
        + item("Shut down", DOTS, 1)
        + paragraph("Let it cool", style("Inner"))
        + paragraph("Bring gloves", style("Outer"))
        + item("Inspect", NUMBERS)
    )
    doc = doctwill.load_bytes("levels.docx", word(body, styles=styles, numbering=LISTS))
    assert doc.content.splitlines() == [
        "1. Prepare",
        "   - Shut down",
        "",
        "     Let it cool",
        "",
        "   Bring gloves",
        "",
        "2. Inspect",
    ]
    locations = [block["source"]["element"] for block in doc.blocks]
    assert len(locations) == len(set(locations)) == 4


def test_a_page_break_and_an_unrelated_paragraph_end_the_item():
    styles = '<w:style w:type="paragraph" w:styleId="Next"><w:name w:val="ListContinue"/></w:style>'
    body = listed("Read first.") + paragraph("On the next page.", style("Next") + "<w:pageBreakBefore/>")
    body += paragraph("Outside.") + paragraph("Other instructions.", style("Next"))
    data = word(body, styles=styles, numbering=numbering(level(0, "•", kind="bullet")))
    doc = doctwill.load_bytes("break.docx", data)
    assert "\n\nOn the next page." in doc.content and "\n\nOther instructions." in doc.content


def test_synthetic_span_boundaries_are_utf8_aware_and_do_not_insert_hidden_words():
    html = '<style>.place{display:block}</style><div><span class="place">港口</span><span class="place">臺南</span><span class="place">Café</span><span style="display:none">secret</span></div>'
    assert [line.strip() for line in markup(html).splitlines() if line.strip()] == ["港口", "臺南", "Café"]


@pytest.mark.parametrize(
    "a,b,want",
    [
        ("L&amp;R", "海港", ["L&R", "海港"]),
        ("A * B", "Z_1", ["A * B", "Z_1"]),
        ("A    B", "C", ["A B", "C"]),
        ("船", "Café_4", ["船", "Café_4"]),
    ],
)
@pytest.mark.parametrize("mail", [False, True])
def test_escaped_or_folded_text_keeps_its_line_breaks(a, b, want, mail):
    text = markup(f'<span style="display:block">{a}</span><span style="display:block">{b}</span>', mail)
    assert [line.strip() for line in text.splitlines() if line.strip()] == want
