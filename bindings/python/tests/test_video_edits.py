"""What a decoder can recover from a submitted clip, including when ignoring MP4 edits."""

import base64
import io
import json
import os
import shutil
import struct
import subprocess
import sys
import wave
from array import array

import doctwill
import pytest
from test_media_files import film, movie_deck, tone
from test_video import Reader
from test_video_providers import gemini, loopback_server, openai, provider, upload  # noqa: F401 - shared endpoint fixture


def ffmpeg(*args):
    if not shutil.which("ffmpeg"):
        pytest.skip("Generating or decoding a movie requires ffmpeg")
    return subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-nostdin", "-threads", "2", "-y", *map(str, args)],
        capture_output=True,
        check=True,
        timeout=30,
    ).stdout


def shorten(data, seconds):
    """Shrink all four clocks of an unfragmented MP4 while leaving the entire sample table."""
    data = bytearray(data)

    def field(start, offset):
        return int.from_bytes(data[start + offset : start + offset + 4], "big")

    def write(start, offset, ticks):
        assert data[start + 4] == 0
        data[start + offset : start + offset + 4] = ticks.to_bytes(4, "big")

    mvhd = data.index(b"mvhd")
    scale = field(mvhd, 16)
    duration = scale * seconds
    write(mvhd, 20, duration)
    for tag, position in [(b"tkhd", 24), (b"mdhd", 20), (b"elst", 12)]:
        offset = 0
        while (at := data.find(tag, offset)) != -1:
            write(at, position, seconds * field(at, 16) if tag == b"mdhd" else duration)
            offset = at + 4
    return bytes(data)


def submitted(data):
    reader = Reader()
    doc = doctwill.load_bytes("trim.pptx", movie_deck(data), video=reader)
    assert len(reader.calls) == 1, doc.warnings
    ((encoded, clip),) = reader.calls
    return encoded, clip["duration_seconds"]


def test_hour_of_samples_edited_to_five_seconds(tmp_path):
    path = tmp_path / "hour.mp4"
    ffmpeg(
        "-f",
        "lavfi",
        "-i",
        "color=size=64x64:rate=1:duration=3600",
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-g",
        "250",
        path,
    )
    shortened = shorten(path.read_bytes(), 5)
    sent, seconds = submitted(shortened)
    path.write_bytes(sent)
    assert 4 <= seconds <= 6
    frames = ffmpeg(
        "-ignore_editlist",
        "1",
        "-i",
        path,
        "-vf",
        "scale=1:1",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "gray",
        "-f",
        "rawvideo",
        "pipe:1",
    )
    assert 4 <= len(frames) <= 6


def movie_with_private_ends(path, b_frames=0):
    # Red and a tone surround a blue and silent middle. One long GOP, so
    # neither cut lands on a key frame. A decoder can use red as preroll,
    # but no such frame belongs to the submitted recording.
    ffmpeg(
        "-f",
        "lavfi",
        "-i",
        "color=red:s=96x64:r=10:d=6,drawbox=color=blue:t=fill:enable='between(t,2,3.99)'",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=660:sample_rate=48000:duration=6,volume=0:enable='between(t,1.95,4.05)'",
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-sc_threshold",
        "0",
        "-g",
        "100",
        "-bf",
        str(b_frames),
        "-c:a",
        "aac",
        path,
    )


@pytest.mark.parametrize("codec", ["copy", "mpeg4"])
def test_between_keyframes_both_ends_even_when_player_ignores_edits(tmp_path, codec):
    movie = tmp_path / "source.mp4"
    if codec == "copy":
        movie_with_private_ends(movie)
    else:
        path = tmp_path / "original.mp4"
        movie_with_private_ends(path)
        ffmpeg("-i", path, "-c:a", "copy", "-c:v", "mpeg4", "-g", "100", "-sc_threshold", "1000000000", movie)
    trimmed = tmp_path / "cut.mp4"
    ffmpeg("-ss", "2.2", "-i", movie, "-t", "1.6", "-c", "copy", trimmed)
    encoded, seconds = submitted(trimmed.read_bytes())
    trimmed.write_bytes(encoded)
    assert 1.5 <= seconds <= 1.7
    frames = ffmpeg(
        "-ignore_editlist",
        "1",
        "-i",
        trimmed,
        "-vf",
        "scale=1:1",
        # Avoid synthesizing duplicate frames for the encoder's B-frame delay.
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "rgb24",
        "-f",
        "rawvideo",
        "pipe:1",
    )
    assert 15 <= len(frames) // 3 <= 17
    assert all(blue > red + 100 for red, blue in zip(frames[::3], frames[2::3], strict=True))
    audio = array(
        "h",
        ffmpeg(
            "-ignore_editlist", "1", "-i", trimmed, "-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"
        ),
    )
    assert 1.5 * 16000 <= len(audio) <= 1.7 * 16000
    assert max(map(abs, audio)) < 100


