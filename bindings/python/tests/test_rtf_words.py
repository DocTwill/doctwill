"""Words of an RTF file that say what the reader passes over: borders, widths, fonts, languages."""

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
