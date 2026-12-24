"""Admission, order and lifetime of a native reader, using a local OCR callback as a gate."""

import io
import os
import signal
import struct
import subprocess
import sys
import threading
import time
import zipfile
import zlib
from pathlib import Path

import doctwill
import pytest


def _image(path):
    def chunk(kind, payload):
        size = struct.pack(">I", len(payload))
        return size + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))

    header = struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0)
    pixels = b"".join(b"\0" + bytes((r, r, 255)) * 16 for r in range(16))
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )
    return path


def test_single_file_callback_stays_on_the_caller(tmp_path):
    path = _image(tmp_path / "scan.png")
    caller = threading.get_ident()
    calls = []

    class Reader:
        def recognize(self, picture, neighbors):
            calls.append(threading.get_ident())
            return "read"

    for source in (path, path.read_bytes(), io.BytesIO(path.read_bytes())):
        (doc,) = doctwill.ingest(source, ocr=Reader())
        assert doc.status in {"ok", "partial"}
        assert doc.chunks[0]["text"] == "read"
    assert calls == [caller] * 3


def test_fewer_files_than_requested_workers(tmp_path):
    paths = [_image(tmp_path / f"{n}.png") for n in range(2)]
    threads = set()

    class Reader:
        def recognize(self, picture, neighbors):
            threads.add(threading.get_ident())
            return "read"

    reader = doctwill.Loader(ocr=Reader())
    assert len(list(reader.batch(tmp_path, workers=64))) == len(paths)
    assert 1 <= len(threads) <= 2


def test_a_slow_member_does_not_stop_discovery(tmp_path):
    paths = [_image(tmp_path / f"{i}.png") for i in range(4)]
    last = threading.Event()
    lock = threading.Lock()

    class Gate:
        calls = 0
        seen = 0

        def recognize(self, png, neighbors):
            with lock:
                self.calls += 1
                position = self.calls
            if position == 1:
                last.wait(5)  # A watchdog for the old group barrier.
                self.seen = self.calls
            elif position == len(paths):
                last.set()
            return "read"

    gate = Gate()
    items = list(doctwill.Loader(ocr=gate).batch_files(paths, workers=2))
    assert gate.seen == len(paths)
    assert [item.path for item in items] == list(map(str, paths))
    assert all(item.document.content.strip() == "read" for item in items)


def test_a_tiny_window_allows_one_large_file_and_close_joins(tmp_path):
    path = _image(tmp_path / "scan.png")

    class Reader:
        calls = 0

        def recognize(self, png, neighbors):
            self.calls += 1
            return "read"

    reader = Reader()
    loader = doctwill.Loader(ocr=reader)
    files = [path] * 128
    with pytest.raises(ValueError, match="max_batch_bytes"):
        loader.batch_files(files, workers=4, max_batch_bytes=0)
    batch = loader.batch_files(files, workers=4, max_batch_bytes=1)
    assert next(batch).document is not None
    batch.close()
    batch.close()
    assert 1 <= reader.calls <= 2
    assert list(batch) == []
    before = reader.calls
    for item in loader.batch_files(files, workers=4, max_batch_bytes=1):
        assert item.document is not None
        break
    assert 1 <= reader.calls - before <= 2


@pytest.mark.parametrize("api", ["batch", "convert_all", "ingest"])
def test_ctrl_c_during_a_read(tmp_path, api):
    # Send a real SIGINT only to a fresh process, never to the test runner.
    path = _image(tmp_path / "scan.png")
    subprocess.run([sys.executable, "-I", __file__, str(path), api], timeout=15, check=True)


def test_interpreter_closes_batches_with_callbacks(tmp_path):
    # The global reference survives until after atexit. At module teardown
    # it is already too late for another thread to finish a Python callback.
    path = _image(tmp_path / "scan.png")
    code = """
import sys, time, doctwill
class Reader:
    def recognize(self, picture, neighbors):
        time.sleep(0.05)
        return "read"

batch = doctwill.Loader(ocr=Reader()).batch_files([sys.argv[1]] * 64, workers=4)
for item in batch:
    assert item.document is not None
    break
"""
    subprocess.run([sys.executable, "-I", "-c", code, str(path)], timeout=15, check=True)


