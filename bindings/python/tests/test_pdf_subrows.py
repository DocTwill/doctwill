"""Records that have their own baselines but share a ruled band."""

import html
from collections import Counter

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def ruled(path, bands, *, scale=1, order="column", shift=None, groups=(), fraction=False):
    """The rules enclose bands. Lines of a band need not be records."""
    width = len(bands[0][0])
    page = canvas(path, (scale * (96 + 132 * width), scale * 820))
    page.scale(scale, scale)
    xs = [48 + 132 * j for j in range(width + 1)]
    y = 760
    text = []
    for n, band in enumerate(bands):
        left = xs[1] if n in groups else xs[0]
        page.line(left, y, xs[-1], y)
        for i, line in enumerate(band):
            for j, word in enumerate(line):
                if word:
                    offset = (shift or {}).get((n, i, j), 0)
                    text.append((j, y - 13 + offset, word, n))
            y -= 18
    page.line(xs[0], y, xs[-1], y)
    if fraction:
        for x in xs[:-1]:
            page.line(x + 44, y + 18, x + 88, y + 18)
    for x in xs:
        page.line(x, 760, x, y)
    if order == "column":
        text.sort(key=lambda p: p[0])
    elif order == "backwards":
        text.reverse()
    for j, y, word, n in text:
        page.setFont("Helvetica" if n else "Helvetica-Bold", 10)
        page.drawCentredString(xs[j] + 66, y, word)
    page.save()
    return path


HEAD = ["Havn", "Vægt", "Pris"]
PORTS = [["Ribe", "4,12", "372"], ["Aarhus", "0,51", "63"], ["Helsingør", "7,99", "80"]]


@pytest.mark.parametrize(("order", "scale"), [("column", 0.5), ("backwards", 2), ("row", 1)])
def test_each_record_keeps_its_numbers_in_either_order(tmp_path, order, scale):
    body = PORTS if order != "row" else PORTS[:2]
    path = ruled(tmp_path / "ports.pdf", [[HEAD], body], scale=scale, order=order)
    doc = doctwill.load(path, include_table_cells=True)
    assert rows(doc.content) == [HEAD, *body]
    (table,) = doc.tables
    assert table["rows"] == len(body) + 1
    assert [(cell["row"], cell["column"], cell["text"]) for cell in table["cells"]] == [
        (i, j, value) for i, row in enumerate([HEAD, *body], 1) for j, value in enumerate(row, 1)
    ]
    (item,) = doctwill.ingest(path)
    (unit,) = [u for packet in item.chunks for u in packet.units if "Aarhus" in u["excerpt"]]
    assert all(name in unit["text"] for name in HEAD)
    assert "| Aarhus | 0,51 | 63 |" in unit["excerpt"]


def test_a_merged_label_keeps_its_entire_group_and_the_next_starts_later(tmp_path):
    head = ["Bassin", "Mesure", "Nord", "Sud"]
    first = [["Aube", "Vitesse", "", ""], ["", "v", "8.12", "7.11"], ["", "Erreur", "< 2e-5", "4.2e-5"]]
    second = [["", "Débit", "3", "13"], ["", "Marge", "1", "2"]]
    last = [["Seine", "Vitesse", "9", "10"], ["", "Erreur", "1", "1.2"]]
    path = ruled(
        tmp_path / "water.pdf",
        [[head], first, second, last],
        groups=[2],
        shift={(1, 0, 0): -36, (3, 0, 0): -9},
    )
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    assert table["merges"] == [
        {"row": 2, "column": 1, "rowspan": 4, "colspan": 1},
        {"row": 6, "column": 1, "rowspan": 2, "colspan": 1},
    ]
    assert [list(map(html.unescape, row)) for row in rows(doc.content)] == [
        head,
        ["Aube", "Vitesse v", "8.12", "7.11"],
        ["Erreur", "< 2e-5", "4.2e-5"],
        ["Débit", "3", "13"],
        ["Marge", "1", "2"],
        ["Seine", "Vitesse", "9", "10"],
        ["Erreur", "1", "1.2"],
    ]
    assert Counter(cell["text"] for cell in table["cells"]) == Counter(
        html.unescape(v) for row in rows(doc.content) for v in row
    )
    (item,) = doctwill.ingest(path, chunk_size=110)
    units = [u["excerpt"] for packet in item.chunks for u in packet.units]
    assert any("| Aube | Marge | 1 | 2 |" in text for text in units)
    assert any("| Seine | Erreur | 1 | 1.2 |" in text for text in units)


