"""Forms whose labels are painted before their values, on a page that has a ruled table too."""

import doctwill
import pytest
from test_pdf_order import key, page, t
from test_pdf_paint import canvas

VALUES = [
    ("Topic:", "Care of the boats in winter"),
    ("Number:", "P 3375"),
    ("Contact:", "mary.stone@harbour.example"),
    ("Telephone:", "020 7382 9026"),
]
WORK = [
    "The harbour looks at the wood of each boat before the first ice",
    "and writes down what the owner has to mend until spring. A boat",
    "that leaks stays in its shed for the summer.",
]


def form(path, step, labels, values):
    """The labels from the top, then the values, then a table with lines."""
    page = canvas(path)
    for x, font, texts in ((72, "Helvetica-Bold", labels), (150, "Helvetica", values)):
        page.setFont(font, 9)
        for text, y in texts:
            page.drawString(x, y, text)
    page.setFont("Helvetica", 9)
    for n in range(4):
        page.line(72, 250 - 18 * n, 400, 250 - 18 * n)
    for x in (72, 200, 400):
        page.line(x, 250, x, 196)
    cells = (("Port", "Depth"), ("Lakeside", "4 metres"), ("Northport", "7 metres"))
    for n, row in enumerate(cells):
        for x, text in zip((76, 204), row, strict=True):
            page.drawString(x, 238 - 18 * n, text)
    page.save()
    return doctwill.load(path).content.replace("**", "")


def panels(tmp_path, forms, draw, gap, shift):
    """Two forms with the same label positions but a different pitch from line to line."""
    painted = []
    for i, rows in enumerate(forms):
        x, y = 48 + i * 274, 81 + (7 * i if draw == "rows" else 0)
        lines = []
        for label, values in rows:
            name = t(x, y, label, 10, b"F2")
            value = b"".join(t(x + gap, y + shift + j * 12, line, 10) for j, line in enumerate(values))
            lines.append((name, value))
            y += 13 + 12 * (len(values) - 1)
        painted.append(lines)
    if draw == "rows":
        data = b"".join(a + b for row in zip(*painted, strict=True) for a, b in row)
    else:
        data = b"".join(pair[k] for k in range(2) for form in painted for pair in form)
    return doctwill.load(page(tmp_path / "forms.pdf", data))


@pytest.mark.parametrize("draw", ["rows", "columns"])
@pytest.mark.parametrize("gap", [82, 123])
@pytest.mark.parametrize("shift", [0, 3, 5])
def test_every_label_keeps_all_lines_of_its_own_form(tmp_path, draw, gap, shift):
    forms = [
        [
            ("Address:", ["42 Cherry Street", "Oakfield"]),
            ("Hours:", ["Monday to Friday", "9 am until noon"]),
            ("Telephone:", ["555 0110"]),
            ("Contact:", ["Martha Lane", "Operations unit"]),
        ],
        [
            ("Office:", ["South Annex", "Sutton"]),
            ("Received:", ["14 December", "11 am"]),
            ("Serial:", ["BS 4422"]),
            ("Manager:", ["Jack Page", "Service team"]),
        ],
    ]
    doc = panels(tmp_path, forms, draw, gap, shift)
    for form in forms:
        for name, lines in form:
            assert key(doc.content).count(key(" ".join([name, *lines]))) == 1
    assert [(table["rows"], table["columns"]) for table in doc.tables] == [(4, 2), (4, 2)]


def commands():
    return [
        [
            ("Build", ["Compile all source", "and run checks."]),
            ("Send", ["Transfer the files."]),
            ("Verify", ["Review the contents", "of the new copy."]),
            ("Release", ["Publish the bundle."]),
        ],
        [
            ("Find", ["Look for an item", "in the local list."]),
            ("Edit", ["Open the editor."]),
            ("Store", ["Save changes", "to the local list."]),
            ("Clear", ["Delete all items."]),
        ],
    ]


