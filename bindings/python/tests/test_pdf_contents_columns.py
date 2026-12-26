"""Page numbers stay with their own printed contents entries beside other material."""

import doctwill
import pytest
from test_pdf_gaps import PAGES, TITLES
from test_pdf_order import t


@pytest.mark.parametrize("before", [False, True])
@pytest.mark.parametrize("numbers_first", [False, True])
@pytest.mark.parametrize(
    "extra", ["credit", "margin", "chart", "series", "paragraph", "between", "offset", "caption", "split"]
)
def test_contents_next_to_artwork_and_marginal_text_keep_each_page_with_its_title(
    tmp_path, before, numbers_first, extra
):
    from test_pdf_order import key, page

    x, right = (315, 292) if before else (59, 241)
    labels = [t(x, 143 + 20 * i, text, 10) for i, text in enumerate(TITLES)]
    if extra == "split":
        for i, title in enumerate(TITLES):
            first, rest = title.split(" ", 1)
            y = 143 + 20 * i
            labels[i] = t(x, y, first, 10) + t(x + 5 * (len(first) + 1), y, rest, 10)
    shift = 3 if extra in ("chart", "paragraph", "offset", "split") else 0
    numbers = [t(right - 5 * len(str(n)), 143 + 20 * i + shift, str(n), 10) for i, n in enumerate(PAGES)]
    side = 186 if before else 247
    if extra in ("chart", "series"):
        kept = ["Northern coast", "Southern coast", "Valley floor", "Open sea"]
        other = [t(side, 183 + 20 * i, text, 8) for i, text in enumerate(kept)]
        if extra == "series":
            counts = [f"{i + 62} %" for i in range(4)]
            other.extend(t(side + 72, 183 + 20 * i, value, 8) for i, value in enumerate(counts))
            kept.extend(counts)
    elif extra == "margin":
        other = [b"BT /F1 8 Tf 0 1 -1 0 40 487 Tm (Seasonal report on tourism) Tj ET\n"]
        kept = ["Seasonal report on tourism"]
    elif extra == "credit":
        other = [t(side - 7, 253, "Photo by the local club", 8)]
        kept = ["Photo by the local club"]
    elif extra == "paragraph":
        kept = ["On the next day our", "team started work on", "a larger survey and", "printed a register"]
        other = [t(side, 174 + 13 * i, line, 9) for i, line in enumerate(kept)]
    else:
        kept = ["Autumn", "Solstice"]
        left = 263 if before else 202
        if extra == "caption":
            left = 301 if before else 156
        other = [t(left, 253 + 40 * i, text, 8) for i, text in enumerate(kept)]
    rows = [numbers, labels] if numbers_first else [labels, numbers]
    heading = t(275 if before else 59, 95, "Contents", 17, b"F2")
    content = heading + b"".join(rows[0] + other + rows[1])
    path = page(tmp_path / "illustration.pdf", content)
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    search = "\n".join(chunk["text"] for chunk in item.chunks)
    found = [line.strip() for line in doc.content.splitlines() if line.strip()]
    for title, n in zip(TITLES, PAGES):
        expected = f"{n} {title}" if before else f"{title}\t{n}"
        assert found.count(expected) == 1, found
        assert key(expected) in key(search)
    assert all(key(doc.content).count(key(text)) == 1 for text in kept)


@pytest.mark.parametrize("numbers_first", [True, False])
@pytest.mark.parametrize("before", [False, True])
@pytest.mark.parametrize(
    ("heading", "titles", "reverse", "digits"),
    [
        ("תוכן העניינים", ["הבית הישן", "הגשר החדש", "המסלול הארוך", "החדר הכחול", "שער הכניסה"], True, None),
        (
            "المحتويات",
            ["البيت القديم", "الجسر الجديد", "الطريق الطويل", "الغرفة الزرقاء", "بوابة الدخول"],
            False,
            None,
        ),
        ("فهرست مطالب", ["خانه قدیمی", "پل جدید", "جاده طولانی", "اتاق آبی", "در ورودی"], False, None),
        (
            "فهرس",
            ["أرض العنب", "الشارع الأول", "قرية صغيرة", "المحطة الجديدة", "الممر الغربي"],
            False,
            "٠١٢٣٤٥٦٧٨٩",
        ),
        ("فهرست", ["آغاز فصل", "گل سفید", "کشت بهاره", "میوه رسیده", "روز بازار"], False, "۰۱۲۳۴۵۶۷۸۹"),
    ],
    ids=["Hebrew", "Arabic", "Persian", "Arabic digits", "Persian digits"],
)
def test_numbers_in_contents_read_from_the_right(
    tmp_path, heading, titles, reverse, digits, before, numbers_first
):
    from test_pdf_rtl_line import letters, read
    from test_pdf_rtl_shows import show

    numbers = ["3", "6", "12", "16", "23"]
    if digits:
        numbers = [n.translate(str.maketrans("0123456789", digits)) for n in numbers]
    chars = letters([[("R", x)] for x in [*titles, heading, *numbers]])

    def draw(text, x, y, size=10, font="R"):
        return show(
            chars, text[::-1] if reverse else text, x - len(text) * size * 0.6, y, size=size, font=font
        )

    names = [draw(text, 332 if before else 384, 212 - 20 * i) for i, text in enumerate(titles)]
    pages = [show(chars, n, 362 if before else 82, 212 - 20 * i, font="L") for i, n in enumerate(numbers)]
    lines = read(
        tmp_path,
        chars,
        [draw(heading, 384, 262, 17, "B"), *(pages + names if numbers_first else names + pages)],
    )
    assert lines[1:] == [f"{n} {text}" if before else f"{text} {n}" for text, n in zip(titles, numbers)]


