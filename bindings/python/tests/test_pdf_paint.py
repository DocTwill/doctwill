"""Pages read in the order their producer painted them, on generated PDFs."""

from __future__ import annotations

import re

import doctwill
import pytest
from test_pdf_columns import prose
from test_pdf_order import key

TABLE = [
    ["Region", "Programme", "Budget", "Status"],
    ["North coast", "Water supply", "1,200,000", "Open"],
    ["Inland", "School meals", "830,500", "Closed"],
    ["Southern", "Road repairs", "2,045,000", "Open"],
    ["Western", "Harbour works", "975,250", "Open"],
]


def canvas(path, size=(612, 792)):
    return pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=size, invariant=1)


def width(text, size=10):
    return pytest.importorskip("reportlab.pdfbase.pdfmetrics").stringWidth(text, "Helvetica", size)


def table(page, top):
    """A borderless table, painted row by row, whose fields a box reading puts on lines of their own."""
    for i, row in enumerate(TABLE):
        page.setFont("Helvetica-Bold" if i == 0 else "Helvetica", 9)
        for x, value in zip([72, 200, 330, 460], row):
            page.drawString(x, top - 16 * i, value)
    return top - 16 * len(TABLE)


def lines(page, x, y, texts, size=10, lead=13):
    page.setFont("Helvetica", size)
    for i, text in enumerate(texts):
        page.drawString(x, y - lead * i, text)
    return y - lead * len(texts)


def rows(text):
    """Table rows as lists of fields, from pipe tables and HTML tables alike."""
    found = []
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("|") and not set(line) <= set("|-: "):
            found.append([f.strip() for f in line.strip("|").split("|")])
        elif line.startswith("<tr>"):
            found.append(
                [re.sub(r"</?[a-z][^>]*>", "", f) for f in re.findall(r"<t[dh][^>]*>.*?</t[dh]>", line)]
            )
    return found


def test_titles_painted_before_all_tables_stand_above_their_own(tmp_path):
    # The last name above the third table has four lines, and its next row begins beside the last of them.
    path = tmp_path / "titles.pdf"
    page = canvas(path)
    for y, size, title in [
        (677, 12, "Grants for the harbour"),
        (514, 12, "Grants for the meadow"),
        (337, 20, "Part five"),
    ]:
        page.setFont("Helvetica-Bold", size)
        page.drawString(57, y, title)
    page.setFont("Helvetica", 9)

    def row(y, label, rights, values):
        page.drawString(60, y, label)
        for right, value in zip(rights, values, strict=True):
            page.drawRightString(right, y, value)

    harbour = [
        ["Copper", "3", "3 900", "11 350"],
        ["Timber", "1", "4 000", "8 000"],
        ["Total", "4", "7 900", "19 350"],
    ]
    meadow = [
        ["Copper", "3", "111 000", "1"],
        ["Garnet", "2", "2 200", "11 964"],
        ["Total", "5", "113 200", "11 965"],
    ]
    for top, works in [(655, harbour), (487, meadow)]:
        for n, text in enumerate(["Number", "of the lanterns", "that are lit"]):
            page.drawCentredString(252, top + 6 - 11 * n, text)
        row(top, "", [341, 429], ["2020", "2019"])
        for middle in (331, 419):
            page.drawCentredString(middle, top - 18, "Amount")
        for n, (label, *values) in enumerate(works):
            row(top - 45 - 14 * n, label, [258, 346, 434], values)
    page.drawString(114, 248, "FIELD OF WORK")
    page.drawString(304, 255, "Charges in all")
    for n, text in enumerate(["Change of", "the amounts", "in percent", "2019/2020"]):
        page.drawCentredString(484, 263 - 11 * n, text)
    row(234, "", [306, 406], ["2019", "2020"])
    for n, label in enumerate(["Lamps of the town", "Ropes of the port", "Sails of the boats"]):
        row(214 - 14 * n, label, [332, 431, 496], [f"74{n} 405", f"84{n} 954", f"+1{n}%"])
    page.save()
    text = doctwill.load(path).content
    words = ["harbour", "19 350", "meadow", "11 965", "Part five", "FIELD OF WORK", "Lamps"]
    places = [text.index(word) for word in words]
    assert places == sorted(places)


