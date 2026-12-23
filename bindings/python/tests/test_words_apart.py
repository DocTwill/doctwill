"""Words of a web page that stand apart on it do not run together: those on both sides of a table in a cell, those of
buttons side by side, and those of a table in a caption, which are there at all."""

import doctwill
import pytest

INNER = "<table><tr><th>Part</th><th>Price</th></tr><tr><td>Bolt</td><td>3</td></tr></table>"


@pytest.fixture
def read(tmp_path):
    def load(html, to=None):
        path = tmp_path / "page.html"
        path.write_text(f"<html><body>{html}</body></html>")
        return doctwill.convert(path, to=to) if to else doctwill.load(path).content

    return load


def cell(html):
    return f"<table><tr><td>a</td><td>b</td></tr><tr><td>{html}</td><td>x</td></tr></table>"


def test_the_words_on_both_sides_of_a_table_in_a_cell(read):
    page = cell(f"Price list{INNER}<i>valid from May</i>")
    assert "| Price list<br>valid from May | x |" in read(page)
    assert "| Part | Price |\n| --- | --- |\n| Bolt | 3 |" in read(page)
    for to in ("text", "html", "xml", "markdown"):
        assert "listvalid" not in read(page, to), to


def test_a_table_at_the_start_of_an_item_leaves_the_mark_with_its_words(read):
    page = cell(f"<ul><li>{INNER}below</li><li>two</li></ul>")
    assert "| - below<br>- two | x |" in read(page)


@pytest.mark.parametrize(
    ("html", "shown"),
    [
        ("<button>Reset</button><button>Done</button>", "Reset Done"),
        ("Alerts for<button>Ada</button>on", "Alerts for Ada on"),
        ("<b>Alerts</b><button>Ada</button>", "Alerts Ada"),
        # Signs stay beside it.
        ("(<button>Reset</button>), <button>Done</button>.", "(Reset), Done."),
        ("a<button></button>b", "a b"),
        ("<span>a<button><b>Ada</b></button></span>b", "a Ada b"),
    ],
)
def test_the_words_of_a_button(read, html, shown):
    assert read(f"<p>{html}</p>").replace("*", "") == shown
    assert f"| {shown} | x |" in read(cell(html))


def test_a_table_in_a_caption_keeps_its_words(read):
    page = f"<table><caption>Bolts{INNER}of May</caption><tr><td>c</td><td>d</td></tr></table>"
    text = read(page)
    assert (
        text == "| Part | Price |\n| --- | --- |\n| Bolt | 3 |\n\nBolts\nof May\n\n| c | d |\n| --- | --- |"
    )
    for to in ("text", "html", "xml"):
        assert all(word in read(page, to) for word in ("Bolt", "3", "Bolts", "of May")), to


def test_a_small_table_in_a_caption_gives_lines_of_it(read):
    page = "<table><caption>Bolts<table><tr><td>of May</td></tr></table>all sizes</caption><tr><td>c</td><td>d</td></tr></table>"
    assert read(page).startswith("Bolts\nof May\nall sizes\n\n| c | d |")