@pytest.mark.parametrize("numbers_first", [False, True])
def test_a_caption_beside_the_numbers_must_not_split_a_multiword_contents_heading(tmp_path, numbers_first):
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "brochure.pdf"
    c = Canvas(str(path), pagesize=(612, 782), invariant=1)
    c.setFont("Helvetica-Bold", 17)
    c.drawString(288, 728, "Table of Contents")
    pairs = [
        ("Arriving by train", 4),
        ("Where to register", 7),
        ("The first session", 13),
        ("Garden tours", 19),
        ("Late departures", 26),
        ("Transport home", 41),
    ]
    for numbers in [numbers_first, not numbers_first]:
        c.setFont("Times-Roman", 11)
        for i, (label, n) in enumerate(pairs):
            y = 674 - i * 22
            if numbers:
                c.drawRightString(302, y, str(n))
            else:
                c.drawString(326, y, label)
        if numbers == numbers_first:
            c.setFont("Helvetica", 8)
            c.drawString(220, 619, "Detail of the conference site")
    c.save()
    doc = doctwill.load(path)
    rows = [s.strip("# ") for s in doc.content.splitlines()]
    assert "Table of Contents" in rows
    assert all(rows.count(f"{n} {title}") == 1 for title, n in pairs)
    assert doc.content.count("Detail of the conference site") == 1


@pytest.mark.parametrize("case", ["heading", "unit"])
def test_an_extra_field_or_column_name_is_not_a_detached_caption(tmp_path, case):
    from test_pdf_order import page

    names = [
        "Northern farms",
        "Eastern farms",
        "Southern farms",
        "Western farms",
        "Lowest farms",
        "Highest farms",
    ]
    amounts = [3, 6, 13, 21, 38, 44]
    fields = t(288, 79, "Contents", 16, b"F2")
    if case == "heading":
        fields += t(318, 121, "District", 10, b"F2") + t(280, 121, "Farms", 10, b"F2")
    else:
        fields += b"".join(t(420, 147 + i * 18, "kg", 10) for i in range(len(names)))
    fields += b"".join(t(318, 147 + i * 18, label, 10) for i, label in enumerate(names))
    fields += t(51, 209, "Map of the valley", 8)
    fields += b"".join(t(298 - 5 * len(str(n)), 147 + i * 18, str(n), 10) for i, n in enumerate(amounts))
    text = doctwill.load(page(tmp_path / "loads.pdf", fields)).content
    if case == "heading":
        assert text.index("District") < text.index(names[0])
    else:
        for label in names:
            assert f"{label} kg" in text


def test_a_neighbouring_paragraph_does_not_choose_the_direction_of_the_contents(tmp_path):
    from test_pdf_rtl_line import letters, read
    from test_pdf_rtl_shows import show

    heading = "المحتويات"
    titles = ["البيت القديم", "الجسر الجديد", "الطريق الطويل", "الغرفة الزرقاء", "بوابة الدخول"]
    other = [
        "Our report is available in other",
        "languages at the reading desk.",
        "The library opens every Monday",
        "and on alternate weekends.",
    ]
    numbers = ["3", "6", "12", "16", "23"]
    chars = letters([[("R", x)] for x in titles + numbers + [heading] + other])
    names = [show(chars, s, 332 - len(s) * 6, 212 - i * 20) for i, s in enumerate(titles)]
    pages = [show(chars, n, 362, 212 - i * 20, font="L") for i, n in enumerate(numbers)]
    notes = [show(chars, s, 15, 195 - i * 14, size=8, font="L") for i, s in enumerate(other)]
    lines = read(tmp_path, chars, [show(chars, heading, 284, 262, size=17, font="B"), *pages, *notes, *names])
    for n, title in zip(numbers, titles, strict=True):
        assert lines.count(f"{n} {title}") == 1
    assert all(" ".join(lines).count(text) == 1 for text in other)
