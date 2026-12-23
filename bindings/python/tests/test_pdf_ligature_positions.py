"""The leading move of a marked glyph belongs before its replacement text."""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, actual, stream, write


def typeset(tmp_path, shown, *, size=12, turned=False):
    # Two embedded subsets of the same face. In the second, a ligature
    # is a single character code whose ActualText spells its letters.
    scale = 12 // size
    tm = b"0 %d -%d 0 72 96" % (scale, scale) if turned else b"%d 0 0 %d 72 680" % (scale, scale)
    ops = b"BT " + tm + b" Tm /Main # Tf " + shown + b" ET"
    glyphs = (
        b"<</Type/Font/Subtype/Type1/BaseFont/QWERTY+Usual/FirstChar 0/LastChar 4"
        b"/Widths[300 740.5 598.3 523.7 550]/ToUnicode 8 0 R/FontDescriptor 6 0 R>>"
    )
    cmap = (
        b"begincmap\n1 begincodespacerange\n<00> <ff>\nendcodespacerange\n"
        b"4 beginbfchar\n<01> <fb03>\n<02> <fb00>\n<03> <fb01>\n<04> <fb02>\nendbfchar\nendcmap"
    )
    obj = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</Main 5 0 R/Extra 7 0 R>>>>>>",
        4: stream(ops.replace(b"#", str(size).encode())),
        5: USUAL,
        6: DESCRIPTOR,
        7: glyphs,
        8: stream(cmap),
    }
    path = write(tmp_path / "typeset.pdf", obj)
    return " ".join(doctwill.load(path).content.split())


@pytest.mark.parametrize("size", [1, 12])
@pytest.mark.parametrize("turned", [False, True])
@pytest.mark.parametrize("move", [b"-310", b"() -310", b"<> -180 <> -130"])
def test_gap_before_first_glyph_is_outside_actual_text(tmp_path, size, turned, move):
    shown = (
        b"(Cli) Tj /Extra # Tf "
        + actual("ff")
        + b"<02> Tj EMC "
        + actual("fi")
        + b"["
        + move
        + b"<03>] TJ EMC /Main # Tf (res) Tj /Extra # Tf "
        + actual("fl")
        + b"["
        + move
        + b"<04>] TJ EMC /Main # Tf (are) Tj"
    )
    assert typeset(tmp_path, shown, size=size, turned=turned) == "Cliff fires flare"


@pytest.mark.parametrize("lead", [b"", b"<> 24", b"-25", b"-260 <> 260"])
def test_a_move_inside_a_word_does_not_introduce_a_space(tmp_path, lead):
    shown = b"(More e) Tj /Extra # Tf " + actual("ffi") + b"[" + lead + b"<01>] TJ EMC /Main # Tf (cient) Tj"
    assert typeset(tmp_path, shown) == "More efficient"


def test_internal_offsets_and_multiple_show_operations_share_one_replacement(tmp_path):
    shown = b"(With) Tj " + actual("fine") + b"[<> -320 (f) -330 (i)] TJ [(n\\351)] TJ EMC ( print) Tj"
    assert typeset(tmp_path, shown) == "With fine print"


def test_an_inline_ligature_cannot_divide_the_page_into_columns(tmp_path):
    # The two shorter lines underneath end below a font switch inside
    # the word. It must stay in one run before the column pass.
    title = b" -180 ".join(b"(" + bytes([c]) + b")" for c in b"DETAILED DESCRIPTION OF CONTROLS")
    shown = (
        b"[" + title + b"] TJ ET BT /Main 12 Tf 88 646 Td "
        b"(The technicians say the drive is e) Tj /Extra 12 Tf "
        + actual("ffi")
        + b"<01> Tj EMC /Main 12 Tf (cient, the engine drives both pumps.) Tj "
        b"ET BT /Main 12 Tf 88 626 Td (Mode specifications and spare parts) Tj "
        b"ET BT /Main 12 Tf 88 608 Td (Mode adjustments in the workshop) Tj "
        b"ET BT /Main 12 Tf 72 420 Td (The remaining data are reported separately.) Tj"
    )
    assert "drive is efficient, the engine" in typeset(tmp_path, shown)


def test_the_gap_in_front_of_a_non_ascii_replacement_also_counts(tmp_path):
    shown = b"(Analyse) Tj " + actual("élève") + b"[() -340 (eleve)] TJ EMC ( suivant) Tj"
    assert typeset(tmp_path, shown) == "Analyse élève suivant"
