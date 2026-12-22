"""Fonts of one name keep their own widths.

Word writes a font once for each section of a document: the same name, the same first and last
letter, and a table of widths in an object of its own that holds 0 for each letter that the section
does not use.
"""

import doctwill
import pytest

TIMES = dict.fromkeys("bdghnopuy", 500) | dict.fromkeys("ace", 444) | dict.fromkeys("ilt", 278)
TIMES |= {"m": 778, "r": 333, "s": 389, " ": 250}
FIRST, LAST = ord(" "), ord("y")


def pdf(path, sections):
    """A page for each section. Its words come in runs that touch each other."""
    count = len(sections)
    kids = " ".join(f"{3 + 4 * n} 0 R" for n in range(count))
    objects = ["<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Kids[{kids}]/Count {count}>>"]
    for n, runs in enumerate(sections):
        me, used, x, content = 3 + 4 * n, set("".join(runs)) | {" "}, 72.0, ""
        for run in runs:
            content += f"BT /F1 12 Tf 1 0 0 1 {x:.3f} 700 Tm ({run}) Tj ET\n"
            x += sum(TIMES[c] for c in run) * 0.012
        widths = " ".join(str(TIMES[chr(c)] if chr(c) in used else 0) for c in range(FIRST, LAST + 1))
        font = f"/FirstChar {FIRST}/LastChar {LAST}/Widths {me + 3} 0 R/Encoding/WinAnsiEncoding"
        objects += [
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {me + 1} 0 R/Resources<</Font<</F1 {me + 2} 0 R>>>>>>",
            f"<</Length {len(content)}>>\nstream\n{content}\nendstream",
            f"<</Type/Font/Subtype/TrueType/BaseFont/TimesNewRomanPSMT{font}>>",
            f"[{widths}]",
        ]
    out, offsets = "%PDF-1.7\n", []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n"
    table = "".join(f"{offset:010d} 00000 n \n" for offset in offsets)
    size = len(objects) + 1
    out += f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Root 1 0 R/Size {size}>>\n"
    path.write_text(out + f"startxref\n{len(out)}\n%%EOF\n", encoding="latin-1")
    return path


A, B = ["the ", "ga", "te"], ["some ", "co", "un", "try"]


@pytest.mark.parametrize("sections", [[A, B], [B, A], [A, A, B, A, B, B]])
def test_a_section_does_not_get_the_widths_of_another(tmp_path, sections):
    doc = doctwill.load(pdf(tmp_path / "sections.pdf", sections))
    assert doc.content.split() == " ".join("".join(runs) for runs in sections).split()


def test_a_document_does_not_get_the_widths_of_another(tmp_path):
    texts = [doctwill.load(pdf(tmp_path / f"{n}.pdf", [runs])).content for n, runs in enumerate([A, B, A])]
    assert [text.strip() for text in texts] == ["the gate", "some country", "the gate"]
