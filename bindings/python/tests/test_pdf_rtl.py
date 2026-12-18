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
