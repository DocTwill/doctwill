"""A Word break belongs in a run. Some generators write it in the paragraph itself; LibreOffice still shows the
break there, so it is read as the same break in a run of its own instead of joining the words around it."""

import pytest
from test_office_text import read, run, word

BREAK = "<w:br/>"
IN_A_RUN = "<w:r><w:br/></w:r>"


@pytest.mark.parametrize(
    "body",
    [
        f"<w:p>{run('Vent')}{{br}}{run('Prestatiekenmerken')}</w:p>",
        f'<w:p>{run("Vent")}<w:bookmarkStart w:id="0" w:name="spec"/>{{br}}{run("Prestatiekenmerken")}</w:p>',
        f'<w:p>{run("Vent")}<w:proofErr w:type="spellStart"/>{{br}}{run("Prestatiekenmerken")}</w:p>',
        f"<w:p>{run('Vent')}</w:p><w:p><w:pPr/>{{br}}{run('Prestatiekenmerken')}</w:p>",
        f"<w:p>{run('Vent')}</w:p><w:p>{{br}}{{br}}{run('Prestatiekenmerken')}</w:p>",
        f'<w:p><w:pPr><w:jc w:val="left"/></w:pPr>{run("Vent")}{{br}}{{br}}{run("Prestatiekenmerken")}</w:p>',
    ],
    ids=[
        "after a run",
        "after a bookmark",
        "after a proofing mark",
        "after empty paragraph properties",
        "two at the start of a paragraph",
        "two between runs",
    ],
)
def test_a_break_written_in_the_paragraph_reads_as_a_break_in_a_run(body):
    expected = read(word(body.format(br=IN_A_RUN))).content
    content = read(word(body.format(br=BREAK))).content
    assert "VentPrestatiekenmerken" not in expected
    assert content == expected


def test_a_document_with_breaks_only_inside_runs_reads_as_before():
    body = "<w:p><w:r><w:t>Na</w:t><w:br/><w:br/><w:t>afloop</w:t></w:r></w:p><w:p><w:r><w:t>library</w:t></w:r></w:p>"
    content = read(word(body)).content
    assert content.split() == ["Na", "afloop", "library"]


def test_runs_without_a_break_still_join_into_one_word():
    content = read(word(f"<w:p>{run('Vent')}{run('Prestatie')}</w:p>")).content
    assert content.strip() == "VentPrestatie"
