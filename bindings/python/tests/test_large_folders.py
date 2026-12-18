"""A folder or a list of paths that the caller names is read whole, however many files it holds.

max_entries bounds the members of an archive, whose listing comes from the data itself. The files of a folder on
the caller's own disk do not count against it. The walk does not follow links, so a link back to a parent folder
cannot make it endless.
"""

import io
import os
import tarfile
import zipfile
from contextlib import closing

import doctwill
import pytest

COUNT = 4_200  # past the default max_entries of 4,096


@pytest.fixture(scope="module")
def inbox(tmp_path_factory):
    root = tmp_path_factory.mktemp("inbox")
    for n in range(COUNT):
        part = root / f"part{n % 3}"
        part.mkdir(exist_ok=True)
        (part / f"note{n:05}.txt").write_text(f"note {n}")
    return root


def names(root):
    return sorted(p.relative_to(root).as_posix() for p in root.rglob("*.txt"))


def number(path):
    return int(str(path)[-9:-4])


def test_batch_reads_every_file_of_a_large_folder(inbox):
    with closing(doctwill.Loader().batch(inbox, workers=4)) as batch:
        items = [(item.path, item.error, item.document) for item in batch]
    assert [path for path, _, _ in items] == names(inbox)
    assert all(error is None for _, error, _ in items)
    assert all(doc.content == f"note {number(path)}" for path, _, doc in items)


def test_batch_files_reads_a_long_list_in_its_order(inbox):
    paths = sorted(inbox.rglob("*.txt"), reverse=True)
    with closing(doctwill.Loader().batch_files(paths, workers=4)) as batch:
        items = [(item.path, item.document.content) for item in batch]
    assert [path for path, _ in items] == [str(p) for p in paths]
    assert all(content == f"note {number(path)}" for path, content in items)


def test_convert_all_and_ingest_read_a_large_folder(inbox):
    converted = list(doctwill.convert_all(inbox, to="text", workers=4))
    assert [c.path for c in converted] == names(inbox)
    assert {c.status for c in converted} == {"ok"}
    assert all(c.output.strip() == f"note {number(c.path)}" for c in converted)
    ingested = list(doctwill.ingest(inbox, workers=4))
    assert [d.path for d in ingested] == names(inbox)
    assert {d.status for d in ingested} == {"ok"}


def test_the_compatible_loader_reads_a_large_folder(inbox):
    loader = doctwill.UnifiedDocumentLoader(ocr_provider=None)
    walked = loader.load_directory(inbox, max_workers=4)
    matched = loader.load_directory(inbox, pattern="*.txt", max_workers=4)
    assert len(walked) == len(matched) == COUNT
    assert [d.content for d in walked] == [d.content for d in matched]


def test_an_archive_keeps_the_limit_that_the_same_files_in_a_folder_do_not_meet(tmp_path):
    folder = tmp_path / "loose"
    folder.mkdir()
    packed = tmp_path / "packed.tar"
    with tarfile.open(packed, "w") as archive:
        for n in range(20):
            data = f"memo {n}".encode()
            (folder / f"memo{n:02}.txt").write_bytes(data)
            info = tarfile.TarInfo(f"memo{n:02}.txt")
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))
    loader = doctwill.Loader(max_entries=8)
    assert [item.document.content for item in loader.batch(folder)] == [f"memo {n}" for n in range(20)]
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        list(loader.batch(packed))
    big = tmp_path / "big.zip"
    with zipfile.ZipFile(big, "w") as archive:
        for n in range(COUNT):
            archive.writestr(f"m{n:05}.txt", "x")
    with pytest.raises(doctwill.LimitError, match=r"max_entries \(4096\)"):
        list(doctwill.Loader().batch(big))


def test_an_archive_inside_a_folder_is_not_opened_on_the_way(tmp_path):
    with zipfile.ZipFile(tmp_path / "inner.zip", "w") as archive:
        for n in range(COUNT):
            archive.writestr(f"m{n:05}.txt", "x")
    (tmp_path / "cover.txt").write_text("cover letter")
    assert [(i.path, i.document.content) for i in doctwill.Loader().batch(tmp_path)] == [
        ("cover.txt", "cover letter")
    ]
    results = list(doctwill.convert_all(tmp_path, to="text"))
    assert [(r.path, r.status) for r in results] == [("cover.txt", "ok"), ("inner.zip", "unsupported")]
    assert "inner.zip is a ZIP archive" in results[1].warnings[0]


def test_links_back_to_a_parent_folder_end_the_walk(tmp_path):
    (tmp_path / "a.txt").write_text("first")
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "b.txt").write_text("second")
    os.symlink("..", tmp_path / "sub" / "up")
    os.symlink(".", tmp_path / "self")
    items = list(doctwill.Loader().batch(tmp_path, workers=2))
    assert [(i.path, i.document.content) for i in items] == [("a.txt", "first"), ("sub/b.txt", "second")]
