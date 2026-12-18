"""Conflicting container timing, cancellation, and hostile provider behavior, all offline."""

import json
import os
import signal
import struct
import sys
import time

import doctwill
import pytest
from test_hidden_pictures import archive, relationships
from test_media_files import film, movie_deck, parts, recording, tone
from test_video import Reader
from test_video_client import ask, read_call
from test_video_providers import loopback_server, openai, provider, upload  # noqa: F401 - shared endpoint fixture


def repeat_edit(movie):
    data = bytearray(movie)
    start = data.index(b"elst")
    assert data[start + 4] == 0
    one = data[start + 12 : start + 24]
    extra = one * 719
    for tag in [b"moov", b"trak", b"edts", b"elst"]:
        pos = data.index(tag) - 4
        size = int.from_bytes(data[pos : pos + 4], "big")
        data[pos : pos + 4] = (size + len(extra)).to_bytes(4, "big")
    data[start + 8 : start + 12] = (720).to_bytes(4, "big")
    data[start + 24 : start + 24] = extra
    return bytes(data)


def test_ambiguous_timelines_are_never_sent(tmp_path, endpoint):
    movie = film(tmp_path)
    box = movie[movie.index(b"moov") - 4 :]
    short = bytearray(box)
    pos = box.index(b"mvhd") + 20
    short[pos : pos + 4] = (10).to_bytes(4, "big")
    changed = [
        movie + short,
        repeat_edit(movie),
        movie + b"\0\0\0\x08moof",
        movie + b"\0\0\0\0free",
        movie + b"\xff\xff\xff\xffmdat",
        movie[:8] + b"\0\0\0\x08moov" + movie[8:],
    ]
    for data in changed:
        doc = doctwill.load_bytes(
            "conflict.pptx", movie_deck(data), video=provider(endpoint), max_video_seconds=60
        )
        assert doc.readings[0]["status"] == "failed" and doc.metadata["video"]["seconds"] == 0
        assert not endpoint.calls


def test_metadata_and_padding_are_removed(tmp_path):
    original = film(tmp_path)
    marker = b"1234567890"
    with_tag = original.replace(b"\xa9too", b"\xa9ART")
    data = with_tag + struct.pack(">I4s", 8 + len(marker), b"free") + marker
    reader = Reader()
    doc = doctwill.load_bytes("tag.pptx", movie_deck(data), video=reader)
    assert doc.readings[0]["status"] == "read", doc.warnings
    ((sent, _),) = reader.calls
    assert marker not in sent and b"\xa9ART" not in sent and b"avc1" in sent


def three():
    return movie_deck(tone(), recording(1) + recording(2, "audioFile", "s"), sound=tone()[:-1] + b"\0")


@pytest.mark.parametrize("stop", [KeyboardInterrupt("stopped"), SystemExit(73), GeneratorExit("closed")])
@pytest.mark.parametrize("mode", ["load", "batch", "convert_all", "ingest"])
def test_callback_control_flow_is_preserved(tmp_path, mode, stop):
    path = tmp_path / "a.pptx"
    path.write_bytes(three())
    calls = []

    def callback(data):
        calls.append(data)
        raise stop

    loader = doctwill.Loader(video=callback)
    with pytest.raises(type(stop)) as caught:
        if mode == "load":
            loader.load(path)
        elif mode == "batch":
            next(loader.batch_files([path] * 6, workers=4))
        else:
            next(getattr(doctwill, mode)([path] * 6, workers=4, video=callback))
    assert caught.value is stop and len(calls) == 1


@pytest.mark.parametrize("mode", ["load", "batch", "convert_all", "ingest", "client"])
def test_interrupt_during_provider_request_stops_the_batch_and_deletes(tmp_path, endpoint, mode, monkeypatch):
    from doctwill.video.http import Transport

    original = Transport.request
    path = tmp_path / "multi.pptx"
    movie = film(tmp_path)
    path.write_bytes(movie_deck(movie, recording(2) + recording(3, "audioFile", "s")))
    if mode == "client":
        endpoint.answers.extend([ask(read_call("frames")), openai()])
    else:
        upload(endpoint, openai())

    def interrupted(self, url, **options):
        response = original(self, url, **options)
        if url == "/responses":
            signal.raise_signal(signal.SIGINT)
        return response

    monkeypatch.setattr(Transport, "request", interrupted)
    video = provider(endpoint, execution="client" if mode == "client" else "server")
    loader = doctwill.Loader(video=video)
    with pytest.raises(KeyboardInterrupt):
        if mode in ("load", "client"):
            loader.load(path)
        elif mode == "batch":
            next(loader.batch_files([path] * 6, workers=4))
        else:
            next(getattr(doctwill, mode)([path] * 6, workers=4, video=video))
    assert [m for m, _, _, _ in endpoint.calls] == (
        ["POST"] if mode == "client" else ["POST", "POST", "DELETE"]
    )


@pytest.mark.parametrize("mode", ["batch", "convert_all", "ingest"])
def test_closing_after_first_result_sends_only_that_document(tmp_path, endpoint, mode):
    path = tmp_path / "one.pptx"
    path.write_bytes(movie_deck(film(tmp_path)))
    upload(endpoint, openai())
    video = provider(endpoint)
    if mode == "batch":
        stream = doctwill.Loader(video=video).batch_files([path] * 8, workers=4)
    else:
        stream = getattr(doctwill, mode)([path] * 8, workers=4, video=video)
    next(stream)
    stream.close()
    assert [m for m, _, _, _ in endpoint.calls] == ["POST", "POST", "DELETE"]


