"""BIFF2 uses three attribute bytes per cell and one length byte per formula."""

import json
import struct

import doctwill
import pytest
from test_damaged_xls import packed


def ref(column, row=0, flags=0xC000):
    return struct.pack("<BHB", 0x44, row | flags, column)


PRODUCT = ref(1) + ref(2) + b"\x05"


def expression(tokens=PRODUCT, *, version=2, col=3, row=0, result=50, length=None, attributes=0):
    length = len(tokens) if length is None else length
    stored = struct.pack("<d", result) if not isinstance(result, bytes) else result
    position = struct.pack("<HH", row, col)
    if version == 2:
        return 6, position + bytes([attributes, 0, 0]) + stored + bytes([0, length]) + tokens
    tag = 0x206 if version == 3 else 0x406
    return tag, position + bytes(2) + stored + struct.pack("<HH", 0, length) + tokens


def sheet(*extra, version=2):
    first = {2: 9, 3: 0x209, 4: 0x409}[version]
    bof = struct.pack("<HH", version, 0x10) + bytes(0 if version == 2 else 2)

    def number(col, n):
        return (
            3 if version == 2 else 0x203,
            struct.pack("<HH", 0, col) + bytes(3 if version == 2 else 2) + struct.pack("<d", n),
        )

    return packed([(first, bof), number(1, 5), number(2, 10), *extra, (10, b"")])


@pytest.mark.parametrize("version", [2, 3, 4])
def test_early_formulas_keep_their_stored_results_and_all_public_views(tmp_path, version):
    path = tmp_path / "inventory.xls"
    path.write_bytes(sheet(expression(version=version, result=51), version=version))
    with doctwill.read_workbook(path, include_formulas=True) as wb:
        assert dict(wb.sheets[0].formulas) == {"D1": "=B1*C1"}
    with pytest.warns(doctwill.DocumentWarning, match="formula in 1 cell"):
        plain = doctwill.load(path)
    loaded = doctwill.load(path, include_formulas=True)
    assert "51" in loaded.content and loaded.content == plain.content
    (f,) = loaded.metadata["formulas"]
    assert (f["cell"], f["formula"], f["cached"]) == ("D1", "=B1*C1", "51")
    assert "D1: =B1*C1" in doctwill.convert(path, to="explain")
    assert json.loads(doctwill.convert(path, to="json"))["metadata"]["formulas"] == [f]
    (item,) = doctwill.ingest(path)
    formulas = [p for p in item.chunks if p["kind"] == "formula"]
    assert any("=B1*C1" in p["text"] and p["program"]["executed"] is False for p in formulas)


@pytest.mark.parametrize(
    ("tokens", "expected"),
    [
        (ref(2, 3, 0) + b"\x1e\x0a\x00\x03", "=$C$4+10"),
        (b"\x25" + struct.pack("<HHBB", 0xC000, 0xC002, 1, 2) + b"\x19\x10\x00", "=SUM(B1:C3)"),
        (ref(1) + b"\x21\x18", "=ABS(B1)"),
        (ref(1) + ref(2) + b"\x22\x02\x04", "=SUM(B1,C1)"),
        (
            b"\x1e\x01\x00\x19\x04\x02\x03\x09\x0c\x1e\x02\x00\x19\x08\x02\x1e\x03\x00\x22\x03\x64",
            "=CHOOSE(1,2,3)",
        ),
    ],
)
def test_biff2_operands_and_token_widths(tmp_path, tokens, expected):
    doc = doctwill.load_bytes("formula.xls", sheet(expression(tokens, col=6, row=3)), include_formulas=True)
    assert [(c["cell"], c["formula"]) for c in doc.metadata["formulas"]] == [("G4", expected)]


def test_the_text_record_belongs_to_the_stored_result_only():
    result = b"\0" * 6 + b"\xff\xff"
    doc = doctwill.load_bytes(
        "formula.xls",
        sheet(expression(b"\x17\x04Note", result=result), (7, b"\x04Text")),
        include_formulas=True,
    )
    (formula,) = doc.metadata["formulas"]
    assert formula["formula"] == '="Note"' and formula["cached"] == "Text"