@pytest.mark.parametrize("b_frames", [0, 3])
def test_edits_keep_samples_on_both_sides_of_the_cut_out_of_the_submission(tmp_path, b_frames):
    path = tmp_path / "middle.mp4"
    movie_with_private_ends(path, b_frames)
    raw = bytearray(path.read_bytes())

    # Keep the entire six-second sample table, with a 1.6 s presentation
    # of the middle of each track starting 2.2 seconds into the media.
    def number(offset):
        return int.from_bytes(raw[offset : offset + 4], "big")

    def write(offset, value):
        raw[offset : offset + 4] = value.to_bytes(4, "big")

    mvhd = raw.index(b"mvhd")
    duration = round(1.6 * number(mvhd + 16))
    write(mvhd + 20, duration)
    for find in (raw.index, raw.rindex):
        write(find(b"tkhd") + 24, duration)
        edit = find(b"elst")
        write(edit + 12, duration)
        write(edit + 16, number(edit + 16) + round(2.2 * number(find(b"mdhd") + 16)))
    sent, seconds = submitted(bytes(raw))
    assert 1.5 <= seconds <= 1.7
    path.write_bytes(sent)
    frames = ffmpeg(
        "-ignore_editlist",
        "1",
        "-i",
        path,
        "-vf",
        "scale=1:1",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "rgb24",
        "-f",
        "rawvideo",
        "pipe:1",
    )
    assert 15 <= len(frames) // 3 <= 17 and all(x < 10 for x in frames[::3])
    audio = array(
        "h",
        ffmpeg(
            "-ignore_editlist", "1", "-i", path, "-vn", "-ar", "16000", "-ac", "1", "-f", "s16le", "pipe:1"
        ),
    )
    assert max(map(abs, audio)) < 100 and 1.5 <= len(audio) / 16000 <= 1.7


def test_audio_only_mp4_trim_and_sample_cleanup(tmp_path):
    original = tmp_path / "original.mp4"
    movie_with_private_ends(original)
    path = tmp_path / "sound.m4a"
    ffmpeg("-i", original, "-vn", "-c:a", "copy", path)
    raw = bytearray(path.read_bytes())
    clock = raw.index(b"mvhd") + 16
    scale = int.from_bytes(raw[clock : clock + 4], "big")
    for name, offset in [(b"mvhd", 20), (b"tkhd", 24), (b"elst", 12)]:
        at = raw.index(name) + offset
        raw[at : at + 4] = round(1.6 * scale).to_bytes(4, "big")
    start = raw.index(b"elst") + 16
    raw[start : start + 4] = (int.from_bytes(raw[start : start + 4], "big") + round(2.2 * 48000)).to_bytes(
        4, "big"
    )
    sent, seconds = submitted(bytes(raw))
    assert 1.59 <= seconds <= 1.61
    assert sent[12:16] == b"fmt " and sent[36:40] == b"data" and max(map(abs, array("h", sent[44:]))) < 100


def test_sound_track_with_an_independent_early_end(tmp_path):
    movie = tmp_path / "audio.mp4"
    movie_with_private_ends(movie)
    raw = bytearray(movie.read_bytes())
    # Make just the audio edit and its tkhd end after the first second.
    start = raw.index(b"mvhd") + 16
    scale = int.from_bytes(raw[start : start + 4], "big")
    for name, offset in [(b"tkhd", 24), (b"elst", 12)]:
        at = raw.rindex(name) + offset
        raw[at : at + 4] = scale.to_bytes(4, "big")
    sent, seconds = submitted(bytes(raw))
    movie.write_bytes(sent)
    assert 5.9 <= seconds <= 6.1
    samples = ffmpeg(
        "-ignore_editlist", "1", "-i", movie, "-vn", "-ar", "16000", "-ac", "1", "-f", "s16le", "pipe:1"
    )
    assert 0.95 <= len(samples) / 32000 <= 1.05


