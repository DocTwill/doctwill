"""Generated East Asian text in legacy Word and PowerPoint records and legacy RTF pages."""

import struct
from uuid import UUID

import doctwill
import pytest
from test_hidden_pictures import compound_file
from test_ppt_outline import ppt95_container, ppt95_rec
from test_word_6 import word_2

PAGES = [
    (932, 0x0411, "cp932", "貨物の到着"),
    (949, 0x0412, "cp949", "화물 도착"),
    (950, 0x0404, "cp950", "船隻到達"),
    (936, 0x0804, "gbk", "船只到达"),
]


def flat(raw, language):
    data = bytearray(word_2([("x" * len(raw) + "\r\n", [0])]))
    at = struct.unpack_from("<I", data, 0x18)[0]
    data[at : at + len(raw)] = raw
    struct.pack_into("<H", data, 6, language)
    return data


def summary(page):
    fmt = UUID("f29f85e0-4ff9-1068-ab91-08002b27b3d9").bytes_le
    header = struct.pack("<HHI16xI16sI", 0xFFFE, 0, 0x00020006, 1, fmt, 48)
    return header + struct.pack("<5IH2x", 24, 1, 1, 16, 2, page)


def deck(raw, page=None):
    def box(data):
        text = ppt95_rec(0x07EE, data, inst=53)
        head = ppt95_rec(0x0FA3, struct.pack("<I", 1) + bytes(32))
        return ppt95_container(0x0FA2, head, ppt95_container(0x0FE0, text))

    slide = ppt95_container(0x03EE, box(raw), ppt95_container(0x03F0, box(b"Note " + raw)))
    body = ppt95_container(0x03E8, ppt95_container(0x07D0, slide, inst=10))
    streams = {
        "Header": b"Microsoft (R) PowerPoint (R) Windows  \0\x07\x01\0\0",
        "PowerPoint Document": ppt95_container(0x0003, body),
    }
    if page is not None:
        streams["\x05SummaryInformation"] = summary(page)
    # This generated CFB uses regular sectors rather than a mini stream.
    return compound_file({name: data.ljust(4096, b"\0") for name, data in streams.items()})


@pytest.mark.parametrize(("page", "language", "codec", "words"), PAGES)
@pytest.mark.parametrize("kind", ["doc", "ppt"])
def test_old_text_uses_the_language_or_corroborated_code_page(tmp_path, page, language, codec, words, kind):
    raw = f"Bay 4 {words} / Site 7".encode(codec)
    path = tmp_path / f"arrival.{kind}"
    path.write_bytes(flat(raw, language) if kind == "doc" else deck(raw, page))
    doc = doctwill.load(path)
    assert f"Bay 4 {words} / Site 7" in doc.content
    assert "\ufffd" not in doc.content
    (item,) = doctwill.ingest(path)
    assert words in "\n".join(c["text"] for c in item.chunks)


def test_unknown_presentation_encoding_is_reported_instead_of_guessed():
    raw = "商品到着".encode("cp932")
    doc = doctwill.load_bytes("deck.ppt", deck(raw))
    assert any("code page" in warning for warning in doc.warnings)
    plain = "Café résumé – reminder".encode("cp1252")
    western = doctwill.load_bytes("deck.ppt", deck(plain, 1252))
    assert "Café résumé – reminder" in western.content
    assert not any("code page" in warning for warning in western.warnings)


@pytest.mark.parametrize("kind", ["doc", "ppt"])
def test_a_damaged_pair_reports_its_replacement(kind):
    raw = "Safe 確認 ".encode("cp932") + b"\x82"
    file = flat(raw, 0x0411) if kind == "doc" else deck(raw, 932)
    doc = doctwill.load_bytes(f"damaged.{kind}", bytes(file))
    assert "Safe" in doc.content and "\ufffd" in doc.content
    assert any("code page" in warning for warning in doc.warnings)