def test_a_label_that_reaches_its_value_has_a_field_of_its_own(tmp_path):
    # The longest label ends so close to its value that both could be the words of one field.
    path = tmp_path / "trades.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    trades = [["Bakers", "2", "8.7%"], ["Carpenters", "6", "26.1%"], ["Glass painters", "15", "65.2%"]]
    second = 72 + width(trades[2][0], 10) + 7
    for n, (label, count, share) in enumerate(trades):
        y = 700 - 12 * n
        page.drawString(72, y, label)
        page.drawString(second, y, count)
        page.drawString(second + 60, y, share)
    page.save()
    assert rows(doctwill.load(path).content) == trades


@pytest.mark.parametrize("dash", ["-", "\u2013"])
def test_a_dash_is_a_value_beside_the_amount_of_the_next_column(tmp_path, dash):
    # An amount that fills its column ends close behind the dash, and both are painted as one run.
    path = tmp_path / "currencies.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 8)
    amounts = [
        ["Trade receivables", "62,253", dash, "13,124,055", "16,910,469"],
        ["Cash and bank", dash, "4,100", "2,365,186", "4,071,771"],
        ["Trade payables", "1,200", "7,350", "239,644", "504,709"],
        ["Borrowings", dash, "5,900", "606,523", "5,843,427"],
        ["Net exposure", "62,253", dash, "15,249,597", "20,477,531"],
    ]
    for n, row in enumerate(amounts):
        y = 700 - 11 * n
        page.drawString(72, y, row[0])
        for right, value in zip((190, 220, 266, 320), row[1:], strict=True):
            page.drawRightString(right, y, value)
    page.save()
    assert rows(doctwill.load(path).content) == amounts


def test_borderless_table_painted_row_by_row(tmp_path):
    path = tmp_path / "budget.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 8)
    page.drawString(72, 760, "Regional Council Report 2024")
    page.drawString(300, 30, "Page 3 of 12")
    bottom = table(page, 700)
    lines(page, 72, bottom - 20, ["The table lists the four largest programmes of the year."])
    page.save()
    doc = doctwill.load(path)
    assert rows(doc.content) == TABLE
    blocks = [b.strip() for b in doc.content.split("\n\n")]
    # The line at the head of this one page shows by its size alone no running head, and stays a block of its own.
    # The page number is no content; it stays as data.
    assert "Regional Council Report 2024" in blocks
    assert "Page 3 of 12" not in doc.content
    kept = [(f["place"], f["text"]) for f in doc.metadata["page_furniture"]]
    assert kept == [("footer", "Page 3 of 12")]
    assert "The table lists the four largest programmes of the year." in blocks
    assert doc.metadata.get("reflowed_pages") == [1]


def test_a_move_of_the_pen_parts_the_words_of_a_bold_title(tmp_path):
    """Narrow type has narrow blanks: here the pen moves by 0.13 em between two words.

    With the words of the titles joined, the reading in paint order lacked words of the
    page and was dropped, and the table with it."""
    path = tmp_path / "titles.pdf"
    page = canvas(path)
    table(page, 660)
    for x, title in ((72, "Budget of the coast"), (320, "Plan for all ports")):
        page.setFont("Helvetica-Bold", 12)
        words = " -131 ".join(" 25 ".join(f"({c})" for c in word) for word in title.split())
        page._code.append(f"BT 1 0 0 1 {x} 300 Tm [{words}] TJ ET")
    column = ["and the boats leave it in the morning", "The harbour lies behind the old town wall"] * 4
    for x in (72, 320):
        lines(page, x, 280, column, lead=14)
    page.save()
    text = doctwill.load(path).content
    assert rows(text) == TABLE
    assert "Budget of the coast" in text and "Plan for all ports" in text


