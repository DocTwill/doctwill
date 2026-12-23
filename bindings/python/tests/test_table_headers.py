"""Which rows of a table name its columns: titles above them, several rows, and tables without."""

import time

import doctwill
import pytest

ITEM = "The chair opened the meeting. The notes of the last one were agreed, with two changes."


def read(tmp_path, rows):
    """The names and their rows in a CSV file. Each row is a string with `|` between its cells."""
    path = tmp_path / "t.csv"
    width = max(row.count("|") for row in rows)
    lines = [",".join(f'"{cell}"' for cell in row.split("|")) for row in rows]
    fill = [line + "," * (width - row.count("|")) for line, row in zip(lines, rows, strict=True)]
    path.write_text("\n".join(fill) + "\n", encoding="utf-8")
    (table,) = doctwill.load(path).tables
    return table["headers"], table["header_rows"]


@pytest.mark.parametrize(
    ("rows", "names", "header"),
    [
        (
            ["Sales by region", "Figures in thousands", "Region|Net|Gross", "North|5|6", "South|7|8"],
            ["Region", "Net", "Gross"],
            [3],
        ),
        # Groups of columns, whose names come again under each.
        (
            ["|2023||2024", "Region|Net|Gross|Net|Gross", "North|5|6|7|8", "South|9|10|11|12"],
            ["Region", "2023 / Net", "2023 / Gross", "2024 / Net", "2024 / Gross"],
            [1, 2],
        ),
        # Units in a row of their own, also after a blank one.
        (["Item|Weight|Price", "|kg|€", "Nut|5|6"], ["Item", "Weight / kg", "Price / €"], [1, 2]),
        (
            ["Item|Weight|Price", "||", "|kg|€", "Nut|5|6"],
            ["Item", "Weight / kg", "Price / €"],
            [1, 3],
        ),
        # Codes at the left whose own name is missing.
        (
            ["||Oil|Gas|Coal", "||t|m³|t", "A|7|5|6|8", "B|8|7|8|9"],
            ["", "", "Oil / t", "Gas / m³", "Coal / t"],
            [1, 2],
        ),
        # Names that take two lines, and names for people and for machines.
        (
            ["DATA|% of all|% of all", "Age|Men|Women", "Under 5|1.3%|1.2%", "5 to 9|3.4%|3.3%"],
            ["DATA / Age", "% of all / Men", "% of all / Women"],
            [1, 2],
        ),
        (
            ["ID|NAME|BEDS|STAFF", "c01|c02|c03|c04", "a1|North|12|40", "a2|South|15|38"],
            ["ID / c01", "NAME / c02", "BEDS / c03", "STAFF / c04"],
            [1, 2],
        ),
        # The first columns have their names one row below the others.
        (
            ["||Cash|Forward", "Year|Week", "1998|1|9.4|8.9", "1998|2|9.1|8.8"],
            ["Year", "Week", "Cash", "Forward"],
            [1, 2],
        ),
        # Years and hours are names above numbers.
        (["Country|2019|2020", "Chad|5|6", "Peru|7|8"], ["Country", "2019", "2020"], [1]),
        (
            ["Day|0|1|2|3|4|5", "Mon|12|9|8|7|7|9", "Tue|11|9|7|8|6|9"],
            ["Day", "0", "1", "2", "3", "4", "5"],
            [1],
        ),
        # Numbers as a person writes them, and places without one.
        (
            ["Fund|Value|Change", "A|NT$ 1,200|(3.5) %", "B|US$ 1 300|-", "C|€5.00|-2 %"],
            ["Fund", "Value", "Change"],
            [1],
        ),
        # Letters in the place of numbers that do not apply or are secret.
        (
            ["Site|2023||2024", "|Full|Part|Full|Part", "Ulm|5|6|7|8", "Jena|X|7|[c]|X", "Hof|8|X|7|X"]
            + ["Celle|X|[c]|X|6"],
            ["Site", "2023 / Full", "2023 / Part", "2024 / Full", "2024 / Part"],
            [1, 2],
        ),
        # Sums above the names, codes, and the numbers of the columns.
        (
            ["|18|21|37", "Site|Rent|Wages|Power", "Ulm|5|6|12", "Jena|6|7|12", "Hof|7|8|13"],
            ["Site", "Rent", "Wages", "Power"],
            [2],
        ),
        (
            ["||296|62|239", "Code|Field|North|South|West", "2|Care|0|12|1", "3|Eyes|5|7|2", "4|Ears|1|0|6"],
            ["Code", "Field", "North", "South", "West"],
            [2],
        ),
        (
            ["1|2|3|4", "Site|Rent|Wages|Power", "Ulm|5|6|12", "Jena|6|7|12", "Hof|7|8|13"],
            ["Site", "Rent", "Wages", "Power"],
            [2],
        ),
        (
            [
                "Total|11|22|9|6",
                "|Costs||Staff|",
                "Site|Rent|Wages|Men|Women",
                "Ulm|5|10|4|2",
                "Jena|6|12|5|4",
            ],
            ["Site", "Costs / Rent", "Wages", "Staff / Men", "Women"],
            [2, 3],
        ),
    ],
)
def test_the_rows_that_name_the_columns(tmp_path, rows, names, header):
    assert read(tmp_path, rows) == (names, header)


def test_names_after_a_long_list_of_properties(tmp_path):
    properties = [f"Property {n}|{n * 37 % 50}.5" for n in range(38)]
    rows = ["Tide station", *properties, "Date|Time|Kind|Reading"]
    rows += [f"0{n}/01/2026|05:1{n}|-1|1.2{n}" for n in range(1, 9)]
    assert read(tmp_path, rows) == (["Date", "Time", "Kind", "Reading"], [40])


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        # A label and its value in each row: the first row stands in for the names.
        (["Principal|100000", "Rate|0.05", "Term|15"], []),
        # The same with a colon, where the first value is a text.
        (["Company:|ACME", "Principal:|100000", "Rate:|0.05"], []),
        (["First digit:|the region", "Second digit:|the kind of road"], []),
        (["Item:|Colour:", "Pump|red", "Valve|blue"], [1]),
        (["Key|Meaning", "Note 1:|Prices of today", "Note 2:|Prices of 2020"], [1]),
        # A form before and after somebody fills it in, also with a gap between a label and its value.
        (["Name:|Town:", "Phone:|Mail:", "Employer:|Since:"], []),
        (["Name:|Ann|Town:|Oslo", "Phone:||Mail:|", "Employer:|ACME|Since:|2019"], []),
        (["Name:||Ann", "Town:||Oslo", "Employer:||ACME"], []),
        # The colon of a time is none of a label.
        (["Line|8:30|9:30", "A|8:31 from 2|9:31 from 4", "B|8:40 from 1|9:40 from 3"], [1]),
        # Rows of words, and rows of numbers that go up by chance.
        (["Name|City", "Ann|Oslo", "Ben|Rome"], [1]),
        (["Kind|a|b|c", "x|1|2|3", "y|1|2|3", "z|1|2|4"], [1]),
        # The label of a section, and a row without figures.
        (["Item|2023|2024", "Income", "Sales|5|6", "Rent|7|8"], [1]),
        (["City|Men|Women", "Oslo|n/a|n/a", "Rome|5|6", "Bonn|7|8"], [1]),
        # Words in place of figures in a table without names.
        (["Oslo|5|6|7", "Rome|n/a|n/a|closed", "Bonn|7|8|9", "Bern|8|9|9"], []),
        (["Oslo|5|6|7", "Rome|c|x|z", "Bonn|7|8|9", "Bern|8|9|9"], []),
        (["Oslo|5|6", "Rome|closed|sold", "Bonn|7|8", "Bern|8|9"], []),
        # Cells that list several amounts.
        (["Care|100|60|40", "Parts|79.00 21.00|50.00 10.00|30.00 9.00", "Food|20|12|8", "Rent|9|5|4"], []),
        # What a form explains below its values.
        (["3.|1060|6030|0620", "|(code)|(type)|(kind)", "4.|5|6|7", "5.|8|9|3"], []),
        (["Table|Description", "Notes|About the tables", "1|Births", "2|Deaths"], [1]),
        # The unit and the date of a report stand above the names, and are none.
        (["Unit: t||Date: 2024-05-01", "Crop|North|South", "Rye|5|6", "Oat|7|8"], [2]),
        (["|Date:|2024-05-01", "Crop|North|South", "Rye|5|6", "Oat|7|8"], [2]),
        # A text that comes again in its column is a value: a colon or a box to tick, the same unit in each row.
        (["Alloy|:|steel", "Finish|:|zinc", "Origin|:|Wales"], []),
        (["☐|Air", "☐|Water", "☐|Soil", "☐|Noise"], []),
        (["Fish|mg/kg", "Nuts|mg/kg", "Milk|mg/l", "Eggs|mg/kg"], []),
        (["Alder|open|north", "Birch|open|south", "Cedar|shut|south", "Elder|open|west"], []),
        # The names stay where the first row below them was taken for one more.
        (["Group|Name|Maker", "0 to 1|Fox|Acme", "1|Owl|Acme", "2|Elk|Acme", "3|Bee|Dune"], [1]),
        # Names that come again as a whole, or for a part of the rows, and one that is a value here and there.
        (["Site|State", "Alder|open", "Site|State", "Birch|shut", "Site|State", "Cedar|open"], [1]),
        (
            ["|North|South", *(f"{n}|Alder {n}|Birch {n}" for n in range(8)), "|North|West", "|North|East"],
            [1],
        ),
        # The rows below have more of the look of values than one name has.
        (["Part|Price|Size|Needed", "Nut|5|7|Needed", "Pin|6|8|Needed", "Cap|7|9|No"], [1]),
        # The same text with another number is a value of the same column too.
        (["Room 1|Ash|Room 2|Elm", "Room 3|Oak|Room 4|Fir", "Room 5|Yew|Room 16|Box"], []),
        (["Slab|from 3 July", "Pipe|from 27 July", "Rod|", "Bar|from 1 July"], []),
        (["Valve|State", "Valve 1|open", "Valve 2|shut", "Valve 3|spare"], [1]),
        # Columns that hold nothing say so in every row. They speak once.
        (["No.|Case|Town|NA|NA|NA", *(f"{n}|{40 - n}|Alder|NA|NA|NA" for n in range(1, 6))], [1]),
        # Minutes and a glossary: the first row says as much as the others.
        ([f"{n}.|{ITEM}" for n in (1, 2, 3)], []),
        ([f"{name}|{ITEM}" for name in ("Delegation", "Purpose", "Membership")], []),
        (
            [
                "報告事項|主席宣布開會並確認上次會議紀錄,全體委員均無異議通過。",
                "討論事項|本案經討論後照案通過,並請秘書處於下次會議提出報告。",
            ],
            [],
        ),
        # Names above such rows, also a long one, and one that only this row has
        (["Topic|Remark", f"1.|{ITEM}", f"2.|{ITEM}"], [1]),
        ([f"No.|Topic|What was said. {ITEM}", f"1.|Opening|{ITEM}", f"2.|Closing|{ITEM}"], [1]),
        ([f"Part|Cost of the year. {ITEM}", "Pump|5", "Valve|6"], [1]),
        (
            [
                "Aim|3. What we do to reach it and how the progress is measured over the next period",
                f"Speed|{ITEM}",
                f"Reach|{ITEM}",
            ],
            [1],
        ),
    ],
)
def test_rows_that_are_no_header(tmp_path, rows, header):
    names, found = read(tmp_path, rows)
    assert found == header
    assert "|".join(filter(None, names)) == "|".join(filter(None, rows[(header or [1])[0] - 1].split("|")))