@pytest.mark.parametrize("draw", ["rows", "columns"])
@pytest.mark.parametrize("gap", [82, 123])
@pytest.mark.parametrize("shift", [0, 3, 5])
@pytest.mark.parametrize("lowercase", [False, True])
def test_a_column_of_commands_keeps_each_explanation_with_its_name(tmp_path, draw, gap, shift, lowercase):
    forms = commands()
    if lowercase:
        forms = [[(name.lower() + "-all", lines) for name, lines in form] for form in forms]
    doc = panels(tmp_path, forms, draw, gap, shift)
    for form in forms:
        for name, lines in form:
            assert key(doc.content).count(key(" ".join([name, *lines]))) == 1
            assert doc.content.count(name) == 1


@pytest.mark.parametrize(("draw", "columns"), [("rows", [4]), ("columns", [])])
def test_an_intact_command_list_keeps_its_original_structure(tmp_path, draw, columns):
    doc = panels(tmp_path, commands(), draw, 82, 0)
    assert [table["columns"] for table in doc.tables] == columns
    if not columns:
        assert "**Build**" in doc.content


@pytest.mark.parametrize("names_first", [False, True])
@pytest.mark.parametrize("shift", [0, 3])
@pytest.mark.parametrize("heading", ["Payment ledger", "Quarterly costs by department"])
def test_two_columns_of_payments_keep_each_amount_with_its_name(tmp_path, names_first, shift, heading):
    offices = [
        [("Clerk", "216.00"), ("Fees", "53.00"), ("Garden", "61.20")],
        [("Taxes", "64.00"), ("Supplies", "21.00"), ("Heating", "43.20")],
    ]
    names = []
    values = []
    for i, office in enumerate(offices):
        for j, (name, payment) in enumerate(office):
            x, top = 50 + 270 * i, 140 + 13 * j
            names.append(t(x, top, name, 10))
            values.append(t(x + 90, top + shift, payment, 10))
    head = t(50, 74, heading, 16, b"F2")
    parts = names + values if names_first else values + names
    doc = doctwill.load(page(tmp_path / "payments.pdf", head + b"".join(parts)))
    for office in offices:
        for name, value in office:
            assert key(doc.content).count(key(name + value)) == 1
    assert key(doc.content).startswith(key(heading))


def test_two_columns_of_titles_are_not_commands(tmp_path):
    columns = [
        [("North", ["River valley", "Hill country"]), ("West", ["New city"]), ("South", ["Old town"])],
        [("Sail", ["Yard boats", "Town marina"]), ("Walk", ["Quiet spots"]), ("Meet", ["Main hall"])],
    ]
    doc = panels(tmp_path, columns, "columns", 112, 0)
    assert all(table["columns"] != 2 for table in doc.tables)
    assert all(name in doc.content for column in columns for name, _ in column)


@pytest.mark.parametrize("step", [13, 18])
def test_a_mail_address_is_a_value_like_the_others(tmp_path, step):
    """It begins in small letters, but no sentence goes on with it."""
    labels, values = [[(row[i], 640 - step * n) for n, row in enumerate(VALUES)] for i in (0, 1)]
    lines = form(tmp_path / "form.pdf", step, labels, values).splitlines()
    for name, value in VALUES:
        assert any(name in line and value.split("@")[0] in line for line in lines), lines


@pytest.mark.parametrize("step", [13, 18])
def test_a_label_of_two_lines_has_its_value_beside_it(tmp_path, step):
    labels, values = [[(row[i], 640 - step * n) for n, row in enumerate(VALUES)] for i in (0, 1)]
    y = 640 - step * 4
    labels += [("Focus of the", y), ("work:", y - 11)]
    values += [(line, y - 11 * n) for n, line in enumerate(WORK)]
    text = form(tmp_path / "form.pdf", step, labels, values)
    lines = text.splitlines()
    for name, value in VALUES:
        assert any(name in line and value.split("@")[0] in line for line in lines), text
    assert any("Focus of the work:" in line and WORK[0] in line for line in lines), text
