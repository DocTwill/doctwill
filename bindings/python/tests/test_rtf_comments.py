"""RTF 1.9.1, Comments (Annotations). All documents are generated here."""

import doctwill
import pytest


def read(body, **options):
    data = (r"{\rtf1\ansi\ansicpg1252 " + body + "}").encode("ascii")
    return doctwill.load_bytes("comments.rtf", data, **options)


def test_comments_preserve_the_anchor_word_and_use_the_author_once():
    doc = read(
        r"Re{\*\atrfstart 723}vi{\*\atrfend 723}"
        r"{\v{\*\atnid XY}{\*\atnauthor Zo\'eb \u26519?}\chatn "
        r"{\*\annotation{\*\atnref 723}{\*\atndate 123}{\*\atnparent 18}"
        r"\pard\plain {\chatn }V\'e9rifier {\b lundi}.\par \u26085?\u26412?}}"
        r"sion{\*\annotation Sans nom}.\par Fin"
    )
    assert doc.content == (
        "Revision.\n\nFin\n\n**Comment (Zoë 林):** Vérifier **lundi**.\n\n日本\n\n**Comment:** Sans nom"
    )
    assert not doc.warnings and "hidden_content" not in doc.metadata
    texts = [doc.content.encode()[b["start"] : b["end"]].decode() for b in doc.blocks]
    assert texts[2] == "**Comment (Zoë 林):** Vérifier **lundi**."
    assert all(b["kind"] == "text" for b in doc.blocks)


def test_notes_frames_headers_and_comments_keep_separate_text():
    doc = read(
        r"{\header En-t\'eate}{\header En-t\'eate}{\footer Bas}"
        r"Test{\*\atnauthor A}{\*\annotation Une note}"
        r"{\super\chftn}{\footnote\chftn Source}"
        r"{\shp{\*\shpinst{\shptxt Cadre}}{\shprslt Copie}}"
    )
    assert doc.content == ("Test[^1]\n\nCadre\n\n[^1]: Source\n\n**Comment (A):** Une note\n\nEn-tête\n\nBas")
    assert not doc.warnings


def test_nonprinting_destinations_report_text_without_disclosing_it():
    doc = read(
        r"left{\*\newstory \u26085?{\b nested}{\*\ud bad}{\*\annotation bad}}"
        r"{\*\second \'e9}{\xe index}{\tc toc}{\ftnsep separator}"
        r"{\*\empty \b }{\*\raw\bin4 xxxx}{\*\bkmkstart tag}"
        r"{\*\themedata deadbeef}{\*\bkmkend tag}right"
    )
    assert doc.content == "leftright"
    assert len(doc.warnings) == 1
    assert "2 unsupported RTF" in doc.warnings[0]
    for private in ("nested", "index", "toc", "separator", "newstory", "bad"):
        assert private not in str(doc.warnings) + str(doc.metadata)


def test_only_visible_comment_text_counts_and_no_orphan_name_is_reused():
    doc = read(
        r"Vis{\*\atnauthor Lost}{\*\annotation {\v secret}}"
        r"{\*\atnauthor Stale}ible{\annotation keep {\deleted hidden}}"
        r"{\deleted{\*\atnauthor Removed}{\*\annotation\plain gone}}"
        r"{\v\footnote Private}{\*\annotation }"
    )
    assert doc.content == "Visible\n\n**Comment:** keep"
    assert doc.metadata["hidden_content"]["text"] == 4
    assert not doc.warnings


def test_no_warning_for_empty_destinations_or_alternate_copies():
    doc = read(
        r"hi{\*\unsupported\bin4 {}ab}{\*\empty {\b }}{\upr{old}{\*\ud new}}"
        r"{\*\atnauthor Missing}{\*\annotation }{\*\annotation\plain Bien}"
    )
    assert doc.content == "hinew\n\n**Comment:** Bien"
    assert not doc.warnings


def test_omitted_text_boxes_are_reported_without_reviving_their_children():
    doc = read(
        r"Body{\shp{\*\shpinst{\sp{\sn fHidden}{\sv 1}}{\shptxt Hidden box}}}"
        r"{\shp{\*\shpinst{\sp{\sn fHidden}{\sv 0}}{\shptxt Visible box}}}"
    )
    assert doc.content == "Body\n\nVisible box"
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert not doc.warnings


def test_comment_limits_and_incomplete_groups():
    with pytest.raises(doctwill.LimitError, match="max_output_bytes"):
        read(r"One{\*\atnauthor " + "a" * 120 + r"}{\*\annotation Two}", max_output_bytes=40)
    doc = read(r"One{\*\annotation Two")
    assert doc.content == "One\n\n**Comment:** Two"
    assert any("incomplete" in w for w in doc.warnings)


