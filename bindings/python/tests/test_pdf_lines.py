"""The words of a printed line stay together, and labelled lines stay apart.

A reading may set the words of one line apart only where the page divides them:
a change of the font, a second column or a table. Two lines that each begin with
a label stay in rows of their own, so that no number stands beside the wrong text.
"""

import re

import doctwill
import pytest
from test_pdf_characters import stream, write

FONTS = {
    5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
    # Glyphs that the file gives no text for: every "A" of this font.
    7: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 65/LastChar 65/Widths[600]/ToUnicode 8 0 R>>",
    8: stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Blank def /CMapType 2 def\n"
        b"1 begincodespacerange <00> <FF> endcodespacerange\n1 beginbfchar <41> <FFFD> endbfchar\n"
        b"endcmap CMapName currentdict /CMap defineresource pop end end"
    ),
    # Every letter half as wide as the size of the font, and a little wider.
    9: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 255/Widths[%s]/Encoding/WinAnsiEncoding>>"
    % b" ".join([b"500"] * 224),
    10: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/FirstChar 32/LastChar 255/Widths[%s]/Encoding/WinAnsiEncoding>>"
    % b" ".join([b"556"] * 224),
}


def page(path, content, size):
    resources = b"/Font<</F1 5 0 R/F2 6 0 R/F3 7 0 R/F4 9 0 R/F5 10 0 R>>"
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 %d %d]/Contents 4 0 R/Resources<<%s>>>>"
            % (*size, resources),
            4: stream(content),
            **FONTS,
        },
    )


def text(x, y, words, font=b"F1", size=9):
    return b"BT /%s %d Tf 1 0 0 1 %.2f %.2f Tm (%s) Tj ET\n" % (font, size, x, y, words.encode("latin-1"))


QUESTIONS = [
    ("3", "Did the organization distribute its assets in accordance with its governing instrument?"),
    ("4", "Is the organization required to notify the attorney general of its intent to dissolve?"),
]
PARTS = [
    ("a", "Become a director or trustee of a successor or transferee organization?"),
    ("b", "Become an employee of, or independent contractor for, a successor organization?"),
    ("c", "Become a direct or indirect owner of a successor or transferee organization?"),
]


def form(path, ahead):
    """A form whose line 2 has parts 2a to 2c. Some producers paint the "2" of
    line 2a right below the label of line 2, before the question of line 2."""
    at = lambda x, top, words, font=b"F1": text(x, 612 - top, words, font)
    dots = lambda top, start: b"".join(at(x, top, ".") for x in range(int(start), 680, 12))
    content = at(36, 40, "Schedule N (Form 990) 2026", b"F2") + at(715, 40, "Page 2")
    top = 92
    for label, question in QUESTIONS:
        content += at(45.4, top, label, b"F2") + at(64.8, top, question)
        content += dots(top, 64.8 + 4.6 * len(question)) + at(696.9, top, label, b"F2")
        top += 12
    top += 12
    content += at(45.4, top, "2", b"F2")
    if ahead:
        content += at(45.4, top + 12, "2", b"F2")
    content += at(
        64.8, top, "Did or will any officer, director, trustee, or key employee of the organization:"
    )
    for i, (letter, question) in enumerate(PARTS):
        top += 12
        if i or not ahead:
            content += at(45.4, top, "2", b"F2")
        content += at(50.4, top, letter, b"F2") + at(64.8, top, question)
        content += dots(top, 64.8 + 4.6 * len(question)) + at(696.9, top, "2" + letter, b"F2")
    return page(path, content, (792, 612))


def test_a_label_painted_ahead_of_its_line_stays_off_the_line_below(tmp_path):
    # Bold labels are written with emphasis.
    rows = doctwill.load(form(tmp_path / "ahead.pdf", ahead=True)).content.replace("*", "").splitlines()
    assert not any("Did or will" in row and "Become a director" in row for row in rows)
    assert not any("2 2a" in row for row in rows)
    assert any("2a" in row.split() for row in rows)


def test_labels_painted_with_their_lines_keep_the_rows_of_the_form(tmp_path):
    # Each label begins the row of its own line, written as a line or in a table.
    text = doctwill.load(form(tmp_path / "in-order.pdf", ahead=False)).content
    rows = [" ".join(row.replace("*", "").replace("|", " ").split()) for row in text.splitlines()]
    assert any(row.startswith("2 Did or will any officer") for row in rows)
    assert any(row.startswith("2a Become a director") for row in rows)


