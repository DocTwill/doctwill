"""The words over tables follow the columns they name."""

import doctwill
import pytest
from test_pdf_grow import dotted
from test_pdf_intro_order import mixed
from test_pdf_paint import canvas, rows
from test_pdf_painted_columns import by_column, page, t


def led(path, *, gap=16, order="head", bold=False):
    p = canvas(path)
    labels = ["Service", "Cost", "Tax", "Due"]
    prices = []

    def header():
        p.setFont("Helvetica-Bold" if bold else "Helvetica", 10)
        for x, v in zip([72, 322, 356, 389], labels, strict=True):
            p.drawString(x, 700 + gap, v)

    if order == "head":
        header()
    p.setFont("Helvetica", 10)
    for i, name in enumerate(["Initial fee", "Bookings", "Street permits", "Membership", "Final fee"]):
        amounts = [f"${42 + i}.45", f"${23 + i}.20", f"${10 + i}.45"]
        prices.append([name, *amounts])
        p.drawString(72, 700 - 16 * i, " ".join([dotted(name, 320), *amounts]))
    if order != "head":
        header()
    p.save()
    return doctwill.load(path), [labels, *prices]


def twins(path, early, large, stop):
    left = [
        ("Chestnut", "16", "21"),
        ("Oak", "290", "371"),
        ("Walnut", "35", "24"),
        ("Teak", "169", "178"),
        ("Maple", "41", "32"),
        ("Poplar", "21", "15"),
    ]
    right = [
        ("Azure", "27", "13"),
        ("Gold", "332", "284"),
        ("White", "91", "341"),
        ("Silver", "16", "18"),
        ("Green", "62", "79"),
        ("Coral", "8", "4"),
    ]
    labels = [("Wood", "2022", "2023"), ("Finish", "2022", "2023")]
    header = b"".join(
        t(x, 92, word, 9, b"F2")
        for x, word in zip([42, 233, 272, 322, 497, 550], labels[0] + labels[1], strict=True)
    )
    captions = [f"Table 1{stop} Sales by region", f"Table 2{stop} Costs by period"]
    titles = b"".join(
        t(x, 72, title, 12 if large else 9, b"F2" if large else b"F1")
        for x, title in zip([42, 322], captions, strict=True)
    )
    data = header + by_column(left, [42, 252, 291], 113, 16) + by_column(right, [322, 517, 570], 117, 19)
    stream = titles + data if early else data + titles
    return doctwill.load(page(path, stream)), captions


@pytest.mark.parametrize("gap", [13, 18, 26])
@pytest.mark.parametrize("bold", [False, True])
@pytest.mark.parametrize("order", ["head", "last"])
def test_names_over_leaders_tie_to_the_amounts(tmp_path, gap, bold, order):
    doc, expected = led(tmp_path / "charges.pdf", gap=gap, bold=bold, order=order)
    assert rows(doc.content) == expected, doc.content
    assert doc.content.count("Service") == 1


@pytest.mark.parametrize("early", [True, False])
@pytest.mark.parametrize("large", [True, False])
@pytest.mark.parametrize("stop", [".", ":"])
def test_each_caption_stands_before_its_own_table(tmp_path, early, large, stop):
    doc, names = twins(tmp_path / "two.pdf", early, large, stop)
    order = [doc.content.index(text) for text in [names[0], "Wood", names[1], "Finish"]]
    assert order == sorted(order), doc.content
    assert len(doc.tables) == 2
    assert all(doc.content.count(label) == 1 for label in names)


def test_a_numbered_caption_is_an_anchor_above_the_table(tmp_path):
    doc = mixed(tmp_path / "last.pdf", "tabpclr", headline=False)
    assert doc.content.index("Table 2. Project expenses") < doc.content.index("Reserved"), doc.content[:525]
    assert doc.content.index("Operational review") < doc.content.index("Table 2. Project expenses")
    assert len(rows(doc.content)) == 7


def test_a_sentence_below_the_table_is_not_a_caption(tmp_path):
    path = tmp_path / "after.pdf"
    p = canvas(path)
    p.setFont("Helvetica", 10)
    data = [
        ["Store", "Week", "Sales"],
        ["North", "1", "39"],
        ["South", "2", "55"],
        ["East", "3", "42"],
        ["West", "4", "67"],
    ]
    for i, row in enumerate(data):
        for x, word in zip([72, 222, 397], row, strict=True):
            p.drawString(x, 715 - 16 * i, word)
    p.drawString(72, 631, "Table 2 describes the following quarter.")
    p.save()
    text = doctwill.load(path).content
    assert text.index("West") < text.index("Table 2 describes")