@pytest.mark.parametrize(
    "body",
    [
        [["Chemin", "7", "91"], ["du nord", "", ""]],
        [["M. Petit", "Rue Voltaire", "2"], ["Bât. D", "Bordeaux", ""]],
        [["- Est", "32", "20"], ["- Ouest", "14", "12"]],
        [["Vitesses", "3 + 5", "2 + 4"], ["et écarts", "+ 9", "+ 12"]],
        [["Choix", "6 (5,", "8 (1,"], ["de méthode", "12)", "22)"]],
        [["Proportion de", "17.5%", "12.4%"], ["la population", "(345)", "(67)"]],
        [["Volume des", "27", "42"], ["déchets", "9", "12"], ["industriels", "6", "28"]],
        [["Anlage (", "3", "18"], ["West)", "4", "51"]],
        [["Villes", "32", "30"], ["Villages", "15", ""]],
    ],
)
def test_a_wrap_address_list_formula_or_interval_is_one_field(tmp_path, body):
    path = ruled(tmp_path / "notes.pdf", [[HEAD], body])
    (table,) = doctwill.load(path, include_table_cells=True).tables
    assert table["rows"] == 2
    assert table["cells"][3]["text"] == " ".join(r[0] for r in body)


def test_displaced_baselines_are_not_records(tmp_path):
    path = ruled(tmp_path / "offset.pdf", [[HEAD], PORTS], shift={(1, i, 1): 6 for i in range(3)})
    assert doctwill.load(path).tables[0]["rows"] == 2


def test_a_fraction_bar_does_not_need_to_touch_the_grid(tmp_path):
    data = [["Valeur", "2", "4"], ["Bénéfice", "23", "41"], ["Capital", "11", "9"]]
    path = ruled(tmp_path / "fraction.pdf", [[HEAD], data], fraction=True)
    assert doctwill.load(path).tables[0]["rows"] == 2


def test_a_split_must_fit_with_all_the_unsplit_rows(tmp_path):
    path = ruled(tmp_path / "limited.pdf", [[HEAD], PORTS, [PORTS[0]]])
    assert doctwill.load(path, max_cells=14).tables[0]["rows"] == 3
    assert doctwill.load(path, max_cells=15).tables[0]["rows"] == 5


@pytest.mark.parametrize(
    ("font", "label", "tail", "values"),
    [
        ("Helvetica", "Erträge aus der Auflösung von", "Rückstellungen", ["1.234", "1.100"]),
        ("STSong-Light", "归属于母公司所有者的", "净利润", ["1,234", "1,100"]),
        ("MSung-Light", "歸屬於母公司業主之", "本期淨利", ["2,050", "1,930"]),
    ],
)
def test_one_amount_column_cannot_disambiguate_a_wrapped_label(tmp_path, font, label, tail, values):
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.cidfonts import UnicodeCIDFont

    path = tmp_path / "statement.pdf"
    page = canvas(path)
    if font != "Helvetica":
        pdfmetrics.registerFont(UnicodeCIDFont(font))
    page.setFont(font, 10)
    for y in [710, 692, 660, 642]:
        page.line(48, y, 428, y)
    for x in [48, 248, 348, 428]:
        page.line(x, 710, x, 642)
    for y, row in [
        (699, ["Item", "EUR", "Note"]),
        (681, [label, values[0], ""]),
        (667, [tail, values[1], ""]),
        (649, ["Total", "9800", "5"]),
    ]:
        for x, text in zip([52, 252, 352], row, strict=True):
            page.drawString(x, y, text)
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    assert table["rows"] == 3
    parts = [c["text"] for c in table["cells"] if c["row"] == 2]
    assert parts == [label + (" " if font == "Helvetica" else "") + tail, " ".join(values)]
    assert doc.content.count(label) == doc.content.count(tail) == 1