def test_decoder_killed_by_sigint_never_advances_to_next_recording(tmp_path, monkeypatch):
    monkeypatch.setenv("PATH", str(tmp_path))
    reader = Reader()
    if os.name != "posix":
        # No child can receive SIGINT here. The movie must fail before any upload.
        data = movie_deck(b"RIFF0000AVI ", recording(1))
        doc = doctwill.load_bytes("test.pptx", data, video=reader)
        assert "process limits" in doc.readings[0]["reason"]
        assert not reader.calls
        return
    executable = tmp_path / "ffmpeg"
    executable.write_text(
        f"#!{sys.executable} -I\nimport os,signal\nsignal.signal(signal.SIGINT,signal.SIG_DFL)\nos.kill(os.getpid(),signal.SIGINT)\n"
    )
    executable.chmod(0o700)
    data = movie_deck(b"RIFF0000AVI ", recording(1) + recording(2, "audioFile", "s"))
    with pytest.raises(KeyboardInterrupt):
        doctwill.load_bytes("test.pptx", data, video=reader)
    assert not reader.calls


def test_connection_and_send_share_the_deadline(monkeypatch, endpoint):
    import http.client
    import threading

    gate = threading.Event()

    def slow_connect(self):
        gate.wait(4)

    monkeypatch.setattr(http.client.HTTPConnection, "connect", slow_connect)
    try:
        doc = doctwill.load_bytes("voice.pptx", movie_deck(tone()), video=provider(endpoint, timeout=0.1))
        assert doc.metadata["video"]["bytes"] == 0 and "timed out" in doc.readings[0]["reason"]
        assert not endpoint.calls
    finally:
        gate.set()


def test_no_trickle_beyond_deadline(tmp_path, endpoint):
    def slow(handler):
        try:
            for _ in range(40):
                handler.wfile.write(b" ")
                time.sleep(0.025)
            handler.wfile.write(json.dumps(openai()[1]).encode())
        except OSError:
            pass

    upload(endpoint, (200, slow, {}))
    data = movie_deck(film(tmp_path))
    doc = doctwill.load_bytes("a.pptx", data, video=provider(endpoint, timeout=0.25))
    assert "timed out" in doc.readings[0]["reason"]
    assert endpoint.calls[-1][0] == "DELETE"


def test_per_document_request_limit_and_one_line_per_statement():
    many = parts(movie_deck(tone(), "".join(recording(n, key=f"v{n}") for n in range(70))))
    links = []
    for n in range(70):
        many[f"ppt/media/f{n}"] = tone()[:-1] + bytes([n])
        links.append((f"v{n}", "audio", f"../media/f{n}"))
    many["ppt/slides/_rels/slide1.xml.rels"] = relationships(links)
    doc = doctwill.load_bytes("tiny.pptx", archive(many), video=lambda data: "One\u2028two\u2029three")
    assert doc.metadata["video"]["requests"] == 32 and doc.metadata["video"]["failed"] == 38
    assert "max_video_calls" in doc.readings[-1]["reason"]
    assert "38 recordings" in str(doc.warnings)
    assert "One two three" in doc.content


def test_explicit_max_video_calls_counts_refusal_and_stateless_turns(tmp_path, endpoint):
    movie = film(tmp_path)
    data = movie_deck(movie, recording(1) + recording(2, "audioFile", "s"))
    upload(endpoint, openai(content=[{"type": "refusal", "refusal": "no"}]))
    doc = doctwill.load_bytes("read.pptx", data, video=provider(endpoint), max_video_calls=1)
    assert len(endpoint.calls) == 3 and [r["status"] for r in doc.readings] == ["refused", "failed"]
    assert doc.metadata["video"]["over_calls"] == 1 and "max_video_calls" in str(doc.warnings)
    endpoint.answers.append(ask(read_call("audio", frames=None)))
    doc = doctwill.load_bytes(
        "read.pptx", data, video=provider(endpoint, execution="client"), max_video_calls=1
    )
    assert len(endpoint.calls) == 4 and doc.metadata["video"]["requests"] == 1
    assert "max_video_calls" in str(doc.warnings)


def test_hosted_body_limit_includes_encoding_and_multipart(tmp_path, endpoint):
    # One WAV fits in 17 kB before base64. A hosted request cannot fit.
    for name in ("openai", "gemini"):
        doc = doctwill.load_bytes(
            "voice.pptx", movie_deck(tone()), video=provider(endpoint, name), max_media_bytes=17000
        )
        assert "max_media_bytes" in doc.readings[0]["reason"]
        assert doc.metadata["video"]["bytes"] == 0 and not endpoint.calls
    movie = film(tmp_path)
    upload(endpoint, openai())
    doc = doctwill.load_bytes("movie.pptx", movie_deck(movie), video=provider(endpoint))
    total = sum(len(body) for _, _, _, body in endpoint.calls)
    assert doc.metadata["video"]["bytes"] == doc.metadata["media"][0]["uploaded_bytes"] == total
    assert total > doc.readings[0]["sent"][0]["bytes"]


def test_standalone_film_is_outside_the_document_reader(tmp_path, endpoint):
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("film.mp4", film(tmp_path), video=provider(endpoint))
    assert not endpoint.calls


def test_omissions_count_shapes_once():
    data = movie_deck(tone(), "".join(recording(n, dual=True) for n in range(110)))
    doc = doctwill.load_bytes("many.pptx", data, max_entries=50)
    assert doc.metadata["media"][-1]["omitted"] == 60