def covering(path, *, header_wraps=False):
    page = canvas(path)
    xs = [72, 220, 360]
    page.setFont("Helvetica-Bold", 9)
    if header_wraps:
        # The first label wraps, and the other labels stand beside its last line.
        page.drawString(xs[0], 712, "Group of")
        page.drawString(xs[0], 700, "patients")
    else:
        page.drawString(xs[0], 700, "Group")
    page.drawString(xs[1], 700, "Visits")
    page.drawString(xs[2], 700, "Share")
    page.setFont("Helvetica", 9)
    groups = [
        ("Adults", [("41", "12.5%"), ("37", "11.2%")]),
        ("Children", [("22", "6.7%"), ("19", "5.8%")]),
        ("Seniors", [("30", "9.1%"), ("28", "8.5%")]),
    ]
    y = 684
    for label, values in groups:
        # The label is painted with the first of its rows, at the middle of both.
        page.drawString(xs[0], y - 8, label)
        for i, (when, (n, share)) in enumerate(zip(["Morning", "Evening"], values)):
            page.drawString(xs[0] + 60, y - 16 * i, when)
            page.drawString(xs[1], y - 16 * i, n)
            page.drawString(xs[2], y - 16 * i, share)
        y -= 36
    page.save()


def test_centred_label_covers_its_rows(tmp_path):
    path = tmp_path / "visits.pdf"
    covering(path)
    text = doctwill.load(path).content
    assert '<td rowspan="2">Adults</td><td>Morning</td><td>41</td><td>12.5%</td>' in text
    assert "<tr><td>Evening</td><td>37</td><td>11.2%</td></tr>" in text
    assert '<td rowspan="2">Children</td><td>Morning</td><td>22</td>' in text


def test_bottom_aligned_header_covers_nothing(tmp_path):
    path = tmp_path / "header.pdf"
    covering(path, header_wraps=True)
    text = doctwill.load(path).content
    assert "<th>Visits</th><th>Share</th>" in text
    assert "<th rowspan" not in text
    assert '<td rowspan="2">Adults</td>' in text


@pytest.mark.parametrize("size", [2, 3])
def test_a_field_that_covers_rows_stands_level_with_one_of_them(tmp_path, size):
    # Word paints row by row, and in the first row of a group also what covers all of its rows: the label, one
    # value at the middle and one of two lines. The next row begins beside them.
    path = tmp_path / "trial.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    xs = [60, 140, 210, 270, 350, 410, 480]
    head = ["Feature", "Kind", "First", "p", "Second", "p", "Third"]
    for x, name in zip(xs, head, strict=True):
        page.drawString(x, 700, name)
    groups = ["Size", "Stage", "Grade", "Nodes", "Margin"]
    kinds = ["Low", "Middle", "High"][:size]

    def value(n, k, c):
        return f"{n + 1}.{k}{c}"

    y = 680
    for n, label in enumerate(groups):
        for k, kind in enumerate(kinds):
            row = {1: [kind], 2: [value(n, k, 2)], 4: [value(n, k, 4)], 6: [value(n, k, 6)]}
            if k == 0:
                row |= {0: [label], 3: [f"0.{n}1 (n=25)"], 5: [f"0.{n}7", "(n=27)"]}
            for c, lines in sorted(row.items()):
                # The middle of what covers the group is the middle of its rows.
                middle = 0 if c in (1, 2, 4, 6) else (7 * (size - 1) - 7 * (len(lines) - 1))
                for i, text in enumerate(lines):
                    page.drawString(xs[c], y - 14 * k - middle - 14 * i, text)
        y -= 14 * size + 8
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    at = {(c["row"], c["column"]): (c["text"], c.get("rowspan", 1)) for c in table["cells"] if c["text"]}
    assert [at[1, c + 1][0] for c in range(7)] == head
    for n, label in enumerate(groups):
        first = 2 + n * size
        assert at[first, 1] == (label, size)
        assert at[first, 4] == (f"0.{n}1 (n=25)", size)
        assert at[first, 6][0] == f"0.{n}7 (n=27)"
        for k, kind in enumerate(kinds):
            own = [at[first + k, c][0] for c in (2, 3, 5, 7)]
            assert own == [kind, value(n, k, 2), value(n, k, 4), value(n, k, 6)]


def test_bullets_of_columns_beside_each_other_are_no_fields(tmp_path):
    # Painted column by column: the first bullet of a column stands above the last row of the one before it.
    path = tmp_path / "help.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    columns = [
        ["Dog walking", "Kennel enrichment", "Help with training"],
        ["Kennel cleaning", "Laundry", "Play in groups"],
        ["Treadmill", "Photographs of pets", "And much more"],
    ]
    for c, items in enumerate(columns):
        for i, item in enumerate(items):
            page.drawString(72 + 160 * c, 700 - 13 * i, "\u2022")
            page.drawString(90 + 160 * c, 700 - 13 * i, item)
    page.save()
    text = doctwill.load(path).content
    listed = [line[2:] for line in text.splitlines() if line.startswith("- ")]
    assert listed == [item for items in columns for item in items]
    assert "|" not in text


