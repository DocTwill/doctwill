"""RTF 1.9.1, Style Sheet. All documents are generated here."""

import doctwill


def read(body):
    data = (r"{\rtf1\ansi\ansicpg1252 " + body + "}").encode("ascii")
    return doctwill.load_bytes("styles.rtf", data)


def told(doc):
    return [warning for warning in doc.warnings if "style sheet" in warning]


def test_a_style_sheet_that_holds_paragraphs_tells_how_many_words_it_left_out():
    # A damaged file whose body stands inside the style sheet: the entry that the first
    # paragraph mark ends counts too (4 words), then 4 and 3 more; a semicolon parts words.
    doc = read(
        r"{\stylesheet{\s0\widctlpar Normal;}{\s1\pard\li0 heading 1;}"
        r"{\s2 Die Kinder lernen gern\par Zweiter Absatz;mit Semikolon\par}"
        r"\pard Nach dem Stil\par}"
        r"\pard Der Text danach\par"
    )
    assert told(doc) == ["Left out 11 words that stand in a damaged style sheet."]
    assert "Der Text danach" in doc.content
    assert "Kinder" not in doc.content and "Semikolon" not in doc.content


def test_a_sound_style_sheet_tells_nothing():
    doc = read(
        r"{\stylesheet{\s0\widctlpar Normal;}{\s1\pard\li0\outlinelevel0 heading 1;}}"
        r"\pard\s1 Titel\par\pard\s0 Inhalt des Absatzes\par"
    )
    assert not told(doc)
    assert "Titel" in doc.content and "Inhalt des Absatzes" in doc.content


def test_hidden_stylesheet_styles_and_inheritance_hide_text_unless_overridden():
    doc = read(
        r"{\stylesheet"
        r"{\s0 Normal;}"
        r"{\s1\v HiddenPara;}"
        r"{\s2\sbasedon1 InheritedHiddenPara;}"
        r"{\s3\sbasedon1\v0 ShownOverridePara;}"
        r"{\*\cs10\v HiddenChar;}"
        r"{\*\cs11\sbasedon10 InheritedHiddenChar;}"
        r"}"
        r"\pard SEENlead {\cs10 LEAKchar} {\cs11 LEAKcharinh} {\cs10\v0 SEENcharover}\par"
        r"\pard\s1 LEAKpara \plain LEAKparaplain {\v0 SEENparaover}\par"
        r"\pard\s2 LEAKparainh\par"
        r"\pard\s3 SEENoverride\par"
        r"\pard SEENtail\par"
    )
    for seen in ("SEENlead", "SEENcharover", "SEENparaover", "SEENoverride", "SEENtail"):
        assert seen in doc.content
    assert "LEAK" not in doc.content


def test_the_tables_that_macos_adds_hold_no_words():
    doc = read(
        r"{\colortbl;\red0\green0\blue0;}{\*\expandedcolortbl;;}"
        r"{\*\listtable{\list{\listlevel\levelnfc23{\*\levelmarker \{disc\}}{\leveltext\'01\uc0\u8226 ;}{\levelnumbers;}}}}"
        r"\pard Text\par"
    )
    assert (doc.content, doc.warnings) == ("Text", [])
