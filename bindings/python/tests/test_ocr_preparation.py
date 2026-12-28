"""Parallel preparation must respect saved answers and keep the same document."""

import doctwill
import pytest
from test_ocr_objects import scan
from test_ocr_together import One, docx, everything


class Concurrent(One):
    max_concurrency = 4


def test_a_saved_answer_never_reaches_the_concurrent_reader():
    pictures = [scan("Valve"), scan("Pipe")]
    data = docx(pictures)
    images = doctwill.load_bytes("tools.docx", data, extract_images=True).images
    reader = Concurrent()
    doc = doctwill.load_bytes("tools.docx", data, ocr=reader, readings={images[0]["id"]: "Supplied"})
    assert len(reader.seen) == 1
    assert doc.metadata["ocr"]["supplied"] == 1
    assert "Supplied" in doc.content


@pytest.mark.parametrize("count", [1, 7, 33])
def test_repeated_pictures_keep_their_citations_and_usage(tmp_path, count):
    pictures = [scan(f"Installation {i}") for i in range(count)]
    path = tmp_path / "steps.docx"
    path.write_bytes(docx(pictures + pictures[::-1]))
    serial, parallel = One(), Concurrent()
    assert everything(path, parallel) == everything(path, serial)
    assert sorted(parallel.seen) == sorted(serial.seen)