# How wide the letters of each font are for its size. The "A" of F3 is a
# letter that gives no text, as one that the font lacks.
WIDE = {b"F3": 0.6, b"F4": 0.5, b"F5": 0.556}
BOLD, PLAIN, BLANK = b"F5", b"F4", b"F3"
CAPTION = [(BOLD, 9, "Tabla"), (BOLD, 9, "3."), (BOLD, 9, "–"), (BOLD, 9, "Ångström")]
BELOW = [(PLAIN, 9, "p<0.05"), (BOLD, 9, "12.5"), (PLAIN, 10, "naïve")]


def runs(x, y, words):
    """Words of (font, size, text) side by side, each with a space behind it."""
    out = b""
    for font, size, word in words:
        out += b"BT /%s %d Tf 1 0 0 1 %.2f %.2f Tm (%s) Tj ET\n" % (font, size, x, y, word.encode("cp1252"))
        x += WIDE[font] * size * (len(word) + (font != BLANK))
    return out


def caption(path, column):
    """A caption over two lines whose first line has glyphs without text in
    three places, or the same caption with a column of words beside it."""
    if column:
        beside = [
            (PLAIN, 9, words) for words in ("before the change", "after the change", "and the difference")
        ]
        content = runs(50, 595, CAPTION) + runs(160, 595, beside[:1])
        content += runs(50, 583, BELOW) + runs(160, 583, beside[1:2]) + runs(160, 571, beside[2:])
    else:
        rest = [
            (BLANK, 9, "AA"),
            (BOLD, 9, "naïve"),
            (BLANK, 10, "AAA"),
            (BOLD, 9, "coração"),
            (BLANK, 9, "A"),
        ]
        content = runs(50, 595, CAPTION + rest) + runs(50, 583, BELOW)
    return page(path, content, (595, 842))


def words(text):
    return " ".join(text.replace("*", "").split())


def test_glyphs_without_text_leave_a_caption_line_whole(tmp_path):
    text = words(doctwill.load(caption(tmp_path / "blanks.pdf", column=False)).content)
    assert "Tabla 3. – Ångström naïve coração p<0.05 12.5 naïve" in text


def test_a_column_beside_a_caption_stays_out_of_it(tmp_path):
    text = words(doctwill.load(caption(tmp_path / "column.pdf", column=True)).content)
    assert "Tabla 3. – Ångström p<0.05 12.5 naïve" in text
    assert "before the change after the change and the difference" in text


def test_indented_single_spaced_paragraph_keeps_line_break(tmp_path):
    """In single-spaced body text (~1.1 em leading, below `same_line_threshold`'s
    1.2 em bound), an indented new paragraph (+1.0..1.5 em right of the previous
    line's left margin, starting left of its right edge) must break onto its own
    line rather than concatenating onto the previous paragraph's closing word."""
    content = (
        text(51.0, 720.0, "Inline norm | x | keeps plain text assembly active.", size=10)
        + text(51.0, 700.0, "Site C scored 13.4 points.", size=10)
        + text(63.0, 688.9, "Although all sites improved after training.", size=10)
        + text(51.0, 677.8, "Second line returns to the left margin.", size=10)
    )
    # Also include a standalone pipe span so plain body_text assembly is exercised directly.
    content += text(360.0, 720.0, "|", size=10)
    out = doctwill.load(page(tmp_path / "indented_para.pdf", content, (595, 842))).content
    assert "points.Although" not in out, out
    assert "points." in out and "Although all sites improved" in out, out


def test_a_bar_beside_no_table_takes_no_layout_from_the_page(tmp_path):
    """The bar between two names in a foot is a run of its own. The page above it keeps its marks."""
    content = text(51, 740, "Growth of the river", b"F2", 18)
    for n, y in enumerate(range(700, 560, -14)):
        words = "The water rose in the spring and fell again before the first days of autumn"
        content += text(51, y, f"{words}, as in the year {1990 + n}.", size=10)
    content += text(51, 530, "Later the", size=10) + text(96, 530, "bridge", b"F2", 10)
    content += text(131, 530, "was closed.", size=10)
    content += text(51, 40, "Papers on Rivers", size=8) + text(120, 40, "|", b"F2", 8)
    content += text(130, 40, "Volume 11", size=8)
    out = doctwill.load(page(tmp_path / "bar.pdf", content, (595, 842))).content
    assert "# Growth of the river\n" in out and "Later the **bridge** was closed." in out, out