WORDS = [
    "harbour",
    "orchard",
    "lantern",
    "ladder",
    "kettle",
    "meadow",
    "canyon",
    "ribbon",
    "saddle",
    "falcon",
    "garnet",
    "island",
    "juniper",
    "marble",
]
ASKED = [f"Is the {a} of the {b} dry" for a in WORDS[:6] for b in WORDS[6:11]]


@pytest.mark.parametrize(
    "rows",
    [
        # A link or a button says the same in every row, and so does the name of its column.
        ["Area|Question|State|More info"]
        + [
            f"{('Net', 'Disk', 'Door')[n % 3]}|{asked}?|{'open' if n % 4 else 'shut'}|More info"
            for n, asked in enumerate(ASKED)
        ],
        ["No.|Name of the seller|Company|Edit|Delete"]
        + [
            f"{n + 100}|{a.title()} {n}|The {asked[7:]} company|Edit|Delete"
            for n, (a, asked) in enumerate(zip(WORDS * 3, ASKED))
        ],
        ["Rule|2012|2013|2014|Source"]
        + [
            f"{asked}|{'Yes' if n % 2 else 'No'}|{'Yes' if n % 3 else 'No'}|Yes|Source"
            for n, asked in enumerate(ASKED)
        ],
        # One of the two values of a column is its name too.
        ["Task|Owner|Done"]
        + [
            f"{asked}|{('Ann', 'Bob', 'Cem')[n % 3]}|{'Done' if n % 2 else 'Open'}"
            for n, asked in enumerate(ASKED)
        ],
    ],
)
def test_a_column_that_says_its_name_in_its_rows_leaves_the_names_alone(tmp_path, rows):
    assert read(tmp_path, rows) == (rows[0].split("|"), [1])


def test_a_first_row_that_comes_again_as_all_others_do_is_no_row_of_names(tmp_path):
    people = [f"{name.title()} one|Town {place}|Choir" for name, place in zip(WORDS, WORDS[3:8])]
    assert read(tmp_path, people * 8)[1] == []
    # The names stand on each page of a report, and only they come again.
    names, place = "Area|State|Owner|More info", lambda n: ("Net", "Disk", "Door", "Lamp")[n % 4]
    states, owners = ("open", "shut", "late"), ("Ann", "Bertil", "Cem", "Dora", "Emilie")
    rows = [f"{place(n)}|{states[n % 3]}|{owners[n % 5]}|More info" for n in range(40)]
    pages = [line for n in range(0, 40, 10) for line in (names, *rows[n : n + 10])]
    assert read(tmp_path, pages)[1] == [1]


@pytest.mark.parametrize(
    "rows",
    [
        # No text of the first row differs from those below it.
        [f"{asked}|{WORDS[n % 9]}|dry" for n, asked in enumerate(ASKED)],
        # The shortest text of a column is still one of its values: one such column is no row of names.
        ["Alt F4|Exit", *(f"Alt F{n + 5}|{asked}" for n, asked in enumerate(ASKED))],
        # A short table has too few rows to tell.
        [
            "Sun|Leave|dry",
            "Thursday|Paint the shed|dry",
            "Saturday|Count the ropes|dry",
            "Wednesday|Mend the nets|dry",
        ],
        # Texts above numbers that come again among them are values too.
        [
            f"Quay {n}|by barge|ca. {n}30|ca. {n}41|ca. {n}55"
            if n % 3 == 1
            else f"Quay {n}||{n}12|{n}27|{n}48"
            for n in range(1, 31)
        ],
    ],
)
def test_a_row_of_data_that_differs_by_chance_is_no_row_of_names(tmp_path, rows):
    assert read(tmp_path, rows)[1] == []


HOURS = "9:00|9:30|10:00|10:30|11:00|Lunch|12:30|1:00"


@pytest.mark.parametrize(
    "rows",
    [
        # Everybody has lunch at the same time.
        [
            f"Room|{HOURS}",
            "4b||Ann|||Bob|Lunch|Bob|",
            "5a|Cem||Ann|Ann||Lunch||Dora",
            "5c||Bob|Bob|Cem||Lunch||",
        ],
        # A cross is the numeral of a month as well.
        ["Part|I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII"]
        + [f"{name}|{'|' * n}X|X{'|' * (10 - n)}" for n, name in enumerate(WORDS[:10])],
        [
            "Dial|Reach|01|02|03",
            "Slow|2 to 40 s|05|10|03",
            "Hold|1 to 60 s|10|10|06",
            "Warn|0 to 10 s|03|04|03",
        ],
        ["Yard|Week 6|Week 8|Week 10|Week 12|Week 14"]
        + [f"{name}|dry|dry|{'wet' if n % 3 else 'dry'}|dry|closed" for n, name in enumerate(WORDS)],
        # The names count on above the second half of the values.
        ["n|0|1|2|3|4|5", "2ⁿ|1|2|4|8|16|32", "n|6|7|8|9|10|11", "2ⁿ|64|128|256|512|1024|2048"],
    ],
)
def test_cells_that_count_up_name_their_columns(tmp_path, rows):
    assert read(tmp_path, rows) == (rows[0].split("|"), [1])


def test_the_days_of_a_calendar_name_no_columns(tmp_path):
    days = [*range(1, 32), *range(1, 5)]
    weeks = [days[at : at + 7] for at in range(0, 35, 7)]
    for form in ("{}", "{:02}"):
        march = ["|".join(form.format(day) for day in week) for week in weeks]
        assert read(tmp_path, march)[1] == []
        names = "Mo|Tu|We|Th|Fr|Sa|Su"
        assert read(tmp_path, [names, *march]) == (names.split("|"), [1])
    # Neither do the times of the first ferry.
    ferries = [
        f"{name} quay|{'|'.join(f'{hour}:{n}5' for hour in range(6, 12))}" for n, name in enumerate(WORDS[:6])
    ]
    assert read(tmp_path, ferries)[1] == []


