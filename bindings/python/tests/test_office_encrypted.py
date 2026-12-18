"""An encrypted legacy Office file is refused as an encrypted PDF is: named, with what to do."""

import struct

import doctwill
import pytest
from test_ppt_outline import CLEAR, chars, deck, header

# [MS-PPT] 2.3.2: the header token of the current user names an encrypted deck.
ENCRYPTED = 0xF3D1C4DF


def slides(token):
    data = deck([header(0), header(1), chars("Rainfall fell in March")], [1])
    assert data.count(struct.pack("<I", CLEAR)) == 1
    return data.replace(struct.pack("<I", CLEAR), struct.pack("<I", token))


def test_an_encrypted_deck_is_refused_with_its_name_and_what_to_do():
    with pytest.raises(doctwill.DocumentError) as refused:
        doctwill.load_bytes("minutes.ppt", slides(ENCRYPTED))
    assert str(refused.value).endswith(
        "minutes.ppt is encrypted or protected by a password. Save a copy without encryption and read that"
    )


def test_the_same_deck_without_encryption_reads():
    content = doctwill.load_bytes("minutes.ppt", slides(CLEAR)).content
    assert "Seasonal wheat yields" in content and "Rainfall fell in March" in content