def test_the_groups_of_one_table_are_the_columns_of_the_next(tmp_path):
    """The heads of the second table repeat the names of the groups in the rows of the first one.
    Side by side there, they do not say that two rows of the first table were merged."""
    content = text(57, 746, "TABLE 2 Groups of farms", size=7)
    heads = [(57, "Group", "of farms"), (135, "Size of their", "fields"), (254, "Fruit", "")]
    for x, *lines in [*heads, (352, "Where this group sells", "most of its fruit")]:
        for y, line in zip((730, 720), lines):
            content += text(x, y, line, b"F2", 9)
    groups = [
        ("1", "Orchards", ("Mostly apples, about as", "many as in all groups"), "At the market"),
        ("2", "Vineyards", (), "To the shops of the next town"),
        ("3", "Greenhouses", (), "Abroad"),
        ("4", "Vineyards", ("Slightly more pears than", "the groups before"), "To schools and"),
        ("5", "Gardens", ("None",), "NA"),
    ]
    for (label, name, fruit, where), y in zip(groups, (690, 677, 664, 651, 629)):
        content += text(57, y, label, size=7) + text(135, y, name, size=7)
        for n, line in enumerate(fruit):
            content += text(254, y - 9.5 * n, line, size=7)
        content += text(352, y, where, size=7)
    content += text(57, 612, "NA, not available.", size=6)
    content += text(57, 543, "TABLE 3 Farms by the group that they belong to", size=7)
    columns = [
        (57, "Farms", "counted"),
        (150, "#1. Orchards", "for apples"),
        (219, "#2. Vineyards", "for wine"),
        (292, "#3. Greenhouses", "for plants"),
        (377, "#4. Vineyards", "for grapes"),
    ]
    for m, (x, head, below) in enumerate(columns):
        content += text(x, 527, head, b"F2", 9) + text(x, 517, below, b"F2", 9)
        for n, row in enumerate(("Fields in use", "Workers", "Tractors", "Barns", "Wells", "Horses")):
            words = f"{37 * (n + 2) * m + 11} (3{m}.{n}0)" if m else row
            content += text(x, 500 - 13 * n, words, size=7)
    out = doctwill.load(page(tmp_path / "groups.pdf", content, (595, 791))).content
    assert "| 2 | Vineyards |  | To the shops of the next town |" in out, out
    assert "| 3 | Greenhouses |  | Abroad |" in out, out
    assert "| Workers | 122 (31.10) | 233 (32.10) | 344 (33.10) | 455 (34.10) |" in out, out


@pytest.mark.parametrize("bar", ["|", "  |  "])
def test_a_bar_between_words_is_no_value_of_a_table(tmp_path, bar):
    """Links with a line below each look like the rows of a table. One with a bar in a cell took
    all marks from its page, and gave some lines twice."""
    rows = [
        (f"Coasts with pictures {bar} Coasts", ""),
        ("Trains at night", ""),
        ("Forests in winter", "Forests with pictures"),
        (f"Harbours with pictures {bar} Coasts", ""),
    ]
    content = text(51, 740, "Growth of the river", b"F2", 18)
    for n, (left, right) in enumerate(rows):
        x, y = 51 + 5.6 * len(left), 700 - 15 * n
        content += text(51, y, left, size=12) + b"51 %d %d 0.6 re f\n" % (y - 2, 5.4 * len(left))
        if right:
            content += text(x + 4, y, right, size=12)
            content += b"%d %d %d 0.6 re f\n" % (x + 4, y - 2, 5.4 * len(right))
    doc = doctwill.load(page(tmp_path / "links.pdf", content, (595, 842)))
    assert not [w for w in doc.warnings if "without Markdown" in w], doc.warnings
    assert doc.content.startswith("# Growth of the river\n"), doc.content
    out = " ".join(doc.content.split())
    for left, right in rows:
        assert out.count(" ".join(f"{left} {right}".split())) == 1, out