def _assert_readers_gone(deadline):
    # On Linux a successful pthread_join can precede removal of the task
    # from /proc by a few milliseconds. Keep the same end-to-end deadline.
    if sys.platform != "linux":
        return
    while True:
        names = []
        for task in Path("/proc/self/task").glob("*/comm"):
            try:
                name = task.read_text().strip()
            except (FileNotFoundError, ProcessLookupError):
                continue
            if name.startswith("doctwill-"):
                names.append(name)
        if not names:
            return
        assert time.monotonic() < deadline, names
        time.sleep(0.001)


def _interrupt(path):
    finished = threading.Event()
    release = threading.Event()
    start = threading.Event()

    def interrupt(*_):
        release.set()
        raise KeyboardInterrupt

    class Reader:
        started = None

        def recognize(self, png, neighbors):
            start.wait(5)
            self.started = time.monotonic()
            if os.name == "nt":
                signal.raise_signal(signal.SIGINT)
            else:
                os.kill(os.getpid(), signal.SIGINT)
            release.wait(5)
            finished.set()
            return "read"

    signal.signal(signal.SIGINT, interrupt)
    reader = Reader()
    api = sys.argv[2]
    if api == "batch":
        batch = doctwill.Loader(ocr=reader).batch_files([path] * 100, workers=1)
    else:
        batch = getattr(doctwill, api)([path] * 100, workers=1, ocr=reader)
    with pytest.raises(KeyboardInterrupt):
        start.set()
        next(batch)
    assert finished.is_set()
    assert time.monotonic() - reader.started < 2
    assert list(batch) == []
    _assert_readers_gone(reader.started + 2)


if __name__ == "__main__":
    _interrupt(sys.argv[1])


@pytest.mark.parametrize("how", ["ingest", "convert_all", "chunks"])
@pytest.mark.parametrize("source", ["paths", "directory", "archive"])
def test_higher_level_batches_parse_ahead_and_yield_in_order(tmp_path, how, source):
    folder = tmp_path / "files"
    folder.mkdir()
    paths = [_image(folder / f"{n:02}.png") for n in range(4)]
    if source == "archive":
        files = tmp_path / "all.zip"
        with zipfile.ZipFile(files, "w") as archive:
            for path in paths:
                archive.write(path, path.name)
    else:
        files = paths if source == "paths" else folder
    last = threading.Event()
    lock = threading.Lock()

    class Reader:
        calls = 0
        seen = 0

        def recognize(self, picture, neighbors):
            with lock:
                self.calls += 1
                number = self.calls
            if number == 1:
                last.wait(5)
                self.seen = self.calls
            elif number == len(paths):
                last.set()
            return "read"

    reader = Reader()
    if how == "ingest":
        items = list(doctwill.ingest(files, workers=2, ocr=reader))
    else:
        output = "chunks" if how == "chunks" else "markdown"
        items = list(doctwill.convert_all(files, to=output, workers=2, ocr=reader))
    assert reader.calls == reader.seen == len(paths)
    assert [Path(item.path).name for item in items] == [p.name for p in paths]
    assert all(item.status in {"ok", "partial"} for item in items)


@pytest.mark.parametrize("read", [doctwill.ingest, doctwill.convert_all])
def test_close_stops_an_unbounded_input_generator(read):
    count = 0

    def files():
        nonlocal count
        while True:
            count += 1
            yield b"preuve"

    stream = read(files(), workers=3, max_batch_bytes=1)
    assert next(stream).path == "document-1"
    stream.close()
    assert not list(stream)
    # At most the delivered item, the next in flight and a descriptor.
    assert count <= 3
    _assert_readers_gone(time.monotonic() + 2)


