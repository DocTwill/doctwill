"""A stacked amount belongs together, including small indices within it."""

import doctwill
import pytest
from made_formulas import Sheet, pdf
from test_pdf_raised import body, down, read, runs, up, w

BEFORE = "Please measure all lengths before the next calculation."
AFTER = "The other terms have the same units as the left hand side."


def form(tmp_path, expr, displayed):
    if displayed:
        paper = Sheet().lines(730, BEFORE).display(660, expr).lines(600, AFTER)
    else:
        paper = (
            Sheet()
            .lines(730, BEFORE)
            .lines(705, "We measure $" + expr + "$ in this experiment.")
            .lines(680, AFTER)
        )
    return pdf(tmp_path / "measure.pdf", paper)


@pytest.mark.parametrize("displayed", [True, False])
@pytest.mark.parametrize(
    ("formula", "value"),
    [
        (r"x + \frac{1}{2}", "x + 1/2"),
        (r"y = \frac{3}{14}", "y = 3/14"),
        (r"M = \frac{a}{b}", "M = a/b"),
        (r"x = 2\frac{1}{2}", "x = 2 1/2"),
        (r"y = \frac{x_1}{a^2}", "y = x<sub>1</sub>/a<sup>2</sup>"),
        (r"x = \frac{a^2}{x_1}", "x = a<sup>2</sup>/x<sub>1</sub>"),
        (r"x = \frac{x_1+y_2}{a^3+1}", "x = (x<sub>1</sub> + y<sub>2</sub>)/(a<sup>3</sup> + 1)"),
        (r"y = \frac{1}{b^2}", "y = 1/b<sup>2</sup>"),
        (r"x = \frac{x^2}{x_2}", "x = x<sup>2</sup>/x<sub>2</sub>"),
        (r"x = \frac{a_1}{a^1}", "x = a<sub>1</sub>/a<sup>1</sup>"),
    ],
)
def test_a_fraction_has_its_own_baselines(tmp_path, displayed, formula, value):
    file = form(tmp_path, formula, displayed)
    doc = doctwill.load(file)
    plain = " ".join(doc.content.split())
    assert value in plain
    assert BEFORE in plain and AFTER in plain
    assert not doc.tables
    assert plain.count("/" + value.split("/", 1)[1]) == 1
    (item,) = doctwill.ingest(file)
    assert value in " ".join(" ".join(p["text"] for p in item.chunks).split())
    assert value in " ".join(doctwill.convert(file, "markdown").split())


@pytest.mark.parametrize(
    ("whole", "num", "den"), [(b"2", b"1", b"2"), (b"15", b"2", b"3"), (b"90", b"7", b"8")]
)
@pytest.mark.parametrize("small", [7, 8])
def test_a_mixed_number_printed_without_a_rule(tmp_path, whole, num, den, small):
    parts = [
        body(b"Use " + whole),
        up(num, small, rise=4, gap=1.5),
        down(den, small, rise=-4, gap=-w(num, small)),
        body(b" cups of milk"),
    ]
    text = read(tmp_path, runs(72, 700, *parts))
    assert text == f"Use {whole.decode()} {num.decode()}/{den.decode()} cups of milk"


@pytest.mark.parametrize(
    ("start", "num", "den", "offset"),
    [
        (b"Set x", b"1", b"2", 0),
        (b"Use 5", b"3", b"0", 0),
        (b"Mix 2", b"9", b"2", 0),
        (b"Move 5", b"1", b"3", 6),
        (b"Part 4", b"A", b"B", 0),
    ],
)
def test_a_pair_of_scripts_is_not_enough(tmp_path, start, num, den, offset):
    text = read(
        tmp_path,
        runs(
            72,
            700,
            body(start),
            up(num, rise=4, gap=1.5),
            down(den, rise=-4, gap=offset - w(num, 7)),
            body(b" units from here"),
        ),
    )
    assert f"{num.decode()}/{den.decode()}" not in text
    assert "units from here" in text


def test_index_outside_the_fraction_stays_with_its_own_word(tmp_path):
    sheet = Sheet().lines(730, "Take a piece of $20 m^2$ for the test.").display(665, r"x = \frac{a^2}{x_1}")
    path = pdf(tmp_path / "both.pdf", sheet)
    doc = doctwill.load(path)
    assert "m<sup>2</sup>" in doc.content
    assert "a<sup>2</sup>/x<sub>1</sub>" in doc.content
    assert r"\frac{a^2}{x_1}" in doctwill.load(path, math="latex").content


@pytest.mark.parametrize("inline", [False, True])
@pytest.mark.parametrize(
    ("anchor", "a", "b"), [(b"S =", b"a", b"b"), (b"x +", b"1", b"2"), (b"v =", b"7", b"12")]
)
@pytest.mark.parametrize("paint", ["rectangle", "line", "none"])
def test_ordinary_fonts_use_the_rule_between_the_letters(tmp_path, inline, anchor, a, b, paint):
    from test_pdf_raised import load

    x, y = 100, 670
    size = 8 if inline else 12
    high, low = (4.7, -4.14) if inline else (8.1, -8.2)
    left = x + w(anchor, 12) + 3
    width = max(w(a, size), w(b, size))
    bar = {
        "rectangle": b"%.3f %.3f %.3f .4 re f" % (left, y + 2.8, width),
        "line": b".4 w %.3f %.3f m %.3f %.3f l S" % (left, y + 3, left + width, y + 3),
        "none": b"",
    }[paint]
    doc = load(
        tmp_path,
        runs(72, 730, body(b"This is the calculation.")),
        runs(x, y, body(anchor)),
        runs(left + (width - w(a, size)) / 2, y + high, (a, size, 0)),
        runs(left + (width - w(b, size)) / 2, y + low, (b, size, 0)),
        bar,
        runs(72, 610, body(b"Please read the adjacent text.")),
    )
    expected = f"{anchor.decode()} {a.decode()}/{b.decode()}"
    assert (expected in doc.content) == (paint != "none")
    assert "Please read the adjacent text." in doc.content and not doc.tables
