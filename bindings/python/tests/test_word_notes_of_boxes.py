"""Foot notes, end notes and comments of a Word file whose mark stands in a text box. Those of a box that Word hides stay
out, also where the box holds nothing but the mark."""

import io
import zipfile

import doctwill
import pytest
from test_office_text import paragraph, run, word
from test_word_hidden_shapes import MC, WP, WPS, A, V, drawing

PARTS = {"footnote": "footnotes", "endnote": "endnotes", "comment": "comments"}


def spaced(file):
    """The file, with the names of drawings known in its parts."""
    names = f'xmlns:wp="{WP}" xmlns:a="{A}" xmlns:wps="{WPS}" xmlns:mc="{MC}" xmlns:v="{V}"'
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(file)) as source, zipfile.ZipFile(out, "w") as target:
        for name in source.namelist():
            text = source.read(name).decode()
            for root in ("document", *PARTS.values()):
                text = text.replace(f"<w:{root} ", f"<w:{root} {names} ", 1)
            target.writestr(name, text)
    return out.getvalue()


def shape(inner, hidden):
    flag = ' hidden="1"' if hidden else ""
    return (
        f'<wps:wsp><wps:cNvPr id="3" name="S"{flag}/><wps:cNvSpPr txBox="1"/><wps:spPr/><wps:txbx>'
        f"<w:txbxContent><w:p>{inner}</w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"
    )


def old(inner, hidden):
    style = "width:100pt;height:50pt" + (";visibility:hidden" if hidden else "")
    box = f"<w:txbxContent><w:p>{inner}</w:p></w:txbxContent>"
    return f'<w:pict><v:shape style="{style}"><v:textbox>{box}</v:textbox></v:shape></w:pict>'


BOXES = {
    "drawing": lambda inner, hidden: drawing(2, WPS, shape(inner, False), hidden=hidden),
    "shape": lambda inner, hidden: drawing(2, WPS, shape(inner, hidden)),
    "old": old,
    "both": lambda inner, hidden: (
        f'<mc:AlternateContent><mc:Choice Requires="wps">{drawing(2, WPS, shape(inner, False), hidden=hidden)}'
        f"</mc:Choice><mc:Fallback>{old(inner, hidden)}</mc:Fallback></mc:AlternateContent>"
    ),
}


def mark(kind, number):
    return f'<w:r><w:{kind}Reference w:id="{number}"/></w:r>'


@pytest.mark.parametrize("words", ["", "HIDDEN"])
@pytest.mark.parametrize("box", BOXES)
@pytest.mark.parametrize("kind", PARTS)
def test_a_note_of_a_hidden_box_stays_out(kind, box, words):
    notes = "".join(
        f'<w:{kind} w:id="{i}">{paragraph(text)}</w:{kind}>' for i, text in [(2, "LEAK"), (3, "SEEN")]
    )
    inner = (run(words) if words else "") + mark(kind, 2)
    for hidden in (True, False):
        line = run("before ") + mark(kind, 3) + f"<w:r>{BOXES[box](inner, hidden)}</w:r>" + run("after")
        doc = doctwill.load_bytes("a.docx", spaced(word(paragraph(line), **{PARTS[kind]: notes})))
        text = doc.content
        assert "SEEN" in text and ("LEAK" in text, "HIDDEN" in text) == (
            not hidden,
            not hidden and words != "",
        )
        withheld = doc.metadata.get("hidden_content") or {}
        assert withheld.get("comments" if kind == "comment" else "notes", 0) == hidden
        assert withheld.get("shapes", 0) == (hidden and words != "")


def test_a_note_of_a_hidden_box_in_a_note_stays_out():
    first = run("SEEN") + f"<w:r>{BOXES['both'](mark('footnote', 3), True)}</w:r>"
    notes = f'<w:footnote w:id="2">{paragraph(first)}</w:footnote><w:footnote w:id="3">{paragraph("LEAK")}</w:footnote>'
    text = doctwill.load_bytes(
        "a.docx", spaced(word(paragraph(run("one ") + mark("footnote", 2)), footnotes=notes))
    )
    assert "SEEN" in text.content and "LEAK" not in text.content
