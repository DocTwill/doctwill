"""Stateless, bounded, local execution of documented Responses video calls."""

import base64
import io
import json
import wave

import doctwill
import pytest
from PIL import Image
from test_media_files import film, movie_deck
from test_video_providers import loopback_server, openai, provider  # noqa: F401 - shared endpoint fixture


def metadata():
    return {
        "type": "video_metadata_call",
        "execution": "client",
        "status": "completed",
        "id": "vmc_1",
        "call_id": "meta",
        "video_id": "recording",
    }


def read_call(*modes, **options):
    return {
        "type": "video_read_call",
        "execution": "client",
        "status": "completed",
        "id": "vrc_1",
        "call_id": "read",
        "video_id": "recording",
        "start_seconds": 0.125,
        "end_seconds": 0.875,
        "modalities": list(modes),
        "frames": {
            "fps": 4,
            "size": {"width": 96, "height": 54},
            "crop": {"x": 5, "y": 6, "width": 190, "height": 110},
        },
        "compression": 0.05,
        **options,
    }


def ask(*calls):
    response = openai()
    response[1]["output"] = [
        {"type": "reasoning", "encrypted_content": "opaque", "id": "rs_1", "summary": []},
        *calls,
    ]
    return response


def http_inputs(endpoint):
    requests = []
    for method, path, headers, raw in endpoint.calls:
        assert (method, path) == ("POST", "/v1/responses")
        message = json.loads(raw)
        assert message["store"] is False and "previous_response_id" not in message
        assert message["tools"] == [{"type": "video_read", "execution": "client"}]
        assert message["include"] == ["reasoning.encrypted_content"]
        assert message["input"][0]["content"][0] == {
            "type": "input_video_reference",
            "execution": "client",
            "video_id": "recording",
        }
        requests.append(message["input"])
    return requests


def test_client_replays_history_with_frames_and_sound(tmp_path, endpoint):
    endpoint.answers.extend([ask(metadata()), ask(read_call("frames", "audio")), openai()])
    data = movie_deck(film(tmp_path))
    doc = doctwill.load_bytes("demo.pptx", data, video=provider(endpoint, execution="client"))
    assert doc.readings[0]["status"] == "read", doc.warnings
    assert "Scene 42" in doc.content
    first, second, third = http_inputs(endpoint)
    assert second[:-1] == first + ask(metadata())[1]["output"]
    assert second[-1] == {
        "type": "video_metadata_call_output",
        "call_id": "meta",
        "execution": "client",
        "output": {"duration_seconds": 1, "width": 320, "height": 180, "source_fps": 25, "has_audio": True},
    }
    assert third[:-1] == second + ask(read_call("frames", "audio"))[1]["output"]
    media = third[-1]
    assert (
        media["status"] == "completed"
        and media["call_id"] == "read"
        and media["type"] == "video_read_call_output"
    )
    frames = media["output"]["frames"]
    assert [f["timestamp_seconds"] for f in frames] == [0.125, 0.375, 0.625]
    for f in frames:
        url = f["image_url"]
        assert url.startswith("data:image/png;base64,")
        with Image.open(io.BytesIO(base64.b64decode(url.partition(",")[2]))) as image:
            assert image.size == (96, 54) and image.mode == "RGB"
    sound = media["output"]["audio"]
    assert sound["start_seconds"] == 0.125 and sound["audio_url"].startswith("data:audio/wav;base64,")
    with wave.open(io.BytesIO(base64.b64decode(sound["audio_url"].partition(",")[2]))) as wav:
        assert wav.getnframes() == 12000 and wav.getframerate() == 16000
    assert doc.metadata["video"]["seconds"] == 0.75 and doc.metadata["video"]["requests"] == 3
    assert doc.metadata["token_usage"]["total_tokens"] == 105
    size = sum(len(raw) for _, _, _, raw in endpoint.calls)
    assert doc.metadata["video"]["bytes"] == doc.metadata["media"][0]["uploaded_bytes"] == size
    assert [piece["media_type"] for piece in doc.readings[0]["sent"]] == ["image/png"] * 3 + ["audio/wav"]
    assert doc.readings[0]["sent"][-1]["bytes"] == len(base64.b64decode(sound["audio_url"].partition(",")[2]))