def test_merged_names(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "t.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.merge_range("A1:G1", "Yearly report")
        sheet.merge_range("A2:A4", "Region")
        sheet.merge_range("B2:E2", "Sales")
        sheet.merge_range("F2:G3", "Staff")
        sheet.merge_range("B3:C3", "2023")
        sheet.merge_range("D3:E3", "2024")
        for n, name in enumerate(["Net", "Gross", "Net", "Gross", "Men", "Women"]):
            sheet.write(3, n + 1, name)
        sheet.merge_range("A5:G5", "Europe")
        for row in range(5, 9):
            sheet.write_row(row, 0, [f"Place {row}", *(row * n for n in range(2, 8))])
    (table,) = doctwill.load(path).tables
    assert table["header_rows"] == [2, 3, 4]
    assert table["headers"] == [
        "Region",
        "Sales / 2023 / Net",
        "Sales / 2023 / Gross",
        "Sales / 2024 / Net",
        "Sales / 2024 / Gross",
        "Staff / Men",
        "Staff / Women",
    ]


@pytest.mark.parametrize(
    ("labels", "rows", "header"),
    [
        # Each label at the left reaches down over the rows of its group, so the first row holds data.
        (
            {"A1:A3": "Harbour", "A4:A5": "Quay"},
            [
                "|Paint the sheds|Anna",
                "|Count the ropes|Bela",
                "|Mend the nets|Carl",
                "|Sweep it|Dora",
                "|Wash it|Emil",
            ],
            [],
        ),
        # No name reaches as deep as this.
        (
            {"A1:A9": "Harbour"},
            [
                "|Paint the sheds|Anna",
                *(f"|Mend net {'abcdefgh'[n]}|Bela" for n in range(8)),
                "Quay|Sweep it|Dora",
            ],
            [],
        ),
        # Names above such groups.
        (
            {"A2:A3": "Harbour", "A4:A5": "Quay"},
            [
                "Place|Work|Who",
                "|Paint the sheds|Anna",
                "|Count the ropes|Bela",
                "|Sweep it|Carl",
                "|Wash it|Dora",
            ],
            [1],
        ),
        # A name that reaches down stands above single labels.
        (
            {"A1:A2": "Crew", "B1:C1": "Shift"},
            ["||", "|Morning|Evening", "Anna|yes|no", "Bela|no|yes", "Carl|yes|yes"],
            [1, 2],
        ),
        # Questions over the columns of their answers, each beside a number that reaches down over both.
        (
            {"A1:A3": "1.", "A4:A6": "2.", "B1:C1": "Why paint the sheds?", "B4:C4": "Who counts the ropes?"},
            ["||", "|a|When they are dry", "|b|Before the frost", "||", "|a|Anna", "|b|Bela"],
            [],
        ),
        # Names above the values beside a label. No name beside it is divided below it.
        (
            {"A1:A4": "Ramp-up"},
            ["|Minutes|Share", "|30|10%", "|20|20%", "|10|30%", "All pulses|59|15"],
            [1],
        ),
    ],
)
def test_a_label_merged_down_over_a_group_is_no_name(tmp_path, labels, rows, header):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "t.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Work")
        for r, row in enumerate(rows):
            for c, text in enumerate(row.split("|")):
                if text:
                    sheet.write(r, c, text)
        for place, text in labels.items():
            sheet.merge_range(place, text)
    (table,) = doctwill.load(path).tables
    assert table["header_rows"] == header, table


@pytest.mark.parametrize("below", ["Loss", "Loss and delay"])
def test_names_are_as_deep_as_the_label_at_their_left(tmp_path, below):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "t.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Cables")
        for place, text in {
            "A1:A3": "Property",
            "B1:B3": "Unit",
            "C1:E1": "Limit",
            "C2:E2": "Category",
        }.items():
            sheet.merge_range(place, text)
        # Numbers name columns here, as the label beside them shows.
        sheet.write_row("C3", [5, 6, 7])
        sheet.write_row("A4", ["Loss", "dB", 0.1, 0.2, 0.3])
        sheet.write_row("A5", ["Delay", "ns", 25, 26, 27])
        if below == "Loss and delay":
            sheet.merge_range("A4:A5", below)
        sheet.write_row("A6", ["Strength", "kN", 8, 9, 10])
    (table,) = doctwill.load(path).tables
    names = ["Property", "Unit", *(f"Limit / Category / {n}" for n in (5, 6, 7))]
    assert (table["headers"], table["header_rows"]) == (names, [1, 2, 3])
    (doc,) = doctwill.ingest(path)
    fields = {c["cell"]: c.get("field") for p in doc.chunks for c in (p.get("data") or {}).get("cells", ())}
    assert fields["D5"] == "Limit Category 6"


MEASURE = ["Measure", "Overall", "Small firms", "New firms"]


@pytest.mark.parametrize(
    ("beside", "header"),
    [
        # Numbers below words are data, also where the label at the left goes on beside them.
        ([MEASURE, ["Bidders", 41, 17, 9], ["Winners", 12, 5, 3], ["Visitors", 230, 88, 61]], [1, 2]),
        ([MEASURE, ["Bidders", 41, 17, 9]], [1, 2]),
        ([[None, *MEASURE[1:]], ["Bidders", 41, 17, 9], ["Winners", 12, 5, 3]], [1, 2]),
        # One more row says the units, the years or a part of a name.
        ([MEASURE, [None, "number", "percent", "percent"]], [1, 2, 3]),
        ([MEASURE, [None, "number", "percent", "percent"], ["Bidders", 41, 17, 9]], [1, 2, 3]),
        ([MEASURE, ["name", 2023, 2024, 2025]], [1, 2, 3]),
        ([MEASURE, [None, None, "of these in towns"]], [1, 2, 3]),
        # The names are numbers themselves.
        ([["Months", 12, 24, 36], ["Miles x 1,000", 10, 20, 30], ["Km x 1,000", 15, 30, 45]], [1, 2, 3, 4]),
    ],
)
@pytest.mark.parametrize("kind", ["xlsx", "html"])
def test_a_label_beside_names_and_data_makes_no_names_of_data(tmp_path, beside, header, kind):
    path = tmp_path / f"t.{kind}"
    title, below = "Who took part in the tenders?", [["Spend", 900, 300, 80], ["Loans", 70, 40, 20]]
    if kind == "xlsx":
        writer = pytest.importorskip("xlsxwriter")
        with writer.Workbook(path) as book:
            sheet = book.add_worksheet()
            sheet.merge_range(0, 0, len(beside), 0, "Goals 1 and 2")
            sheet.merge_range("B1:E1", title)
            for r, row in enumerate(beside, 1):
                sheet.write_row(r, 1, row)
            for r, row in enumerate(below, len(beside) + 1):
                sheet.write_row(r, 0, ["Goal 3", *row])
    else:
        lines = [f'<td rowspan="{len(beside) + 1}">Goals 1 and 2</td><td colspan="4">{title}</td>']
        lines += ["".join(f"<td>{'' if text is None else text}</td>" for text in row) for row in beside]
        lines += ["".join(f"<td>{text}</td>" for text in ["Goal 3", *row]) for row in below]
        path.write_text("<table>" + "".join(f"<tr>{line}</tr>" for line in lines) + "</table>")
    (table,) = doctwill.load(path).tables
    assert table["header_rows"] == header
    if kind == "xlsx":
        (doc,) = doctwill.ingest(path)
        (packet,) = [p for p in doc.chunks if p["evidence"][0].get("header_rows")]
        assert packet["evidence"][0]["header_rows"] == header


