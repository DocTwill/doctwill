"""Which row of a table on a slide of a binary deck (.ppt, .pps) names its columns. The file does not say it: it shows
in how the first row looks, as in PPTX."""

import struct

import doctwill
import pytest
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_order import anchor, form
from test_ppt_titles import TEXT, deck, line, text

ROWS = [["Boat", "Port", "Crew"], ["Vega", "Oslo", "Anna"], ["Lyra", "Narvik", "Bo"]]
COLOUR, FLAGS = 0x0181, 0x01BF
USED, UNUSED = (FLAGS, 0x0010_0010), (FLAGS, 0x0010_0000)
BLUE, WHITE = (COLOUR, 0x00DD_BB99), (COLOUR, 0x00FF_FFFF)
# The first colour of a deck is that of its background, the fifth one fills shapes.
BACKGROUND, OF_THE_DECK = (COLOUR, 0x0800_0000), (COLOUR, 0x0800_0004)
PLAIN = (None, [])


def table(first, others):
    """A table whose cells say how bold they are and what fills their shape."""
    space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 300, 150), version=1)
    is_table = ppt_record(0xF122, struct.pack("<HI", 0x039F, 1), instance=1, version=3)
    cells = [
        text((column * 100, row * 50, 100, 50), line(words, 18, bold), props=props, inside=True)
        for row, texts in enumerate(ROWS)
        for bold, props in [first if row == 0 else others]
        for column, words in enumerate(texts)
    ]
    # PowerPoint draws each edge as a line without height or width.
    edge = ppt_holder(0xF004, form(20), ppt_record(0xF00F, struct.pack("<4i", 0, 50, 300, 50)))
    head = ppt_holder(0xF004, space, form(0, 0x201), is_table, anchor(TEXT))
    return ppt_holder(0xF003, head, *cells, edge)


NAMED = {
    "bold": ((True, []), PLAIN),
    "a band of another colour": ((None, [BLUE, USED]), (None, [WHITE, USED])),
    "a band where the others have none": ((None, [BLUE]), PLAIN),
    "a band in a colour of the deck": ((None, [OF_THE_DECK, USED]), (None, [BACKGROUND, USED])),
}
NAMELESS = {
    "all alike": (PLAIN, PLAIN),
    "all bold": ((True, []), (True, [])),
    "all on one colour": ((None, [BLUE, USED]), (None, [BLUE, USED])),
    "white on white": ((None, [WHITE, USED]), PLAIN),
    "the colour of the background": ((None, [BACKGROUND, USED]), PLAIN),
    "a colour that is not used": ((None, [BLUE, UNUSED]), PLAIN),
}


@pytest.mark.parametrize("case", [*NAMED, *NAMELESS])
def test_the_first_row_names_the_columns_if_it_looks_different(tmp_path, case):
    path = tmp_path / "a.ppt"
    path.write_bytes(deck(table(*{**NAMED, **NAMELESS}[case])))
    doc = doctwill.load(path)
    (found,) = doc.tables
    assert found["header_rows"] == ([1] if case in NAMED else [])
    # The cells stand in the same places, whatever names them.
    assert doc.content.split("\n") == [
        "| Boat | Port | Crew |",
        "| --- | --- | --- |",
        "| Vega | Oslo | Anna |",
        "| Lyra | Narvik | Bo |",
    ]
    cell = "th" if case in NAMED else "td"
    assert f"<{cell}>Boat</{cell}><{cell}>Port</{cell}>" in doctwill.convert(path, to="html")