@pytest.mark.parametrize(
    ("page", "charset", "raw", "words"),
    [
        (10004, 84, b"\xd3\xe4\xc7\xe5", "سلام"),
        (10005, 83, b"\xf9\xec\xe5\xed", "שלום"),
        (10021, 87, b"\xe4\xb7\xc2", "ไทย"),
        (1361, 130, "한글과 漢字".encode("johab"), "한글과 漢字"),
    ],
)
def test_additional_rtf_pages_have_explicit_and_font_forms(page, charset, raw, words):
    escapes = "".join(f"\\'{b:02x}" for b in raw)
    for setting in (
        rf"\ansicpg{page}",
        rf"{{\fonttbl{{\f0\fnil\fcharset{charset} Text;}}}}\f0",
        rf"{{\fonttbl{{\f0\fnil\cpg{page} Text;}}}}\f0",
    ):
        data = rf"{{\rtf1\ansi{setting} {escapes}\par}}".encode("ascii")
        doc = doctwill.load_bytes("page.rtf", data)
        assert doc.content == words
        assert not doc.warnings


def test_invalid_johab_pair_and_unassigned_thai_byte_are_reported():
    for page, raw in [(1361, r"\'80"), (10021, r"\'fc")]:
        data = rf"{{\rtf1\ansi\ansicpg{page} left{raw}right\par}}".encode("ascii")
        doc = doctwill.load_bytes("page.rtf", data)
        assert doc.content == "left\ufffdright"
        assert any("not valid" in warning and str(page) in warning for warning in doc.warnings)


def test_every_modern_hangul_syllable_in_johab():
    words = "".join(chr(cp) for cp in range(0xAC00, 0xD7A4))
    text = "".join(f"\\'{byte:02x}" for byte in words.encode("johab"))
    doc = doctwill.load_bytes("all.rtf", rf"{{\rtf1\ansi\ansicpg1361 {text}\par}}".encode())
    assert doc.content == words
    assert not doc.warnings


def test_a_western_language_does_not_select_a_double_byte_page():
    data = flat("Büro Köln".encode("cp1252"), 0x0407)
    assert doctwill.load_bytes("west.doc", bytes(data)).content == "Büro Köln"


@pytest.mark.parametrize(("page", "language", "codec", "words"), PAGES)
def test_word_two_does_not_revive_hidden_or_deleted_double_byte_runs(tmp_path, page, language, codec, words):
    visible = words.encode(codec)
    hidden = "秘密".encode(codec) if codec != "cp949" else "비밀".encode(codec)
    data = bytearray(
        word_2(
            [
                ("x" * len(visible), []),
                ("Y" * len(hidden), [128]),
                ("Z" * len(hidden), [4]),
                (" done.\r\n", []),
            ]
        )
    )
    at = struct.unpack_from("<I", data, 0x18)[0]
    raw = visible + hidden + hidden
    data[at : at + len(raw)] = raw
    struct.pack_into("<H", data, 6, language)
    path = tmp_path / "words.doc"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert f"{words} done." in doc.content
    assert hidden.decode(codec) not in str(doc.to_dict())
    assert doc.metadata["hidden_content"]


def test_a_missing_code_page_does_not_decode_literals_via_an_unrelated_property_set():
    raw = "商品到着".encode("cp932")
    data = deck(raw, 932)
    for other in (
        summary(932).replace(b"\xe0\x85\x9f", b"\0\0\0"),
        summary(932).replace(b"\x10\0\0\0\x02", b"\x08\0\0\0\x02"),
    ):
        changed = data.replace(summary(932), other)
        doc = doctwill.load_bytes("deck.ppt", changed)
        assert "商品到着" not in doc.content
        assert any("code page" in warning for warning in doc.warnings)


def test_the_property_set_cannot_turn_a_western_accent_into_a_replacement():
    raw = "Café".encode("cp1252")
    doc = doctwill.load_bytes("deck.ppt", deck(raw, 932))
    assert "Café" in doc.content
    assert any("code page" in warning for warning in doc.warnings)