def test_only_pcm_samples_and_format_survive_without_ffmpeg(monkeypatch):
    def chunk(tag, data):
        return tag + struct.pack("<I", len(data)) + data + b"\0" * (len(data) % 2)

    clean = tone()
    info = chunk(b"LIST", b"INFO" + chunk(b"IART", b"Hidden artist") + chunk(b"ICMT", b"GPS hidden"))
    for before, after in [(info, b""), (b"", info), (chunk(b"JUNK", b"odd"), info)]:
        body = b"WAVE" + chunk(b"fmt ", clean[20:36] + b"\0\0private") + before + clean[36:] + after
        original = b"RIFF" + struct.pack("<I", len(body)) + body
        monkeypatch.setenv("PATH", "")
        sent, seconds = submitted(original)
        assert sent == clean and seconds == 1
        with wave.open(io.BytesIO(sent)) as stream:
            assert stream.readframes(stream.getnframes()) == clean[44:]


@pytest.mark.parametrize("name", ["openai", "gemini", "vertex-gemini"])
def test_wav_cleaned_on_the_wire_without_ffmpeg(monkeypatch, endpoint, name):
    original = tone()
    tag = b"LIST" + struct.pack("<I", 12) + b"INFOprivate!"
    body = original[8:36] + tag + original[36:]
    raw = b"RIFF" + struct.pack("<I", len(body)) + body
    monkeypatch.setenv("PATH", "")
    endpoint.answers.append(openai() if name == "openai" else gemini())
    setting = provider(endpoint, name, **({"project": "test"} if name == "vertex-gemini" else {}))
    doctwill.load_bytes("audio.pptx", movie_deck(raw), video=setting)
    ((_, _, _, data),) = endpoint.calls
    request = json.loads(data)
    if name == "openai":
        encoded = request["input"][0]["content"][0]["audio_url"].partition(",")[2]
    else:
        encoded = request["contents"][0]["parts"][0]["inlineData"]["data"]
    assert base64.b64decode(encoded) == original


def test_budget_reserves_the_model_request_before_upload(tmp_path, endpoint):
    data = movie_deck(film(tmp_path))
    upload(endpoint, openai())
    doctwill.load_bytes("size.pptx", data, video=provider(endpoint))
    limit = len(endpoint.calls[0][-1]) + 50
    endpoint.calls.clear()
    upload(endpoint, openai())
    doc = doctwill.load_bytes("tight.pptx", data, video=provider(endpoint), max_media_bytes=limit)
    assert not endpoint.calls and doc.metadata["video"]["bytes"] == 0
    assert "max_media_bytes" in doc.readings[0]["reason"]


def test_gemini_reserves_generation_before_upload(endpoint, monkeypatch):
    from doctwill.video import providers

    monkeypatch.setattr(providers, "_INLINE", 1)
    data = tone()
    doc = doctwill.load_bytes(
        "budget.pptx", movie_deck(data), video=provider(endpoint, "gemini"), max_media_bytes=len(data) + 512
    )
    assert not endpoint.calls and doc.metadata["video"]["bytes"] == 0
    assert "max_media_bytes" in doc.readings[0]["reason"]


def test_call_cap_does_not_invalidate_paid_readings(tmp_path):
    data = movie_deck(tone())
    reader = Reader()
    doctwill.load_bytes("one.pptx", data, cache_dir=tmp_path, video=reader)
    for name in ["one.pptx", "another.pptx"]:
        doc = doctwill.load_bytes(name, data, cache_dir=tmp_path, video=reader, max_video_calls=0)
        assert doc.readings[0]["status"] == "read" and doc.metadata["video"]["calls"] == 0
    assert len(reader.calls) == 1


def test_missing_fd_support_is_named(tmp_path, monkeypatch):
    if os.name != "posix":
        # Windows refuses the process before ffmpeg can check its protocols.
        monkeypatch.setenv("PATH", str(tmp_path))
        doc = doctwill.load_bytes("no-fd.pptx", movie_deck(b"RIFF0000AVI "), video=Reader())
        assert "process limits" in doc.readings[0]["reason"]
        return
    movie = film(tmp_path)
    program = tmp_path / "ffmpeg"
    program.write_text(
        f"#!{sys.executable} -I\nimport sys\nprint(\"Unrecognized option 'fd'.\",file=sys.stderr)\nsys.exit(1)\n"
    )
    program.chmod(0o700)
    monkeypatch.setenv("PATH", str(tmp_path))
    doc = doctwill.load_bytes("no-fd.pptx", movie_deck(movie), video=Reader())
    assert "fd protocol" in doc.readings[0]["reason"]


def test_ingestion_position_of_hidden_content():
    from doctwill.ingestion import IngestedDocument

    result = IngestedDocument("a.pptx", "ok", "pptx", None, [], [], {"slides": 1})
    assert result.hidden_content == {"slides": 1} and not result.metadata and not result.readings