def test_captions_of_pictures_at_different_heights_stay_whole(tmp_path):
    # Below each picture stands its caption, at another height than the ones beside it. The third one of
    # the second row covers no rows: the line below the first one of its right neighbour is no row.
    path = tmp_path / "pictures.pdf"
    page = canvas(path)
    page.setPageSize((792, 612))
    page.setFont("Helvetica", 7.5)
    pictures = [
        [
            (465.0, "Girls of the harbour school in uniform, 1938", "Church (a034)"),
            (
                455.2,
                "Girls (not in uniform) in front of the old",
                "cairn at the lake, near the summer school",
                "(c57-d10)",
            ),
            (449.2, "A service for the pupils who leave, 1941", "(c57-d22)"),
            (438.8, "Pupils of the hill school with a teacher and", "a guest, 1940 (c57-d12)"),
        ],
        [
            (287.2, "Pupils of the hill school on a Sunday walk", "at the lake (c57-d8)"),
            (
                280.5,
                "Pupils in Sunday clothes, with the cairn",
                "behind them, at the lake near",
                "the school (c57-d11)",
            ),
            (243.8, "Pupils of the mission school beside", "the mill (c57-d5)"),
            (280.5, "Pupils of the mission school before", "the new house (c57-d24)"),
        ],
        [
            (114.0, "The chapel of the school at the river", "(c50-d1)"),
            (126.0, "The chapel of the school from the south", "(c50-d4)"),
            (129.0, "A pupil of the house at the river with", "two friends (LH16)"),
            (73.5, "The summer camp (1068)"),
        ],
    ]
    for row in pictures:
        for c, (top, *lines) in enumerate(row):
            for i, line in enumerate(lines):
                page.drawCentredString([128, 292, 457, 622][c], top - 8.2 * i, line)
    page.save()
    text = doctwill.load(path).content
    assert "|" not in text
    assert all(" ".join(lines) in text for row in pictures for _, *lines in row)


def ruled(path, kind):
    page = canvas(path)
    page.setLineWidth(0.5)
    xs = [72, 180, 300, 420, 540]
    data = [["Item", "Count", "Price", "Total"]]
    data += [[f"Part {k}", str(10 + k), f"{k}.50", f"{(10 + k) * k}.0"] for k in range(1, 6)]
    ys = [700 - 18 * i for i in range(len(data) + 1)]
    if kind == "records":
        # Rules around the header and around the whole body only.
        for y in (ys[0], ys[1], ys[-1]):
            page.line(xs[0], y, xs[-1], y)
        for x in xs:
            page.line(x, ys[0], x, ys[-1])
    else:
        # The first column has no rules between its rows.
        for i, y in enumerate(ys):
            page.line(xs[0] if i in (0, 1, len(ys) - 1) else xs[1], y, xs[-1], y)
        for x in xs:
            page.line(x, ys[0], x, ys[-1])
    page.setFont("Helvetica", 9)
    for i, row in enumerate(data):
        for j, value in enumerate(row):
            page.drawString(xs[j] + 4, ys[i] - 13, value)
    page.save()
    return data


def test_ruled_body_with_many_records(tmp_path):
    path = tmp_path / "records.pdf"
    data = ruled(path, "records")
    assert rows(doctwill.load(path).content) == data


def test_merged_cell_painted_in_turn_is_divided(tmp_path):
    path = tmp_path / "turn.pdf"
    data = ruled(path, "turn")
    text = doctwill.load(path).content
    assert rows(text) == data
    assert "rowspan" not in text