def test_a_bar_alone_in_a_column_of_times_is_a_value(tmp_path):
    """There the bus does not stop."""
    stops = ["Harbour", "Old mill", "Church", "Station", "Bridge", "School", "Lake", "Wood"]
    content = text(51, 740, "Line 7 to the wood", b"F2", 18)
    for n, stop in enumerate(stops):
        y = 700 - 14 * n
        content += text(51, y, stop, size=9)
        for k in range(4):
            time = "|" if (n, k) in {(2, 0), (5, 0), (5, 2)} else f"1{k}{n * 4:02}"
            content += text(200 + 60 * k, y, time, size=9)
    doc = doctwill.load(page(tmp_path / "times.pdf", content, (595, 842)))
    assert not [w for w in doc.warnings if "without Markdown" in w], doc.warnings
    assert r"| Church | \| | 1108 | 1208 | 1308 |" in doc.content, doc.content
    assert r"| School | \| | 1120 | \| | 1320 |" in doc.content, doc.content


def test_bars_that_part_the_columns_of_a_printout_stand_between_two_values(tmp_path):
    """The headings above such a table begin elsewhere. Two columns were taken for one."""
    lines = [
        "Rivermouth".ljust(84) + "REPORT ON THE BUDGET",
        "Town council of Rivermouth".ljust(69)
        + "STATEMENT OF THE GUARANTEES AND COUNTERGUARANTEES".ljust(95)
        + "Page 2",
        "Consolidated".ljust(77) + "BUDGET AND SOCIAL INSURANCE",
        " " * 78 + "third term 2020 \\(to December\\)",
        "-" * 172,
    ]
    labels = [
        "  Guarantees for loans within the country",
        "OF THE TOWNS \\(X\\)",
        "  Guarantees for loans abroad",
        "  Guarantees for loans of the harbour",
        "OF THE COMPANIES \\(XI\\)",
        "  Guarantees for loans of the market",
        "  Guarantees for loans of the bridge",
        "GUARANTEES THROUGH FUNDS \\(XII\\)",
    ]
    rows = [(label, [f"{n},{17 * n:02}", f"1{n},50", "0,00", f"{n},75"]) for n, label in enumerate(labels)]
    for label, values in rows:
        lines.append(
            label.ljust(85 + label.count("\\")) + "".join("|" + value.rjust(20) + " " for value in values)
        )
    content = b"".join(text(57, 520 - 10.5 * n, line, b"F4", 7) for n, line in enumerate([*lines, lines[4]]))
    out = doctwill.load(page(tmp_path / "printout.pdf", content, (841, 595))).content
    cells = [[c.strip(r" \|") for c in re.split(r"(?<!\\)\|", line)] for line in out.split("\n")]
    cells = [[c for c in row if c] for row in cells]
    for label, values in rows:
        assert [label.replace("\\", "").strip(), *values] in cells, out


def test_words_a_blank_apart_are_no_cells(tmp_path):
    """The words of short lines often stand below each other."""
    days = [
        ("Friday 16th July:", "Ezek. 13: 1 - 16", "2 Cor. 9: 6 - end"),
        ("Saturday 17th July:", "Ezek. 14: 1 - 11", "2 Cor. 10: 1 - 9"),
        ("Monday 19th July:", "Ezek. 14: 12 - end", "2 Cor. 11: 1 - 15"),
        ("Tuesday 20th July:", "Ezek. 18: 1 - 20", "2 Cor. 11: 16 - end"),
    ]
    content, y = text(51, 780, "Readings", b"F2", 18), 740
    for day in days:
        for line in day:
            content += text(51, y, line, size=12)
            y -= 14.4
        y -= 12
    out = doctwill.load(page(tmp_path / "readings.pdf", content, (595, 842))).content
    assert "|" not in out, out
    for day in days:
        assert " ".join(day) in " ".join(re.sub("[#*]", "", out).split()), out