@pytest.mark.parametrize("tokens,length", [(b"\xff", 1), (PRODUCT, 25), (b"", 0), (b"\x19\x04\xff", 3)])
def test_bad_tokens_do_not_hide_a_good_peer_or_pretend_to_be_a_formula(tmp_path, tokens, length):
    path = tmp_path / "bad.xls"
    path.write_bytes(sheet(expression(), expression(tokens, col=4, result=77, length=length)))
    loaded = doctwill.load(path, include_formulas=True)
    assert [f["formula"] for f in loaded.metadata["formulas"]] == ["=B1*C1"]
    assert "77" in loaded.content
    assert any("1 XLS formula" in w for w in loaded.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and any("1 XLS formula" in w for w in item.warnings)
    assert any(p["kind"] == "formula" and "=B1*C1" in p["text"] for p in item.chunks)


def test_a_short_or_out_of_bounds_formula_cannot_replace_an_earlier_cell():
    result = b"\0" * 6 + b"\xff\xff"
    data = sheet(expression(), expression(col=257, result=result), (7, b"\x04Nope"), (6, b"\0\0"))
    loaded = doctwill.load_bytes("invalid.xls", data, include_formulas=True)
    assert "Nope" not in loaded.content and "50" in loaded.content
    assert [(c["cell"], c["formula"]) for c in loaded.metadata["formulas"]] == [("D1", "=B1*C1")]


@pytest.mark.parametrize("protected", [False, True])
def test_per_cell_protection_applies_even_without_an_xf_record(tmp_path, protected):
    path = tmp_path / "reserved.xls"
    path.write_bytes(sheet(expression(attributes=0x80), (0x12, struct.pack("<H", protected))))
    doc = doctwill.load(path, include_formulas=True)
    assert "50" in doc.content
    want = [] if protected else ["=B1*C1"]
    assert [x["formula"] for x in doc.metadata.get("formulas", [])] == want
    assert ("=B1*C1" in doctwill.convert(path, to="explain")) is not protected
    (item,) = doctwill.ingest(path)
    assert ("=B1*C1" in repr(item.chunks)) is not protected
    with doctwill.read_workbook(path, include_formulas=True) as wb:
        assert list(wb.sheets[0].formulas.values()) == want


def test_a_hidden_amount_does_not_appear_in_the_inventory(tmp_path):
    path = tmp_path / "hidden.xls"
    path.write_bytes(
        sheet((0x24, bytes([4, 4, 0, 0])), expression(), expression(b"\x1e\x57\x02", col=4, result=599))
    )
    doc = doctwill.load(path, include_formulas=True)
    assert [c["cell"] for c in doc.metadata["formulas"]] == ["D1"]
    assert "599" not in doc.content
    with pytest.warns(doctwill.DocumentWarning, match="formula in 1 cell"):
        doctwill.load(path)


def test_the_extended_xf_can_also_hide_a_formula_on_a_protected_sheet(tmp_path):
    path = tmp_path / "styles.xls"
    looks = [(0x43, b"\0\0\0\0"), (0x43, b"\0\0\x80\0")]
    path.write_bytes(
        sheet(
            *looks, (0x12, b"\1\0"), expression(), expression(b"\x1e\x56\x01", attributes=1, col=4, result=78)
        )
    )
    doc = doctwill.load(path, include_formulas=True)
    assert [f["formula"] for f in doc.metadata["formulas"]] == ["=B1*C1"]
    assert "78" in doc.content
    assert "=342" not in doctwill.convert(path, to="explain")


def test_biff2_memory_tokens_and_array_constants_have_shorter_operands():
    # One tArrayV operand followed by an array of one row and two columns.
    prefix = b"\x40" + bytes(6)
    extra = struct.pack("<BHBdBd", 2, 1, 1, 2.0, 1, 3.0)
    data = sheet(expression(prefix + extra, length=len(prefix)), expression(b"\x29\x03\x1e\x0d\0", col=4))
    doc = doctwill.load_bytes("two.xls", data, include_formulas=True)
    assert [e["formula"] for e in doc.metadata["formulas"]] == ["={2,3}", "=13"]
