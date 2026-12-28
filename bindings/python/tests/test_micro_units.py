"""Search treats equivalent micro units alike, preserving cited text and Greek words."""

import doctwill
import pytest


@pytest.mark.parametrize("unit", ["m", "m²", "g", "s", "L", "A", "F", "mol", "Hz", "Ω"])
def test_both_spellings_recall_the_same_measurement(unit):
    docs = [f"Sample {n} contains 5 {sign}{unit}" for n, sign in enumerate(("µ", "μ"))]
    for sign in ("µ", "μ"):
        query = doctwill.index_text(sign + unit)
        assert sum(query in doctwill.index_text(doc) for doc in docs) == 2


@pytest.mark.parametrize("word", ["μ", "μικρό", "μmolten", "aμm", "μm_extra", "`5 µm`", "µ"])
def test_other_words_and_code_are_preserved(word):
    assert doctwill.index_text(word) == word