@pytest.mark.parametrize("sign", ["\u00d7", "\u00b1"])
def test_a_sign_that_joins_two_numbers_parts_no_column(tmp_path, sign):
    """A paper sets each number and each sign of "512 × 128" as a text of its own, 0.22 em apart."""
    rows = [("Input layer", "512", "128", "1"), ("Pooling", "256", "64", "16"), ("Fold", "128", "32", "32")]
    rows += [
        ("Pooling again", "64", "16", "64"),
        ("Second fold", "64", "16", "64"),
        ("Last layer", "8", "2", "64"),
    ]
    content, y = text(72, 700, "Layers") + text(200, 700, "Output shape"), 686
    for name, *numbers in rows:
        x = 200
        for number in numbers:
            for part in (sign, number) if x > 200 else (number,):
                content += text(x, y, part)
                x += 9 * (0.556 * len(part) if part != sign else 0.584) + 0.22 * 9
        content += text(72, y, name)
        y -= 14
    for y in (710, 696, 610):
        content += b" 72 %d 210 0.6 re f" % y
    out = doctwill.load(page(tmp_path / "sizes.pdf", content, (400, 780))).content
    for name, *numbers in rows:
        assert f"| {name} | {f' {sign} '.join(numbers)} |" in out, out


@pytest.mark.parametrize(
    ("shown", "words"),
    [
        ("(blue) Tj /F3 10 Tf (Asky) Tj", "blue sky"),
        ("/F3 10 Tf (blueA) Tj /F1 10 Tf (sky) Tj", "blue sky"),
        ("(12) Tj /F3 10 Tf (A34) Tj", "12 34"),
        # Nothing stands before or behind these.
        ("/F3 10 Tf (Ablue skyA) Tj", "blue sky"),
    ],
)
def test_a_glyph_without_a_letter_at_the_end_of_a_run_parts_two_words(tmp_path, shown, words):
    """The file has no text for the glyph between them. The warning counts it."""
    content = f"BT /F1 10 Tf 72 700 Td {shown} ET".encode()
    doc = doctwill.load(page(tmp_path / "unknown.pdf", content, (595, 842)))
    assert doc.content.strip() == words
    assert any("no Unicode mapping" in w for w in doc.warnings)


@pytest.mark.parametrize(
    ("label", "line", "right"),
    [
        ("Teachers Guide", "have searched for a book like this one, but end up in harm.", 0),
        ("Hittleman", "decades. When I started, there were few of them.", 0),
        ("Hittleman", "decades. When I started, there were few of them.", 3),
    ],
)
def test_two_texts_over_each_other_are_no_word(tmp_path, label, line, right):
    """Some programs break the line too late behind bold type: both texts begin at the margin, or nearly so."""
    content = text(72, 700, "Thank you for downloading", size=12)
    content += text(230, 700, "Principles of Economics", b"F2", 16)
    content += text(72, 681, label, b"F2", 16) + text(72 + right, 681, line, size=12)
    out = doctwill.load(page(tmp_path / "over.pdf", content, (595, 842))).content
    assert f"{label}** {line}" in out or f"{label} {line}" in out, out


def test_bold_type_inside_a_word_parts_no_word(tmp_path):
    # The bold letters of this font are as wide as 0.556 of its size, and the others as 0.5.
    content = text(72, 700, "SENSIS", b"F5", 12) + text(72 + 6 * 6.672, 700, "PLUS Gourmet", b"F4", 12)
    out = doctwill.load(page(tmp_path / "bold.pdf", content, (595, 842))).content
    assert "**SENSIS**PLUS Gourmet" in out, out


def test_a_wide_blank_that_the_pen_goes_back_over_parts_no_word(tmp_path):
    """The blanks of a justified line are 40 pt wide, and the last word is shown back over one of them."""
    # "Ending: " is 81.03 wide with that blank, "Complete" 51.35, a blank of the font 3.34 and "10" 13.34.
    number = 81.03 + 51.35 + 3.34
    content = b"BT /F1 12 Tf 37 Tw 1 0 0 1 72 700 Tm (Ending: Complete ) Tj 0 Tw "
    content += b"1 0 0 1 %.2f 700 Tm (10) Tj ET " % (72 + number)
    content += text(72 + number + 13.34, 705, "th", size=8) + text(72 + number + 20.01, 700, " wall", size=12)
    out = doctwill.load(page(tmp_path / "wide.pdf", content, (595, 842))).content
    assert "10th wall" in out.replace("<sup>", "").replace("</sup>", ""), out
