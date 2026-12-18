import hashlib
import json

import local_data
import pytest


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


@pytest.fixture
def base(tmp_path, monkeypatch):
    monkeypatch.setenv("DOCTWILL_DATA", str(tmp_path / "data"))
    folder = tmp_path / "data/demo/nested"
    folder.mkdir(parents=True)
    (folder / "a b.txt").write_bytes(b"one")
    (folder.parent / "數值.csv").write_bytes(b"1,2")
    return local_data.root()


def test_seal_detects_every_kind_of_change(base):
    entry = {"path": "demo"}
    entry.update(local_data.seal(base, "demo", entry))
    assert (entry["files"], entry["bytes"]) == (2, 6)
    assert local_data.check(base, "demo", entry) == []

    (base / "demo/nested/a b.txt").write_bytes(b"two")
    (base / "demo/數值.csv").rename(base / "demo/extra.csv")
    assert local_data.check(base, "demo", entry) == [
        "missing 數值.csv",
        "unrecorded extra.csv",
        "changed nested/a b.txt",
    ]


def test_seal_is_written_once_and_cannot_be_swapped(base):
    entry = {"path": "demo"}
    entry.update(local_data.seal(base, "demo", entry))
    with pytest.raises(SystemExit, match="already sealed"):
        local_data.seal(base, "demo", entry)
    local_data.seal_path(base, "demo").write_text("")
    assert local_data.check(base, "demo", entry) == ["seal differs from local_data.json"]


def test_links_and_absent_sets_are_reported(base, tmp_path):
    assert local_data.check(base, "gone", {"path": "gone", "seal": ""}) == ["missing folder gone"]
    assert local_data.check(base, "demo", {"path": "demo", "seal": ""}) == ["missing seal demo.sha256"]
    (base / "demo/link").symlink_to(tmp_path)
    with pytest.raises(ValueError, match="cannot contain links"):
        local_data.seal(base, "demo", {"path": "demo"})


def test_view_is_checked_and_independent_of_its_source(base, tmp_path, monkeypatch):
    stored = base / "store.bin"
    stored.write_bytes(b"body")
    monkeypatch.setattr(local_data, "plan", lambda *_: [(stored, "papers/P1.pdf", sha(b"body"))])
    out = tmp_path / "view"
    assert local_data.view(base, "public", out) == 1
    (out / "papers/P1.pdf").write_bytes(b"edited")
    assert stored.read_bytes() == b"body"
    with pytest.raises(SystemExit, match="not empty"):
        local_data.view(base, "public", out)

    monkeypatch.setattr(local_data, "plan", lambda *_: [(stored, "papers/P1.pdf", sha(b"other"))])
    with pytest.raises(ValueError, match="Wrong content"):
        local_data.view(base, "public", tmp_path / "wrong")


def test_plan_covers_the_committed_manifests(base):
    labels = base / "labels"
    labels.mkdir()
    (labels / "pairs.tar.gz").write_bytes(b"labels")
    local_data.seal(base, "labels", {"path": "labels"})
    work = list(local_data.plan(base, "field"))
    assert len(work) == 2737 and len({relative for _, relative, _ in work}) == len(work)
    assert (labels / "pairs.tar.gz", "papers/pairs.tar.gz", sha(b"labels")) in work
    assert all(source.stem == value for source, _, value in work if source.parent.name == "files")
    assert len(list(local_data.plan(base, "public"))) == 14


def test_catalogue_is_complete():
    for name, entry in local_data.catalogue().items():
        assert entry["about"] and entry["files"] > 0 and len(entry["seal"]) == 64, name
        assert not entry["path"].startswith(("/", "..")), name
    assert json.loads(local_data.CATALOGUE.read_text())["sets"].keys() >= {"corpus", "retrieval", "labels"}
