import importlib.util
from pathlib import Path


def step(name):
    # Other benchmarks have modules of the same names, so do not import by bare name.
    path = Path(__file__).resolve().with_name(f"{name}.py")
    spec = importlib.util.spec_from_file_location(f"order_{name}", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


pages = step("pages")
compare = step("compare")


def test_a_unit_is_kept_only_whole_and_in_order():
    units = [
        {"kind": "para", "words": ["growth", "rate", "rose"]},
        {"kind": "row", "words": ["North", "12.5", "45%"]},
        {"kind": "para", "words": ["one"]},
    ]
    kept = "The **growth rate** rose.\n\n| North | 12.5 | [45%](#n) |"
    assert pages.check(units, kept) == []
    out = pages.check(units, "growth rate fell rose\n\n12.5 45% North")
    assert [(b["i"], b["why"], b["at"]) for b in out] == [(0, "interrupted", 2), (1, "reordered", 1)]
    assert [b["why"] for b in pages.check(units, "growth rose North")] == ["missing", "missing"]
    # Glyphs without text are no words of a unit.
    gaps = [{"kind": "caption", "words": ["Table", "東京", "3."]}]
    assert pages.check(gaps, "Table 3.") == []


def record(case, features, breaks, units=10, writer="reportlab"):
    return {
        "case": case,
        "writer": writer,
        "features": features,
        "units": units,
        "breaks": [{"i": i, "kind": "para", "why": "interrupted"} for i in breaks],
        "error": None,
    }


def test_breaks_and_mends_are_counted_by_paint_order():
    old = {
        1: record(1, ["marks_last", "cols2"], [0, 1]),
        2: record(2, ["cols1"], [3]),
        3: record(3, [], [], 5, "office"),
    }
    new = {
        1: record(1, ["marks_last", "cols2"], [1, 2]),
        2: record(2, ["cols1"], [3]),
        3: record(3, [], [], 5, "office"),
    }
    rows, examples = compare.compare(old, new)
    assert (rows["marks_last"]["breaks"], rows["marks_last"]["mends"], rows["marks_last"]["both"]) == (
        1,
        1,
        1,
    )
    assert (rows["plain"]["pages"], rows["plain"]["breaks"], rows["plain"]["both"]) == (1, 0, 1)
    assert (rows["office"]["pages"], rows["all"]["units"]) == (1, 25)
    assert examples == {("para", "interrupted"): [1]}
    met = dict(compare.goals(rows))
    assert met == {
        "marks_last: breaks 1 <= mends 1": True,
        "office: breaks 0 <= mends 0": True,
        "plain pages: breaks 0 == 0": True,
        "all: breaks 1 <= units 25 / 1000": False,
    }


def test_a_plain_page_is_read_with_its_units_whole(tmp_path):
    import doctwill

    # Helvetica, so that the page is the same everywhere, and no raised marks: both readers set
    # some of them apart from their words, painted in place or not.
    meta = pages.drawn(7, tmp_path, family="helvetica", plain=True, marks=False)
    assert not set(meta["features"]) & set(pages.ORDERS)
    assert pages.counted(meta["units"]) > 40
    text = doctwill.load(tmp_path / "7.pdf").content
    assert pages.check(meta["units"], text) == []


def test_glyphs_without_text_divide_no_line_of_a_plain_page(tmp_path):
    import doctwill

    # Three columns in a TrueType font whose lines hold words of a script that the font lacks: their
    # glyphs give no text, and the words around them stay on their lines.
    meta = pages.drawn(3200015, tmp_path)
    assert "cols3" in meta["features"] and not set(meta["features"]) & set(pages.ORDERS)
    assert any(word in pages.GAPS for unit in meta["units"] for word in unit["words"])
    text = doctwill.load(tmp_path / "3200015.pdf").content
    assert pages.check(meta["units"], text) == []


def test_a_change_of_font_divides_no_caption_of_a_plain_page(tmp_path):
    import doctwill

    # Two columns in a TrueType font and captions in bold with words in the regular face: the gap
    # before a word in another face is wider than the cells of the page allow, but a word space.
    meta = pages.drawn(3200160, tmp_path)
    assert {"cols2", "emphasis"} <= set(meta["features"]) and not set(meta["features"]) & set(pages.ORDERS)
    captions = [unit for unit in meta["units"] if unit["kind"] == "caption"]
    assert len(captions) >= 2
    text = doctwill.load(tmp_path / "3200160.pdf").content
    assert pages.check(captions, text) == []