def test_wrapped_fields_painted_field_by_field_stay_in_their_row(tmp_path):
    path = tmp_path / "wrapped.pdf"
    page = canvas(path)
    xs = [72, 200, 330, 460]
    page.setFont("Helvetica-Bold", 9)
    for x, label in zip(xs, TABLE[0]):
        page.drawString(x, 700, label)
    page.setFont("Helvetica", 9)
    fields = [
        (["North coast", "Water supply", "1,200,000", "Open"], ["district", "renewal"]),
        (["Inland", "School", "830,500", "Closed"], ["valleys", "meals"]),
        (["Southern", "Road", "2,045,000", "Open"], ["islands", "repairs"]),
    ]
    y = 682
    for first, second in fields:
        for j, (x, value) in enumerate(zip(xs, first)):
            page.drawString(x, y, value)
            if j < len(second):
                page.drawString(x, y - 11, second[j])
        y -= 30
    page.save()
    assert rows(doctwill.load(path).content) == [
        TABLE[0],
        ["North coast district", "Water supply renewal", "1,200,000", "Open"],
        ["Inland valleys", "School meals", "830,500", "Closed"],
        ["Southern islands", "Road repairs", "2,045,000", "Open"],
    ]


def test_link_over_two_lines_is_one_link(tmp_path):
    path = tmp_path / "link.pdf"
    page = canvas(path)
    bottom = table(page, 700)
    first = "The full budget of every programme is published in the annual report of the"
    lines(page, 72, bottom - 20, [first, "regional council, which also lists the members of each committee."])
    y = bottom - 20
    end = 72 + width(first)
    page.linkURL(
        "https://example.org/report", (end - width("annual report of the"), y - 2, end, y + 9), relative=0
    )
    page.linkURL(
        "https://example.org/report", (72, y - 15, 72 + width("regional council"), y - 4), relative=0
    )
    page.save()
    text = doctwill.load(path).content
    links = re.findall(r"\[([^\]]*)\]\(https://example\.org/report\)", text)
    assert len(links) == 1
    assert links[0].startswith("annual report of the regional council")
    assert "published in the [annual" in text


def test_a_link_in_a_table_stays_with_its_field(tmp_path):
    path = tmp_path / "linked.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 8)
    page.drawString(72, 760, "Regional Council Report 2024")
    bottom = table(page, 700)
    lines(page, 72, bottom - 20, ["The table lists the four largest programmes of the year."])
    page.linkURL("https://example.org/budget", (330, 682, 330 + width("1,200,000", 9), 693), relative=0)
    page.save()
    doc = doctwill.load(path)
    assert doc.metadata.get("reflowed_pages") == [1]
    # As in Word and PowerPoint, the address follows the words of the field.
    linked = [[f"[{v}](https://example.org/budget)" if v == "1,200,000" else v for v in row] for row in TABLE]
    assert rows(doc.content) == linked


def test_numbered_steps_stay_items(tmp_path):
    path = tmp_path / "steps.pdf"
    page = canvas(path)
    bottom = table(page, 700)
    lines(page, 72, bottom - 30, ["The offices follow four steps each year:"])
    steps = ["Collect the forms.", "Check the totals.", "Send the report.", "Archive the forms."]
    for i, step in enumerate(steps):
        page.drawString(72, bottom - 50 - 14 * i, f"{i + 1}.")
        page.drawString(90, bottom - 50 - 14 * i, step)
    page.save()
    blocks = [b.strip() for b in doctwill.load(path).content.split("\n\n")]
    for i, step in enumerate(steps):
        assert f"{i + 1}. {step}" in blocks


def test_prose_columns_are_read_one_after_the_other(tmp_path):
    path = tmp_path / "columns.pdf"
    page = canvas(path)
    left = [
        "The survey covered the northern",
        "districts in spring, when farms",
        "had finished their planting.",
    ]
    right = ["Prices for seed rose in the", "second quarter, and the shops", "ordered for the whole region."]
    lines(page, 72, 700, left)
    lines(page, 312, 700, right)
    table(page, 600)
    page.save()
    words = " ".join(doctwill.load(path).content.split())
    assert " ".join(left) in words
    assert " ".join(right) in words


def test_chart_gridlines_make_no_table(tmp_path):
    path = tmp_path / "chart.pdf"
    page = canvas(path)
    page.setLineWidth(0.3)
    for k in range(6):
        page.line(100, 400 + 40 * k, 500, 400 + 40 * k)
    for k in range(5):
        page.line(100 + 100 * k, 400, 100 + 100 * k, 600)
    page.setFont("Helvetica", 8)
    for k in range(6):
        page.drawString(80, 397 + 40 * k, str(20 * k))
    for k, month in enumerate(["Jan", "Apr", "Jul", "Oct", "Dec"]):
        page.drawString(94 + 100 * k, 388, month)
    page.drawString(250, 610, "Monthly rainfall in millimetres")
    page.save()
    text = doctwill.load(path).content
    assert "|" not in text and "<table>" not in text
    assert "Monthly rainfall in millimetres" in text
    assert all(month in text for month in ["Jan", "Apr", "Jul", "Oct", "Dec"])


