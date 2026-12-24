"""Symbol byte codes and glyph indices are different kinds of text records."""

import json

import doctwill
import pytest
from test_metafile_sight import deck
from test_metafile_text import box, emf, font, pack, run, wmf, word, wtext


def equation(kind, face, charset):
    if kind == "wmf":
        name = face.encode("ascii").ljust(32, b"\0")
        logical = pack("5h8B", -20, 0, 0, 0, 400, 0, 0, 0, charset, 0, 0, 0, 0)
        return wmf((0x02FB, logical + name), (0x012D, pack("H", 0)), wtext(12, 32, b"-3 a"))
    letters = "\uf02d3 \uf061" if kind == "private" else "-3 a"
    return emf(font(1, 20, face, charset), run(12, 32, letters))


@pytest.mark.parametrize("kind", ["emf", "wmf", "private"])
@pytest.mark.parametrize("ext", ["docx", "pptx"])
def test_symbol_codes_retain_the_minus_and_the_greek_letter(tmp_path, kind, ext):
    data = equation(kind, "Symbol", 2)
    picture = ("wmf" if kind == "wmf" else "emf", data)
    path = tmp_path / f"formula.{ext}"
    path.write_bytes(word(picture) if ext == "docx" else deck(picture))
    doc = doctwill.load(path)
    assert "−3 α" in doc.content and "−3 α" in json.loads(doctwill.convert(path, to="json"))["content"]
    assert not any("symbol font" in w for w in doc.warnings)
    (entry,) = doctwill.ingest(path)
    assert any("−3 α" in chunk["text"] for chunk in entry.chunks)


@pytest.mark.parametrize("face", ["Symbol", "SymbolMT"])
def test_symbol_is_known_by_face_even_with_default_charset(face):
    drawing = equation("emf", face, 1)
    assert "−3 α" in doctwill.load_bytes("formula.docx", word(("emf", drawing))).content


def test_unknown_symbols_indices_and_hidden_runs_stay_out():
    drawing = emf(
        font(1, 20, "Symbola", 2),
        run(10, 10, "a"),
        font(2, 20, "Symbol", 2),
        run(10, 40, "b", options=0x10),
        run(10, 70, "D"),
        box(0, 63, 100, 101),
        run(10, 110, "g"),
    )
    doc = doctwill.load_bytes("formula.docx", word(("emf", drawing)))
    assert "γ" in doc.content and not any(s in doc.content for s in "αβΔ")
    assert any("Left out 2 runs" in w for w in doc.warnings)


def test_an_ordinary_font_keeps_ordinary_letters():
    drawing = equation("emf", "Arial", 0)
    assert "-3 a" in doctwill.load_bytes("letters.docx", word(("emf", drawing))).content
