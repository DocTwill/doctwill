"""Only visible Office placements can supply link or picture evidence."""

import json

import doctwill
import pytest
from test_hidden_pictures import anchored, document, drawing, para, shown
from test_hidden_pictures import deck as presentation
from test_hidden_pictures import run as frame
from test_hidden_pictures import word as pictures
from test_office_text import OFFICE, deck, paragraph, replaced, run, word
from test_slide_sight import BOX, OVER, box, picture, slides


def read(path, key):
    doc = doctwill.load(path)
    expected = doc.metadata[key]
    (one,) = doctwill.ingest(path)
    first, second = doctwill.ingest([path, path], workers=2)
    converted = json.loads(doctwill.convert(path, to="json"))
    chunks = doctwill.convert(path, to="chunks", extract_images=key == "pictures")
    assert chunks.metadata[key] == converted["metadata"][key]
    assert (
        one.metadata[key]
        == expected
        == first.metadata[key]
        == second.metadata[key]
        == converted["metadata"][key]
    )
    assert "LEAK" not in str(expected)
    return expected


def test_hidden_and_covered_word_pictures_have_no_file_names(tmp_path):
    path = tmp_path / "illustrated.docx"
    path.write_bytes(document())
    found = read(path, "pictures")
    assert sorted(item["name"] for item in found) == [f"{i}.png" for i in range(1, 5)]
    assert all(item["element"] >= 1 for item in found)
    assert doctwill.load(path, extract_images=True).metadata["pictures"] == found
    assert "1.png" not in doctwill.load(path).content


def test_hidden_groups_and_slides_do_not_name_pictures(tmp_path):
    path = tmp_path / "illustrated.pptx"
    path.write_bytes(presentation())
    assert read(path, "pictures") == [{"slide": 1, "name": "image1.png"}]


def test_a_picture_with_one_covered_placement_keeps_its_other_placement(tmp_path):
    path = tmp_path / "plan.pptx"
    path.write_bytes(slides(picture(BOX) + box(OVER, "Plan"), picture(BOX), image=shown()))
    assert read(path, "pictures") == [{"slide": 2, "name": "image1.png"}]


def test_an_unused_picture_with_identical_bytes_cannot_give_a_spurious_name(tmp_path):
    path = tmp_path / "two.docx"
    data = shown()
    path.write_bytes(
        pictures([para(frame("<w:t>Text</w:t>")), para(frame(drawing(1, "Diagram")))], {1: data, 2: data})
    )
    doc = doctwill.load(path)
    assert "pictures" not in doc.metadata


def test_multirun_link_labels_and_hidden_links(tmp_path):
    jump = '<w:hyperlink r:id="{}">{}</w:hyperlink>'.format
    body = paragraph(jump("manual", run("Pump ") + run("guide", "<w:b/>")))
    body += paragraph(jump("other", run("LEAK", "<w:vanish/>")))
    body += paragraph(run("[Typed](https://example.org/not-a-link)"))
    path = tmp_path / "guide.docx"
    url = "https://example.org/manual"
    path.write_bytes(word(body, links=[("manual", url), ("other", "https://example.org/LEAK")]))
    result = read(path, "links")
    assert [(item["text"], item["address"]) for item in result] == [("Pump guide", url)]
    assert result[0]["element"] >= 1


def test_a_click_target_on_a_slide_retains_its_slide_and_words(tmp_path):
    shape = (
        '<p:sp><p:nvSpPr><p:cNvPr id="5" name="Button"><a:hlinkClick r:id="go"/></p:cNvPr>'
        "<p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>"
        "<a:p><a:r><a:t>Open catalog</a:t></a:r></a:p></p:txBody></p:sp>"
    )
    url = "https://example.org/list"
    rel = f'<Relationship Id="go" Type="{OFFICE}/hyperlink" Target="{url}" TargetMode="External"/>'
    path = tmp_path / "buttons.pptx"
    path.write_bytes(
        replaced(
            deck(shape),
            "ppt/slides/_rels/slide1.xml.rels",
            lambda s: s.replace("</Relationships>", rel + "</Relationships>"),
        )
    )
    assert read(path, "links") == [{"slide": 1, "text": "Open catalog", "address": url}]


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_workbook_picture_names_use_visible_anchors_only(tmp_path, fmt):
    path = tmp_path / f"anchors.{fmt}"
    path.write_bytes(anchored(fmt))
    found = read(path, "pictures")
    assert [(p["name"], p["sheet"], p.get("cell")) for p in found] == [
        (f"image{n}.png", "Shown", cell) for n, cell in enumerate(["B2", "K5", "N5", "B10", "Q6", None], 1)
    ]
    assert doctwill.load(path, extract_images=True).metadata["pictures"] == found


def test_references_have_a_separate_bound_and_never_replace_the_text(tmp_path):
    rows = [("link" + str(i), "https://example.org/guide/" + str(i)) for i in range(20)]
    line = paragraph(" ".join(f'<w:hyperlink r:id="{key}">{run("Open")}</w:hyperlink>' for key, _ in rows))
    path = tmp_path / "bounded.docx"
    path.write_bytes(word(line, links=rows))
    doc = doctwill.load(path, max_blocks=3)
    assert doc.content.count("Open") == 20
    assert len(doc.metadata["links"]) == 3
    assert doc.metadata["references_truncated"]
    assert any("inventory" in note for note in doc.warnings)
