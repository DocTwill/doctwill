"""Paid OCR stops at a Python interruption. All readers and documents are local."""

import io
import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

import doctwill
import pytest


class Stop(BaseException):
    setting = True  # A provider's setting flag must never disguise a cancellation.


class Reader:
    def __init__(self, error):
        self.error = error
        self.calls = 0
        self.lock = threading.Lock()

    def recognize(self, picture, neighbors):
        with self.lock:
            self.calls += 1
            if self.calls == 2:
                raise self.error
            return f"PAGE {self.calls}"


@pytest.fixture
def pages(tmp_path):
    from test_ocr_reading import page, scanned

    path = tmp_path / "pages.pdf"
    path.write_bytes(scanned([page(f"PAGE {n}") for n in range(1, 6)]))
    return path


@pytest.mark.parametrize("kind", [KeyboardInterrupt, SystemExit, GeneratorExit, Stop])
def test_a_provider_can_end_the_read_on_page_two(pages, kind):
    for read in (
        lambda r: doctwill.load(pages, ocr=r),
        lambda r: doctwill.load_bytes(pages.name, pages.read_bytes(), ocr=r),
        lambda r: doctwill.convert(pages, ocr=r),
        lambda r: list(doctwill.ingest(pages, ocr=r)),
        lambda r: list(doctwill.convert_all(pages.read_bytes(), ocr=r)),
    ):
        reader = Reader(kind(23))
        with pytest.raises(kind) as raised:
            read(reader)
        assert raised.value is reader.error
        assert reader.calls == 2


def test_an_ordinary_failure_still_costs_just_one_page(pages):
    reader = Reader(ValueError("private request data"))
    doc = doctwill.load(pages, ocr=reader)
    assert reader.calls == 5
    readings = doc.to_dict()["readings"]
    assert [r["status"] for r in readings] == ["read", "failed", "read", "read", "read"]
    assert readings[1]["reason"] == "the OCR provider raised ValueError"


@pytest.mark.parametrize("workers", [1, 8])
def test_interrupt_in_a_batch_stops_all_readers(pages, workers):
    from test_batch import _assert_readers_gone

    # A single PDF tests page two. More copies exercise workers racing for the GIL.
    for read in (
        lambda r: doctwill.Loader(ocr=r).batch(pages.parent, workers=workers),
        lambda r: doctwill.Loader(ocr=r).batch_files([pages] * 40, workers=workers),
        lambda r: doctwill.ingest(pages.parent, ocr=r, workers=workers),
        lambda r: doctwill.convert_all([pages] * 40, ocr=r, workers=workers),
    ):
        reader = Reader(KeyboardInterrupt("stop"))
        stream = read(reader)
        with pytest.raises(KeyboardInterrupt) as raised:
            next(stream)
        assert raised.value is reader.error
        assert reader.calls == 2
        assert list(stream) == []
        _assert_readers_gone(time.monotonic() + 2)


def test_workbook_interrupt(tmp_path):
    from test_hidden_pictures import one_cell, sheet_picture, shown, workbook

    path = tmp_path / "pages.xlsx"
    pictures = {n: shown(n) for n in range(1, 6)}
    path.write_bytes(workbook("xlsx", [one_cell(n, 0, sheet_picture(n)) for n in pictures], pictures))
    for read in (
        lambda r: doctwill.convert(path, to="chunks", ocr=r),
        lambda r: list(doctwill.ingest([path], workers=8, ocr=r)),
        lambda r: list(doctwill.convert_all(path, to="chunks", ocr=r)),
    ):
        reader = Reader(GeneratorExit())
        with pytest.raises(GeneratorExit) as raised:
            read(reader)
        assert raised.value is reader.error
        assert reader.calls == 2


def test_a_loader_can_be_reused_after_interruption(pages):
    reader = Reader(SystemExit(37))
    loader = doctwill.Loader(ocr=reader)
    with pytest.raises(SystemExit) as raised:
        list(loader.batch_files([pages], workers=8))
    assert raised.value is reader.error and raised.value.code == 37
    assert loader.load(pages).content
    assert reader.calls == 7


def test_an_interrupt_prevents_queued_requests(pages):
    from test_batch import _assert_readers_gone

    # Put two readers inside the provider with only one request slot.
    waiting = threading.Barrier(2)
    stop = SystemExit(6)

    class Agent(doctwill.OCRAgent):
        sent = 0

        def recognize(self, picture, neighbors):
            waiting.wait(5)
            return super().recognize(picture, neighbors)

        def _request(self, png, neighbors, structured):
            self.sent += 1
            raise stop

    class Model:
        def invoke(self, request):
            raise AssertionError("unexpected transport")

    agent = Agent(chat_model=Model(), model_id="local", max_workers=1)
    with pytest.raises(SystemExit) as raised:
        list(doctwill.ingest([pages, pages], workers=8, ocr=agent))
    assert raised.value is stop and agent.sent == 1
    _assert_readers_gone(time.monotonic() + 2)


