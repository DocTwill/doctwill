"""Generated documents and in-process readers. Never contact a hosted provider."""

import hashlib
import io
import shutil
import subprocess
import wave

import doctwill
import pytest
from test_media_files import (
    CODECS,
    film,
    movie_deck,
    odp,
    python_deck,
    recording,
    shape,
    sheet_sound,
    tone,
    word_sound,
)


class Reader:
    model = "fixture"
    cache_key = "clip-v1"

    def __init__(self):
        self.calls = []

    def recognize(self, data, clip):
        self.calls.append((data, clip))
        statements = [
            {"kind": "speech", "text": "Sound 31", "start_seconds": 0.1, "end_seconds": 0.4},
            {"kind": "action", "text": "A tone sounds.", "start_seconds": 0},
        ]
        if clip["media_type"] == "video/mp4":
            statements.append({"kind": "screen", "text": "Scene 42", "start_seconds": 0.5})
        return {"statements": statements, "input_tokens": 17, "output_tokens": 9, "model": "reader-1"}


def test_repeated_clip_has_one_timed_reading_per_placement(tmp_path, monkeypatch):
    original = film(tmp_path)
    data = python_deck(original)
    reader = Reader()
    doc = doctwill.load_bytes("talk.pptx", data, video=reader)
    assert len(reader.calls) == 1, doc.warnings
    ((raw, clip),) = reader.calls
    assert clip["has_audio"] and clip["fps"] == 25
    assert doc.content.index("Slide 1") < doc.content.index("Model reading") < doc.content.index("Slide 2")
    assert "Slide 3" not in doc.content and doc.content.count("Scene 42") == 1
    assert doc.metadata["video"]["hidden"] == 1 and doc.metadata["video"]["seconds"] == 1
    assert doc.metadata["token_usage"] == {"input_tokens": 17, "output_tokens": 9, "total_tokens": 26}
    first, repeat = doc.readings
    assert first["status"] == "read" and first["model"] == "reader-1"
    assert first["sha256"] == hashlib.sha256(raw).hexdigest()
    assert repeat["same_as"] == 0 and repeat["status"] == "repeat"
    times = doc.metadata["media"][0]["statements"]
    assert [t["start_seconds"] for t in times] == [0, 0.1, 0.5]
    for t in times:
        b = doc.blocks[t["block"]]
        assert b["reading"] == 0 and b["source"]["slide"] == 1
        assert "Model reading" in doc.content.encode()[b["start"] : b["end"]].decode()
    monkeypatch.setenv("PATH", "")
    failed = doctwill.load_bytes("missing.pptx", data, video=reader)
    assert not failed.metadata["video"]["calls"] and "Install ffmpeg" in failed.readings[0]["reason"]


@pytest.mark.parametrize("fmt", CODECS)
def test_standard_video_for_every_container(tmp_path, fmt):
    original = film(tmp_path, fmt)
    reader = Reader()
    doc = doctwill.load_bytes("talk.pptx", movie_deck(original), video=reader)
    assert len(reader.calls) == 1, doc.warnings
    ((data, clip),) = reader.calls
    assert b"avc1" in data and b"mp4a" in data and data[4:8] == b"ftyp"
    assert clip["has_audio"] and clip["media_type"] == "video/mp4" and clip["width"] == 320
    assert doc.readings[0]["sent"][0]["bytes"] == len(data)
    if fmt in ("mp4", "mov"):
        # Remuxing preserves the encoded video samples.
        def samples(raw):
            return subprocess.run(
                [
                    "ffmpeg",
                    "-v",
                    "error",
                    "-i",
                    "pipe:0",
                    "-map",
                    "0:v:0",
                    "-c",
                    "copy",
                    "-f",
                    "h264",
                    "pipe:1",
                ],
                input=raw,
                capture_output=True,
                check=True,
                timeout=15,
            ).stdout

        assert samples(original) == samples(data)


