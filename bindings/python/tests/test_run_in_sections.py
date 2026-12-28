import doctwill
import docx
import pytest


@pytest.mark.parametrize("numbers,expected", [([1, 2, 3], True), ([1, 4, 8], False), ([1], False)])
def test_only_matching_numbered_run_in_sections_become_headings(tmp_path, numbers, expected):
    book = docx.Document()
    for n, label in zip(numbers, ["Shipping", "Landing", "Permit renewal"]):
        p = book.add_paragraph(f"3.{n} ")
        p.add_run(label + ".").bold = True
        p.add_run(
            " Each party must send notice to the other parties at least thirty days before the next change."
        )
    path = tmp_path / "terms.docx"
    book.save(path)
    doc = doctwill.load(path)
    assert doc.content.count("Each party") == len(numbers)
    assert (len([b for b in doc.blocks if b["kind"] == "heading"]) == len(numbers)) == expected
    if expected:
        assert "## 3.1 Shipping.\n\nEach party" in doc.content
