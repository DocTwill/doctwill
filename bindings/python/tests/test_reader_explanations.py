import doctwill
import pytest


@pytest.mark.parametrize("extension", ["docx", "pptx", "xlsx", "odt", "ods"])
def test_truncated_package_explains_the_missing_end(extension):
    with pytest.raises(doctwill.DocumentError) as caught:
        doctwill.load_bytes("cut." + extension, b"PK\x03\x04" + bytes(55))
    reason = str(caught.value)
    assert "end of the file is missing" in reason
    assert "(invalid Zip archive:" in reason and "EOCD" in reason
