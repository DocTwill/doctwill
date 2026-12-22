"""Where a long text with links is cut into passages."""

import doctwill
import pytest
from doctwill.layout import _LINK, _split

LINK = "https://example.com/reports/{0}/a-long-name-of-a-page"


@pytest.mark.parametrize(
    "link",
    [
        "<a href='" + LINK + "'>Report {0} of the year</a>",
        "<a href='" + LINK + "' title='The report {0} (new)'>Report {0} of the year</a>",
        "<a href='" + LINK + "_(part_{0})'><img src='{0}.png' alt='Picture of page {0}'> Report {0}</a>",
    ],
)
@pytest.mark.parametrize("between", ["", " ", " and also "])
def test_no_passage_begins_or_ends_inside_a_link(tmp_path, link, between):
    path = tmp_path / "page.html"
    path.write_text("<p>" + between.join(link.format(n) for n in range(40)) + "</p>")
    whole = doctwill.load(path).content
    links = [whole[match.start() : match.end()] for match in _LINK.finditer(whole)]
    assert [f"Report {n}" in link for n, link in enumerate(links)] == [True] * 40
    texts = [chunk["text"] for item in doctwill.ingest([path], chunk_size=200) for chunk in item.chunks]
    assert len(texts) > 4
    assert all(any(link in text for text in texts) for link in links)
    assert all(text.count("[") == text.count("](") for text in texts)


def test_a_link_that_fits_nowhere_is_cut():
    link = "[Report of the year](https://example.com/" + "a" * 500 + ")"
    parts = list(_split("See " + link + " and more", "", 100, len))
    assert "".join(parts) == "See " + link + " and more"
    assert all(0 < len(part) <= 100 for part in parts)


def test_brackets_that_are_no_link_do_not_move_a_cut():
    text = "Seal [4 mm] (steel) and [a list of (parts " * 20
    parts = [part.replace("[", "{") for part in _split(text, "", 100, len)]
    assert parts == list(_split(text.replace("[", "{"), "", 100, len))
