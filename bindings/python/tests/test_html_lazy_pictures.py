from base64 import b64encode

import doctwill
import pytest
from test_ocr_objects import read, scan


@pytest.mark.parametrize("attribute", ["data-src", "srcset"])
def test_lazy_embedded_picture_can_be_read(attribute):
    uri = "data:image/png;base64," + b64encode(scan("PICTURE")).decode()
    attr = uri + " 1x" if attribute == "srcset" else uri
    data = f'<html><body><p>Front<img {attribute}="{attr}">Back</p></body></html>'.encode()
    doc, _, reader = read("web.html", data)
    assert len(reader.seen) == 1 and "PICTURE 1" in doc.content
    assert len(doctwill.load_bytes("web.html", data, extract_images=True).images) == 1


def test_a_hidden_picture_does_not_reach_ocr():
    uri = "data:image/png;base64," + b64encode(scan("PICTURE")).decode()
    data = f'<html><body><p>Intro</p><div hidden><img data-src="{uri}"></div></body></html>'.encode()
    assert not read("web.html", data)[2].seen