def test_old_codec_clamped_and_missing_decoder_reported(tmp_path, monkeypatch):
    movie = film(tmp_path, size="1440x360", fps=50, codec="mpeg4")
    reader = Reader()
    data = movie_deck(movie)
    doc = doctwill.load_bytes("large.pptx", data, video=reader)
    assert len(reader.calls) == 1, doc.warnings
    ((_, clip),) = reader.calls
    assert clip["width"] <= 1280 and clip["fps"] <= 30
    monkeypatch.setenv("PATH", "")
    doc = doctwill.load_bytes("large.pptx", data, video=reader)
    assert doc.readings[0]["status"] == "failed" and "Install ffmpeg" in doc.readings[0]["reason"]
    assert len(reader.calls) == 1


@pytest.mark.parametrize(
    "name,build", [("sheet.xlsx", sheet_sound), ("voice.docx", word_sound), ("talk.odp", odp)]
)
def test_sound_in_other_documents_is_read_once(name, build):
    reader = Reader()
    doc = doctwill.load_bytes(name, build(), video=reader)
    assert len(reader.calls) == 1 and reader.calls[0][0] == tone()
    assert doc.readings[0]["object"] == "audio" and doc.content.count("Sound 31") == 1
    if name.endswith("odp"):
        assert [r["status"] for r in doc.readings] == ["read", "repeat", "skipped"]


def test_sound_conversion(tmp_path):
    if not shutil.which("ffmpeg"):
        pytest.skip("Generating MP3 requires ffmpeg")
    sound = subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330",
            "-t",
            "1",
            "-f",
            "mp3",
            "pipe:1",
        ],
        capture_output=True,
        timeout=15,
        check=True,
    ).stdout
    reader = Reader()
    doc = doctwill.load_bytes("song.pptx", movie_deck(sound), video=reader)
    assert len(reader.calls) == 1, doc.warnings
    ((data, info),) = reader.calls
    assert info["media_type"] == "audio/wav"
    with wave.open(io.BytesIO(data)) as stream:
        assert stream.getframerate() == 16000 and stream.getnchannels() == 1


def test_seconds_limit_does_not_open_or_charge_links_and_cache_hits(tmp_path):
    data = movie_deck(
        tone(),
        recording(2) + recording(3, key="x") + recording(4, "audioFile", "s"),
        sound=tone()[:-1] + b"\x00",
    )
    reader = Reader()
    doc = doctwill.load_bytes("set.pptx", data, video=reader, max_video_seconds=1)
    assert [r["status"] for r in doc.readings] == ["read", "skipped", "failed"]
    assert "max_video_seconds" in doc.readings[-1]["reason"]
    assert doc.metadata["video"]["seconds"] == 1 and len(reader.calls) == 1
    data = movie_deck(tone())
    loader = doctwill.Loader(video=reader, cache_dir=tmp_path)
    doc = loader.load_bytes("first.pptx", data)
    cached = loader.load_bytes("first.pptx", data)
    reused = loader.load_bytes("second.pptx", data)
    assert doc.metadata["video"]["seconds"] == 1 and cached.metadata["video"]["seconds"] == 0
    assert cached.metadata["token_usage_cached"] == doc.metadata["token_usage"]
    assert reused.metadata["video"]["cached"] == 1 and reused.metadata["video"]["seconds"] == 0
    assert "token_usage" not in reused.metadata and len(reader.calls) == 2
    assert "Model reading" not in doctwill.load_bytes("first.pptx", data, cache_dir=tmp_path).content


@pytest.mark.parametrize("status", ["cut", "refused", "empty", "failed"])
def test_incomplete_readings_withhold_text_and_keep_tokens(tmp_path, status):
    calls = []

    def read(data):
        calls.append(data)
        answer = {"input_tokens": 5, "output_tokens": 1, "statements": []}
        if status != "empty":
            answer["statements"].append({"text": "secret", "start_seconds": 2, "kind": "action"})
        if status in ("cut", "refused"):
            answer[status] = True
        return answer

    read.cache_key = "failed"
    deck = movie_deck(tone(), shape("Native") + recording(2))
    for _ in range(2):
        doc = doctwill.load_bytes("bad.pptx", deck, video=read, cache_dir=tmp_path)
        assert doc.readings[0]["status"] == status
        assert doc.metadata["video"][status] == 1 and doc.metadata["incomplete"]
        assert doc.metadata["token_usage"]["total_tokens"] == 6
        assert doc.content.strip() == "Native" and "slide 1" in doc.warnings[-1]
    assert len(calls) == 2