def test_a_name_at_the_right_rule_can_continue_on_the_next_line(tmp_path):
    path = tmp_path / "wide.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for y in [712, 692, 636]:
        page.line(40, y, 490, y)
    for x in [40, 230, 355, 490]:
        page.line(x, 712, x, 636)
    # Paint each column in turn so only the baseline proof is available.
    records = [
        (698, ["Article", "Brutto", "Netto"]),
        (679, ["Posten", "845", "812"]),
        (662, ["Aufwendungen für den", "722", "631"]),
        (645, ["Betrieb", "590", "538"]),
    ]
    for y, row in records:
        page.drawRightString(225 if y == 662 else 180, y, row[0])
    for column, x in enumerate([240, 374], 1):
        for y, row in records:
            page.drawString(x, y, row[column])
    page.save()
    (table,) = doctwill.load(path, include_table_cells=True).tables
    assert table["rows"] == 2
    assert table["cells"][3]["text"] == "Posten Aufwendungen für den Betrieb"


KEEPERS = [
    ["Town", "Keeper", "Part", "Goods"],
    ["Aldby", "Ann Miller", "north", "coal and gas"],
    ["Barrow", "Ben Carter", "south", "peat"],
    ["Corley", "", "west", "wood and coal"],
    ["Denham", "Dan Baker", "east", ""],
    ["Elsdon", "Eve Turner", "north", "gas"],
    ["Formby", "Finn Mason", "west", "peat and wood"],
    ["Garton", "Gus Fisher", "south", "coal"],
]


def framed(path, records, order):
    """Upright rules, a frame and a rule below the header, but none between the rows."""
    from reportlab.lib.utils import simpleSplit

    page = canvas(path)
    xs, y, text = [48, 168, 288, 408, 540], 760, []
    page.line(xs[0], y, xs[-1], y)
    for i, record in enumerate(records):
        fields = [
            simpleSplit(field, "Helvetica", 9, right - left - 10)
            for field, left, right in zip(record, xs, xs[1:])
        ]
        for j, field in enumerate(fields):
            text += [(i, j, n, y - 13 - 11 * n, line) for n, line in enumerate(field)]
        y -= 7 + 11 * max(map(len, fields))
        if i in (0, len(records) - 1):
            page.line(xs[0], y, xs[-1], y)
    for x in xs:
        page.line(x, 760, x, y)
    text.sort(
        key={
            "column": lambda t: (t[1], t[0]),
            "field": lambda t: t[:3],
            "line": lambda t: (t[0], t[2], t[1]),
        }[order]
    )
    page.setFont("Helvetica", 9)
    for _, j, _, y, line in text:
        page.drawString(xs[j] + 5, y, line)
    page.save()
    return path


@pytest.mark.parametrize("order", ["column", "field", "line"])
def test_rows_of_words_without_rules_between_them_stay_apart(tmp_path, order):
    assert rows(doctwill.load(framed(tmp_path / "a.pdf", KEEPERS, order)).content) == KEEPERS


@pytest.mark.parametrize("order", ["column", "field"])
def test_a_field_that_wraps_stays_in_its_row(tmp_path, order):
    records = [row[:] for row in KEEPERS]
    records[1][3] = "coal, gas and some peat of the northern coast"
    records[3][1] = "Cara Smith and the two sons of her brother"
    records[6][3] = "wood of the upper yard and of the lower one, both sold in the spring of the year"
    path = framed(tmp_path / "a.pdf", records, order)
    assert rows(doctwill.load(path).content) == records