@pytest.mark.parametrize(
    "opts",
    [
        {"start_seconds": -1},
        {"start_seconds": 1e-320},
        {"frames": {"fps": 2, "size": {"width": 4000, "height": 4000}}},
        {
            "frames": {
                "fps": 2,
                "size": {"width": 96, "height": 54},
                "crop": {"x": 0, "y": 0, "width": 70, "height": 80},
            }
        },
        {"end_seconds": 0.11},
        {"frames": {"fps": 1000}},
        {"frames": {"fps": 2, "crop": {"x": 0, "y": 0, "width": 999999, "height": 20}}},
        {"frames": {"fps": 1, "size": {"width": 999999, "height": 1000}}},
    ],
)
def test_refuse_unbounded_calls(tmp_path, endpoint, opts):
    endpoint.answers.extend([ask(read_call("frames", **opts)), openai()])
    doc = doctwill.load_bytes(
        "a.pptx", movie_deck(film(tmp_path)), video=provider(endpoint, execution="client")
    )
    assert doc.readings[0]["status"] == "failed" and "Scene 42" not in doc.content
    first, second = http_inputs(endpoint)
    assert isinstance(second[-1]["output"], str) and len(first) == 1
    assert doc.metadata["video"]["seconds"] == 0 and doc.metadata["token_usage"]["total_tokens"] == 70


def test_client_does_not_fall_back_to_upload_or_spend_without_decoder(tmp_path, endpoint, monkeypatch):
    data = movie_deck(film(tmp_path))
    monkeypatch.setenv("PATH", "")
    doc = doctwill.load_bytes("a.pptx", data, video=provider(endpoint, execution="client"))
    assert "Install ffmpeg" in doc.readings[0]["reason"] and not endpoint.calls
    assert "sent" not in doc.readings[0] and not doc.metadata["video"]["seconds"]


def test_client_repeated_read_counts_and_incomplete_turn(tmp_path, endpoint):
    first = read_call("audio", frames=None)
    again = read_call("audio", frames=None, id="vrc_2", call_id="read2")
    endpoint.answers.extend([ask(first), ask(again), openai("incomplete")])
    doc = doctwill.load_bytes(
        "a.pptx", movie_deck(film(tmp_path)), video=provider(endpoint, execution="client")
    )
    assert doc.readings[0]["status"] == "cut" and doc.metadata["video"]["seconds"] == 1.5
    assert doc.metadata["token_usage"]["total_tokens"] == 105
    assert len(doc.readings[0]["sent"]) == 2


def test_replays_and_later_films_share_one_byte_budget(tmp_path, endpoint):
    from test_media_files import recording

    reader = provider(endpoint, execution="client")
    movie = film(tmp_path)
    other = film(tmp_path, duration=1.5)
    data = movie_deck(movie, recording(1) + recording(2, "videoFile", "s"), sound=other)
    one = read_call("audio", frames=None)
    second = read_call("audio", frames=None, id="vrc_2", call_id="read2")
    endpoint.answers.extend([ask(one), ask(second), openai(), ask(one), openai()])
    limit = 55000
    doc = doctwill.load_bytes("a.pptx", data, video=reader, max_media_bytes=limit)
    size = sum(len(raw) for _, _, _, raw in endpoint.calls)
    assert size <= limit and doc.metadata["video"]["bytes"] == size
    assert sum(v.get("uploaded_bytes", 0) for v in doc.metadata["media"]) == size
    assert doc.metadata["video"]["seconds"] == 0.75
    assert "max_media_bytes" in doc.readings[0]["reason"]
    assert len(doc.readings[0]["sent"]) == 1


def test_smaller_successful_retry_retains_partial_reading(tmp_path, endpoint):
    rejected = read_call("frames", frames={"fps": 500})
    retry = read_call("frames", id="vrc_2", call_id="read2")
    endpoint.answers.extend([ask(rejected), ask(retry), openai()])
    doc = doctwill.load_bytes(
        "a.pptx", movie_deck(film(tmp_path)), video=provider(endpoint, execution="client")
    )
    assert doc.readings[0]["status"] == "read" and "Scene 42" in doc.content
    assert doc.metadata["incomplete"] and "unavailable" in str(doc.warnings)
    assert doc.metadata["video"]["seconds"] == 0.75


def test_client_budget_counts_each_read_and_keeps_tokens_after_error(tmp_path, endpoint):
    one = read_call("audio", frames=None)
    two = read_call("audio", frames=None, id="vrc_2", call_id="read2")
    endpoint.answers.extend([ask(one, two), (500, {"error": "secret"}, {})])
    doc = doctwill.load_bytes(
        "a.pptx",
        movie_deck(film(tmp_path)),
        video=provider(endpoint, execution="client"),
        max_video_seconds=1,
    )
    _, second = http_inputs(endpoint)
    assert "audio" in second[-2]["output"] and "budget" in second[-1]["output"]
    assert doc.readings[0]["status"] == "failed" and "secret" not in str(doc.warnings)
    assert doc.metadata["video"]["seconds"] == 0.75 and doc.metadata["token_usage"]["total_tokens"] == 35
