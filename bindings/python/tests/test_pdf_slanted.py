"""A diagonal run crosses a table without belonging to any of its cells."""

import math

import doctwill
import pytest
from test_pdf_paint import rows
from test_pdf_turned import document, form

COLUMNS = (72, 216, 360, 504)
TABLE = [["Ville", "Lots", "Poids"]] + [
    [city, str(i + 11), f"{4 * i + 1} kg"]
    for i, city in enumerate(("Arles", "Blois", "Lyon", "Metz", "Nantes"))
]


def turn(angle, x, y):
    s, c = math.sin(math.radians(angle)), math.cos(math.radians(angle))
    return b"%.7f %.7f %.7f %.7f %d %d" % (c, s, -s, c, x, y)


def show(text, x, y, angle=0):
    return b"BT /F 11 Tf %s Tm (%s) Tj ET\n" % (turn(angle, x, y), text.encode())


def grid(ruled, heading=0):
    data = b""
    if ruled:
        for x in COLUMNS:
            data += b"%d 421 m %d 565 l S\n" % (x, x)
        for y in range(421, 566, 24):
            data += b"72 %d m 504 %d l S\n" % (y, y)
    for i, row in enumerate(TABLE):
        for x, field in zip(COLUMNS, row):
            data += show(field, x + 12, 549 - i * 24, heading if not i else 0)
    return data


def prose(n):
    return b"".join(
        show(f"Le train {col + 1} arrive au quai {i + 3}.", 70 + 255 * col, 612 - 17 * i)
        for col in range(n)
        for i in range(14)
    )


# Paint the second line first. The first line is made of separate text objects.
STAMP = show("Valid until 2032", 0, 0) + show("Interior", 48, 22) + show("Uso", 0, 22)


@pytest.mark.parametrize(
    "angle,before,as_form,rotate",
    [(45, True, False, 0), (-30, False, True, 0), (30, False, False, 90), (45, True, True, 270)],
)
@pytest.mark.parametrize("style", ["ruled", "unruled", "one", "two"])
def test_diagonal_does_not_change_the_body(tmp_path, angle, before, as_form, rotate, style):
    body = grid(style == "ruled") if style in ("ruled", "unruled") else prose(1 if style == "one" else 2)
    page = b"/Rotate %d" % rotate
    clean = document(tmp_path / "clean.pdf", body, page=page)
    reference = doctwill.load(clean, include_table_cells=True)
    if style in ("ruled", "unruled"):
        assert rows(reference.content) == TABLE
    args = {}
    if as_form:
        args = {"names": b"/XObject<</S 6 0 R>>", "extra": {6: form(STAMP, b"0 0 140 45")}}
    mark = b"q %s cm %s Q\n" % (turn(angle, 203, 477), b"/S Do" if as_form else STAMP)
    path = document(tmp_path / "marked.pdf", mark + body if before else body + mark, page=page, **args)
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.tables == reference.tables
    assert doc.content == reference.content + "\n\nUso Interior\n\nValid until 2032"
    assert doc.blocks[:-2] == reference.blocks
    for i in range(len(doc.blocks) - 2, len(doc.blocks)):
        assert doc.blocks[i]["kind"] == "text"
        assert doc.blocks[i]["source"]["page"] == 1
        x, y, right, bottom = doc.metadata["block_boxes"][str(i)]
        assert right - x > 20 and bottom - y > 20


def test_quarter_turn_and_skew_keep_their_cells(tmp_path):
    for angle in (2, 90):
        path = document(tmp_path / "labels.pdf", grid(True, angle))
        doc = doctwill.load(path)
        assert rows(doc.content) == TABLE


def test_shear_changes_the_letters_but_not_the_baseline(tmp_path):
    # Page turn cancels the rotation in the text matrix. A shear of the
    # vertical stroke is still present, as for synthetic italics.
    body = grid(True).replace(show("Lots", 228, 549), b"")
    label = b"q 0 -1 1 0 0 792 cm BT /F 11 Tf 0 1 -1 .25 243 228 Tm (Lots) Tj ET Q"
    path = document(tmp_path / "tilted.pdf", body + label)
    assert rows(doctwill.load(path).content) == TABLE


def test_diagonal_column_names_and_chart_labels_keep_each_word(tmp_path):
    chart = show("Fjord", 85, 270, 45) + show("Lagune", 185, 270, 45)
    path = document(tmp_path / "labels.pdf", grid(True, 45) + chart)
    doc = doctwill.load(path)
    for label in [*TABLE[0], "Fjord", "Lagune"]:
        assert doc.content.count(label) == 1
        assert label in doc.content.splitlines()
    assert rows(doc.content)[-5:] == TABLE[1:]


def test_diagonal_only_obeys_crop_and_block_limit(tmp_path):
    data = show("Outside", 200, 700, 45) + show("Uno", 120, 380, 45) + show("Dos", 170, 380, 45)
    path = document(tmp_path / "labels.pdf", data, page=b"/CropBox[80 300 470 460]")
    doc = doctwill.load(path)
    assert doc.content == "Uno\n\nDos"
    assert doc.metadata["page_routes"] == ["native"]
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.load(path, max_blocks=1)


def test_synthetic_oblique_shear_does_not_inflate_horizontal_advance(tmp_path):
    """Synthetic italic/oblique text sets a non-zero `c` shear in `Tm` (e.g.
    `1 0 0.25 1 x y Tm`). Per ISO 32000-1 §9.4.4, horizontal text advance along
    `(1, 0)` scales by `hypot(rm.a, rm.b)` of `T_rm = T_m × CTM`, NOT
    `hypot(a, c)`. Including the `c` shear inflated `bbox.width` by ~3% per char,
    creating a phantom overlap that broke cross-font word gluing on long oblique
    words (`dictionar` + `y` → `dictionar y`)."""
    from test_pdf_characters import stream, write

    step = 6.0  # 600/1000 em at 10pt
    rows_data = [
        (b"979", b"First", b"objectArra", b"y"),
        (b"980", b"Second", b"dictionar", b"y"),
        (b"981", b"Third", b"XRefTableEntr", b"y"),
        (b"982", b"Fourth", b"subsequent", b"s"),
    ]
    ops = []
    for idx, (num, col2, stem, tail) in enumerate(rows_data):
        y = 700 - 16 * idx
        ops.append(
            b"BT /F1 10 Tf 1 0 0.25 1 40 %d Tm (%s) Tj "
            b"60 0 Td (%s) Tj "
            b"80 0 Td (%s) Tj "
            b"/F2 10 Tf %.3f 0 Td (%s) Tj ET" % (y, num, col2, stem, step * len(stem), tail)
        )
    warr = b"[%s]" % b" ".join(b"600" for _ in range(32, 127))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>"
        ),
        4: stream(b"\n".join(ops)),
        5: (
            b"<</Type/Font/Subtype/Type1/BaseFont/ObliqueA/Encoding/WinAnsiEncoding"
            b"/FirstChar 32/LastChar 126/Widths" + warr + b">>"
        ),
        6: (
            b"<</Type/Font/Subtype/Type1/BaseFont/ObliqueB/Encoding/WinAnsiEncoding"
            b"/FirstChar 32/LastChar 126/Widths" + warr + b">>"
        ),
    }
    doc = doctwill.load(write(tmp_path / "oblique_word.pdf", objects))
    for expected in ("objectArray", "dictionary", "XRefTableEntry", "subsequents"):
        assert expected in doc.content, doc.content
    for bad in ("objectArra y", "dictionar y", "XRefTableEntr y"):
        assert bad not in doc.content, doc.content