def test_notes_merged_over_the_whole_table_hide_no_names(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "t.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.write_row("A1", ["Region", "Under 19", None, "All ages"])
        sheet.merge_range("B1:C1", "Under 19")
        sheet.merge_range("D1:E1", "All ages")
        sheet.write_row("B2", ["Payments", "Starts"] * 2)
        for r, name in enumerate(["North", "South", "East"], 3):
            sheet.write_row(f"A{r}", [name, 6290 + r, 350 + r, 9970 + r, 630 + r])
        for r in range(6, 13):
            sheet.merge_range(f"A{r}:E{r}", f"{r - 5}) Starts of this kind are counted by month.")
    (table,) = doctwill.load(path).tables
    names = [f"{group} / {name}" for group in ("Under 19", "All ages") for name in ("Payments", "Starts")]
    assert (table["headers"], table["header_rows"]) == (["Region", *names], [1, 2])


def test_notes_below_two_tables_beside_each_other_hide_no_names(tmp_path):
    names = [("Harvest", 1, 2), ("Boxes", 1, 2), ("Weight in week", 2, 1)]
    note = ("The boxes of one harvest are counted once, and empty ones never.", 4, 1)
    lots = [[f"lot {n}", str(n % 3 + 2), f"{n}.5", f"{n}.7"] for n in range(11, 17)]
    rows = [
        [*names, "", *names],
        ["1", "2", "", "1", "2"],
        *([*left, "", *right] for left, right in zip(lots[:3], lots[3:], strict=True)),
        *([note, "", note] for _ in range(3)),
    ]
    own = ["Harvest", "Boxes", "Weight in week / 1", "Weight in week / 2"]
    assert of_merged(tmp_path, rows) == ([*own, "", *own], [1, 2])


def test_a_wide_table_of_words(tmp_path):
    rows = ["|".join(f"r{row}c{column}x" for column in range(3000)) for row in range(80)]
    # Rows that differ only in their numbers have no names above them.
    assert read(tmp_path, rows)[1] == []
    names, header = read(tmp_path, [rows[0].replace("r", "name "), *rows])
    assert (len(names), header) == (3000, [1])


def of_merged(tmp_path, rows, marked=0):
    """The names and their rows in a page with one table. A cell is a text, or a text with the number of
    its columns and rows. The first `marked` rows are marked as a header."""
    lines = []
    for r, row in enumerate(rows):
        tag = "th" if r < marked else "td"
        cells = [cell if isinstance(cell, tuple) else (cell, 1, 1) for cell in row]
        spans = [f"<{tag} colspan={wide} rowspan={high}>{text}</{tag}>" for text, wide, high in cells]
        lines.append(f"<tr>{''.join(spans)}</tr>")
    path = tmp_path / "t.html"
    path.write_text(f"<!doctype html><table>{''.join(lines)}</table>", encoding="utf-8")
    (table,) = doctwill.load(path).tables
    return table["headers"], table["header_rows"]


LOSS = ("Loss of power in percent, by the distance from the coast in kilometres", 4, 1)


@pytest.mark.parametrize(
    ("rows", "names", "header"),
    [
        # Distances, shares and years name columns where the cell at the left reaches down to them.
        (
            [[("Set-up", 1, 2), LOSS], ["2", "4", "8", "16"]]
            + [[f"Mast {n}", f"{n}.2", f"{n}.4", f"{n}.7", f"{n}.9"] for n in range(5)],
            ["Set-up", *(f"{LOSS[0]} / {n}" for n in (2, 4, 8, 16))],
            [1, 2],
        ),
        # One with a point in it is no sign of an item, as `2.1` is before a text.
        (
            [[("Set-up", 1, 2), LOSS], ["0.5", "1", "2.5", "10"]]
            + [[f"Mast {n}", f"{n}.2", f"{n}.4", f"{n}.7", f"{n}.9"] for n in range(5)],
            ["Set-up", *(f"{LOSS[0]} / {n}" for n in ("0.5", "1", "2.5", "10"))],
            [1, 2],
        ),
        (
            [[("", 1, 2), ("Discount", 2, 1), ("Total", 1, 2)], ["5 %", "10 %"]]
            + [[f"Fund {n}", f"{n}1", f"{n}2", f"{n}3"] for n in range(1, 6)],
            ["", "Discount / 5 %", "Discount / 10 %", "Total"],
            [1, 2],
        ),
        # A name of its own with a unit below it, and groups that divide two rows further down.
        (
            [
                [("Page", 1, 3), ("Speed", 1, 2), ("Damping", 2, 1)],
                [("by length", 2, 1)],
                ["m/s", "900", "1500"],
            ]
            + [[f"{n}6", f"{n}.0", f"{n}2", f"{n}7"] for n in range(1, 6)],
            ["Page", "Speed / m/s", "Damping / by length / 900", "Damping / by length / 1500"],
            [1, 2, 3],
        ),
        # The other names go on beside those that reach down.
        (
            [
                ["No. of", ("Ship", 1, 2), ("Length", 1, 2), "Owner and", ("Crew", 1, 2)],
                ["the list", "harbour"],
            ]
            + [[f"{n}", f"Boat {n}", f"{n}7.5", f"Town of Hook {n}", f"{n + 3}"] for n in range(1, 7)],
            ["No. of / the list", "Ship", "Length", "Owner and / harbour", "Crew"],
            [1, 2],
        ),
        (
            [[("Name", 1, 2), ("Trip", 2, 1), ("Hours", 1, 2), ("Crew", 1, 2)], ["from", "to"]]
            + [[f"Boat {n}", f"{n} May", f"{n + 2} May", f"{n}8", f"{n + 3}"] for n in range(1, 7)],
            ["Name", "Trip / from", "Trip / to", "Hours", "Crew"],
            [1, 2],
        ),
        (
            [
                ["Canton", ("People", 1, 2), ("Homes", 1, 2), ("Homes by number of people", 3, 1)],
                ["", "1", "2", "3"],
            ]
            + [[f"Town {n}", f"{n}7,833", f"{n},420", f"{n}86", f"{n}10", f"{n}39"] for n in range(1, 7)],
            ["Canton", "People", "Homes", *(f"Homes by number of people / {n}" for n in (1, 2, 3))],
            [1, 2],
        ),
        # Fewer than half of them reach down, beside the first of the values.
        (
            [[("Region", 1, 3), ("Year", 1, 3), "Ship", "Harbour", "Owner"]]
            + [[f"Boat {n}", f"Hook {n}", f"Town {n}"] for n in range(1, 3)]
            + [["South", "2024", f"Raft {n}", f"Quay {n}", f"Firm {n}"] for n in range(1, 6)],
            ["Region", "Year", "Ship", "Harbour", "Owner"],
            [1],
        ),
        # Each record says in its first row how it is divided.
        (
            [["Site", "Shops", "Doors"]]
            + [
                line
                for n in range(3)
                for line in ([(f"Town {n}", 1, 2), (f"Mall {n}", 2, 1)], [f"{n}4", f"{n}5"])
            ],
            ["Site", "Shops", "Doors"],
            [1],
        ),
    ],
)
@pytest.mark.parametrize("marked", [0, 1])
def test_names_end_where_their_merged_cells_end(tmp_path, rows, names, header, marked):
    assert of_merged(tmp_path, rows, marked) == (names, header)


def test_a_merged_group_ends_with_its_cell(tmp_path):
    """Another group goes on over the empty cells at its right, where the names come again."""
    names = ["Sign", "Price", "Sign", "Price"]
    rows = [[f"Yard {n}", f"{n}1", f"{n}2", f"{n}3", f"{n}4"] for n in range(5)]
    merged = of_merged(tmp_path, [[("Yard", 1, 2), ("Boats", 2, 1), "", ""], names, *rows])
    assert merged == (["Yard", "Boats / Sign", "Boats / Price", "Sign", "Price"], [1, 2])
    plain = of_merged(tmp_path, [["Yard", "Boats", "", "Ropes", ""], ["", *names], *rows])
    boats, ropes = ["Boats / Sign", "Boats / Price"], ["Ropes / Sign", "Ropes / Price"]
    assert plain == (["Yard", *boats, *ropes], [1, 2])


def test_a_text_at_the_left_beside_groups_that_reach_down_does_not_part_them_from_their_names(tmp_path):
    groups = ["", ("Boats", 2, 2), ("Ropes", 2, 2)]
    names = ["", "Sign", "Price", "Sign", "Price"]
    rows = [[f"Yard {n}", *(f"{n}{c}" for c in range(4))] for n in range(5)]
    found = of_merged(tmp_path, [groups, ["Report of May"], names, *rows])
    boats, ropes = ["Boats / Sign", "Boats / Price"], ["Ropes / Sign", "Ropes / Price"]
    assert found == (["Report of May", *boats, *ropes], [1, 2, 3])


def test_a_form_above_the_names_ends_where_its_cells_and_theirs_cross(tmp_path):
    """Groups of columns end where names do. Here two names stand below an answer and the next label."""
    form = [("Harbour", 2, 1), ("Aldermouth", 3, 1), ("Inspector", 2, 1), ("Ada Lund", 2, 1)]
    names = [("No.", 1, 2), ("Loads", 3, 1), ("Results", 4, 1), ("Remark", 1, 2)]
    parts = ["Berth", "Day", "Tons", "Strength", "Needed", "Found", "Seen by"]
    rows = [[f"{n}", *(f"{n}{c}" for c in range(8))] for n in range(1, 7)]
    found = of_merged(tmp_path, [form, names, parts, *rows])
    loads, results = [f"Loads / {name}" for name in parts[:3]], [f"Results / {name}" for name in parts[3:]]
    assert found == (["No.", *loads, *results, "Remark"], [2, 3])
    # The same cells are groups where the names end with them.
    groups = [("Harbour", 2, 1), ("Loads", 3, 1), ("Results", 4, 1)]
    found = of_merged(tmp_path, [groups, ["No.", *parts, "Remark"], *rows])
    assert found[1] == [1, 2]


INCOME = "Measure: average monthly income"


@pytest.mark.parametrize(
    ("above", "names"),
    [
        # Beside the only name of the first column: it reaches down to the years, or none stands below it.
        (
            [[("Region", 1, 2), (INCOME, 4, 1)], ["2021", "2022", "2023", "2024"]],
            ["Region", *(f"{INCOME} / {year}" for year in range(2021, 2025))],
        ),
        (
            [["Region", (INCOME, 4, 1)], ["", "2021", "2022", "2023", "2024"]],
            ["Region", *(f"{INCOME} / {year}" for year in range(2021, 2025))],
        ),
        # Groups can stand between.
        (
            [
                [("Region", 1, 3), (INCOME, 4, 1)],
                [("Men", 2, 1), ("Women", 2, 1)],
                ["2023", "2024", "2023", "2024"],
            ],
            ["Region", *(f"{INCOME} / {who} / {year}" for who in ("Men", "Women") for year in (2023, 2024))],
        ),
        # Without these texts there would be two columns of each year, also below the numbers of the columns.
        (
            [["", ("Men: all", 2, 1), ("Women: all", 2, 1)], ["Region", "2023", "2024", "2023", "2024"]],
            ["Region", *(f"{who}: all / {year}" for who in ("Men", "Women") for year in (2023, 2024))],
        ),
        (
            [
                ["", ("Men: all", 2, 1), ("Women: all", 2, 1)],
                ["", "(1)", "(2)", "(3)", "(4)"],
                ["", "North", "South", "North", "South"],
            ],
            [
                "",
                *("Men: all / (1) / North", "Men: all / (2) / South"),
                *("Women: all / (3) / North", "Women: all / (4) / South"),
            ],
        ),
    ],
)
def test_a_heading_with_a_colon_stays_above_its_names(tmp_path, above, names):
    rows = [[f"Town {n}", *(f"{n},{c}50" for c in range(1, 5))] for n in range(1, 7)]
    assert of_merged(tmp_path, [*above, *rows]) == (names, list(range(1, len(above) + 1)))


def test_a_title_with_its_number_above_the_names_is_none_of_them(tmp_path):
    """The number of a note in a statement of accounts names no column, and its title can have a colon."""
    title = ["4", ("Costs of the year: harbour office", 4, 1)]
    names = [["", "", "2010-11", "", "2009-10"], ["", "", "£000", "", "£000"]]
    empty = [""] * 5
    rows = [
        empty,
        ["", "Crews", "10", "", "21"],
        ["", "Other costs", "27", "", "42"],
        empty,
        ["", "", "37", "", "63"],
    ]
    rows += [empty, ["", ("The harbour office counts the hours of its crews.", 4, 1)]]
    found = of_merged(tmp_path, [title, *names, *rows])
    assert found == (["", "", "2010-11 / £000", "", "2009-10 / £000"], [2, 3])


def test_notes_merged_over_some_names_are_none(tmp_path):
    names = ["No.", "Goods", "Tons", "Boxes", "Crates", "Bags"]
    rows = [[f"{n}", f"rope {n}", *(f"{n}{c}" for c in range(4))] for n in range(1, 7)]
    notes = [("Yard: Aldermouth", 3, 1), ("Day: 12 May", 3, 1)]
    assert of_merged(tmp_path, [notes, names, *rows]) == (names, [2])
    # A label that reaches down over the rows is no name.
    label = [("Yard:", 1, 8), ("Day: 12 May", 5, 1)]
    _, header = of_merged(tmp_path, [label, names[1:], *(row[1:] for row in rows)])
    assert header == [2]


def test_a_name_that_comes_again_behind_each_group_belongs_to_it(tmp_path):
    """Without the year there would be two totals. The price of all is only one."""
    groups = [("Yard", 1, 2), ("2023", 2, 1), "", ("2024", 2, 1), "", ""]
    names = ["Boats", "Ropes", "Total<br>loss", "Boats", "Ropes", "Total loss", "Price"]
    rows = [[f"Yard {n}", *(f"{n}{c}" for c in range(7))] for n in range(5)]
    found = of_merged(tmp_path, [groups, names, *rows])
    loss = ["2023 / Total\nloss", "2024 / Total loss"]
    old, new = [[f"{year} / Boats", f"{year} / Ropes"] for year in (2023, 2024)]
    assert found == (["Yard", *old, loss[0], *new, loss[1], "Price"], [1, 2])


def test_a_name_behind_groups_that_divide_in_other_ways_belongs_to_none(tmp_path):
    groups = [("Metal", 1, 2), ("Limits", 2, 1), "", ("Stress at", 2, 1), ""]
    rows = [[f"Metal {n}", *(f"{n}{c}" for c in range(6))] for n in range(5)]
    found = of_merged(tmp_path, [groups, ["Low", "High", "Notes", "100 °F", "200 °F", "Notes"], *rows])
    limits, stress = ["Limits / Low", "Limits / High"], ["Stress at / 100 °F", "Stress at / 200 °F"]
    assert found == (["Metal", *limits, "Notes", *stress, "Notes"], [1, 2])


def test_a_name_that_begins_below_a_group_belongs_to_it(tmp_path):
    """Its cell can reach a little further than that of the group. A wide one is a name of its own."""
    groups = [("Yard", 1, 2), ("Boats", 2, 1), "", ("Ropes", 2, 1)]
    rows = [[f"Yard {n}", f"{n}1", (f"{n}2", 2, 1), f"{n}3", f"{n}4"] for n in range(5)]
    names, header = of_merged(tmp_path, [groups, ["Sign", ("Price", 2, 1), "Length", "Price"], *rows])
    assert names == ["Yard", "Boats / Sign", *["Boats / Price"] * 2, "Ropes / Length", "Ropes / Price"]
    assert header == [1, 2]
    groups = [("Yard", 1, 2), ("Boats", 2, 1), "", "", ""]
    rows = [[f"Yard {n}", f"{n}1", (f"{n}2", 4, 1)] for n in range(5)]
    names, _ = of_merged(tmp_path, [groups, ["Sign", ("What was seen", 4, 1)], *rows])
    assert names == ["Yard", "Boats / Sign", "Boats / What was seen", *["What was seen"] * 3]


COUNT = ["", "(1)", "(2)", "(3)", "(4)"]
KINDS = ["", "OLS", "IV", "OLS", "IV"]
WAGES = ["", ("Log of wage", 2, 1), ("Hours of work", 2, 1)]


@pytest.mark.parametrize(
    "names",
    [
        [COUNT],
        [["Variable", *COUNT[1:]]],
        [["", "Model 1", "Model 2", "Model 3", "Model 4"]],
        [COUNT, KINDS],
        [WAGES, COUNT],
        [WAGES, COUNT, KINDS],
        [["", ("Dependent variable", 4, 1)], COUNT],
    ],
)
@pytest.mark.parametrize("star", ["*", "†", "\u2217", "<sup>*</sup>"])
def test_numbers_with_the_stars_of_a_test_are_values(tmp_path, names, star):
    rows = [
        ["Education", f"0.081{star}{star}", f"0.112{star}", "0.104", f"0.093{star}"],
        ["", "(0.012)", "(0.031)", "(0.029)", "(0.041)"],
        ["Experience", f"-0.022{star}", "0.019", f"-0.020{star}{star}", "0.018"],
        ["", "(0.010)", "(0.011)", "(0.012)", "(0.013)"],
        ["Observations", "1,204", "1,204", "988", "988"],
    ]
    assert of_merged(tmp_path, [*names, *rows])[1] == [*range(1, len(names) + 1)]


def test_numbers_in_brackets_name_columns_only_if_they_count_them(tmp_path):
    def of(*numbers):
        rows = [["Harbours", *numbers], *([f"Berths {n}", f"{n}7", f"{n}2", f"{n}9"] for n in range(3, 9))]
        return of_merged(tmp_path, rows)[1]

    assert of("(1)", "(2)", "(3)") == [1]
    # Losses, and the numbers of notes
    assert not of("(4)", "(5)", "(6)") and not of("(1)", "(3)", "(5)") and not of("1", "2", "3")


def balance(fields, *counts):
    """A balance sheet as offices print it: fields of the form above it, and a row that counts its columns."""

    def line(code, label, *values, end):
        return [code, (label, 5, 1), *values, (end, 3, 1)]

    count = [line("", *counts[:-1], end=counts[-1])] if counts else []
    return [
        *fields,
        line("", "Assets", "Line", "At the start of the year", end="At its end"),
        *count,
        ["", ("I. Fixed assets", 10, 1)],
        *(
            line(str(n), f"Asset {n}", str(n), f"{n + 7},134", end=f"{n * 2},569")
            for n in range(1000, 1040, 10)
        ),
    ]


BLANK = [""] * 5
DATE = [
    ["", "", "", "as of", "2025-12-31", "(day)", *BLANK],
    [*BLANK, "Form 1", "", "Code", ("1801001", 3, 1)],
]
BUDGET = [["", ("on 1 April 2026", 6, 1), "Form no.", ("2 (budget)", 3, 1)], ["", ("Office: Ferries", 10, 1)]]


@pytest.mark.parametrize("fields", [DATE, BUDGET])
@pytest.mark.parametrize(
    "counts",
    [
        ("1", "2", "3", "4"),
        ("1", "2", "3", "4 = 3 + 2"),
        ("1.", "2.", "3.", "4."),
        ("A", "B", "1", "2"),
        ("А", "Б", "1", "2 (1+3)"),
    ],
)
def test_the_names_stand_above_the_row_that_counts_the_columns(tmp_path, fields, counts):
    names, header = of_merged(tmp_path, balance(fields, *counts))
    assert header == [3]
    assert names == ["", *["Assets"] * 5, "Line", "At the start of the year", *["At its end"] * 3]


@pytest.mark.parametrize("counts", [("1", "2", "4", "5"), ("0", "1", "2", "3"), ("1.1", "1.2", "1.3", "1.4")])
def test_other_numbers_below_a_row_of_words_count_no_columns(tmp_path, counts):
    without = of_merged(tmp_path, balance(DATE))
    assert of_merged(tmp_path, balance(DATE, *counts)) == without


def test_the_names_above_the_count_can_leave_rows_empty_beside_taller_ones(tmp_path):
    rows = [
        [("Item", 1, 3), "Code", ("Line", 1, 3), ("Approved for the year", 1, 3), ("Paid", 2, 1)],
        ["or", ("in the period", 2, 1)],
        ["part", ("", 2, 1)],
        ["1", "2", "3", "4", ("5", 2, 1)],
        *([f"Wages {n}", f"{n}100", f"{n}0", f"{n}6,100", (f"{n}3,054", 2, 1)] for n in range(2, 8)),
    ]
    names, header = of_merged(tmp_path, rows)
    assert header == [1, 2, 3]
    assert names == [
        "Item",
        "Code / or / part",
        "Line",
        "Approved for the year",
        *["Paid / in the period"] * 2,
    ]
    # A row with a gap right above the count is no part of such names.
    log = [
        ["a", "b", "c", "d"],
        ["Some", "Log", "", "bold"],
        ["1", "2", "3", "4"],
        ["fixed", "20", "30", "40"],
    ]
    assert of_merged(tmp_path, log)[1] == [1]


def test_a_note_beside_many_rows_makes_no_names_of_them_above_a_count(tmp_path):
    rows = [["Ship", "Harbour", ("Kept by the guard", 1, 10)]]
    rows += [[f"Boat {name}", f"{name} town"] for name in (*MEMBERS, *MEMBERS)][:9]
    rows += [["1", "2", "3"], *([f"Raft {n}", f"{n}7", f"{n}2"] for n in range(1, 5))]
    assert len(of_merged(tmp_path, rows)[1]) < 2


def test_a_table_keeps_its_names_above_another_one_whose_columns_are_counted(tmp_path):
    first = [["Ship", "Crew", "Length", "Year"]]
    first += [[f"Boat {n}", f"{n + 3}", f"{n}7.5", f"19{n}5"] for n in range(1, 9)]
    second = [["Harbour", "Depth", "Berths", "Owner"], ["1", "2", "3", "4"], ["Hook", "11", "7", "town"]]
    assert of_merged(tmp_path, [*first, *second]) == (first[0], [1])


def test_a_calendar_keeps_the_days_of_the_week_above_its_first_month(tmp_path):
    def month(name, first, last):
        days = [""] * first + [f"{n:02}" for n in range(1, last + 1)]
        return [[name], [*"MTWTFSS"], *(days[at : at + 7] for at in range(0, len(days), 7)), [""]]

    # The first of May is a Monday, so its first week counts the columns.
    rows = [*month("January", 6, 31), *month("May", 0, 31), *month("September", 4, 30)]
    assert of_merged(tmp_path, rows)[1] == [2]


def test_the_names_of_one_table_of_a_form_name_no_columns_of_the_next(tmp_path):
    costs = balance(DATE, "1", "2", "3", "4")
    goals = [[cell if cell != ("Assets", 5, 1) else ("Goals", 5, 1) for cell in row] for row in costs[2:]]
    assert of_merged(tmp_path, [*costs, *goals])[1] != [3]
    # The same names can come again on the next page.
    assert of_merged(tmp_path, [*costs, *costs[2:]])[1] == [3]


def test_a_long_text_above_figures_is_their_name(tmp_path):
    parts = (
        "Density (J), heat of the plate (J), width (nm), roughness of the edge (mm), loss (W), depth (m); "
        * 3
    )
    names = bold("Pressure (GPa)", parts)
    assert of_merged(tmp_path, [names, ["61", "3.54 2.68 85.4 1,898 9.9 10/15 200"]])[1] == [1]
    # Figures themselves name nothing, however many of them stand in a cell.
    assert (
        of_merged(tmp_path, [bold("(5 + 7)", "(501 - 50) + (7 * 12) - " * 12), ["(6 + 7)", "(5 - 4)"]])[1]
        == []
    )
    # Such a text above a few others explains them.
    assert of_merged(tmp_path, [names, ["61", "The plate was cold."]])[1] == []


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        ([["Kind", "Ending", "Description"], [("No kinds were registered this year.", 3, 1)]], [1]),
        # Two texts above one line are a layout, a sum with its source is no name, and neither is a long text.
        ([["Copyright 2021", "Rewards"], [("Leave the list", 2, 1)]], []),
        ([["Total", "8", "18"], [("Source: the harbour office", 3, 1)]], []),
        ([["Home", "News", "Contact"], [("The ferry leaves at noon. " * 12, 3, 1)]], []),
    ],
)
def test_a_table_without_entries_keeps_its_names(tmp_path, rows, header):
    assert of_merged(tmp_path, [bold(*rows[0]), rows[1]])[1] == header


