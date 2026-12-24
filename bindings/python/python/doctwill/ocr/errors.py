"""What a request to a hosted model can end with.

Each error has one sentence that names the host. It never holds a key, a picture or words of the server, which can repeat
a part of them.
"""

import re


class OCRRequestError(Exception):
    """A picture has no answer.

    `sentence` says why, and `status_code` is the status of the server's answer, if there was one. With `setting` every
    other picture would meet the same, and the read ends.
    """

    setting = False

    def __init__(self, sentence, status_code=None, setting=False):
        super().__init__(sentence)
        self.sentence = sentence
        self.status_code = status_code
        self.setting = setting


class NoConnection(OCRRequestError):
    """Nothing answers at the address."""


class NoAnswerInTime(OCRRequestError):
    """The time for an answer is over."""


class RequestRejected(OCRRequestError):
    """The server says that the request is wrong."""


class TooManyRequests(OCRRequestError):
    """The server has no room now."""


class ServerError(OCRRequestError):
    """The server failed."""


class UnreadableAnswer(OCRRequestError):
    """The server answered with something else than its API says."""


def made(kind, sentence, status, setting):
    """The error for a failure of the agent. A wrong setting is an OCRSettingError, as everywhere."""
    found = {c.__name__: c for c in OCRRequestError.__subclasses__()}.get(kind, OCRRequestError)
    if setting and found is not NoConnection:
        from .setting import OCRSettingError

        error = OCRSettingError(sentence)
        error.sentence, error.status_code = sentence, status
        return error
    return found(sentence, status, setting)


def seen(error):
    """The status, the words and the times to wait in an error of a chat model that the caller has made."""
    response = getattr(error, "response", None)
    status = next(
        (
            value
            for owner in (error, response)
            for name in ("status_code", "code", "status")
            if isinstance(value := getattr(owner, name, None), int) and 0 <= value < 1000
        ),
        None,
    )
    text = str(error)
    if status is None and (match := re.match(r"\s*(\d{3})\b", text)):
        status = int(match[1])
    headers = getattr(response, "headers", None) or {}
    waits = []
    for name in ("retry-after-ms", "retry-after"):
        try:
            value = headers.get(name)
        except (AttributeError, TypeError):
            break
        if value is not None:
            waits.append((name, str(value)))
    return status, text, waits


__all__ = [
    "NoAnswerInTime",
    "NoConnection",
    "OCRRequestError",
    "RequestRejected",
    "ServerError",
    "TooManyRequests",
    "UnreadableAnswer",
]
