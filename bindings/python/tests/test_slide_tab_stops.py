import doctwill
import pytest
from pptx import Presentation
from pptx.oxml import parse_xml
from pptx.oxml.ns import nsdecls


@pytest.mark.parametrize("setting", ["aligned", "mixed", "indent", "one", "default"])
def test_slide_tab_stops_describe_a_table(tmp_path, setting):
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    text = slide.shapes.add_textbox(200000, 200000, 7000000, 3400000).text_frame
    rows = ["District\tWidth\tLength", "Ridge\t12\t21", "Valley\t25\t32"]
    if setting == "one":
        rows = rows[:1]
    if setting == "indent":
        rows = ["\t" + x for x in rows]
    for i, row in enumerate(rows):
        p = text.add_paragraph() if i else text.paragraphs[0]
        if setting != "default":
            stop = 2800000 if setting == "mixed" and i == 1 else 2300000
            p._p.get_or_add_pPr().append(
                parse_xml(f'<a:tabLst {nsdecls("a")}><a:tab pos="{stop}"/><a:tab pos="4500000"/></a:tabLst>')
            )
        p.text = row
    path = tmp_path / "districts.pptx"
    deck.save(path)
    doc = doctwill.load(path)
    assert doc.content.count("District") == 1
    assert len(doc.tables) == int(setting == "aligned"), doc.content
    if setting == "aligned":
        assert "| Ridge | 12 | 21 |" in doc.content
        assert doc.tables[0]["source"]["slide"] == 1
        (item,) = doctwill.ingest(path)
        assert any("Valley" in c["text"] for c in item.chunks)
