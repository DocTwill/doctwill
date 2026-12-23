"""Many pictures at the same time: one request for each, and the next one as soon as one has its answer."""

import queue
import re
import threading
import time

from .._native import _before_ocr

# A server that asks for a longer wait has no room today. The picture is then reported as unread.
LONGEST = 120
# So often is one picture asked for again when the server has too many calls.
TRIES = 8
# After so many seconds without such an answer the agent tries more calls at the same time again.
CALM = 60


class Gate:
    """So many calls of one agent at the same time, over all files that it reads.

    An answer "too many" halves the number once for all calls that were under way together, and no
    call starts before the time that the server names.
    """

    def __init__(self, most):
        self.most = self.now = max(1, most)
        self._under_way = 0
        self._not_before = self._changed = 0.0
        self._free = threading.Condition()

    def __enter__(self):
        with self._free:
            while True:
                now = time.monotonic()
                if self.now < self.most and now - max(self._changed, self._not_before) > CALM:
                    self.now, self._changed = min(self.most, 2 * self.now), now
                if now >= self._not_before and self._under_way < self.now:
                    self._under_way += 1
                    return now
                self._free.wait(min(1, max(0.01, self._not_before - now)) if now < self._not_before else 1)

    def __exit__(self, *_):
        with self._free:
            self._under_way -= 1
            self._free.notify_all()

    def slower(self, started, seconds):
        """The server had too many calls when a call that began at `started` came."""
        with self._free:
            now = time.monotonic()
            if started > self._changed:
                self.now, self._changed = max(1, self.now // 2), now
            self._not_before = max(self._not_before, now + seconds)


def too_many(error, turn):
    """The seconds to wait after a refusal for too many calls. None for any other error, or when waiting does not help."""
    response = getattr(error, "response", None)
    status = next(
        (
            v
            for owner in (error, response)
            for name in ("status_code", "code", "status")
            if isinstance(v := getattr(owner, name, None), int)
        ),
        None,
    )
    message = str(error)
    if status is None and re.match(r"\s*429\b", message):
        status = 429
    # 529: the same from Anthropic. A used-up account answers 429 as well, and stays so.
    if status not in (429, 529) or "insufficient_quota" in message:
        return None
    headers = getattr(response, "headers", None) or {}
    for name, scale in (("retry-after-ms", 0.001), ("retry-after", 1)):
        try:
            seconds = float(headers.get(name)) * scale
        except (AttributeError, TypeError, ValueError):
            continue
        break
    else:
        said = re.search(r"retry(?:_delay|Delay| in)\D{0,20}?(\d+(?:\.\d+)?)", message)
        seconds = float(said[1]) if said else min(2**turn, 30)
    return max(0.0, seconds) if seconds <= LONGEST else None


def each(recognize, pictures, neighbors, at_once):
    """What recognize() returned for each picture, or the exception that it raised, in the order of the pictures.

    A failure belongs to its picture. Only a wrong setting ends the rest: None for a picture that was not asked for.
    """
    answers = [None] * len(pictures)
    left = iter(range(len(pictures)))
    back = queue.SimpleQueue()
    lock, ended = threading.Lock(), threading.Event()

    def work():
        while True:
            with lock:
                index = None if ended.is_set() else next(left, None)
            if index is None:
                break
            try:
                answer = recognize(pictures[index], neighbors[index])
            except BaseException as error:  # noqa: BLE001 - handed to the caller's thread
                answer = error
                if getattr(error, "setting", False) or not isinstance(error, Exception):
                    ended.set()
            back.put((index, answer))
        back.put(None)

    # Daemons: a program that is stopped does not wait for the answers under way.
    count = max(1, min(at_once, len(pictures)))
    threads = [threading.Thread(target=work, name=f"doctwill-ocr-{n}", daemon=True) for n in range(count)]
    try:
        for thread in threads:
            thread.start()
        while count:
            try:
                item = back.get(timeout=0.2)
            except queue.Empty:
                # Ends here when the caller stops the read or the batch.
                _before_ocr()
                continue
            if item is None:
                count -= 1
                continue
            index, answers[index] = item
            if isinstance(item[1], BaseException) and not isinstance(item[1], Exception):
                raise item[1]
    finally:
        ended.set()
    return answers


def ask(recognizer, shown):
    """All pictures of a file, each with the pages beside it. The loader calls this."""
    pictures, neighbors = [picture for picture, _ in shown], [beside for _, beside in shown]
    many = getattr(recognizer, "recognize_many", None)
    if callable(many):
        return list(many(pictures, neighbors))
    return each(recognizer.recognize, pictures, neighbors, recognizer.max_concurrency)
