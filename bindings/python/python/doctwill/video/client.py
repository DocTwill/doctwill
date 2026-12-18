"""Stateless Responses video tool loop. Model arguments can select only this recording."""

import json
import math
import shutil
import time

from .._native import _video_sample

_MAX_TURNS = 8
_MAX_CALLS = 16
_MAX_URLS = 64 << 20


def _bytes(url):
    prefix, _, encoded = url.partition(",")
    return (len(url) - len(prefix) - 1) // 4 * 3 - (
        2 if encoded.endswith("==") else int(encoded.endswith("="))
    )


def _number(value):
    if type(value) not in (int, float) or not math.isfinite(value):
        raise ValueError
    return value


def _read(call, data, clip, left, seconds, timeout):
    start = _number(call["start_seconds"])
    end = min(_number(call["end_seconds"]), clip["duration_seconds"])
    modes = call["modalities"]
    if (
        not 0 <= start < end
        or not isinstance(modes, list)
        or not 1 <= len(modes) <= 2
        or not set(modes) <= {"frames", "audio"}
    ):
        raise ValueError
    if seconds + (end - start) > clip["remaining_seconds"]:
        return "This would exceed the remaining seconds budget.", 0
    frames = call.get("frames") if "frames" in modes else None
    if "frames" in modes and not frames:
        raise ValueError
    query = {
        "start_seconds": start,
        "end_seconds": end,
        "audio": "audio" in modes,
        "frames": frames,
        "max_pixels": clip["max_pixels"],
        "max_bytes": left,
        "timeout": timeout,
    }
    return _video_sample(data, query), end - start


def respond(request, result, body, data, clip, parse):
    """Replay full response items (including compression and encrypted reasoning), in order."""
    body["include"] = ["reasoning.encrypted_content"]
    body["tools"] = [{"type": "video_read", "execution": "client"}]
    left = min(clip["max_media_bytes"], _MAX_URLS)
    seen = set()
    sent = result["sent"] = []
    error = None
    new = []
    interval = 0.0
    if not shutil.which("ffmpeg"):
        result["failed"] = "Install ffmpeg to sample video on this machine."
        return
    turns = min(_MAX_TURNS, clip["remaining_requests"])
    for turn in range(turns):
        # Each stateless POST includes the entire preceding history. Account
        # every byte of the actual encoded payload, including previous URLs.
        encoded = json.dumps(body, ensure_ascii=False, allow_nan=False).encode()
        if len(encoded) > clip["max_media_bytes"] - request.uploaded:
            result["failed"] = "Client video replay would exceed the document max_media_bytes limit."
            return
        if time.monotonic() >= request.until:
            raise TimeoutError
        before = request.uploaded
        try:
            response, _ = request.request(
                "/responses",
                body=encoded,
                headers={"Content-Type": "application/json"},
                model=True,
                media=bool(new),
            )
        finally:
            if request.uploaded > before:
                result["seconds"] += interval
                sent.extend(new)
        new = []
        interval = 0.0
        calls = [
            item
            for item in response.get("output", [])
            if item.get("type") in ("video_read_call", "video_metadata_call")
        ]
        parse(result, response, final=not calls)
        if result.get("failed") or result.get("refused") or result.get("cut"):
            return
        if not calls:
            if not sent:
                result["failed"] = error or "The model did not inspect the recording."
            elif error:
                result["warning"] = error
            return
        if turn == turns - 1 or len(seen) + len(calls) > _MAX_CALLS:
            result["failed"] = (
                "Reached max_video_calls during client video reading."
                if turns < _MAX_TURNS
                else "The model exceeded the client video tool limit."
            )
            return
        left = min(left, max(0, clip["max_media_bytes"] - request.uploaded - len(encoded)))
        history = body["input"]
        history.extend(response["output"])
        for call in calls:
            key = call["call_id"]
            if (
                not isinstance(key, str)
                or not 0 < len(key.encode()) <= 64
                or key in seen
                or call.get("execution") != "client"
                or call.get("status") != "completed"
                or call.get("video_id") != "recording"
            ):
                raise ValueError
            seen.add(key)
            output = {"type": call["type"] + "_output", "execution": "client", "call_id": key}
            if call["type"] == "video_metadata_call":
                output["output"] = {
                    "duration_seconds": clip["duration_seconds"],
                    "width": clip["width"],
                    "height": clip["height"],
                    "source_fps": clip["fps"],
                    "has_audio": clip["has_audio"],
                }
            else:
                if time.monotonic() >= request.until:
                    raise TimeoutError
                output["status"] = "completed"
                try:
                    value, delta = _read(
                        call, data, clip, left, result["seconds"] + interval, request.until - time.monotonic()
                    )
                except (ValueError, KeyError, TypeError, OverflowError):
                    value = "This interval could not be read. Request a smaller or shorter segment."
                if isinstance(value, str):
                    error = "A requested segment was unavailable or exceeded the video limits."
                else:
                    interval += delta
                    for frame in value.get("frames", ()):
                        url = frame["image_url"]
                        left -= len(url)
                        spec = call["frames"]
                        size = spec.get("size") or spec.get("crop") or clip
                        new.append(
                            {
                                "media_type": url.split(";", 1)[0][5:],
                                "width": size["width"],
                                "height": size["height"],
                                "bytes": _bytes(url),
                            }
                        )
                    if "audio" in value:
                        url = value["audio"]["audio_url"]
                        left -= len(url)
                        new.append({"media_type": "audio/wav", "width": 0, "height": 0, "bytes": _bytes(url)})
                output["output"] = value
            history.append(output)
