"""Opt-in video and sound readings. Credentials alone never enable a reader."""

import inspect

from .providers import Video, VideoSettingError

__all__ = ["Video", "VideoSettingError"]


class _Callback:
    """Accept either a function of the recording alone or a reader that takes its description too."""

    def __init__(self, reader):
        self._read = getattr(reader, "recognize", reader)
        self.provider = getattr(reader, "provider", "custom")
        self.model = getattr(reader, "model", "")
        self.cache_key = getattr(reader, "cache_key", None)
        self._with_clip = True
        try:
            signature = inspect.signature(self._read)
        except (TypeError, ValueError):
            return
        try:
            signature.bind(b"", {})
        except TypeError:
            try:
                signature.bind(b"")
            except TypeError:
                raise VideoSettingError(
                    "The video reader must take the recording and optionally its description."
                ) from None
            self._with_clip = False

    def recognize(self, data, clip):
        result = self._read(data, clip) if self._with_clip else self._read(data)
        if isinstance(result, list):
            return {"statements": result}
        if isinstance(result, str):
            return {
                "statements": [
                    {
                        "kind": "action",
                        "start_seconds": 0,
                        "end_seconds": clip["duration_seconds"],
                        "text": result,
                    }
                ]
            }
        if isinstance(result, dict):
            # Timing of sends is accounted by the loader for caller-owned functions.
            return {
                k: v for k, v in result.items() if k not in ("seconds", "requests", "sent", "uploaded_bytes")
            }
        raise TypeError("The video reader must return statements or a description.")


def resolve(video):
    """A provider name, its settings, a function, or an object with recognize(data, clip)."""
    if video is False or video is None:
        return None
    if isinstance(video, str):
        provider, _, model = video.strip().partition(":")
        return Video(provider, model=model.strip() or None)
    if isinstance(video, Video):
        return video
    if callable(video) or callable(getattr(video, "recognize", None)):
        return _Callback(video)
    raise VideoSettingError("video requires a provider name or a video reader.")
