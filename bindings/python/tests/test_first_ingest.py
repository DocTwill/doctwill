"""The first ingest() of a process imports only what its document asks for."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import pytest
from test_pdf_long_pages import page

TEXT = "BT /F1 10 Tf 1 0 0 1 72 700 Tm (A short page with one line of text.) Tj ET"
READ = (
    "import sys, doctwill; before = set(sys.modules); units = list(doctwill.ingest(sys.argv[1]));"
    "assert units; print('\\n'.join(sorted(set(sys.modules) - before)))"
)
# The largest of them take longer to load than a small file takes to read.
OTHERS = [
    "difflib",
    "doctwill.core.mime_mapper",
    "doctwill.ocr",
    "doctwill.workbook",
    "html",
    "logging",
    "statistics",
    "tempfile",
    "zipfile",
]


@pytest.mark.parametrize("kind", ["pdf", "txt"])
def test_a_small_document_loads_no_reader_of_another_kind(tmp_path: Path, kind: str) -> None:
    path = tmp_path / "small.txt"
    path.write_text("A short text.\n\nIt has two paragraphs.\n", encoding="utf-8")
    name = page(tmp_path, "small", TEXT) if kind == "pdf" else str(path)
    found = subprocess.run(
        [sys.executable, "-c", READ, name], capture_output=True, encoding="utf-8", check=False
    )
    assert found.returncode == 0, found.stderr
    assert not set(found.stdout.split()) & set(OTHERS)