@pytest.mark.parametrize("place", ["", "______________"])
def test_captions_in_brackets_below_the_places_of_a_form_make_no_names(tmp_path, place):
    def of(*rows):
        return of_merged(tmp_path, [bold(*rows[0]), *rows[1:]])[1]

    signed = [("Head of the harbour office", 2, 1), place, "A. Berg"]
    captions = [("", 2, 1), "(signature)", "(full name)"]
    assert of(signed, captions, [("Board of the port", 2, 1), "", ""]) == []
    assert of(captions) == of(captions, [("Agreed:", 4, 1)]) == []
    codes = [
        ["3.", "0112010", "0731", "Nursing"],
        ["", "(code of the plan)", "(code (of the kind))", "(name)"],
    ]
    assert of(*codes, ["4.", "Sum", "813,200", "crowns"]) == []


@pytest.mark.parametrize(
    "names",
    [
        [["Item", "Price", "Weight"], ["", "(crowns)", "(tons)"]],
        [["", "2025", "2024"], ["", "(audited)", "(not audited)"]],
        [["", "2025.", "2024."], ["", "(audited)", "(not audited)"]],
        [["(old) Item", "(new) Price", "(new) Weight (net)"]],
        [["(Item)", "(Price new)", "(Weight net)"]],
        [["", "(Group one)", "(Group two)"]],
    ],
)
def test_words_in_brackets_below_a_name_belong_to_it(tmp_path, names):
    rows = [[f"Rope {n}", f"{n}7", f"{n}2"] for n in range(1, 5)]
    assert of_merged(tmp_path, [*(bold(*row) for row in names), *rows])[1] == [*range(1, len(names) + 1)]