@pytest.mark.parametrize("order", ["column", "line"])
def test_the_lines_of_one_record_are_no_rows(tmp_path, order):
    head = ["Buyer", "Seller", "Carrier", "Agent"]
    parts = [
        "Ann Miller\n12 High Street\nAldby\nNorthern Coast",
        "Ben Carter\n3 Low Road\nBarrow\nSouth Shore",
    ]
    record = [*parts, "Cara Smith\n5 Mill Lane\nCorley\nWest Hills", "Dan Baker\n8 Quay\nDenham\nEast Moor"]
    if order == "line":
        record = [
            "Coal and gas for the yards of the northern coast in the winter of the year",
            "Peat and wood for the yards of the southern coast in the spring and summer",
            "Ann Miller and the two sons of her brother in the western hills",
            "Paid in full before the first day of the month and not in parts or later",
        ]
    path = framed(tmp_path / "a.pdf", [head, record], order)
    assert rows(doctwill.load(path).content) == [head, [field.replace("\n", " ") for field in record]]


@pytest.mark.parametrize("order", ["column", "backwards", "row"])
def test_complementary_dashes_do_not_join_two_measurement_rows(tmp_path, order):
    header = ["Term", "Estimate", "Paid"]
    pair = [["North", "33", "-"], ["South", "-", "24"]]
    last = ["Total", "33", "24"]
    path = ruled(tmp_path / "pairs.pdf", [[header], pair, [last]], order=order)
    doc = doctwill.load(path, include_table_cells=True)
    assert rows(doc.content) == [header, *pair, last]
    assert [table["rows"] for table in doc.tables] == [4]


@pytest.mark.parametrize(
    ("rows_first", "case"),
    [(True, "wrapped"), (False, "wrapped"), (True, "section"), (True, "same_pitch"), (True, "short")],
)
def test_a_tight_lowercase_continuation_stays_with_its_label(tmp_path, rows_first, case):
    path = tmp_path / "repairs.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    name = "Replacing the worn equipment" if case != "short" else "Cleaning"
    tail = "Work on site" if case == "section" else "in the engine room"
    data = [
        ["Purpose", "Estimate", "Paid"],
        ["Insurance", "165", "144"],
        [name, "125", "118"],
        [tail, "", ""],
        ["Dismantling", "421", "403"],
        ["Testing", "168", "154"],
        ["Shipping", "441", "403"],
    ]
    texts = []
    y = 705
    for r, row in enumerate(data):
        for c, word in enumerate(row):
            if word:
                texts.append((c, y, word))
        y -= 12 if r == 2 or case == "same_pitch" else 19
    if not rows_first:
        texts.sort(key=lambda item: item[0])
    for c, y, word in texts:
        page.drawString([64, 216, 306][c], y, word)
    page.save()
    doc = doctwill.load(path)
    if case == "wrapped":
        data[2][0] += " " + data.pop(3)[0]
        assert rows(doc.content) == data, doc.content
    else:
        assert rows(doc.content) == data, doc.content
    assert doc.content.count(tail) == 1


@pytest.mark.parametrize("column", [0, 1, 2])
def test_a_wrapped_heading_names_one_column(tmp_path, column):
    path = tmp_path / "head.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    headers = ["Department", "Cost", "Sales"]
    headers[column] = "Total value"
    xs = [72, 205, 338]
    for x, name in zip(xs, headers, strict=True):
        page.drawString(x, 712, name)
    page.drawString(xs[column], 700, "in winter")
    data = [[f"Area {i}", str(12 + i), str(128 + i)] for i in range(5)]
    for i, row in enumerate(data):
        for x, word in zip(xs, row, strict=True):
            page.drawString(x, 680 - 18 * i, word)
    page.save()
    headers[column] += " in winter"
    doc = doctwill.load(path)
    assert rows(doc.content) == [headers, *data], doc.content
    assert doc.tables[0]["headers"] == headers