def strip(path, *, late, size, gap, short=False):
    p = canvas(path)
    table = [["Category", "Opening", "Entries", "Closing"]] + [
        [k, str(i * 12 + 15), str(i + 127), str(i * 19 + 55)]
        for i, k in enumerate(["Storage", "Navigation", "Maintenance", "Archives", "Cataloguing", "Finance"])
    ]
    p.setFillColorRGB(0.65, 0.75, 0.90)
    p.rect(200 if short else 55, 684, 200 if short else 490, gap + 19, fill=1, stroke=0)
    p.setFillColorRGB(0, 0, 0)
    caption = "Current annual figures"

    def name():
        p.setFont("Helvetica-Bold", size)
        p.drawCentredString(300, 690 + gap, caption)

    if not late:
        name()
    for i, row in enumerate(table):
        p.setFont("Helvetica-Bold" if i == 0 else "Helvetica", 10)
        for x, v in zip([60, 216, 350, 486], row, strict=True):
            p.drawString(x, 690 - i * 15, v)
    if late:
        name()
    p.save()
    return doctwill.load(path), table, caption


@pytest.mark.parametrize("late", [True, False])
@pytest.mark.parametrize("size", [10, 14])
@pytest.mark.parametrize("gap", [13, 18])
def test_a_centered_title_on_the_same_colored_strip_as_the_columns_stays_outside(tmp_path, late, size, gap):
    doc, table, caption = strip(tmp_path / "strip.pdf", late=late, size=size, gap=gap)
    assert doc.content.count(caption) == 1, doc.content
    assert doc.content.index(caption) < doc.content.index("Category")
    assert rows(doc.content.replace("**", "")) == table
    if doc.tables:
        assert doc.tables[0]["headers"] == table[0]


def test_a_strip_over_just_two_columns_can_name_a_group(tmp_path):
    doc, table, caption = strip(tmp_path / "group.pdf", late=False, size=14, gap=15, short=True)
    first, *rest = rows(doc.content.replace("**", ""))
    assert " ".join(filter(None, first)) == caption
    assert rest == table


@pytest.mark.parametrize("first", [True, False])
@pytest.mark.parametrize(
    "labels", [["Mo", "Tu", "We", "Th", "Fr"], ["Red", "Tan", "Ink", "Day", "Sun"], ["Far", "Near", "Both"]]
)
@pytest.mark.parametrize("groups", [2, 3])
def test_group_names_remain_above_a_row_of_repeated_column_names(tmp_path, first, labels, groups):
    from test_pdf_order import grid
    from test_pdf_order import page as sheet

    width = len(labels)
    titles = ["First", "Second", "Third"][:groups]
    values = [[str(100 * i + j + 1) for j in range(width * groups)] for i in range(4)]
    data = []
    for row in values:
        divided = []
        for i, cell in enumerate(row):
            if i and i % width == 0:
                divided.append("")
            divided.append(cell)
        data.append(divided)
    drawn = grid(44, 136, ([30] * width + [12]) * (groups - 1) + [30] * width, data, 18)
    top = b""
    for i, title in enumerate(titles):
        x = 44 + (30 * width + 12) * i
        top += grid(x, 100, [30 * width], [[title]], 18) + grid(x, 118, [30] * width, [labels], 18)
    result = doctwill.load(sheet(tmp_path / "groups.pdf", top + drawn if first else drawn + top))
    actual = rows(result.content)
    assert actual[-5:] == [labels * groups, *values], result.content
    assert all(
        result.content.count(t) == 1 and result.content.index(t) < result.content.index(labels[0])
        for t in titles
    )
    assert result.tables[0]["header_rows"] == [1, 2]
    assert actual[0] == titles
    assert result.tables[0]["headers"] == [f"{title} / {label}" for title in titles for label in labels]


def test_different_wrapped_names_do_not_create_a_row_of_group_labels(tmp_path):
    from test_pdf_order import grid
    from test_pdf_order import page as sheet

    top = b""
    for i, (name, labels) in enumerate(
        [("West", ["Tons", "Hill", "Air"]), ("East", ["Rate", "Run", "Road"])]
    ):
        x = 44 + 122 * i
        top += grid(x, 100, [110], [[name]], 18) + grid(x, 118, [36] * 3, [labels], 18)
    body = [[str(i + j + 1) for j in range(6)] for i in range(4)]
    result = doctwill.load(
        sheet(tmp_path / "wrapped.pdf", top + grid(44, 136, [36, 36, 50, 36, 36, 36], body, 18))
    )
    assert rows(result.content)[0] == ["West Tons", "Hill", "Air", "East Rate", "Run", "Road"]
    assert rows(result.content)[1:] == body