LINES = [
    "The board reviews the annual plan in spring",
    "Members receive the draft two weeks earlier",
    "Every committee sends a written opinion first",
    "The chair collects open questions by email",
    "Minutes are published after the next meeting",
    "Reserves must cover nine months of spending",
]


def write(path, objects):
    """A PDF of the objects, numbered from 1, with its cross-reference table."""
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % at for at in offsets)
    out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
    path.write_bytes(bytes(out))
    return path


def tagged(path, order, mark=b"/Marked true"):
    """Lines painted top to bottom, each a paragraph of the structure tree, in the order given."""
    content = b"".join(
        b"/P<</MCID %d>>BDC BT /F 11 Tf 72 %d Td (%s) Tj ET EMC\n" % (n, 700 - 16 * n, line.encode())
        for n, line in enumerate(LINES)
    )
    first = 8
    return write(
        path,
        [
            b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<<%s>>>>" % mark,
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
            b"<</Length %d>>stream\n%sendstream" % (len(content), content),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
            b"<</Type/StructTreeRoot/K 7 0 R>>",
            b"<</Type/StructElem/S/Document/P 6 0 R/K[%s]>>"
            % b" ".join(b"%d 0 R" % (first + i) for i in range(len(order))),
            *(b"<</Type/StructElem/S/P/P 7 0 R/Pg 3 0 R/K %d>>" % n for n in order),
        ],
    )


def test_complete_tags_keep_their_order(tmp_path):
    order = list(reversed(range(len(LINES))))
    text = doctwill.load(tagged(tmp_path / "tagged.pdf", order)).content
    assert sorted(LINES, key=text.index) == [LINES[n] for n in order]


def tagged_fields(path, heading):
    """A table whose fields are tagged as paragraphs, and the label of its second group as `heading`."""
    # So close to each other that the page has no gutter, which would make the tags give up their order.
    columns = [60, 84, 112, 140, 168, 196, 224]
    rows = [["", "M", "SE", "", "Std. Error", "", "Std. Error"]]
    rows += [
        [f"Pier {n}", f"4.{n}669", f".{n}7888", f"-.{n}57", ".124", f"1.{n}86", ".247"] for n in range(1, 5)
    ]
    rows += [["Moles"]]
    rows += [
        [f"Mole {n}", f"3.{n}297", f".{n}2836", f"-1.{n}09", ".124", f"2.{n}15", ".247"] for n in range(1, 5)
    ]
    fields = [(60, 740, "Height of the water at the piers, with its error", "P")]
    # The names of two groups stand over their columns, each above a rule as wide as these.
    fields += [(156, 718, "Morning", "P"), (212, 718, "Evening", "P")]
    for r, row in enumerate(rows):
        for x, text in zip(columns, row, strict=False):
            if text:
                fields.append((x, 710 - 8 * r, text, heading if text == "Moles" else "P"))
    fields.append((60, 610, "The office measured it on every day of the week", "P"))
    content = b"140 716 54 0.3 re f 196 716 54 0.3 re f\n" + b"".join(
        b"/%s<</MCID %d>>BDC BT /F 6 Tf %d %d Td (%s) Tj ET EMC\n" % (tag.encode(), n, x, y, text.encode())
        for n, (x, y, text, tag) in enumerate(fields)
    )
    first = 8
    kids = b" ".join(b"%d 0 R" % (first + n) for n in range(len(fields)))
    write(
        path,
        [
            b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
            b"<</Length %d>>stream\n%sendstream" % (len(content), content),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
            b"<</Type/StructTreeRoot/K 7 0 R>>",
            b"<</Type/StructElem/S/Document/P 6 0 R/K[%s]>>" % kids,
            *(
                b"<</Type/StructElem/S/%s/P 7 0 R/Pg 3 0 R/K %d>>" % (tag.encode(), n)
                for n, (*_, tag) in enumerate(fields)
            ),
        ],
    )
    return doctwill.load(path)