@pytest.mark.parametrize("read", [doctwill.ingest, doctwill.convert_all])
def test_an_input_generator_can_abort_a_batch(pages, read):
    from test_batch import _assert_readers_gone

    stop = GeneratorExit()

    def paths():
        yield pages
        raise stop

    with pytest.raises(GeneratorExit) as raised:
        list(read(paths(), workers=8, ocr=Reader(AssertionError())))
    assert raised.value is stop
    _assert_readers_gone(time.monotonic() + 2)


def test_closing_a_generator_stops_an_in_flight_file(pages):
    from PIL import Image
    from test_batch import _assert_readers_gone, _image

    # The first file waits for the second to enter recognize. Closing the
    # generator must wait for that call and prevent pages 2 through 5.
    running = threading.Event()
    release = threading.Event()
    finished = threading.Event()
    first = _image(pages.parent / "first.png").read_bytes()

    class Gated:
        calls = 0

        def recognize(self, picture, neighbors):
            # PNG filtering and deflate can change without changing a pixel.
            if picture[16:24] == first[16:24]:
                assert (
                    Image.open(io.BytesIO(picture)).convert("RGB").tobytes()
                    == Image.open(io.BytesIO(first)).convert("RGB").tobytes()
                )
                assert running.wait(5)
                return "first"
            self.calls += 1
            if self.calls == 1:
                running.set()
                release.wait(5)
                finished.set()
            return "read"

    reader = Gated()
    stream = doctwill.convert_all([first, pages], workers=2, ocr=reader)
    assert next(stream).output.strip() == "first"
    release.set()
    stream.close()
    assert reader.calls == 1
    assert finished.is_set()
    _assert_readers_gone(time.monotonic() + 2)


@pytest.mark.parametrize("read", [doctwill.ingest, doctwill.convert_all])
def test_ocr_continues_while_the_caller_uses_a_result(read, tmp_path):
    from test_batch import _assert_readers_gone, _image

    path = _image(tmp_path / "scan.png")
    ahead = threading.Event()

    class Provider:
        calls = 0

        def recognize(self, picture, neighbors):
            self.calls += 1
            if self.calls == 2:
                ahead.set()
            return "read"

    # The first result must leave the one-file window before the second
    # picture can be admitted. The caller never asks for a second result.
    reader = Provider()
    stream = read([path] * 10, workers=8, ocr=reader, max_batch_bytes=1)
    try:
        assert next(stream).status == "ok"
        assert ahead.wait(5)
    finally:
        stream.close()
    assert reader.calls == 2
    _assert_readers_gone(time.monotonic() + 2)


def test_actual_ctrl_c_in_a_child(tmp_path):
    from test_hidden_pictures import shown

    pptx = pytest.importorskip("pptx")
    deck = pptx.Presentation()
    for n in range(3):
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.shapes.add_picture(io.BytesIO(shown(n)), 0, 0)
    path = tmp_path / "pages.pptx"
    deck.save(path)
    subprocess.run([sys.executable, "-I", __file__, str(path)], timeout=20, check=True)


def _interrupt(path):
    def send():
        if os.name == "nt":
            signal.raise_signal(signal.SIGINT)
        else:
            os.kill(os.getpid(), signal.SIGINT)

    class Signal:
        calls = 0

        def recognize(self, picture, neighbors):
            self.calls += 1
            if self.calls == 1:
                send()
            return "read"

    for read in (
        lambda r: doctwill.load(path, ocr=r),
        lambda r: list(doctwill.ingest([path], ocr=r, workers=1)),
        lambda r: list(doctwill.convert_all([path], ocr=r, workers=8)),
    ):
        reader = Signal()
        with pytest.raises(KeyboardInterrupt):
            read(reader)
        assert reader.calls == 1

    # This answer is released on a worker *after* recognize returns.
    # Only the main thread can handle the pending signal. No sleep or race
    # with a timer is needed to put SIGINT between callbacks.
    class Answer(str):
        def __del__(self):
            send()

    class Between:
        calls = 0

        def recognize(self, picture, neighbors):
            self.calls += 1
            return Answer("first") if self.calls == 1 else "later"

    reader = Between()
    stream = doctwill.Loader(ocr=reader).batch_files([path], workers=8)
    with pytest.raises(KeyboardInterrupt):
        next(stream)
    assert reader.calls == 1
    assert list(stream) == []

    # Ctrl-C in the caller's code closes a retained stream via closing().
    # Another request is already in progress. Closing must join it before
    # returning without sending its remaining slides.
    from contextlib import closing

    running = threading.Event()
    release = threading.Event()
    finished = threading.Event()

    class Busy:
        calls = 0

        def recognize(self, picture, neighbors):
            self.calls += 1
            if self.calls == 4:
                running.set()
                release.wait(5)
                finished.set()
            return "read"

    def interrupt(*_):
        release.set()
        raise KeyboardInterrupt

    signal.signal(signal.SIGINT, interrupt)
    reader = Busy()
    stream = doctwill.ingest([path] * 10, ocr=reader, workers=8, max_batch_bytes=1)
    with pytest.raises(KeyboardInterrupt), closing(stream):
        next(stream)
        assert running.wait(5)
        send()
    assert finished.is_set() and reader.calls == 4
    assert list(stream) == []


if __name__ == "__main__":
    _interrupt(Path(sys.argv[1]))
