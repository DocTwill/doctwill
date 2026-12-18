"""Made-up sheets in eight languages, in several shapes and sizes and at several places of a sheet. Whatever the words are,
a value keeps its label and the names of its column, and tables that have nothing to do with each other stay apart."""

import re

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

# A title, a unit, the total, two groups, the names of the columns and the labels of the rows
WORDS = {
    "German": (
        "Kosten je Standort|Angaben in Tsd. €|Summe|Plan|Ist",
        "Standort|Miete|Löhne|Strom|Wasser|Fracht|Steuern",
        "Ulm|Jena|Köln|Trier|Passau|Celle",
    ),
    "Greek": (
        "Έξοδα ανά κατάστημα|σε χιλιάδες €|Σύνολο|Σχέδιο|Πραγματικά",
        "Κατάστημα|Ενοίκιο|Μισθοί|Ρεύμα|Νερό|Μεταφορές|Φόροι",
        "Βόλος|Χανιά|Πάτρα|Κοζάνη|Δράμα|Σέρρες",
    ),
    "Russian": (
        "Расходы по филиалам|в тыс. руб.|Итого|План|Факт",
        "Филиал|Аренда|Оплата труда|Энергия|Вода|Перевозки|Налоги",
        "Казань|Омск|Тула|Пермь|Томск|Сочи",
    ),
    "Arabic": (
        "التكاليف حسب الفرع|بالآلاف|المجموع|الخطة|الفعلي",
        "الفرع|الإيجار|الأجور|الكهرباء|الماء|الشحن|الضرائب",
        "حلب|عمان|صور|طنجة|أسوان|مسقط",
    ),
    "Hindi": (
        "शाखा के अनुसार खर्च|हज़ार में|कुल|योजना|वास्तविक",
        "शाखा|किराया|वेतन|बिजली|पानी|ढुलाई|कर",
        "आगरा|पटना|सूरत|नासिक|जयपुर|कोच्चि",
    ),
    "Thai": (
        "ค่าใช้จ่ายตามสาขา|หน่วย: พันบาท|รวม|แผน|จริง",
        "สาขา|ค่าเช่า|ค่าจ้าง|ค่าไฟ|ค่าน้ำ|ค่าขนส่ง|ภาษี",
        "ตาก|น่าน|เลย|ตรัง|พะเยา|ระยอง",
    ),
    "Japanese": (
        "拠点別の費用|（単位：千円）|合計|計画|実績",
        "拠点|家賃|給与|電気|水道|運賃|税金",
        "青森|盛岡|山形|金沢|松江|高知",
    ),
    "Korean": (
        "지점별 비용|단위: 천원|합계|계획|실적",
        "지점|임대료|급여|전기|수도|운송|세금",
        "춘천|여수|안동|목포|강릉|제주",
    ),
}
# Rows and columns of values, the first row and column of the sheet, and the empty columns between two parts
SIZES = [
    (3, 1, 0, 0, 1),
    (4, 2, 2, 1, 1),
    (6, 6, 0, 0, 2),
    (45, 3, 5, 2, 3),
    (5, 30, 1, 0, 1),
    (200, 2, 0, 4, 2),
]


