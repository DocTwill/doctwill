"""Signs that slides draw with a symbol font, on decks built here. PowerPoint stores such a sign as a code of
the private use area, U+F000 and the place of the sign in its font, or as the letter with the same place."""

import struct

import doctwill
from test_hidden_pictures import ppt_holder, ppt_record
from test_office_text import deck, read, replaced, shape, slide_lines
from test_passage_parity import diagram
from test_ppt_lists import read as read_ppt
from test_ppt_outline import chars, header, ppt_table_group

ARROW, SMILE, TICK = "\uf0e0", "\uf04a", "\uf0fc"


def run(text, letters="", signs="", look=""):
    letters = letters and f'<a:latin typeface="{letters}"/>'
    signs = signs and f'<a:sym typeface="{signs}" panose="05000000000000000000"/>'
    return f"<a:r><a:rPr {look}>{letters}{signs}</a:rPr><a:t>{text}</a:t></a:r>"


def box(*runs):
    return shape("", paragraphs=f"<a:p>{''.join(runs)}</a:p>")


def test_a_code_is_the_sign_of_the_font_for_symbols():
    assert slide_lines(box(run(f"Pump {ARROW} valve {SMILE}", signs="Wingdings"))) == ["Pump → valve ☺"]
    assert slide_lines(box(run("\uf0b3 2 bar", signs="Symbol"), run(f" {TICK}", signs="Wingdings"))) == [
        "≥ 2 bar ✓"
    ]
    assert slide_lines(box(run("\uf050", signs="Wingdings 2"), run("\uf061", signs="Webdings"))) == ["✓✔"]
    # PowerPoint leaves the font for symbols on the letters typed after a sign. They are letters.
    assert slide_lines(box(run("Débit &lt; 5 à 6", signs="Wingdings"))) == ["Débit < 5 à 6"]
    # A code without a font that says what it draws stays, and so does one that the font has no sign for.
    assert slide_lines(box(run(f"a {ARROW} b", signs="Arial"), run("\uf07f", signs="Wingdings"))) == [
        f"a {ARROW} b\uf07f"
    ]


def test_letters_in_a_symbol_font_are_signs():
    change = [run("D", letters="Symbol"), run("M/M = 7 "), run("m", letters="Symbol"), run("m")]
    assert slide_lines(box(*change)) == ["ΔM/M = 7 μm"]
    both = run(f"m {ARROW} n &lt; p", letters="Symbol", signs="Wingdings")
    assert slide_lines(box(both)) == ["μ → ν < π"]
    # The look of a run stays with its sign.
    assert slide_lines(box(run("Angle "), run("\uf071", signs="Symbol", look='b="1"'))) == ["Angle **θ**"]


def test_diagrams_masters_and_passages_show_the_signs(tmp_path):
    flow = replaced(
        diagram(),
        "ppt/diagrams/data1.xml",
        lambda x: x.replace("<a:r><a:t>Pumpe</a:t></a:r>", run("\uf0b3 5 bar", signs="Symbol")),
    )
    assert "≥ 5 bar" in read(flow, "a.pptx").content
    path = tmp_path / "heat.pptx"
    path.write_bytes(
        deck(
            box(run(f"Heat {ARROW} work", signs="Wingdings")),
            master=box(run(f"Safe {SMILE}", signs="Wingdings")),
        )
    )
    assert doctwill.load(path).content.split() == ["Heat", "→", "work", "Safe", "☺"]
    (passage,) = doctwill.convert(str(path), to="chunks")
    assert passage["text"] == passage["embed"][0]["text"] == "Heat → work\n\nSafe ☺"


FONTS = ("Arial", "Symbol", "Wingdings", "MT Extra")
ARIAL, SYMBOL, WINGDINGS, EXTRA = range(4)


def words(*runs):
    """The text of a binary shape: for each run its characters, the font of its letters and that of its signs."""
    text = "".join(text for text, *_ in runs)
    body = struct.pack("<IHI", len(text) + 1, 0, 0)
    for at, (part, *fonts) in enumerate(runs, 1):
        named = [(bit, font) for bit, font in zip((1 << 16, 1 << 23), fonts) if font is not None]
        body += struct.pack("<II", len(part) + (at == len(runs)), sum(bit for bit, _ in named))
        body += b"".join(struct.pack("<H", font) for _, font in named)
    return header(4) + chars(text) + ppt_record(0x0FA1, body)


def binary(text):
    fsp = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    return ppt_holder(0xF004, fsp, ppt_holder(0xF00D, text))


def test_a_binary_deck_shows_its_signs(tmp_path):
    def line(*runs):
        return read_ppt(tmp_path, binary(words(*runs)), fonts=FONTS)

    assert line(("demanding \uf0b3 2 hits", ARIAL, SYMBOL)) == "demanding ≥ 2 hits"
    assert (
        line((f"no delay {ARROW} faster ", None, WINGDINGS), ("\uf06dg/dL", ARIAL, SYMBOL))
        == "no delay → faster μg/dL"
    )
    assert line(("D", SYMBOL), ("M/M", ARIAL), (f"m {ARROW}", SYMBOL, WINGDINGS)) == "ΔM/Mμ →"
    # Two signs of one run, a soft return between them, and a font that is not known.
    assert line(("  \uf061\v\uf062 ", None, SYMBOL), ("\uf06c", ARIAL, EXTRA)) == "α  \nβ \uf06c"


def test_a_table_of_a_binary_deck_shows_its_signs(tmp_path):
    cells = [((0, 0, 100, 50), "Dose"), ((100, 0, 200, 50), "Mice"), ((0, 50, 100, 100), None)]
    cells.append(((100, 50, 200, 100), "12"))
    group = ppt_table_group(cells, [(0, 50, 200, 50), (100, 0, 100, 100)])
    fsp = ppt_record(0xF00A, struct.pack("<II", 2003, 0xA00), instance=1, version=2)
    anchor = ppt_record(0xF00F, struct.pack("<4i", 0, 50, 100, 100))
    empty = ppt_holder(0xF004, fsp, anchor)
    assert empty in group
    dose = ppt_holder(0xF00D, words(("\uf0a3 5 ", ARIAL, SYMBOL), ("m", SYMBOL), ("g", ARIAL)))
    group = ppt_holder(0xF003, group[8:].replace(empty, ppt_holder(0xF004, fsp, anchor, dose)))
    assert read_ppt(tmp_path, group, fonts=FONTS) == "| Dose | Mice |\n| --- | --- |\n| ≤ 5 μg | 12 |"


def test_what_no_symbol_font_draws_stays_as_it_is():
    data = deck(
        box(run("a = 5 mm", letters="Arial"), run(" à", signs="Arial"), run(" abc", letters="Symbola"))
    )
    assert read(data, "a.pptx").content.strip() == "a = 5 mm à abc"
    # A blank is one in every font, and a comment is no text.
    line = run("p = 3\u00a0N", letters="Symbol") + run("<!--LEAK-->", letters="Symbol")
    line += run(f" {TICK}", signs="Wingdings,Sans-Serif")
    assert read(deck(box(line)), "a.pptx").content.strip() == "π = 3\u00a0Ν ✓"
    # The fonts of the end of a paragraph, of its bullet and of the next run draw nothing here.
    end = '<a:endParaRPr><a:latin typeface="Symbol"/></a:endParaRPr>'
    mixed = (
        '<a:pPr><a:buFont typeface="Wingdings"/><a:buChar char="§"/></a:pPr>'
        + run("cut")
        + run("a", letters="Symbol")
    )
    assert read(deck(box(mixed, run("b"), end)), "a.pptx").content.strip() == "- cutαb"