def test_names_can_be_said_again_in_a_second_row(tmp_path):
    names = [["", "Najviša", "Najniža", "Volumen"], ["", "High", "Low", "Volume"]]
    empty = [["", "-", "-", "-"], ["Total", "", "", ""], ["Bonds", "-", "-", "-"]]
    assert of_merged(tmp_path, [*(bold(*row) for row in names), *empty])[1] == [1, 2]
    days = [["No.", "Name", *"12345"], ["", "", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday"]]
    people = [[str(n), name, *[""] * 5] for n, name in enumerate(MEMBERS, 1)]
    assert of_merged(tmp_path, [*(bold(*row) for row in days), *people])[1] == [1, 2]
    # One record without its first field, above a note
    record = [
        ["Path", "Page", "Level", "Sheet"],
        ["", "Base", "L", "QR"],
        ["No other codes are read.", "", "", ""],
    ]
    assert of_merged(tmp_path, [bold(*record[0]), *record[1:]])[1] == [1]
    # Other words stand below: the row can be one of them.
    words = [["Monday", "calm", "rough", "none"], ["Tuesday", "rough", "calm", "some"]]
    assert of_merged(tmp_path, [bold(*names[0]), names[1], *words])[1] == [1]


def test_fields_of_a_form_above_the_names_are_no_groups_of_them(tmp_path):
    def rows(first, *numbers):
        return [[f"{first} {n}", *(f"{n}{k}" for k in numbers)] for n in range(1, 6)]

    names = ["Assets", "Line", "Opening", "Closing"]
    dated = [["", "as of", "2025-12-31", "(day)"], names, *rows("Ship", 1, 134, 569)]
    assert of_merged(tmp_path, dated)[1] == [2]
    between = [["For", "2025-01-01", "to", "2025-12-31"], names, *rows("Ship", 1, 134, 569)]
    assert of_merged(tmp_path, between)[1] == [2]
    plan = [["Version", ("23", 3, 1)], ["Published", ("30.12.2024", 3, 1)], names, *rows("Ship", 1, 134, 569)]
    assert of_merged(tmp_path, plan)[1] == [3]
    groups = [["", "Period from", "2025-01-01", "to", "2025-03-31", ""]]
    groups += [[("Way", 1, 2), ("Letters", 5, 1)], [str(n) for n in range(1, 6)]]
    assert of_merged(tmp_path, [*groups, *rows("Post", 1, 3, 5, 6, 8)])[1] == [2, 3]
    # Dates over the names of their columns are groups.
    years = [["Assets", ("31.12.2025", 2, 1), ("31.12.2024", 2, 1)], ["", "EUR", "%", "EUR", "%"]]
    assert of_merged(tmp_path, [*years, *rows("Ship", 134, 5, 569, 6)])[1] == [1, 2]
    whole = [[("District", 1, 2), ("2023-04-30", 3, 1)], ["New", "Longer", "Total"], *rows("Hook", 1, 2, 3)]
    assert of_merged(tmp_path, whole)[1] == [1, 2]


def test_a_date_among_the_names_makes_no_field_of_them(tmp_path):
    rows = [["Ship", "sold", "in May"], ["Boat", "kept", "in June"], ["Raft", "sold", "in July"]]
    assert of_merged(tmp_path, [bold("Name", "31.12.2025", "Note"), *rows])[1] == [1]
    # The version and the date of a device among the names of what it measures, above a note over some columns
    names = ["Time", "Volt one", "Volt two", "Probe", "V1.30", ("2026-05-27 12:42", 2, 1), "Device"]
    values = [["0.00", "1.5", "2.5", "10", ("Folder of the measurement", 3, 2), "1"]]
    values += [["0.01", "1.6", "2.6", "10", "1"]]
    values += [[f"0.0{n}", f"1.{n}", f"2.{n}", "10", "", "", "", "1"] for n in range(2, 9)]
    assert of_merged(tmp_path, [names, *values])[1] == [1]


def test_a_text_over_all_that_a_table_holds_is_its_title(tmp_path):
    names = ["", "Bank", "Code", "Kind"]
    banks = [["", f"Bank of {name}", f"HR-{n}", "savings"] for n, name in enumerate(MEMBERS, 1)]
    assert of_merged(tmp_path, [["", ("Register of banks", 3, 1)], bold(*names), *banks])[1] == [2]
    # Labels stand at the left of the values that a group names.
    years = [["", ("Price in crowns", 3, 1)], ["", "2020", "2021", "2022"]]
    assert of_merged(tmp_path, [*years, *([name, "7.1", "7.4", "8.2"] for name in MEMBERS)])[1] == [1, 2]


def test_values_that_reach_down_many_rows_make_no_names_of_these(tmp_path):
    bands = [bold("Band", "Use", "Band abroad", "Use abroad", "Service")]
    bands += [["110-112 kHz", ("110-130 kHz", 1, 6), "112 kHz", ("112-130 kHz", 1, 6), ("Maritime", 1, 7)]]
    bands += [[f"{n}-{n + 3} kHz", f"{n}-{n + 2} kHz"] for n in range(112, 127, 3)]
    bands += [
        ["129-130 kHz", "5.61", "129 kHz", "5.64"],
        ["130-148 kHz", "Fixed", "130 kHz", "Fixed", "Radio"],
    ]
    assert of_merged(tmp_path, bands)[1] == [1]
    # Without names of its own such a table has none in its first rows.
    assert len(of_merged(tmp_path, [bold(*bands[1]), *bands[2:]])[1]) < 2


def test_lines_of_a_form_above_an_empty_row_are_no_groups(tmp_path):
    names = [["Month", ("Pay", 2, 1), "Extra"] * 2]
    values = [[f"{n}", ("", 2, 1), "", f"{n + 12}", ("", 2, 1), ""] for n in range(1, 13)]
    groups = [[("First year", 4, 1), ("Second year", 4, 1)], [("", 8, 1)]]
    assert of_merged(tmp_path, [*groups, *names, *values])[1] == [1, 3]
    form = [[("Name (last, first)", 5, 1), ("Number", 3, 1)], *groups]
    assert of_merged(tmp_path, [*form, *names, *values])[1] == [4]


JOB = [["Project:", "Timetable for the ferry"], ["Task:", "Drawings"], ["Tools:", "Ruler, pencil"]]


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        # A label over the rows of a group, and a job with what was done in it.
        ([[("Coast", 1, 3), "West", "Approved"], ["Centre", "Pending"], ["East", "Open"]], []),
        ([[("April to June", 1, 4), ("Harbour office", 2, 1)], *JOB], []),
        # Several amounts in one cell are no name.
        ([[("Coast", 1, 3), "1,514 -- 109", "Open"], ["270", "Open"], ["630", "Shut"]], []),
        (
            [
                [("Coast", 1, 2), "West", "Open"],
                ["East", "Shut"],
                [("Hills", 1, 2), "Top", "Shut"],
                ["Foot", "Open"],
            ],
            [],
        ),
        # Names stand above the first label, or beside it above numbers.
        (
            [["<b>Part</b>", "<b>Side</b>", "<b>State</b>"], [("Coast", 1, 3), "West", "Approved"]]
            + [["Centre", "Pending"]]
            + [["East", "Open"]],
            [1],
        ),
        ([[("Start", 1, 4), "Minutes", "Power"], ["6", "270"], ["4", "630"], ["3", "925"]], [1]),
        ([[("Sales", 1, 4), "2022", "2023"], ["6", "270"], ["4", "630"], ["3", "925"]], [1]),
        # Most names reach down, also the one without a text.
        (
            [
                [("<b>Rule</b>", 1, 2), ("", 1, 2), "<b>Limit</b>"],
                ["<b>in force</b>"],
                [("Water", 1, 2), "Lead", "open"],
                ["Zinc", "shut"],
                [("Air", 1, 2), "Dust", "open"],
                ["Smoke", "shut"],
            ],
            [1],
        ),
    ],
)
def test_a_row_in_which_a_label_begins_names_no_columns(tmp_path, rows, header):
    assert of_merged(tmp_path, rows)[1] == header