def test_a_table_whose_fields_are_tagged_as_paragraphs_is_a_table(tmp_path):
    text = tagged_fields(tmp_path / "fields.pdf", "P").content
    assert '<th colspan="2">Morning</th><th colspan="2">Evening</th></tr>' in text
    assert "<td>Pier 2</td><td>4.2669</td><td>.27888</td><td>-.257</td><td>.124</td>" in text


def test_a_table_takes_no_heading_of_the_tags(tmp_path):
    text = tagged_fields(tmp_path / "heading.pdf", "H2").content
    assert "## Moles\n" in text


def test_suspect_tags_leave_the_order_to_the_page(tmp_path):
    order = list(reversed(range(len(LINES))))
    path = tagged(tmp_path / "suspect.pdf", order, mark=b"/Marked true/Suspects true")
    text = doctwill.load(path).content
    assert sorted(LINES, key=text.index) == LINES


def test_too_many_runs_keep_the_first_reading(tmp_path):
    path = tmp_path / "many.pdf"
    count = 20_100
    page = canvas(path, (612, 40 + 4 * count))
    page.setFont("Helvetica", 3)
    for i in range(count):
        page.drawString(20 + 25 * (i % 2), 20 + 4 * (count - i), f"run {i} end")
    page.save()
    doc = doctwill.load(path)
    assert "run 0 end" in doc.content and f"run {count - 1} end" in doc.content
    assert not doc.metadata.get("reflowed_pages")


def test_coordinates_out_of_range_keep_the_first_reading(tmp_path):
    path = tmp_path / "far.pdf"
    page = canvas(path)
    table(page, 700)
    page.setFont("Helvetica", 9)
    page.drawString(3e6, 300, "far away")
    page.save()
    doc = doctwill.load(path)
    assert rows(doc.content) == TABLE
    assert not doc.metadata.get("reflowed_pages")


@pytest.mark.parametrize(("size", "upper", "lower"), [(9, 16, 10), (10, 16, 10), (11, 20, 8)])
def test_a_page_whose_lower_part_is_painted_first_begins_at_its_top(tmp_path, size, upper, lower):
    wide = [line.capitalize() for line in prose(1, 30, upper, size)[0]]
    left, right = prose(2, 30, lower)
    path = tmp_path / "form.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 16)
    page.drawString(72, 756, "Disclosure of interests")
    foot = 610 - 13 * upper
    page.setFont("Helvetica-Bold", 12)
    page.drawString(72, foot, "Definitions")
    lines(page, 72, foot - 20, left, 9, 11)
    lines(page, 318, foot - 20, right, 9, 11)
    table(page, lines(page, 72, 730, wide, size) - 8)
    page.save()
    text = key(doctwill.load(path).content)
    parts = ["Disclosure of interests", *wide, "North coast", "Definitions", *left, *right]
    places = [text.find(key(part)) for part in parts]
    assert places[0] >= 0 and places == sorted(places), text


@pytest.mark.parametrize(("size", "count", "wide"), [(9, 13, 0), (9, 13, 6), (10, 10, 6)])
def test_columns_with_a_picture_at_one_height_stay_whole(tmp_path, size, count, wide):
    left, right = prose(2, 30, 2 * count, size)
    above = [line.capitalize() for line in prose(1, 30, 6, size)[0]][:wide]
    path = tmp_path / "manual.pdf"
    page = canvas(path)
    # The number of the page is painted first, the title under each of two pictures after all text.
    lines(page, 72, 30, ["118"], 9)
    page.setFont("Helvetica-Bold", 16)
    page.drawString(72, 750, "The river report of the year")
    top = lines(page, 72, 730, above, size, size + 3) - 6 if above else 730
    feet = [top - (size + 2) * count - down for down in (70, 77)]
    for x, column, foot in zip((72, 312), (left, right), feet):
        lines(page, x, top, column[:count], size, size + 2)
        lines(page, x, foot - 18, column[count:], size, size + 2)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(72, feet[0], "Work on the harbour")
    page.drawString(312, feet[1], "Plans of the council")
    page.save()
    text = key(doctwill.load(path).content)
    parts = ["The river report of the year", *above, *left[:count], "Work on the harbour", *left[count:]]
    parts += [*right[:count], "Plans of the council", *right[count:]]
    places = [text.find(key(part)) for part in parts]
    assert places[0] >= 0 and places == sorted(places), text