def test_receipts_account_for_ocr_and_video_together(tmp_path):
    from test_hidden_pictures import archive, shown
    from test_media_files import parts

    class Poster:
        def recognize(self, picture, neighbors):
            return {"text": "Poster read", "input_tokens": 3, "output_tokens": 6}

    files = parts(python_deck(film(tmp_path)))
    poster = next(p for p in files if p.startswith("ppt/media/") and p.endswith(".png"))
    files[poster] = shown()
    doc = doctwill.load_bytes("both.pptx", archive(files), ocr=Poster(), video=Reader())
    assert doc.metadata["ocr"]["calls"] == 1 and doc.metadata["video"]["calls"] == 1
    assert doc.metadata["token_usage"] == {"input_tokens": 20, "output_tokens": 15, "total_tokens": 35}
    assert "Poster read" in doc.content and "Scene 42" in doc.content


def test_size_duration_and_pixel_limits_do_not_send(tmp_path):
    data = film(tmp_path)
    reader = Reader()
    for limit, maximum in [("max_video_seconds", 0.5), ("max_media_bytes", 500), ("max_pixels", 100)]:
        doc = doctwill.load_bytes("limit.pptx", movie_deck(data), video=reader, **{limit: maximum})
        assert limit in doc.readings[0]["reason"] and not doc.metadata["video"]["seconds"]
    at = data.index(b"mvhd")
    scale = int.from_bytes(data[at + 16 : at + 20], "big")
    forged = data[: at + 20] + (700 * scale).to_bytes(4, "big") + data[at + 24 :]
    doc = doctwill.load_bytes("long.pptx", movie_deck(forged), video=reader)
    assert "600 seconds" in doc.readings[0]["reason"]
    assert not reader.calls


def test_subprocess_limits_and_demuxer_are_enforced(tmp_path, monkeypatch):
    import os
    import sys

    if os.name != "posix":
        pytest.skip("ffmpeg conversion requires Unix descriptor and resource limits")
    program = tmp_path / "ffmpeg"
    program.write_text(
        f"#!{sys.executable} -I\n"
        + """
import os,resource,sys
args=sys.argv
assert args[args.index("-f")+1]=="avi"
assert args[args.index("-format_whitelist")+1]=="avi"
assert args[args.index("-protocol_whitelist")+1]=="fd"
assert args[args.index("-i")+1]=="fd:" and args[-1]=="fd:"
assert "OPENAI_API_KEY" not in os.environ
assert resource.getrlimit(resource.RLIMIT_AS)[0]==1536<<20
assert resource.getrlimit(resource.RLIMIT_FSIZE)[0]==256
os.write(1,b"x"*2000)
"""
    )
    program.chmod(0o700)
    monkeypatch.setenv("PATH", str(tmp_path))
    monkeypatch.setenv("OPENAI_API_KEY", "not-a-real-key")
    reader = Reader()
    doc = doctwill.load_bytes("limit.pptx", movie_deck(b"RIFF0000AVI "), video=reader, max_media_bytes=256)
    assert "media limit (256 bytes)" in doc.readings[0]["reason"]
    assert not reader.calls


def test_playlist_and_unknown_bytes_never_reach_a_reader():
    for data in (b"#EXTM3U\nfile:local.mp4", b"ffconcat version 1.0\nfile 'a'", b"not a film"):
        reader = Reader()
        doc = doctwill.load_bytes("bad.pptx", movie_deck(data), video=reader)
        assert not reader.calls and doc.readings[0]["status"] == "failed"
