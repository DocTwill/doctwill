"""The digest of a large package is made beside its reader, that of a small file when somebody asks. Whoever
asks for it gets it."""

import hashlib
import os
import subprocess
import sys
import threading
import zipfile

import doctwill
import pytest

OPEN = "http://schemas.openxmlformats.org/"
WORDS = "Ordinary words"
PARTS = {
    "[Content_Types].xml": f"""<Types xmlns="{OPEN}package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/word/document.xml"
 ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>""",
    "_rels/.rels": f"""<Relationships xmlns="{OPEN}package/2006/relationships"><Relationship Id="a"
 Type="{OPEN}officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>""",
    "word/document.xml": f"""<w:document xmlns:w="{OPEN}wordprocessingml/2006/main"><w:body><w:p><w:r>
<w:t>{WORDS}</w:t></w:r></w:p></w:body></w:document>""",
}


@pytest.fixture(params=[0, 1 << 20, 48 << 20], ids=["small", "large", "very large"])
def package(tmp_path, request):
    path = tmp_path / "file.docx"
    with zipfile.ZipFile(path, "w") as file:
        for name, body in PARTS.items():
            file.writestr(name, body)
        file.writestr("word/media/clip.bin", bytes(request.param))
    return path


def test_every_view_of_a_document_has_the_digest(package):
    known = hashlib.sha256(package.read_bytes()).hexdigest()

    def load():
        return doctwill.Loader().load(package)

    doc = load()
    assert doc.content.strip() == WORDS and doc.warnings == []
    assert doc.metadata["sha256"] == known
    # The text is the same before and after somebody has asked, and asking twice gives one answer.
    assert doc.content.strip() == WORDS and doc.metadata["sha256"] == known
    assert load().metadata["sha256"] == known
    assert load().to_dict()["metadata"]["sha256"] == known
    assert load().to_agent()["document"]["sha256"] == known
    assert known in load().render("xml")
    assert doctwill.Loader().load_bytes("file.docx", package.read_bytes()).metadata["sha256"] == known
    [item] = doctwill.ingest(package)
    assert [packet["document"]["sha256"] for packet in item.chunks] == [known] == [item.sha256]


FILES = {
    "a.txt": b"Ordinary words\n",
    "a.csv": b"Ort,Menge\nKiel,4\n",
    "a.html": b"<p>Ordinary words</p>",
    "a.rtf": rb"{\rtf1 Ordinary words\par}",
    "a.eml": b"Subject: Ordinary words\r\nFrom: a@example.com\r\n\r\nWords\r\n",
    "a.json": b'{"words": 4}',
    "a.xml": b"<a><b>Ordinary words</b></a>",
}


@pytest.mark.parametrize("name", FILES)
@pytest.mark.parametrize("size", [0, 1 << 20], ids=["small", "large"])
def test_a_file_of_any_format_has_its_digest(name, size, tmp_path):
    path = tmp_path / name
    path.write_bytes(FILES[name] + b" " * size)
    known = hashlib.sha256(path.read_bytes()).hexdigest()
    for doc in (doctwill.load(path), doctwill.Loader().load_bytes(name, path.read_bytes())):
        text = doc.content
        assert "4" in text or "words" in text
        assert (doc.metadata["sha256"], doc.content) == (known, text)


def test_who_keeps_many_documents_gets_the_digest_of_each(tmp_path):
    """More than may wait in a process."""
    path, docs = tmp_path / "a.txt", []
    for n in range(48):
        path.write_bytes(b"%d words\n" % n + b" " * 500_000)
        docs.append((doctwill.load(path), hashlib.sha256(path.read_bytes()).hexdigest(), f"{n} words"))
    path.write_bytes(b"Another text")
    assert all(doc.content.strip() == text for doc, _, text in docs)
    assert all(doc.metadata["sha256"] == known for doc, known, _ in docs)


def test_threads_that_ask_at_once_get_one_answer(package):
    known = hashlib.sha256(package.read_bytes()).hexdigest()

    def ask(doc, digest, found):
        found.append(doc.metadata["sha256"] if digest else doc.content.strip())

    for _ in range(5):
        doc, found = doctwill.Loader().load(package), []
        threads = [threading.Thread(target=ask, args=(doc, n % 2, found)) for n in range(8)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        assert sorted(found) == sorted([known, WORDS] * 4)


FORKED = """
import hashlib, os, sys, doctwill
path = sys.argv[1]
known = hashlib.sha256(open(path, "rb").read()).hexdigest()
for _ in range(20):
    doc = doctwill.Loader().load(path)
    child = os.fork()
    found = doc.metadata["sha256"] == known and doc.content.strip() == "Ordinary words"
    if child == 0:
        os._exit(not found)
    assert found and os.waitpid(child, 0)[1] == 0
"""


@pytest.mark.skipif(not hasattr(os, "fork"), reason="requires POSIX fork")
def test_a_forked_child_does_not_wait_for_a_thread_that_it_lacks(package):
    subprocess.run([sys.executable, "-I", "-c", FORKED, str(package)], timeout=60, check=True)