COSTS = [
    ["1.", ("A person may claim the costs that follow, if they are fair.", 2, 1)],
    ["", "a.", "The transport of one or more bicycles to a place in the country."],
    ["", "b.", "The rent of a shed for the bicycles while the person waits for a house."],
    ["", "c.", "The fee of a mechanic, if a bicycle was damaged on the way."],
]
POINTS = [
    ["Up to five points", ("How far the project draws on money of others", 2, 1)],
    ["", "5 points", "It draws on more than half."],
    ["", "3 points", "It draws on a third."],
]


@pytest.mark.parametrize(
    "rows",
    [
        # What stands at the left has the next number of the list below it, or nothing.
        [*COSTS, ["2.", ("A person may not claim the price of a new bicycle.", 2, 1)]],
        [
            *COSTS,
            ["2.", ("Other costs are:", 2, 1)],
            ["", "a.", "The paint of the shed."],
            ["", "b.", "Its roof."],
        ],
        COSTS,
        POINTS,
    ],
)
def test_the_items_below_a_text_over_their_columns_are_no_names(tmp_path, rows):
    assert of_merged(tmp_path, rows)[1] == []


@pytest.mark.parametrize(
    "rows",
    [
        # Below names, the rows have a label at the left and a value for each name, or one for some of them.
        [
            ["Mode", ("Travel", 2, 1)],
            ["", "Rail", "Bus"],
            ["North", "slow", "fast"],
            ["South", "fast", "late"],
        ],
        [["Finding", ("Rating", 2, 1)], ["", "Grave", "Small"], ["No quotes", "", "yes"]],
        [
            ["Day", ("Hours", 2, 1)],
            ["", "From", "To"],
            ["Monday", ("closed", 2, 1)],
            ["Friday", "nine", "ten"],
        ],
        # Units stand below the names.
        [["Cable", ("Power", 2, 1)], ["", "Direct", "Star"], ["", "kW", "kW"], ["16 mm", "6 7", "13 18"]],
    ],
)
def test_names_below_a_group_of_columns(tmp_path, rows):
    assert of_merged(tmp_path, rows)[1][:2] == [1, 2]


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        # Fields with their values stand beside the label of a form, and not each column of the title has one.
        (
            [
                [("Call for yards", 1, 5), ("Only for the office", 3, 1)],
                ["File number", "YARD-18-00XX", ""],
                ["Short name", "", ""],
                ["Partners", "one", ""],
                ["Language of the form", "English", ""],
                [("Papers for the bank", 3, 1), "Edition of spring"],
            ],
            [2, 3, 4, 5],
        ),
        # The items of a list stand beside its number.
        (
            [
                [("1.", 1, 4), ("A person may claim the costs that follow.", 2, 1)],
                ["a.", "The transport of one or more bicycles to a place in the country."],
                ["b.", "The rent of a shed for the bicycles while the person waits."],
                ["c.", "The fee of a mechanic, if a bicycle was damaged on the way."],
                ["2.", ("A person may not claim the price of a new bicycle.", 2, 1)],
            ],
            [2, 3, 4],
        ),
    ],
)
def test_words_beside_a_label_name_no_other_words(tmp_path, rows, header):
    found = of_merged(tmp_path, rows)[1]
    assert not {*found} & {*header}, found


def test_names_of_words_beside_a_label(tmp_path):
    rows = [
        [("Coast", 1, 4), ("Boats of the week", 3, 1)],
        ["Boat", "Captain", "State"],
        ["Heron", "Ann Moe", "at sea"],
        ["Plover", "Ben Oak", "in the yard"],
        [("Lake", 1, 2), "Teal", "Cleo Ash", "at sea"],
        ["Swan", "Dora Elm", "for sale"],
    ]
    assert of_merged(tmp_path, rows)[1] == [1, 2]


@pytest.mark.parametrize("blank", [False, True])
def test_names_beside_a_label_can_reach_down_over_rows(tmp_path, blank):
    rows = [
        [("Coast", 1, 5 + blank), ("Boats of the week", 3, 1)],
        [("Boat", 2, 1), ("State", 1, 2)],
        ["Name", "Captain"],
        *[["", "", ""]] * blank,
        ["Heron", "Ann Moe", "at sea"],
        ["Plover", "Ben Oak", "in the yard"],
        [("Lake", 1, 2), "Teal", "Cleo Ash", "at sea"],
        ["Swan", "Dora Elm", "for sale"],
    ]
    assert of_merged(tmp_path, rows)[1][:3] == [1, 2, 3]


FORM = [
    [("Family name", 3, 1), ("Lindqvist", 9, 1)],
    [("First name", 3, 1), ("Philippa", 3, 1), ("Date of birth", 3, 1), ("4 May 2003", 3, 1)],
    [("Course", 2, 1), ("Drawing for beginners", 5, 1), ("Painting for advanced students", 5, 1)],
    [("Reason", 2, 1), ("The course before had no free place", 10, 1)],
    [("Teacher", 4, 1), ("Doctor Harrington, room 217", 8, 1)],
    [("Place and day", 3, 1), ("Aldermouth, 2 April 2026", 4, 1), ("Signature", 2, 1), ("P. L.", 3, 1)],
]


def test_the_answers_in_a_form_name_no_columns(tmp_path):
    assert of_merged(tmp_path, FORM)[1] == []
    (item,) = doctwill.ingest(tmp_path / "t.html")
    lines = [line for packet in item.chunks for unit in packet.units for line in unit["text"].split("\n")]
    assert any("Lindqvist" in line for line in lines)
    assert not any("Lindqvist" in line and "Date of birth" in line for line in lines)
    # Where each row has as many cells as there are names, only the borders stand elsewhere.
    rows = [[("Region", 2, 1), ("Sales", 2, 1), ("Staff", 2, 1)]]
    rows += [[f"Place {n}", (f"{n}1", 2, 1), (f"{n}2", 3, 1)] for n in range(5)]
    assert of_merged(tmp_path, rows)[1] == [1]
    # One row alone proves nothing.
    rows = [[("<b>Place</b>", 2, 1), ("<b>Time</b>", 2, 1)], ["Hall", ("open from 8 to 9", 2, 1), "noon"]]
    assert of_merged(tmp_path, rows)[1] == [1]


def bold(*cells):
    cells = [cell if isinstance(cell, tuple) else (cell, 1, 1) for cell in cells]
    return [(f"<b>{text}</b>" if text else "", wide, high) for text, wide, high in cells]


def pairs(*texts):
    """Cells over two columns."""
    return [(text, 2, 1) for text in texts]