class Page:
    """A sheet that is filled part by part, with what a reader has to find in it."""

    def __init__(self, language, size):
        (self.title, self.unit, self.total, *self.groups), names, labels = (
            part.split("|") for part in WORDS[language]
        )
        self.rows, self.columns, self.row, self.left, self.gap = size
        self.names = [names[0], *self.many(names[1:], self.columns)]
        self.labels = self.many(labels, self.rows)
        self.cells, self.tables, self.heads, self.merges = {}, [], [], []

    @staticmethod
    def many(words, count):
        """The words again and again, with a number from the second time on."""
        rounds = [
            f"{word} {n}" if n > 1 else word for n in range(1, count // len(words) + 2) for word in words
        ]
        return rounds[:count]

    def line(self, values, column=None):
        for c, value in enumerate(values, self.left if column is None else column):
            if value is not None:
                self.cells[self.row, c] = value
        self.row += 1

    def body(self, column=None, seed=1, places=None):
        for r, label in enumerate(self.labels):
            row = {0: label} | {
                c: (r * 37 + c * 11 + seed * 5) % 900 + 0.5 for c in range(1, self.columns + 1)
            }
            wide = [None] * ((places or range(self.columns + 1))[-1] + 1)
            for c, value in row.items():
                wide[places[c] if places else c] = value
            self.line(wide, column)

    def found(self, top, left=None, right=None, names=None, rows=None):
        """Notes a table from the row `top` to the last one, and the names in its rows `rows`."""
        left = self.left if left is None else left
        right = left + self.columns if right is None else right
        self.tables.append((top, left, self.row - 1, right))
        self.heads.append((names, rows))

    def read(self, path):
        with writer.Workbook(path) as book:
            sheet = book.add_worksheet("S")
            for place in self.merges:
                sheet.merge_range(*place, "")
            for (row, column), value in self.cells.items():
                sheet.write(row, column, value)
        return doctwill.load(path, include_table_cells=True)


def names_and_rows(page):
    page.line(page.names)
    page.body()
    page.found(page.row - page.rows - 1, names=page.names, rows=[1])


def a_title_a_unit_and_a_total(page):
    """The title and its blank row can be a part of their own. They belong to no other table."""
    page.line([page.title])
    page.line([page.unit])
    page.row += 1
    top = page.row
    page.line(page.names)
    page.body()
    page.line([page.total, *(n * 100.25 for n in range(1, page.columns + 1))])
    page.found(top, names=page.names, rows=[1])


def a_blank_row_below_the_names(page):
    top = page.row
    page.line(page.names)
    page.row += 1
    page.body()
    page.found(top, names=page.names, rows=[1])


def two_blank_rows_before_the_totals(page):
    """More than one blank row always ends a table."""
    top = page.row
    page.line(page.names)
    page.body()
    page.found(top, names=page.names, rows=[1])
    page.row += 2
    top = page.row
    page.line([page.total, *(n * 100.25 for n in range(1, page.columns + 1))])
    page.found(top)


def empty_columns_between_all_columns(page):
    step = page.gap + 1
    places = [n * step for n in range(page.columns + 1)]
    names = [None] * (places[-1] + 1)
    for place, name in zip(places, page.names, strict=True):
        names[place] = name
    top = page.row
    page.line(names)
    page.body(places=places)
    page.found(top, right=page.left + places[-1], names=[name or "" for name in names], rows=[1])


def groups_above_the_names(page, merged=False):
    """Each group has all names again."""
    first, second = page.groups
    width = page.columns
    top = page.row
    page.line([None, first, *[None] * (width - 1), second])
    if merged and width > 1:
        for start in (page.left + 1, page.left + 1 + width):
            page.merges.append((top, start, top, start + width - 1))
    page.line([*page.names, *page.names[1:]])
    for r, label in enumerate(page.labels):
        page.line([label, *((r * 37 + c * 11) % 900 + 0.5 for c in range(2 * width))])
    names = [page.names[0], *(f"{group} / {name}" for group in page.groups for name in page.names[1:])]
    page.found(top, right=page.left + 2 * width, names=names, rows=[1, 2])


def merged_groups_above_the_names(page):
    groups_above_the_names(page, merged=True)


def units_below_the_names(page):
    top = page.row
    page.line(page.names)
    units = ["kg", "m²", "%", "€"]
    units = [units[c % 4] for c in range(page.columns)]
    page.line([None, *units])
    page.body()
    names = [page.names[0], *(f"{name} / {unit}" for name, unit in zip(page.names[1:], units, strict=True))]
    page.found(top, names=names, rows=[1, 2])


def words_in_all_cells(page):
    """Only the first row names the columns, although every other one could."""
    top = page.row
    page.line(page.names)
    for r, label in enumerate(page.labels):
        page.line([label, *(f"{page.groups[(r + c) % 2]} {r * 31 + c}" for c in range(page.columns))])
    page.found(top, names=page.names, rows=[1])


def years_above_numbers(page):
    top = page.row
    years = range(1990, 1990 + page.columns)
    page.line([page.names[0], *years])
    page.body()
    page.found(top, names=[page.names[0], *map(str, years)], rows=[1])


def years_at_the_left(page):
    top = page.row
    page.line(page.names)
    page.labels = [2090 - n if n < 190 else f"{page.total} {n}" for n in range(page.rows)]
    page.body()
    page.found(top, names=page.names, rows=[1])


def numbers_that_count_up(page):
    """Such as the hours of a day or the weeks of a year."""
    top = page.row
    page.columns += 5
    numbers = range(1, page.columns + 1)
    page.line([page.names[0], *numbers])
    page.body()
    page.found(top, names=[page.names[0], *map(str, numbers)], rows=[1])


def an_empty_form(page):
    """Nobody has filled it in. Its labels name no columns."""
    top = page.row
    for label, other in zip(page.labels, reversed(page.labels), strict=True):
        page.line([f"{label}:", f"{page.total} {other}:"])
    page.found(top, right=page.left + 1, rows=[])


def labels_that_call_for_their_values(page):
    """A form: each label ends in a colon, and its value stands some columns away. Nothing names a column."""
    colon = "：" if re.search("[぀-鿿]", page.title) else ":"
    top = page.row
    for n, label in enumerate(page.labels):
        page.line([label + colon, *[None] * page.gap, page.title if n % 3 == 0 else n * 4 + 1.5])
    page.found(top, right=page.left + page.gap + 1, rows=[])


def two_tables_beside_each_other(page):
    """Both have labels of their own."""
    top = page.row
    right = page.left + page.columns + 1 + page.gap
    page.line(page.names)
    page.body()
    page.found(top, names=page.names, rows=[1])
    page.row = top
    page.line(page.names, right)
    page.body(right, seed=7)
    page.found(top, left=right, names=page.names, rows=[1])


def a_remark_beside_a_table(page):
    names_and_rows(page)
    row, column = page.row - page.rows, page.left + page.columns + 1 + page.gap
    page.cells[row, column] = page.title
    page.tables.append((row, column, row, column))
    page.heads.append((None, None))


def a_numbered_list_beside_a_table(page):
    top = page.row
    right = page.left + page.columns + 1 + page.gap
    page.line(page.names)
    page.body()
    page.found(top, names=page.names, rows=[1])
    page.row = top
    for n, label in enumerate(reversed(page.labels), 1):
        page.line([n, label], right)
    page.found(top, left=right, right=right + 1)


def two_tables_below_each_other(page):
    """A blank row, and then a header with other names."""
    top = page.row
    page.line(page.names)
    page.body()
    page.found(top, names=page.names, rows=[1])
    page.row += 1
    top = page.row
    other = [page.total, *(f"{page.groups[0]} {n}" for n in range(1, page.columns + 1))]
    page.line(other)
    page.body(seed=3)
    page.found(top, names=other, rows=[1])


SHAPES = [
    names_and_rows,
    a_title_a_unit_and_a_total,
    a_blank_row_below_the_names,
    two_blank_rows_before_the_totals,
    empty_columns_between_all_columns,
    groups_above_the_names,
    merged_groups_above_the_names,
    units_below_the_names,
    words_in_all_cells,
    years_above_numbers,
    years_at_the_left,
    numbers_that_count_up,
    an_empty_form,
    labels_that_call_for_their_values,
    two_tables_beside_each_other,
    a_remark_beside_a_table,
    a_numbered_list_beside_a_table,
    two_tables_below_each_other,
]


def place(table):
    letters = re.findall(r"([A-Z]+)(\d+)", table["range"])
    (left, top), (right, bottom) = (
        (sum((ord(c) - 64) * 26**n for n, c in enumerate(x[::-1])) - 1, int(y) - 1) for x, y in letters
    )
    return top, left, bottom, right


@pytest.mark.parametrize("shape", SHAPES, ids=lambda shape: shape.__name__)
@pytest.mark.parametrize("language", WORDS)
def test_made_up_sheets(tmp_path, language, shape):
    for size in SIZES:
        page = Page(language, size)
        shape(page)
        doc = page.read(tmp_path / "t.xlsx")
        tables = {place(table): table for table in doc.tables}
        for where, (names, rows) in zip(page.tables, page.heads, strict=True):
            assert where in tables, (size, sorted(tables))
            table = tables.pop(where)
            if rows is not None:
                assert table["header_rows"] == rows, size
            if names is not None:
                assert table["headers"] == names, size
        assert len(tables) <= (shape is a_title_a_unit_and_a_total), size


@pytest.mark.parametrize("language", WORDS)
def test_passages_of_made_up_sheets(tmp_path, language):
    """Each value stands in one passage with its label and the name of its column. The index has no amounts."""
    for size in SIZES:
        page = Page(language, size)
        a_title_a_unit_and_a_total(page)
        doc = page.read(tmp_path / "t.xlsx")
        passages = doc.passages(400, context_chars=400)
        assert all(len(passage["text"]) <= 400 for passage in passages)
        for (row, column), value in page.cells.items():
            if isinstance(value, float) and row < page.row - 1:
                words = [page.cells[row, page.left], page.names[column - page.left], str(value)]
                assert any(all(word in passage["text"] for word in words) for passage in passages), (
                    size,
                    words,
                )
        index = " ".join(passage["index_text"] for passage in passages)
        assert page.labels[0] in index and not re.search(r"\d\.\d", index)
