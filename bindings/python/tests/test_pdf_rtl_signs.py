"""A sign that the first reading of a page leaves out does not turn its words around."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write

LINES = [
    "שלום עולם חברה",
    "דוח שנתי חדש",
    "ילדים בבית ספר",
    "הזמנה מספר תאריך",
    "לקוח חדש בעיר",
]


def page(tmp_path, lines):
    """Each line is a list of shows from left to right, as they stand on the page."""
    chars = sorted(set("".join("".join(line) for line in lines)))
    cmap = [b"%d beginbfchar" % len(chars)]
    cmap += [b"<%02x><%04x>" % (i, ord(char)) for i, char in enumerate(chars, 65)]
    cmap.append(b"endbfchar")
    draws = []
    for row, line in enumerate(lines):
        x = 40
        for show in line:
            codes = bytes(chars.index(c) + 65 for c in show).hex().encode()
            draws.append(b"BT /F 10 Tf %d %d Td <%s> Tj ET" % (x, 260 - 20 * row, codes))
            x += 6 * len(show)
    font = b"<</Type/Font/Subtype/TrueType/BaseFont/Rose/FirstChar 65/LastChar %d/Widths["
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 300]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream(b"\n".join(draws)),
        5: font % (64 + len(chars)) + b"600 " * len(chars) + b"]/ToUnicode 6 0 R>>",
        6: stream(to_unicode(b"\n".join(cmap))),
    }
    return doctwill.load(write(tmp_path / "page.pdf", objects)).content


@pytest.mark.parametrize(
    "extra",
    [
        [],
        ["93", "%", " " + "ספר חדש"[::-1]],
        ["$", "1,250.00", " " + "סכום שלום"[::-1]],
        ["Total 18", "%"],
    ],
)
def test_right_to_left_words_stay_forward_beside_a_sign(tmp_path, extra):
    lines = [[line[::-1]] for line in LINES]
    found = page(tmp_path, [*lines, extra] if extra else lines).split()
    for word in " ".join(LINES).split():
        assert word in found


@pytest.mark.parametrize(
    "line,text",
    [
        (["93%", " " + "ספר חדש"[::-1]], "ספר חדש 93%"),
        (["93% ", "ספר חדש"[::-1]], "ספר חדש 93%"),
        (["93%", " ", "ספר חדש"[::-1]], "ספר חדש 93%"),
        (["עולם"[::-1] + " ", "93%", " " + "ספר חדש"[::-1]], "ספר חדש 93% עולם"),
        (["30", " " + "עמוד"[::-1], " ", "12", " " + "פרק"[::-1]], "פרק 12 עמוד 30"),
        (["2015-03-17", " " + "תאריך"[::-1]], "תאריך 2015-03-17"),
        (["1,250.00", " " + "סכום שלום"[::-1]], "סכום שלום 1,250.00"),
        (["חדש"[::-1], " " + "ספר"[::-1]], "ספר חדש"),
        (["Rose", " " + "ספר חדש"[::-1]], "Rose ספר חדש"),
        ([" " + "ספר חדש"[::-1]], "ספר חדש"),
        ([".", "ספר חדש"[::-1]], "ספר חדש."),
    ],
)
def test_the_blank_beside_a_right_to_left_word_stays_where_it_is_painted(tmp_path, line, text):
    found = page(tmp_path, [line])
    assert found.replace("\u2067", "").replace("\u2069", "").strip() == text


@pytest.mark.parametrize(
    "line",
    [
        'חברת הדוגמה בע"מ מודיעה',
        "תל-אביב עיר גדולה",
        "לקוח / ספק חדש",
        "רחוב מס' חמש בעיר",
        "מנהל & עובד חדש",
        "סכום כולל, מסים ודמי משלוח.",
    ],
)
def test_a_mark_does_not_leave_a_hebrew_line_backwards(tmp_path, line):
    assert page(tmp_path, [[line[::-1]]]).replace("&amp;", "&").strip() == line


@pytest.mark.parametrize("off", [0, 0.007])
def test_hebrew_words_of_a_substitute_font_beside_the_blanks_of_the_line(tmp_path, off):
    # The face of the line has no Hebrew. It paints the blanks first, in one
    # show with a move across each word, then another face paints the words.
    # Their places differ by the rounding of the numbers.
    from test_pdf_mapping import page

    letters = "םולשדחרפס "
    table = b"%d beginbfchar\n" % len(letters)
    table += b"".join(b"<%02X><%04X>\n" % (i, ord(c)) for i, c in enumerate(letters, 65)) + b"endbfchar"
    font = b"/Subtype/TrueType/BaseFont/ABCDEF+%s/FirstChar 65/LastChar 74/ToUnicode 7 0 R/Widths["
    font += b"570 " * 9 + b"260]"
    blanks = b"/Plain 14 Tf 31.92 0 Td [(J) -1710 (J) -1710 (J)] TJ"
    words = b"/Ink 14 Tf %.3f 0 Td [(ABCD) -260 (DEF) -260 (GHI)] TJ" % (off - 31.92)
    objects = {6: b"<</Type/Font" + font % b"Olive" + b">>", 7: stream(to_unicode(table))}
    doc = doctwill.load(page(tmp_path / "line.pdf", font % b"Laurel", blanks + b" " + words, objects))
    text = doc.content.lstrip("# ").translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert text.split() == ["ספר", "חדש", "שלום"]
