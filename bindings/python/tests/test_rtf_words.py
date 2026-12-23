"""Words of an RTF file that say what the reader passes over: borders, widths, fonts, languages."""

import time

import doctwill
import pytest

# As Word writes them around each cell and each piece of text.
CELL = (
    r"\clvertalc\clbrdrt\brdrs\brdrw10\brdrcf1 \clbrdrl\brdrnone \cltxlrtb\clftsWidth3\clwWidth2400\clpadt15"
)
TEXT = r"\rtlch\fcs1 \af31\afs20\alang1025 \ltrch\fcs0 \lang2057\langfe1033\langnp2057\insrsid42\charrsid7 "
TABLE = (
    r"\trowd\clvmgf{cell}\cellx2000{cell}\cellx4000{cell}\cellx6000"
    r"\pard\intbl {text}Coast\cell {text}Oslo\cell {{{text}\b 12}}\cell\row"
    r"\trowd\clvmrg{cell}\cellx2000\clmgf{cell}\cellx4000\clmrg{cell}\cellx6000"
    r"\pard\intbl {text}\cell {text}Narvik\cell\cell\row\pard "
)


def read(tmp_path, body):
    path = tmp_path / "a.rtf"
    path.write_text(r"{\rtf1\ansi " + body + "}")
    return doctwill.load(path)


@pytest.mark.parametrize("body", [r"One {text}two\par Three{text}\par ", TABLE])
def test_words_that_say_nothing_here_change_nothing(tmp_path, body):
    full = read(tmp_path, body.format(text=TEXT, cell=CELL))
    bare = read(tmp_path, body.format(text="", cell=""))
    assert full.content == bare.content
    assert full.tables == bare.tables
    assert not full.warnings


def test_merged_cells_stay_merged_among_them(tmp_path):
    (table,) = read(tmp_path, TABLE.format(text=TEXT, cell=CELL)).tables
    merges = [(m["row"], m["column"], m["rowspan"], m["colspan"]) for m in table["merges"]]
    assert sorted(merges) == [(1, 1, 2, 1), (2, 2, 1, 2)]


def test_a_group_of_an_unknown_kind_is_still_left_out(tmp_path):
    # The star says that readers which do not know the word skip the group.
    document = read(tmp_path, r"One {\*\langfoo two }{\*\brdrfoo three }{\langfoo four}\par ")
    assert document.content == "One four"
    assert document.warnings


@pytest.mark.parametrize("edge", ["pmartab", "pindtab"])
def test_a_tab_to_an_edge_of_the_page_parts_two_words(tmp_path, edge):
    """As Word writes a line above the page with a part at the left, one in the middle and one at the right."""
    line = rf"{{\header Trial 7{{\ptablnone \{edge}qc }}Draft{{\ptabldot \{edge}qr }}May 2020\par}}Dose\par "
    assert read(tmp_path, line).content == "Dose\n\nTrial 7\tDraft\tMay 2020"


def fields(line):
    """Each `{ code | result }` as the groups of a field."""
    marks = {"{": r"{\field{\*\fldinst {", "|": r"}}{\fldrslt {", "}": "}}}", "\\": r"\\"}
    return "".join(marks.get(sign, sign) for sign in line)


@pytest.mark.parametrize(
    ("line", "shown"),
    [
        # The reading above a word, as Word and LibreOffice write it.
        (
            r'Go { EQ \* jc2 \* "Font:MS Mincho" \* hps10 \o\ad(\s\up 9(kana),KANJI)|} now',
            "Go KANJI(kana) now",
        ),
        (r"Half: { EQ \f({ REF a |1},2)}", "Half: 1/2"),
        (r"Half: { EQ \f(1,2) |0.5}", "Half: 0.5"),
        (r"See { GOTOBUTTON page2 { EQ \f(1,{ REF a |2})|} there|}", "See 1/2 there"),
        # The link of a form of the British government.
        (
            '{ MACROBUTTON FollowHLink { HYPERLINK "http://example.org/a" |Equality test guide}|}',
            "Equality test guide",
        ),
        ("Made of { MACROBUTTON  AcceptAllChangesInDoc 75|}% old paper", "Made of 75% old paper"),
        ("Purpose\t{ GOTOBUTTON _Toc1  { PAGEREF _Toc1 |7}}", "Purpose\t7"),
        (r"See { GOTOBUTTON ZEqn7 \* MERGEFORMAT { REF ZEqn7 |(2.1)}} too", "See (2.1) too"),
        ("Press { GOTOBUTTON page2 Go to { REF a |page 2} now} here", "Press Go to page 2 now here"),
        # The target is no text, wherever it comes from, nor is what stands in the code of another field.
        ("Press { GOTOBUTTON page2 }here", "Press here"),
        ("Press { GOTOBUTTON { REF a |LEAK two} }here", "Press here"),
        (r"Press { MACROBUTTON  \* MERGEFORMAT |}here", "Press here"),
        ("Pay { IF { GOTOBUTTON a { REF b |LEAK}} = 1 |no} tax", "Pay no tax"),
    ],
)
def test_the_text_of_a_button_or_an_equation_stands_in_its_code(tmp_path, line, shown):
    document = read(tmp_path, fields(line).replace("\t", r"\tab ") + r"\par ")
    assert document.content.replace("\\", "") == shown
    assert not document.warnings


def test_hidden_words_in_the_code_of_a_button_stay_out(tmp_path):
    code = (
        r"{ GOTOBUTTON a SEEN one, }{\v LEAK a, }"
        + fields("{ REF a |")
        + r"\v LEAK b}}}"
        + fields("{ REF b |SEEN two}")
    )
    inner = r"{ GOTOBUTTON a SEEN one, }" + fields("{ REF b |SEEN two}") + fields("{ REF a |") + r"\v LEAK}}}"
    for button in (code, inner):
        document = read(tmp_path, r"Go {\field{\*\fldinst " + button + r"}{\fldrslt }} now\par ")
        assert document.content == "Go SEEN one, SEEN two now"
        assert document.metadata["hidden_content"] == {"text": 1}


def test_fields_that_lie_in_each_other_without_end(tmp_path):
    """Each hands its result up to the one around it, so the whole must not grow with their number."""
    result = "x" * 1_000_000
    body = (
        r"{\field{\*\fldinst GOTOBUTTON a "
        + r"{\field{\*\fldinst REF}{\fldrslt y" * 3000
        + result
        + "}}" * 3000
        + "}}"
    )
    start = time.perf_counter()
    document = read(tmp_path, body + r" End\par ")
    assert time.perf_counter() - start < 4
    assert document.content.endswith("End")
