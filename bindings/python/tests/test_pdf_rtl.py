"""One Hebrew line can be drawn by the line, by the word or by the letter."""

import doctwill
import pytest
from test_pdf_characters import array, codes, stream, to_unicode
from test_pdf_mapping import composite, page


def read(tmp_path, line, placement, size):
    signs = "".join(sorted(set(line)))

    def show(s):
        return codes(s, signs=signs, width=2)

    # The composite face declares an advance of 600 units for every glyph.
    step = 0.6 * size
    visual = line[::-1]
    if placement == "string":
        ops = show(visual) + b" Tj"
    elif placement == "array":
        ops = b"[%s 10 %s] TJ" % (show(visual[:2]), show(visual[2:]))
    elif placement == "letters":
        ops = b" ".join(b"%g 0 Td %s Tj" % (-step, show(c)) for c in line)
        ops = b"%g 0 Td " % (step * len(line)) + ops
    else:
        split = visual.index(" ") + (placement == "space-left")
        ops = b"%s Tj %g 0 Td %s Tj" % (show(visual[:split]), step * split, show(visual[split:]))
    mapping = to_unicode(array(b" ", signs=signs, width=2), width=2)
    font = composite(extra=b"/ToUnicode 7 0 R")
    path = page(tmp_path / "reading.pdf", font, b"/Ink %g Tf " % size + ops, {7: stream(mapping)})
    return " ".join(doctwill.load(path).content.lstrip("# ").split())


@pytest.mark.parametrize("placement", ["string", "array", "space-left", "space-right", "letters"])
@pytest.mark.parametrize("size", [6, 12, 24])
def test_hebrew_letters_and_spaces_are_ordered_once(tmp_path, placement, size):
    line = "בית ספר גדול"
    assert read(tmp_path, line, placement, size) == line


def test_a_hebrew_line_with_repeated_letters_and_punctuation(tmp_path):
    assert read(tmp_path, "חלון פתוח!", "string", 12) == "חלון פתוח!"


@pytest.mark.parametrize("line", ["הוראות לנבחן ", "בשאלון זה שש שאלות. ", "בין לקוחות המשרד: "])
@pytest.mark.parametrize("back", [450, 500, 590])
def test_a_blank_that_is_taken_back_does_not_turn_a_hebrew_line(tmp_path, line, back):
    """Word steps back over the blank at the end of a line, so that it lies under the last letter."""
    visual, signs = line[::-1], "".join(sorted(set(line)))
    parts = [codes(part, signs=signs, width=2) for part in (visual[:1], visual[1:])]
    font, mapping = (
        composite(extra=b"/ToUnicode 7 0 R"),
        to_unicode(array(b" ", signs=signs, width=2), width=2),
    )
    ops = b"/Ink 12 Tf [%s %d %s] TJ" % (parts[0], back, parts[1])
    path = page(tmp_path / "back.pdf", font, ops, {7: stream(mapping)})
    assert doctwill.load(path).content.lstrip("# ").split() == line.split()
