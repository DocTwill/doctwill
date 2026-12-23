"""The default budget for expanded packages reads large ordinary files and still stops a bomb."""

import io
import zipfile

import doctwill
import pytest

MIB = 1 << 20


def padded(data, megabytes):
    """Add a part of zeros that no reader opens; the budget counts every part of a package."""
    out = io.BytesIO(data)
    with (
        zipfile.ZipFile(out, "a", zipfile.ZIP_DEFLATED, compresslevel=1) as z,
        z.open("xl/media/padding.bin", "w") as part,
    ):
        block = bytes(MIB)
        for _ in range(megabytes):
            part.write(block)
    return out.getvalue()


def workbook():
    writer = pytest.importorskip("xlsxwriter")
    out = io.BytesIO()
    with writer.Workbook(out) as book:
        book.add_worksheet("Plan").write("A1", "Kept value")
    return out.getvalue()


def test_a_workbook_that_unpacks_past_256_mib_reads_with_the_default():
    data = padded(workbook(), 260)
    assert len(data) < 2 * MIB
    assert "Kept value" in doctwill.load_bytes("large.xlsx", data).content
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes("large.xlsx", data, max_archive_bytes=256 * MIB)


def test_a_bomb_still_stops_at_the_default(tmp_path):
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes("bomb.xlsx", padded(workbook(), 600))
    bomb = tmp_path / "bomb.zip"
    with (
        zipfile.ZipFile(bomb, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z,
        z.open("zeros.txt", "w") as part,
    ):
        block = bytes(MIB)
        for _ in range(600):
            part.write(block)
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        list(doctwill.Loader().batch(bomb))