def test_a_group_of_shapes_only_reads_visible_text_boxes():
    doc = read(
        r"Caption{\*\shpgrp{\shp{\*\shpinst{\shptxt Oui}}}"
        r"{\shp{\*\shpinst{\sp{\sn fHidden}{\sv 1}}{\shptxt Non}}}}"
    )
    assert doc.content == "Caption\n\nOui"
    assert doc.metadata["hidden_content"] == {"text": 1}
    assert not doc.warnings


@pytest.mark.parametrize(
    "header",
    [
        r"{\fonttbl{\f0\fswiss Arial;}}{\*\generator Riched20 10.0.19041}\viewkind4\uc1",
        r"{\*\generator LibreOffice/7.6}{\*\userprops}{\*\pgdsctbl{\pgdsc0 Default Page Style;}}",
        (
            r"{\*\fchars !).}{\*\lchars $([}{\*\docvar {Name}{Value}}{\*\mmathPr\mmathFont34}"
            r"{\*\userprops{\propname Colour}\proptype30{\staticval bleu}}{\*\template C:\\a.dot}{\xe index}"
        ),
        (
            r"{\*\xmlopen namespace}{\*\xmlattrname key}{\*\xmlattrvalue attr}{\*\protusertbl Owner}"
            r"{\*\revtbl Author;}{\*\ffhelptext Instructions}{\aftncn next}{\ftnsep marker}{\tcn contents}"
        ),
    ],
)
def test_nonprinting_properties_and_indexes_are_not_missing_text(header):
    doc = read(header + r"\pard Hello\par")
    assert doc.content == "Hello"
    assert not doc.warnings and "hidden_content" not in doc.metadata


def test_unsupported_nested_comment_with_text_is_reported():
    doc = read(r"Body{\footnote Note{\*\annotation aside}}")
    assert doc.content == "Body\n\nNote"
    assert len(doc.warnings) == 1 and "1 unsupported RTF" in doc.warnings[0]


def test_stray_shape_property_in_a_paragraph_cannot_swallow_later_rows():
    doc = read(
        r"\trowd\cellx900\cellx1800\pard\plain\sp\intbl \u33590?\cell 7\cell\row "
        r"\pard\intbl Dos\cell 8\cell\row\pard Fin{\sp{\sn key}{\sv private}}"
    )
    assert "| 茶 | 7 |" in doc.content and "| Dos | 8 |" in doc.content
    assert doc.content.endswith("Fin") and not doc.warnings


def test_table_records_in_a_damaged_shape_are_recovered_without_its_other_text():
    rows = r"\trowd\cellx500\cellx1200\pard\intbl \u27700?\cell 30\cell\row"
    doc = read(
        r"Start{\shp{\*\shpinst{broken " + rows + r"\pard private\par}}}"
        r"{\shp{\*\shpinst{\sp{\sn fHidden}{\sv 1}}{broken " + rows + r"}}}"
        r"{\shp{\*\shpinst{\sp{\sn special}{\sv " + rows + r"}}}}"
    )
    assert doc.content.count("| 水 | 30 |") == 1
    assert len(doc.tables) == 1 and "private" not in doc.content
    assert any("Recovered an RTF table" in w for w in doc.warnings)


def test_math_runs_and_printed_fallbacks_survive_once():
    doc = read(
        r"{\mmath{\*\moMathPara{\moMathParaPr private}{\*\moMath{\mr x}{\mr +}{\mr y}}}"
        r"{\mmathPict old}}\par "
        r"{\*\object{\*\objdata 1234}{\*\result Copie}}\par "
        r"{\shp{\shprslt Ancien}}{\shp{\*\shpinst{\shptxt Nouveau}}{\shprslt Double}}"
        r"{\*\background{\shp{\*\shpinst{\shptxt Fond}}}}"
    )
    assert doc.content.split() == ["x+y", "Copie", "Ancien", "Nouveau", "Fond"]
    assert not doc.warnings


def test_math_delimiters_and_cells_preserve_the_separate_operands():
    doc = read(
        r"{\*\moMathPara{\*\moMath{\md{\mdPr{\mbegChr [}{\mendChr ]}}"
        r"{\me{\mr a}}{\me{\mr b}}}}{\*\moMath{\mm{\mmPr{\mcount 200}}"
        r"{\mmr{\me 1}{\me 2}}{\mmr{\me 3}{\me 4}}}}}"
    )
    assert doc.content == "[a|b]\n[1 2] [3 4]"


def test_broken_double_byte_font_uses_ansi_only_for_a_single_byte_run():
    doc = read(
        r"{\fonttbl{\f5\fnil\fcharset128 Sans;}}"
        r"{\loch\f5 caf\'e9} {\dbch\f5 \'82\'a0} {\dbch\f5 \'e9}"
    )
    assert doc.content == "café あ �"
    assert any("932" in warning for warning in doc.warnings)
