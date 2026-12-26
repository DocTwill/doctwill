"""Pull quotes between two columns of running text."""

import re

import doctwill
import pytest
from test_pdf_order import FONTS, H, grid, key, page, stream, t, write


def inset_article(path, size, bold, draw, frame, *, link=False, table=False, compound=False):
    """The words on both sides of the quotation move out of its way."""
    left = [
        "The harbour office sent a notice about the first",
        "week of the autumn season to the visiting crews.",
        "Each team must bring the more important tools",
        "from its own stores and keep the boats ready.",
        "A group of volunteers came",
        "from the town to repair the",
        "ancient pier. Most of the",
        "equipment was left in the",
        "storage room. By the close",
        "of the month the work was",
        "almost complete. Two more teams came to help",
        "when the weather improved and the last boats",
        "left for the northern islands, where the old",
        "fleet will spend the remaining days of summer.",
    ]
    right = [
        "The following morning the crews went back to",
        "the harbour. They carried supplies from the",
        "market and considered two plans for an early",
        "start. A few of the smaller vessels had been",
        "on the island for several",
        "days. Local people agreed",
        "to work on the deconstruc-",
        "tion of the wooden tower.",
        "Before leaving we took a",
        "last photograph of the",
        "signal mast at the end of the narrow road.",
        "A lighthouse has stood there since the early",
        "days of the settlement and is visible from a",
        "long way down the channel in clear weather.",
    ]
    middle = ["The tide will", "wait for no", "one at sea"]
    if compound:
        left[0] = "The long-term harbour plan included a notice"
        right[6:8] = ["to work on the long-", "term health of the pier."]
    beside = [t(48, 100 + 14 * i, line, 10) for i, line in enumerate(left)]
    beyond = [t(388 if 4 <= i < 10 else 322, 100 + 14 * i, line, 10) for i, line in enumerate(right)]
    quote = [
        t(234, 156 + (size + 2) * i, line, size, b"F2" if bold else b"F1") for i, line in enumerate(middle)
    ]
    drawings = {
        "first": quote + beside + beyond,
        "last": beside + beyond + quote,
        "middle": beside + quote + beyond,
        "woven": [v for pair in zip(beside, beyond, strict=True) for v in pair] + quote,
    }
    border = b"216 564 156 84 re S\n" if frame else b""
    data = border + b"".join(drawings[draw])
    if table:
        rows = [["Port", "Boats"], ["North", "24"], ["South", "31"], ["West", "12"]]
        data = grid(216, 146, [78, 78], rows, 18) + b"".join(beside + beyond)
    if link:
        start = 48 + 5 * left[0].index("notice")
        objects = {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>/Annots[7 0 R 8 0 R]>>" % H,
            4: stream(data),
            **FONTS,
            7: b"<</Type/Annot/Subtype/Link/Rect[321 661 352 675]/A<</S/URI/URI(https://harbour.example/market)>>>>",
            8: b"<</Type/Annot/Subtype/Link/Rect[%d 689 %d 703]/A<</S/URI/URI(https://harbour.example/market)>>>>"
            % (start, start + 30),
        }
        write(path, objects)
    else:
        page(path, data)
    doc = doctwill.load(path, include_table_cells=table)
    return doc, [key(" ".join(group)) for group in (left, right, middle)]


@pytest.mark.parametrize("draw", ["first", "last", "middle", "woven"])
@pytest.mark.parametrize("frame", [False, True])
@pytest.mark.parametrize(("size", "bold"), [(10, False), (10, True), (13, False), (17, True), (19, False)])
def test_quotation_between_shortened_columns_leaves_both_stories_whole(tmp_path, draw, frame, size, bold):
    doc, (left, right, quote) = inset_article(tmp_path / "inset.pdf", size, bold, draw, frame)
    assert key(doc.content) in (left + right + quote, left + quote + right, quote + left + right)
    assert "deconstruction" in doc.content and "deconstruc-" not in doc.content
    assert not doc.tables


def test_a_link_stays_on_its_own_word_beside_an_inset(tmp_path):
    doc, (left, right, quote) = inset_article(tmp_path / "linked.pdf", 16, True, "woven", True, link=True)
    assert doc.content.count("[market](https://harbour.example/market)") == 1
    assert doc.content.count("[notice](https://harbour.example/market)") == 1
    assert doc.content.count("https://harbour.example/market") == 2
    plain = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", doc.content)
    assert key(plain) in (left + right + quote, left + quote + right, quote + left + right)


def test_a_printed_compound_stays_hyphenated_in_a_short_line(tmp_path):
    doc, (left, right, quote) = inset_article(
        tmp_path / "compound.pdf", 16, False, "first", False, compound=True
    )
    assert key(doc.content) in (left + right + quote, left + quote + right, quote + left + right)
    assert doc.content.count("long-term") == 2


@pytest.mark.parametrize("bold", [False, True])
def test_a_pull_quote_keeps_a_paragraph_of_its_own(tmp_path, bold):
    doc, (_, _, quote) = inset_article(tmp_path / "quote.pdf", 16, bold, "last", True)
    data = doc.content.encode()
    blocks = [(block["kind"], key(data[block["start"] : block["end"]].decode())) for block in doc.blocks]
    assert ("text", quote) in blocks


def test_a_grid_between_two_columns_keeps_its_rows(tmp_path):
    doc, _ = inset_article(tmp_path / "grid.pdf", 16, True, "middle", False, table=True)
    assert [(t["rows"], t["columns"]) for t in doc.tables] == [(4, 2)]
    assert [cell["text"] for cell in doc.tables[0]["cells"]] == [
        "Port",
        "Boats",
        "North",
        "24",
        "South",
        "31",
        "West",
        "12",
    ]


@pytest.mark.parametrize("size", [10, 14])
@pytest.mark.parametrize("shift", [0, 2])
def test_a_few_rows_beside_the_quote_cannot_split_off_a_table(tmp_path, size, shift):
    left = []
    right = []
    runs = []
    for i in range(18):
        short = 6 <= i < 12
        left.append(
            f"cleared {i} feet of the bank" if short else f"our survey of channel {i} was delayed at dawn"
        )
        right.append(
            f"recorded {i} more boats" if short else f"the second survey of area {i} began at sunrise"
        )
        y = 101 + 13 * i
        runs.append(t(44, y, left[-1], 10) + t(382 if short else 320, y + shift, right[-1], 10))
    quote = ["The old boats", "return to the", "village at dawn"]
    for i, words in enumerate(quote):
        runs.append(
            t(220 if i == 1 else 216, 179 + (size + 3) * i, words, size, b"F2" if size == 10 else b"F1")
        )
    doc = doctwill.load(page(tmp_path / "article.pdf", b"".join(runs)))
    assert key(doc.content) == key(" ".join([*left, *right, *quote]))
    assert not doc.tables and "|" not in doc.content
