"""RTF in the code pages of the Macintosh (RTF 1.9.1, Character Set and Code Page Support). All documents are generated here."""

import doctwill
import pytest


def escaped(text, codec):
    return "".join(chr(b) if b < 128 else f"\\'{b:02x}" for b in text.encode(codec))


WORDS = [
    (10001, 78, "shift_jis", "お読みください"),
    (10003, 79, "euc_kr", "볼트는 창고에 있습니다"),
    (10008, 80, "gbk", "螺丝在仓库里"),
    (10002, 81, "big5", "螺絲在倉庫裡"),
    (10006, 85, "mac_greek", "Οι βίδες είναι στην αποθήκη"),
    (10081, 86, "mac_turkish", "Dişli ve İğne, ışık"),
    (10029, 88, "mac_latin2", "Łożysko i śruba, čep"),
    (10007, 89, "mac_cyrillic", "Болты лежат в сарае"),
]


@pytest.mark.parametrize(("page", "charset", "codec", "words"), WORDS)
def test_a_file_written_on_a_macintosh_keeps_its_letters(page, charset, codec, words):
    text = escaped(words, codec)
    for data in (
        rf"{{\rtf1\mac\ansicpg{page} {text}\par}}",
        rf"{{\rtf1\mac{{\fonttbl{{\f0\fnil\fcharset{charset} Osaka;}}}}\f0 {text}\par}}",
        rf"{{\rtf1\mac{{\fonttbl{{\f0\fnil\cpg{page} Osaka;}}}}\f0 {text}\par}}",
    ):
        doc = doctwill.load_bytes("words.rtf", data.encode("ascii"))
        assert doc.content == words
        assert not doc.warnings


def test_icelandic_has_a_page_but_no_set_of_its_own():
    words = "Þetta er öðruvísi bolti, 7 kr."
    data = rf"{{\rtf1\mac\ansicpg10079 {escaped(words, 'mac_iceland')}\par}}"
    assert doctwill.load_bytes("words.rtf", data.encode("ascii")).content == words


def test_a_page_that_is_not_known_keeps_its_warning():
    doc = doctwill.load_bytes("words.rtf", rb"{\rtf1\mac\ansicpg10021 Bolt \'a1\'a2\par}")
    assert doc.content == "Bolt \ufffd\ufffd"
    assert any("Code page 10021 is not supported" in warning for warning in doc.warnings)
