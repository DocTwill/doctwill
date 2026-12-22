"""Many fonts map a glyph to the shape of its letter and not to the letter: beginning, middle and end of a word
have codes of their own in Arabic. The text holds the letters, so that a search for a word finds it."""

import re

import doctwill
import pytest
from test_pdf_rtl_line import draw, letters, read

FORM = re.compile("[\ufb00-\ufb06\ufb1d-\ufdf9\ufe70-\ufefc]")
ARABIC = ["ﻳﻌﻠﻢ اﻟﻄﺎﻟﺐ", "ﻓﻲ اﻟﻤﻜﺘﺒﺔ"]


def passages(path):
    (document,) = doctwill.ingest(path)
    return "\n".join(chunk["text"] for chunk in document.chunks)


@pytest.mark.parametrize(
    "shown, spelled",
    [
        ("ﺟﺎﻣﻌﺔ اﻟﻄﺐ", "جامعة الطب"),
        ("داراﻟﺴﻼم", "دارالسلام"),
        ("ﭘﮋوﻫﺶ ﮔﯿﺎه", "پژوهش گیاه"),
        ("ﻋﺒﺪ ﷲ", "عبد الله"),
        ("ﻋﺒﺪ اﷲ", "عبد الله"),
        ("ﺳﻌﺮ ۵ ﷼", "سعر ۵ ﷼"),
        ("\ufb2cלום \ufb31ית", "ש\u05bc\u05c1לום ב\u05bcית"),
    ],
    ids=["shapes", "lam with alef", "persian", "word", "word behind its alef", "sign", "hebrew"],
)
def test_the_shapes_of_letters_are_spelled_as_letters(tmp_path, shown, spelled):
    draw(tmp_path, [[("R", ARABIC[0])], [("R", shown)], [("R", ARABIC[1])]])
    doc = doctwill.load(tmp_path / "page.pdf")
    raw = doc.content.encode()
    whole = "\n".join(raw[block["start"] : block["end"]].decode() for block in doc.blocks)
    for text in (doc.content, whole, passages(tmp_path / "page.pdf")):
        assert spelled in " ".join(text.split())
        assert "المكتبة" in text
        assert not FORM.search(text)


def test_the_cells_of_a_table_hold_letters(tmp_path):
    rows = [["ﺟﺎﻣﻌﺔ اﻟﻄﺐ", "ﺳﻼم"], ["ﻣﻜﺘﺒﺔ", "ﻃﺎﻟﺐ"], ["ﻣﻌﻠﻢ", "ﻛﺘﺎب"]]
    chars = letters([[("R", cell)] for row in rows for cell in row])
    draws = [b"%d 160 m %d 280 l S" % (x, x) for x in (60, 220, 380)]
    draws += [b"60 %d m 380 %d l S" % (y, y) for y in (160, 200, 240, 280)]
    for row, cells in enumerate(rows):
        for right, cell in zip((372, 212), cells, strict=True):
            code = bytes(chars.index(c) + 65 for c in cell[::-1]).hex().encode()
            draws.append(b"BT /R 10 Tf %d %d Td <%s> Tj ET" % (right - 6 * len(cell), 256 - 40 * row, code))
    read(tmp_path, chars, draws)
    doc = doctwill.load(tmp_path / "page.pdf")
    assert len(doc.tables) == 1
    for text in (str(doc.tables), doc.content, passages(tmp_path / "page.pdf")):
        assert "جامعة الطب" in text
        assert "سلام" in text
        assert not FORM.search(text)
