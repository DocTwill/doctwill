"""A Type 1 mathematical face can call an opening parenthesis /p and a prime /one."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import cff_program, page


def formula(tmp_path, *, family="TeX-mathA10", embedded=False, mapped=False, subtype="Type1", extra=b""):
    font = f"/Subtype/{subtype}/BaseFont/{family}/FirstChar 65/LastChar 70/Widths[400 400 600 250 750 500]".encode()
    names = [b"p", b"q", b"quotedblleft", b"one", b"Eth", b"circumflex"]
    objects = {}
    if embedded:
        entries = b"".join(b"dup %d /%s put\n" % (code, name) for code, name in enumerate(names, 65))
        program = b"%!PS-AdobeFont-1.0\n/Encoding 256 array\n" + entries + b"readonly def\n"
        font += b"/FontDescriptor 7 0 R"
        objects[7] = b"<</Type/FontDescriptor/FontName/TeX-mathA10/Flags 4/FontFile 8 0 R>>"
        objects[8] = stream(program, b"/Length1 %d" % len(program))
    else:
        font += b"/Encoding<</Differences[65 /" + b"/".join(names) + b"]>>"
    if mapped:
        font += b"/ToUnicode 9 0 R"
        objects[9] = stream(
            to_unicode(b"4 beginbfchar <41><0070> <42><0071> <43><201C> <44><0031> endbfchar")
        )
    font += extra
    shown = (
        b"/Plain 14 Tf (f) Tj /Ink 14 Tf (A) Tj /Plain 14 Tf (x) Tj /Ink 14 Tf (BC) Tj "
        b"/Plain 14 Tf (2x) Tj 0 -23 Td (C) Tj /Ink 14 Tf (DEF) Tj"
    )
    return page(tmp_path / "signs.pdf", font, shown, objects)


def flat(text):
    return "".join(text.split())


@pytest.mark.parametrize("family", ["TeX-mathA10", "ABCDEF+TeX-mathA7", "TeX-mathA12-Regular"])
@pytest.mark.parametrize("embedded", [False, True])
@pytest.mark.parametrize("mapped", [False, True])
def test_formula_glyphs_keep_their_meaning_in_plain_text(tmp_path, family, embedded, mapped):
    path = formula(tmp_path, family=family, embedded=embedded, mapped=mapped)
    doc = doctwill.load(path)
    assert "f(x)=2x" in flat(doc.content)
    assert "C′←×" in flat(doc.content)
    (item,) = doctwill.ingest(path)
    assert "f(x)=2x" in flat(" ".join(chunk["text"] for chunk in item.chunks))
    assert "f(x)=2x" in flat(doctwill.convert(path, to="markdown"))


@pytest.mark.parametrize("font", ["TeX-mathA10Text", "Orchid", "MathArt", "TeX-mathAX10"])
def test_similar_names_do_not_reinterpret_ordinary_letters(tmp_path, font):
    doc = doctwill.load(formula(tmp_path, family=font))
    assert "fpxq" in flat(doc.content)
    assert "C1" in flat(doc.content)


def test_a_named_font_without_glyph_evidence_is_not_enough(tmp_path):
    font = b"/Subtype/Type1/BaseFont/TeX-mathA10/Encoding/WinAnsiEncoding"
    doc = doctwill.load(page(tmp_path / "letters.pdf", font, b"(p1q) Tj"))
    assert "p1q" in doc.content


def test_a_deliberate_unicode_mapping_has_priority(tmp_path):
    names = b"/Subtype/Type1/BaseFont/TeX-mathA10/Encoding<</Differences[65/p/q]>>/ToUnicode 7 0 R"
    table = stream(to_unicode(b"2 beginbfchar <41><27E8> <42><27E9> endbfchar"))
    doc = doctwill.load(page(tmp_path / "better.pdf", names, b"(AB) Tj", {7: table}))
    assert "⟨⟩" in flat(doc.content)


@pytest.mark.parametrize("name, expected", [(b"Z", "⊎"), (b"uni005A", "Z")])
def test_explicit_differences_replace_program_names(tmp_path, name, expected):
    # The name Z is a disjoint union in this font. An explicit Unicode
    # glyph name really is a letter.
    extra = b"/Encoding<</Differences[65/%s]>>" % name
    doc = doctwill.load(formula(tmp_path, embedded=True, extra=extra))
    assert f"f{expected}x)" in flat(doc.content)


@pytest.mark.parametrize(
    "family, expected", [(b"TeX-mathA10", "()"), (b"TeX-mathB10", "⟮⟯"), (b"Ordinary", "pq")]
)
def test_the_same_glyph_names_in_different_cff_faces(tmp_path, family, expected):
    font = b"/Subtype/Type1/BaseFont/%s/FontDescriptor 7 0 R" % family
    data = stream(cff_program(names=(b"p", b"q")), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/%s/Flags 4/FontFile3 8 0 R>>" % family
    doc = doctwill.load(page(tmp_path / "signs.pdf", font, b"(PQ) Tj", {7: descriptor, 8: data}))
    assert flat(doc.content) == expected


def test_a_large_delimiter_and_ordinary_letters(tmp_path):
    font = b"/Subtype/Type1/BaseFont/TeX-mathX12/Encoding<</Differences[65/circumflex/plus]>>"
    doc = doctwill.load(page(tmp_path / "large.pdf", font, b"(A) Tj /Plain 14 Tf (x) Tj /Ink 14 Tf (B) Tj"))
    assert "(x}" in flat(doc.content)
