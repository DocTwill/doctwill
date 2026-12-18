"""A corrupt in-memory package is a bad document, not a missing file."""

import io
import zipfile

import doctwill
import pytest


@pytest.mark.parametrize(
    ("ext", "part"),
    [
        ("docx", "word/document.xml"),
        ("pptx", "ppt/slides/slide1.xml"),
        ("xlsx", "xl/workbook.xml"),
        ("xlsm", "xl/workbook.xml"),
        ("odt", "content.xml"),
        ("ods", "content.xml"),
        ("odp", "content.xml"),
    ],
)
def test_package_integrity_errors_are_document_errors(tmp_path, ext, part):
    path = tmp_path / f"devis.{ext}"
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_STORED) as package:
        package.writestr(part, "<root>Bleu</root>")
    path.write_bytes(data.getvalue().replace(b"Bleu", b"Vert"))
    with pytest.raises(doctwill.DocumentError, match="(?i)checksum"):
        doctwill.load(path)
    with pytest.raises(doctwill.DocumentError, match="(?i)checksum"):
        doctwill.load_bytes(path.name, path.read_bytes())
    with pytest.raises(doctwill.LimitError):
        doctwill.load(path, max_archive_bytes=1)
    with pytest.raises(FileNotFoundError):
        doctwill.load(tmp_path / f"missing.{ext}")
    (result,) = doctwill.ingest(path)
    assert result.status == "failed" and result.warnings


@pytest.mark.parametrize("error", [ConnectionError, FileNotFoundError])
def test_provider_io_failure_leaves_the_office_document_readable(error):
    from test_ocr_objects import Reader, frame, opendocument, scan

    class Unavailable(Reader):
        def recognize(self, picture, neighbors):
            raise error("private service details")

    body = f"<text:p>Start {frame('Pictures/chart.png')}</text:p><text:p>End</text:p>"
    data = opendocument("odt", body, {"Pictures/chart.png": scan("Chart")})
    doc = doctwill.load_bytes("example.odt", data, ocr=Unavailable())
    assert "Start" in doc.content and "End" in doc.content
    (picture,) = doc.to_dict()["readings"]
    assert picture["status"] == "failed"
    assert picture["reason"] == f"the OCR provider raised {error.__name__}"
    assert doc.metadata["incomplete"] and doc.warnings
    assert "invalid document" not in str(doc.warnings)
