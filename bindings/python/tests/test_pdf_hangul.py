"""Word gaps written as advances between Korean syllables."""

import doctwill
import pytest
from test_pdf_characters import array, codes, stream, to_unicode
from test_pdf_mapping import composite, page


def positioned(tmp_path, words, em, gap):
    signs = "".join(sorted(set("".join(words))))
    mapping = to_unicode(array(b" ", signs=signs, width=2), width=2)
    font = composite(extra=b"/ToUnicode 7 0 R").replace(b"/DW 600", b"/DW 1000")
    ops = [b"/Ink %g Tf 99.98 Tz" % em]
    for i, word in enumerate(words):
        if i:
            ops.append(b"%g 0 Td" % (em * (1 + gap)))
        for j, char in enumerate(word):
            if j:
                ops.append(b"%g 0 Td" % em)
            ops.append(codes(char, signs=signs, width=2) + b" Tj")
    path = page(tmp_path / "line.pdf", font, b" ".join(ops), {7: stream(mapping)})
    return " ".join(doctwill.load(path).content.lstrip("# ").split())


@pytest.mark.parametrize("em", [6, 12, 24])
def test_hangul_words_are_separated_only_at_a_word_gap(tmp_path, em):
    words = ["작은", "새가", "날아갑니다"]
    assert positioned(tmp_path, words, em, 0.5) == " ".join(words)
    assert positioned(tmp_path, words, em, 0) == "".join(words)
    assert positioned(tmp_path, ["花", "鳥"], em, 0) == "花鳥"