@pytest.mark.parametrize("read", [doctwill.ingest, doctwill.convert_all])
def test_mixed_sources_fail_independently(read, tmp_path):
    file = tmp_path / "記錄.log"
    file.write_text("une page")
    items = list(read([file, b"first", io.BytesIO(b"next"), tmp_path / "absent", file], workers=3))
    assert [i.path for i in items] == [
        str(file),
        "document-2",
        "document",
        str(tmp_path / "absent"),
        str(file),
    ]
    assert [i.status for i in items] == ["ok", "ok", "ok", "failed", "ok"]
    assert items[0] == items[-1]
    for options in ({"workers": 0}, {"workers": 65}, {"max_batch_bytes": 0}):
        with pytest.raises(ValueError):
            next(read([file], **options))


@pytest.mark.parametrize("api", ["batch", "batch_files", "ingest", "convert_all"])
@pytest.mark.parametrize("workers", [None, 1, 4])
def test_ocr_read_ahead_bounds_paid_work_and_respects_serial_callbacks(tmp_path, api, workers):
    class Reader:
        def __init__(self):
            self.calls = []
            self.lock = threading.Lock()

        def recognize(self, picture, neighbors):
            with self.lock:
                self.calls.append(threading.get_ident())
            return "read"

    path = _image(tmp_path / "scan.png")
    paths = [path] * 500
    if api == "batch":
        source = tmp_path / "scans.zip"
        with zipfile.ZipFile(source, "w") as archive:
            for i in range(500):
                archive.write(path, f"{i}.png")
    else:
        source = paths
    reader = Reader()
    options = {} if workers is None else {"workers": workers}
    if api in {"batch", "batch_files"}:
        stream = getattr(doctwill.Loader(ocr=reader), api)(source, **options)
    else:
        stream = getattr(doctwill, api)(source, ocr=reader, **options)
    next(stream)
    stream.close()
    assert 1 <= len(reader.calls) <= 2 * (workers or 1) + 1
    if workers in {None, 1}:
        assert len(set(reader.calls)) == 1


def test_unchanged_error_receipts(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    with zipfile.ZipFile("bundle.zip", "w") as archive:
        archive.writestr("notes.xyz", bytes(range(256)) * 3)
        archive.writestr("fail.json", b"{")
        archive.writestr("valid.txt", b"good")
    for workers in (1, 4):
        (missing,) = doctwill.convert_all(["missing.pdf"], workers=workers)
        assert missing.status == "failed"
        assert missing.warnings == [
            f"[Errno 2] No such file in the current folder {Path.cwd()}: 'missing.pdf'."
        ]
        unknown, bad, good = doctwill.convert_all("bundle.zip", workers=workers)
        assert (unknown.status, unknown.warnings) == (
            "unsupported",
            ["notes.xyz is not in a format DocTwill reads."],
        )
        assert bad.status == "failed" and good.output == "good"


@pytest.mark.parametrize("entry", ["load", "bytes", "ingest", "convert", "chunks"])
def test_exit_waits_for_a_direct_native_reader_to_reattach(tmp_path, entry):
    """The callback is still in native work when shutdown starts.

    Exit handlers run in reverse order. The observer registered before
    importing DocTwill must see the callback return before teardown.
    """
    path = _image(tmp_path / "exit.png")
    code = """
import atexit, os, sys, threading, time

entered = threading.Event()
release = threading.Event()
returned = threading.Event()

def observe():
    os.write(1, b"joined" if returned.is_set() else b"unfinished")

atexit.register(observe)
import doctwill
atexit.register(release.set)

class Reader:
    def recognize(self, picture, neighbors):
        entered.set()
        assert release.wait(5)
        time.sleep(0.05)
        returned.set()
        return "finished"

def read():
    path, api = sys.argv[1:]
    if api == "load":
        doctwill.load(path, ocr=Reader())
    elif api == "bytes":
        with open(path, "rb") as source:
            doctwill.load_bytes(path, source.read(), ocr=Reader())
    elif api == "ingest":
        list(doctwill.ingest(path, ocr=Reader()))
    else:
        doctwill.convert(path, to="chunks" if api == "chunks" else "markdown", ocr=Reader())

threading.Thread(target=read, daemon=True).start()
assert entered.wait(5)
sys.exit(0)
"""
    result = subprocess.run(
        [sys.executable, "-I", "-c", code, str(path), entry],
        check=False,
        timeout=15,
        capture_output=True,
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout == b"joined"
    assert result.stderr == b""
