"""Track visibility is a property of the movie, independent of the slide and poster."""

import io
import wave
from array import array

import doctwill
import pytest
from test_media_files import movie_deck, recording
from test_video import Reader
from test_video_edits import ffmpeg


def tracks(path, pictures, sounds):
    """Make distinguishable picture and sound tracks, then set only tkhd.track_enabled."""
    inputs = []
    maps = []
    for i, source in enumerate(
        ["color=lime:s=96x64:r=10", "color=red:s=64x48:r=5"][: len(pictures)]
        + ["anullsrc=r=48000:cl=mono", "sine=frequency=660:sample_rate=48000"][: len(sounds)]
    ):
        inputs.extend(["-f", "lavfi", "-i", source])
        maps.extend(["-map", str(i)])
    ffmpeg(*inputs, *maps, "-t", "1", "-threads", "2", "-c:v", "libx264", "-c:a", "aac", path)
    data = bytearray(path.read_bytes())
    at = 0
    for enabled in (*pictures, *sounds):
        at = data.index(b"tkhd", at) + 7
        # Both 2 and 3 have the in-movie flag. Only bit zero enables the track.
        data[at] = 2 | enabled
    assert data.find(b"tkhd", at) < 0
    return bytes(data)


def load_tracks(tmp_path, ext, pictures, sounds):
    raw = tracks(tmp_path / f"tracks.{ext}", pictures, sounds)
    deck = tmp_path / "tracks.pptx"
    shape = recording(2) if pictures else recording(3, "audioFile", "s")
    deck.write_bytes(movie_deck(raw, shape, sound=raw if not pictures else None))
    reader = Reader()
    doc = doctwill.load(deck, video=reader)
    return doc, reader.calls


@pytest.mark.parametrize("ext", ["mp4", "mov"])
@pytest.mark.parametrize(
    ("pictures", "sounds"),
    [
        ((0, 1), (1, 0)),  # the first picture is off
        ((1, 0), (0, 1)),  # the first sound is off
        ((0, 1), (0, 1)),  # both first tracks are off
        ((1, 1), (1, 0)),  # two enabled pictures
        ((0,), ()),  # no replacement picture
        ((1,), (0,)),  # no replacement sound
    ],
)
def test_ambiguous_or_disabled_movie_tracks_make_no_call(tmp_path, ext, pictures, sounds):
    doc, calls = load_tracks(tmp_path, ext, pictures, sounds)
    assert not calls and doc.metadata["video"]["calls"] == 0
    (reading,) = doc.readings
    assert reading["status"] == "failed" and "conflicting or unsupported" in reading["reason"]
    assert "sent" not in reading and doc.metadata["video"]["seconds"] == 0


@pytest.mark.parametrize("ext", ["mp4", "mov", "m4a"])
@pytest.mark.parametrize("sounds", [(0,), (0, 1)])
def test_disabled_first_sound_alone_makes_no_call(tmp_path, ext, sounds):
    doc, calls = load_tracks(tmp_path, ext, (), sounds)
    assert not calls and doc.metadata["video"]["calls"] == 0
    (reading,) = doc.readings
    assert reading["object"] == "audio" and reading["status"] == "failed"
    assert "conflicting or unsupported" in reading["reason"]


@pytest.mark.parametrize("ext", ["mp4", "mov"])
def test_disabled_later_tracks_cannot_replace_the_visible_movie(tmp_path, ext):
    doc, calls = load_tracks(tmp_path, ext, (1, 0), (1, 0))
    assert doc.readings[0]["status"] == "read", doc.warnings
    (item,) = doc.metadata["media"]
    assert (item["width"], item["height"]) == (96, 64)
    ((data, clip),) = calls
    path = tmp_path / "submitted.mp4"
    path.write_bytes(data)
    assert data.count(b"tkhd") == 2 and clip["fps"] == 10
    frames = ffmpeg("-i", path, "-vf", "scale=1:1", "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1")
    assert frames and all(green > red + 100 for red, green in zip(frames[::3], frames[1::3], strict=True))
    sound = ffmpeg("-i", path, "-vn", "-ac", "1", "-f", "s16le", "pipe:1")
    assert sound and not any(sound)


@pytest.mark.parametrize("ext", ["mp4", "mov", "m4a"])
@pytest.mark.parametrize("unsupported_edit", [False, True])
def test_disabled_later_sound_cannot_replace_the_visible_sound(tmp_path, ext, unsupported_edit):
    raw = bytearray(tracks(tmp_path / f"tracks.{ext}", (), (1, 0)))
    if unsupported_edit:
        # A rate of two would prevent a reading on an active track.
        # The edit list of an inactive alternate has no effect on playback.
        rate = raw.rindex(b"elst") + 20
        assert raw[rate : rate + 4] == b"\0\1\0\0"
        raw[rate : rate + 4] = b"\0\2\0\0"
    deck = tmp_path / "sounds.pptx"
    deck.write_bytes(movie_deck(b"", recording(3, "audioFile", "s"), sound=raw))
    reader = Reader()
    doc = doctwill.load(deck, video=reader)
    calls = reader.calls
    assert doc.readings[0]["status"] == "read", doc.warnings
    ((data, clip),) = calls
    assert clip["media_type"] == "audio/wav"
    with wave.open(io.BytesIO(data)) as stream:
        samples = array("h", stream.readframes(stream.getnframes()))
        assert samples and not any(samples)
