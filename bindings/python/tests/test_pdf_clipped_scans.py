"""A clipped text layer needs positive ink evidence from the picture it describes."""

import doctwill
import pytest
from test_pdf_hidden_text import BODY, WIDE_FONT, _page, _t
from test_pdf_under_pictures import ROWS, SHARP, WHOLE, _packed, _photo, _picture, _printed


def clipping(tmp_path, ink, *, after="", extra="", reverse=False, rows=ROWS):
    _, layer = _printed(rows)
    clipped = f"q 0 0 5 5 re W n 0 g\n{layer}{extra}Q\n"
    paint = WHOLE + clipped if reverse else clipped + WHOLE
    return _page(
        tmp_path / "article.pdf",
        BODY + paint + after,
        "/XObject<</X20 20 0 R>>",
        more=WIDE_FONT | {20: _packed(_picture(ink))},
        fonts="/F2 6 0 R",
    )


@pytest.mark.parametrize("reverse", [False, True])
def test_a_cutting_can_supply_a_clipped_text_layer(tmp_path, reverse):
    shown, _ = _printed()
    path = clipping(tmp_path, shown, reverse=reverse)
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    outputs = [doc.content, " ".join(c["text"] for c in item.chunks)]
    for text in outputs:
        clean = " ".join(text.replace("|", " ").split())
        assert all(row in clean for row in ROWS)
    assert not doc.metadata.get("hidden_content")


@pytest.mark.parametrize("kind", ["photo", "empty", "displaced", "covered", "short"])
def test_a_picture_alone_does_not_authorize_clipped_text(tmp_path, kind):
    ink, _ = _printed(down=15 if kind == "displaced" else 0)
    if kind == "photo":
        ink = _photo
    elif kind == "empty":
        ink = None
    after = "0 g 60 400 400 200 re f\n" if kind == "covered" else ""
    rows = ROWS[:1] if kind == "short" else ROWS
    path = clipping(tmp_path, ink, after=after, rows=rows)
    doc = doctwill.load(path)
    assert "harbour" not in doc.content and "ferry" not in doc.content
    assert doc.metadata["hidden_content"]["text"] >= len(rows)


def test_a_clipped_line_without_ink_is_not_restored_with_its_neighbors(tmp_path):
    shown, _ = _printed()
    path = clipping(tmp_path, shown, extra=_t(340, 411, "Private label", 11))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert "ferry" in doc.content and doc.metadata["hidden_content"]["text"] > 0
    assert "Private" not in doc.content and "Private" not in str(item.chunks)


@pytest.mark.parametrize("all_rows", [False, True])
def test_a_bar_in_the_raster_is_no_evidence_of_printed_letters(tmp_path, all_rows):
    original, _ = _printed()

    def ink(image):
        original(image)
        pen = pytest.importorskip("PIL.ImageDraw").Draw(image)
        for i in range(len(ROWS) if all_rows else 1):
            y = 24 + i * 30
            pen.rectangle((6 * SHARP, (y - 8) * SHARP, 360 * SHARP, y * SHARP), fill=0)

    path = clipping(tmp_path, ink)
    doc = doctwill.load(path)
    assert "harbour" not in doc.content
    assert doc.metadata["hidden_content"]["text"] > 0
    if all_rows:
        assert "ferry" not in doc.content


def test_a_later_redaction_keeps_the_covered_line_out(tmp_path):
    shown, _ = _printed()
    path = clipping(tmp_path, shown, after="0 g 60 566 400 30 re f\n")
    doc = doctwill.load(path)
    assert "harbour" not in doc.content and doc.metadata["hidden_content"]["text"] > 0


@pytest.mark.parametrize(
    "other",
    [
        [row[::-1] for row in ROWS],
        ["No part of this text belongs to this article"] * len(ROWS),
        [" ".join(word[::-1] for word in row.split()) for row in ROWS],
    ],
)
def test_an_unrelated_article_can_have_exactly_the_same_baselines_and_gaps(tmp_path, other):
    shown, _ = _printed(other)
    path = clipping(tmp_path, shown)
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert "harbour" not in doc.content and "ferry" not in str(item.chunks)
    assert doc.metadata["hidden_content"]["text"] >= len(ROWS)


@pytest.mark.parametrize("x,y", [(70, 576), (85, 576), (70, 546), (104, 486)])
def test_coincident_clipped_words_cannot_borrow_the_ink_of_the_scan(tmp_path, x, y):
    shown, _ = _printed()
    path = clipping(tmp_path, shown, extra=_t(x, y, "Secret", 11))
    doc = doctwill.load(path)
    assert "Secret" not in doc.content and doc.metadata["hidden_content"]["text"] > 0


@pytest.mark.parametrize(
    ("printed", "hidden"),
    [
        ("master", "secret"),
        ("leaves", "hidden"),
        ("reports", "secrets"),
        ("village", "private"),
        ("oranges", "account"),
        ("months", "credit"),
        ("winter", "stored"),
        ("master", "amount"),
        ("master", "number"),
        ("harbour", "mailbox"),
        ("ferry", "owner"),
        ("nobody", "frozen"),
    ],
)
def test_one_replaced_word_inside_a_matching_article_stays_out(tmp_path, printed, hidden):
    def codes(word):
        return "<" + "".join(f"{ord(c):04X}" for c in word) + ">"

    shown, layer = _printed()
    assert codes(printed) in layer
    layer = layer.replace(codes(printed), codes(hidden))
    clipped = f"q 0 0 5 5 re W n 0 g\n{layer}Q\n"
    path = _page(
        tmp_path / "article.pdf",
        BODY + clipped + WHOLE,
        "/XObject<</X20 20 0 R>>",
        more=WIDE_FONT | {20: _packed(_picture(shown))},
        fonts="/F2 6 0 R",
    )
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert hidden not in doc.content and hidden not in str(item.chunks)
    assert doc.metadata["hidden_content"]["text"] > 0
    assert "baker" in doc.content or "bicycle" in doc.content