MEMBERS = ["Ada Berg", "Ben Dale", "Cleo Fox", "Dan Holm", "Eva Lund", "Finn Moe"]


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        # The rows of a vote begin one column beside their names, and most fields are empty.
        (
            [bold("No.", *pairs("Member", "For", "Against", "Remark"), "")]
            + [pairs(f"{n}.", name, "yes" if n % 3 else "", "", "") for n, name in enumerate(MEMBERS, 1)],
            [1],
        ),
        # A checklist, where one name stands above the number and the text, and nobody has filled it in.
        (
            [bold("Part", ("Item", 2, 1), "What to look for", "Found on page")]
            + [["", f"{n}a", (f"What {name} says of the yard", 2, 1), ""] for n, name in enumerate(MEMBERS)],
            [1],
        ),
        # One name for the code and the label, and amounts that begin one column beside their name.
        (
            [bold(("Class", 4, 1), *pairs("Paid in 2023", "Budget for 2024", "Plan for 2025"))]
            + [["6", ("Income", 3, 1), *pairs("2,371", "2,063", "3,418")]]
            + [["", f"{n}1", (name, 3, 1), f"{n}8", "", f"{n}4", "", "75"] for n, name in enumerate(MEMBERS)],
            [1],
        ),
        # Another part of the table has other columns.
        (
            [bold("No.", ("Programme", 2, 1), "General", "Special", "Total")]
            + [["1", ("Roads", 2, 1), "30", "42", "72"], ["2", ("Quay", 2, 1), "11", "24", "35"]]
            + [[("Results of the year", 6, 1)]]
            + [[(f"{n}", 2, 1), (f"Places in {name}", 3, 1), "piece"] for n, name in enumerate(MEMBERS, 1)],
            [1],
        ),
        # The values follow in the next table.
        (
            [bold(("Month", 1, 2), ("All", 1, 2), ("Change in %", 2, 1), "Flats", ("Change in %", 2, 1))]
            + [["Year", "Month", "Year", "Month"]],
            [1],
        ),
        (
            [bold(("Reference", 2, 1), ("Amount", 4, 1))]
            + [bold(("Date", 1, 3), ("Text", 1, 3), ("Due", 1, 2), ("Paid", 1, 2), ("Rest", 2, 1))]
            + [bold("not yet due", "due"), ["(a)", "(b)", "(a-b)", "(b-c)"]],
            [1, 2, 3],
        ),
        # Words in brackets below the names explain them.
        (
            [bold(("What was counted", 1, 2), "North", "South"), ["[register A]", "[register B]"]]
            + [
                row
                for n, name in enumerate(MEMBERS)
                for row in ([(name, 1, 2), f"{n} of 9 [A]", f"{n} of 8 [B]"], ["not yet all", "all"])
            ],
            [1],
        ),
        # A unit, or where to sign and write a name, explains no names.
        ([[("5.", 1, 2), ("What the money is spent on:", 3, 1)], ["(in euros)", "", ""]], []),
        ([[("Head of the yard", 1, 2), "________", "A. Berg"], ["(signature)", "(name)"]], []),
        # Nobody has filled in the bill, and only the sums stand in several cells.
        (
            [["Number", ("What it is", 2, 1), "Price", "Pieces", ("Total", 3, 1)]]
            + [["", ("", 2, 1), "", "", ("- €", 3, 1)]] * 8
            + [["", "", (text, 3, 1), ("- €", 3, 1)] for text in ("Sum", "Tax of 20 %", "To be paid")],
            [1],
        ),
        # The amounts of several lines stand in one cell, some behind the sign of the currency.
        (
            [[("What it is", 2, 1), ("Harbour fund", 3, 1), ("Water fund", 3, 1), ("Total", 2, 1)]]
            + [
                [
                    (f"To {name}", 3, 1),
                    "$",
                    f"{n},200 - 300",
                    (f"- {n}45 60", 3, 1),
                    (f"{n},200 45 360", 2, 1),
                ]
                for n, name in enumerate(MEMBERS, 1)
            ],
            [1],
        ),
        # Below the first rows another part has names of its own.
        (
            [bold(*pairs("Property", "Value"))]
            + [pairs(f"{text} of the yard", f"{text} oak") for text in ("Floor", "Roof", "Gate", "Fence")]
            + [bold("Property", ("Measured", 2, 1), "Unit")]
            + [[f"Length {name}", (f"about {n}0", 2, 1), "mm"] for n, name in enumerate(MEMBERS, 1)],
            [1],
        ),
        # A line of a form stands above the names.
        (
            [[("Second year, spring", 4, 1)], pairs("Fee for the boat", "Yes")]
            + [["Course", ("Title", 2, 1), "Hours"]]
            + [
                [f"SE {n}601", (f"Sailing with {name}", 2, 1), f"{n}.00"] for n, name in enumerate(MEMBERS, 1)
            ],
            [3],
        ),
        # The answers of a form name nothing, also where they are numbers.
        (
            [
                bold(("Family name", 3, 1), ("Lindqvist", 9, 1)),
                pairs("Age", "36", "Rooms", "3", "Rent", "500"),
                [("Children", 4, 1), ("2", 3, 1), ("Telephone", 2, 1), ("555", 3, 1)],
                [("Street", 2, 1), ("Harbour Road", 3, 1), ("Number", 4, 1), ("5", 3, 1)],
                [("Reason", 2, 1), ("The course before had no free place", 10, 1)],
                [("Place and day", 5, 1), ("Aldermouth, 2 April 2026", 7, 1)],
            ],
            [],
        ),
    ],
)
def test_names_stay_above_cells_that_are_cut_in_other_places(tmp_path, rows, header):
    assert of_merged(tmp_path, rows)[1] == header


CHANCES = "Many people at the harbour know the boats and would like to learn how to mend them."


@pytest.mark.parametrize(
    ("rows", "header"),
    [
        ([[("Outside", 1, 2), "Chances", "Risks"], [CHANCES, CHANCES.replace("Many", "Few")]], [1]),
        # Nothing stands above the codes beside the label.
        (
            [[("Shutter", 1, 9), "", "60 pictures", "50 pictures", ("Iris", 1, 6), "", ""]]
            + [[f"1{n:X}", f"1/{20 - n}000", f"1/{20 - n}00", f"{n}", f"F{14 - n}"] for n in range(8, 13)]
            + [[f"0{n:X}", f"1/{n}00", f"1/{n}0"] for n in (12, 11, 10)],
            [1],
        ),
        (
            [[("Depth", 1, 6), "North", "South", ("Width", 1, 6)]]
            + [[f"{n}2", f"{n}8"] for n in range(1, 6)]
            + [[f"Hook {n}", f"{n}30", f"{n}41", f"{n}9"] for n in range(1, 6)],
            [1],
        ),
        # A single text goes on from the page before.
        (
            [[("b) c) d)", 1, 4), "", "and written down"]]
            + [[f"Rule {name}", f"The {name} is kept in the shed"] for name in WORDS[:3]]
            + [[("e) f)", 1, 3), f"Rule {WORDS[3]}", "The key is kept by the guard"]]
            + [[f"Rule {name}", f"The {name} is kept in the hall"] for name in WORDS[4:6]],
            [],
        ),
    ],
)
def test_names_beside_a_label_that_reaches_down(tmp_path, rows, header):
    assert of_merged(tmp_path, rows)[1] == header


@pytest.mark.parametrize("high", [9, 26])
def test_a_text_over_more_rows_than_a_header_has_names_no_column(tmp_path, high):
    """Also where most cells beside it reach down as far. Only on a fine grid do all cells of a row."""
    groups = [
        [
            [(f"{side} ferry", 1, high), ("goods", 1, high), f"{side} landing 1", ("daily", 1, high)],
            *([f"{side} landing {n}"] for n in range(2, high + 1)),
        ]
        for side in ("North", "South")
    ]
    assert of_merged(tmp_path, groups[0])[1] == of_merged(tmp_path, groups[0] + groups[1])[1] == []
    names = [("<b>Service</b>", 1, high), ("<b>Goods</b>", 1, high), ("<b>Crates</b>", 1, high)]
    values = [
        [(f"{side} ferry", 1, high), ("coal", 1, high), (f"{n}7", 1, high)]
        for n, side in enumerate("NESW", 1)
    ]
    rows = [row for cells in [names, *values] for row in [cells, *([] for _ in range(high - 1))]]
    assert of_merged(tmp_path, rows)[1] == [1]


def test_the_labels_of_a_long_group_name_no_column(tmp_path):
    """Its first row has no numbers below it, and most of its cells reach down over the group."""
    docx = pytest.importorskip("docx")
    document = docx.Document()
    table = document.add_table(52, 4)
    trees = ["Alder", "Dogwood", "Ginkgo", "Hazel"]
    for row in range(52):
        table.cell(row, 1).text = f"{trees[row % 4]} landing" + ", behind the old granary" * (row % 3 == 2)
    for top, label in [(0, "North shore ferry"), (26, "Island night boats")]:
        for column, text in [(0, label), (2, "goods and people"), (3, "Berg and Linden")]:
            table.cell(top, column).merge(table.cell(top + 25, column)).text = text
    document.save(tmp_path / "a.docx")
    (table,) = doctwill.load(tmp_path / "a.docx").tables
    assert table["header_rows"] == []


def test_long_texts_below_the_names_cost_their_length(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "t.xlsx"
    long = "a few words " * 2600
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet()
        for r, text in enumerate(["", "so", f"{long}more", *[long] * 61]):
            sheet.write_row(r, 0, ["Yard", *(text or f"Name {c}" for c in range(12))])
    start = time.process_time()
    (table,) = doctwill.load(path).tables
    # Each text of a column against each other one took three seconds.
    assert time.process_time() - start < 1
    assert table["header_rows"] == [1]
