"""Infer Indic vowel order only within a font that shows unambiguous visual-order words."""

import doctwill
import pytest
from test_pdf_vowel_signs import Face, apart, read

PAIRS = [
    ("िशव िवकास ित्र दिलतो", "शिव विकास त्रि दलितो"),
    ("ਿਸਰ ਿਦਨ ਿਕਤਾਬ", "ਸਿਰ ਦਿਨ ਕਿਤਾਬ"),
    ("િશવ િવકાસ િક્ર", "શિવ વિકાસ ક્રિ"),
    ("िक़ला िनशान िक्\u200dष", "क़िला निशान क्\u200dषि"),
]


def draw(text):
    return [(c, 0 if c in "਼़઼्੍્\u200d" else 0.25 if c == " " else 0.55) for c in text]


def together(text):
    font = Face()
    codes = b"".join(font.code(*pair) for pair in draw(text))
    return font, b"<%s> Tj" % codes


@pytest.mark.parametrize("written,expected", PAIRS)
@pytest.mark.parametrize("separate", [False, True])
def test_the_sign_follows_its_whole_consonant_group(tmp_path, written, expected, separate):
    font, shown = apart(draw(written)) if separate else together(written)
    path = font.write(tmp_path / "words.pdf", shown)
    assert doctwill.load(path).content.strip() == expected
    (item,) = doctwill.ingest(path)
    assert expected in "\n".join(packet["text"] for packet in item.chunks)


@pytest.mark.parametrize(
    "text",
    [
        "शिव विकास दलितो",
        "िशव दिलतो",
        "िशव िवकास अग्नि",
        "ਿਸਰ ਿਦਨ ਜਿ",
        "િશવ િવકાસ કિ",
        "िशव िवकास ਿਦਨ",
    ],
)
def test_no_reordering_without_repeated_evidence_in_the_same_script(tmp_path, text):
    expected = "शिव विकास ਿਦਨ" if text == "िशव िवकास ਿਦਨ" else text
    assert read(tmp_path, *together(text)) == expected


@pytest.mark.parametrize("base,sign", [("ਨ", "ੂੰ"), ("ક", "ું"), ("ग", "ु")])
@pytest.mark.parametrize("space", [0, 0.04, 0.25, 0.55])
def test_only_a_nondisplacing_blank_can_leave_a_mark_stranded(tmp_path, base, sign, space):
    font = Face({"gap": " "})
    data = [(base, 0.55), ("gap", space), *((c, 0.0) for c in sign)]
    codes = b"".join(font.code(c, w) for c, w in data)
    result = read(tmp_path, font, b"<%s> Tj" % codes)
    assert result == base + ("" if space < 0.1 else " ") + sign


def test_the_evidence_stays_in_its_font(tmp_path):
    from test_pdf_characters import stream, to_unicode
    from test_pdf_mapping import composite, page

    def encoded(text, first):
        letters = sorted(set(text))
        pairs = b"\n".join(b"<%04x><%04x>" % (first + i, ord(c)) for i, c in enumerate(letters))
        data = b"%d beginbfchar\n" % len(letters) + pairs + b"\nendbfchar"
        text = b"".join(b"%04x" % (first + letters.index(c)) for c in text)
        return text, stream(to_unicode(data, width=2))

    a, names = encoded("िशव िवकास दिलतो", 16)
    b, other = encoded("शिव विकास अग्नि", 130)
    drawing = b"<%s> Tj 0 -32 Td /Plain 14 Tf <%s> Tj" % (a, b)
    first = composite(extra=b"/ToUnicode 7 0 R")
    second = composite(extra=b"/ToUnicode 8 0 R")
    parts = {6: b"<</Type/Font" + second + b">>", 7: names, 8: other}
    doc = doctwill.load(page(tmp_path / "subset.pdf", first, drawing, parts))
    assert doc.content.split() == ["शिव", "विकास", "दलितो", "शिव", "विकास", "अग्नि"]


@pytest.mark.parametrize("tail", ["िक्", "िकं", "िका", "िक़्"])
def test_unfinished_clusters_are_never_guessed(tmp_path, tail):
    expected = "किं" if tail == "िकं" else tail
    assert read(tmp_path, *together("िशव िवकास " + tail)) == "शिव विकास " + expected