def grouped_columns(path, groups, measurements, *, offset=0):
    """One band holds the column labels and all the readings, printed down each column."""
    page = canvas(path)
    step = 68
    left = 48
    page.setFont("Helvetica", 10)
    for group, title in enumerate(groups):
        x = left + 2 * step * group
        page.rect(x, 710, 2 * step, 20)
        page.drawCentredString(x + step, 717, title)
        for j, label in enumerate(("Start", "Finish")):
            col = 2 * group + j
            edge = x + j * step
            page.rect(edge, 700 - 16 * len(measurements), step, 10 + 16 * len(measurements))
            page.drawCentredString(edge + step / 2, 702, label)
            for i, row in enumerate(measurements):
                page.drawCentredString(edge + step / 2, 686 - 16 * i + (offset if col == 1 else 0), row[col])
    page.save()
    return doctwill.load(path, include_table_cells=True)


@pytest.mark.parametrize("groups", [["Delta", "Hill"], ["Ridge", "Valley", "Coast"]])
def test_merged_groups_above_stacked_measurements(tmp_path, groups):
    readings = [[str(10 * i + j) for j in range(2 * len(groups))] for i in range(1, 5)]
    doc = grouped_columns(tmp_path / "groups.pdf", groups, readings)
    assert rows(doc.content) == [groups, ["Start", "Finish"] * len(groups), *readings]
    (table,) = doc.tables
    assert table["rows"] == len(readings) + 2
    assert table["headers"] == [f"{g} / {label}" for g in groups for label in ("Start", "Finish")]
    (item,) = doctwill.ingest(tmp_path / "groups.pdf")
    units = [unit["excerpt"] for packet in item.chunks for unit in packet.units]
    assert any(f"{groups[-1]} / Finish" in u and " | ".join(readings[-1]) in u for u in units)
    assert [c["colspan"] for c in table["cells"] if c["row"] == 1] == [2] * len(groups)


@pytest.mark.parametrize("offset, last", [(6, "37"), (0, "(37)")])
def test_unaligned_or_qualified_lines_stay_in_their_cells(tmp_path, offset, last):
    readings = [["13", "14", "15", "16"], ["23", "24", "25", "26"], ["33", "34", "35", last]]
    doc = grouped_columns(tmp_path / "notes.pdf", ["Bay", "Field"], readings, offset=offset)
    assert doc.tables[0]["rows"] == 2


def test_independent_panels_keep_their_own_summary(tmp_path):
    path = tmp_path / "panels.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, title in enumerate(["Pond", "River"]):
        x = 48 + i * 160
        page.rect(x, 710, 160, 20)
        page.drawCentredString(x + 80, 717, title)
        for j, name in enumerate(["Morning", "Evening"]):
            left = x + j * 80
            page.rect(left, 630, 80, 80)
            page.drawCentredString(left + 40, 696, name)
            for n in range(3):
                page.drawCentredString(left + 40, 680 - 16 * n, str(20 * i + 2 * n + j + 1))
        page.rect(x, 610, 160, 20)
        page.drawCentredString(x + 80, 617, f"Mean = {20 * i + 3}.5")
    page.save()
    doc = doctwill.load(path, include_table_cells=True)
    assert [t["columns"] for t in doc.tables] == [2, 2]
    assert rows(doc.content)[:4] == [["Morning", "Evening"], ["1", "2"], ["3", "4"], ["5", "6"]]
    assert doc.content.index("Pond") < doc.content.index("Mean = 3.5") < doc.content.index("River")
    assert doc.content.index("River") < doc.content.index("Mean = 23.5")
    assert all(t["source"]["page"] == 1 for t in doc.tables)
