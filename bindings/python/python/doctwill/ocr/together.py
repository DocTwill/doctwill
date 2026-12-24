"""Many pictures at the same time for a recognizer of the caller, which is called in threads. The agent for hosted models
does this in Rust."""

import queue
import threading

from .._native import _before_ocr


def beside(call):
    """A function that begins call() in a thread of its own and gives the queue for its result.

    Fetching a key can take long, and nothing can end it from outside. Whoever waits for it can go when the read ends.
    """

    def begin():
        back = queue.SimpleQueue()

        def run():
            try:
                back.put((call(), None))
            except BaseException as error:  # noqa: BLE001 - handed to the one who waits
                back.put((None, error))

        threading.Thread(target=run, name="doctwill-key", daemon=True).start()
        return back

    return begin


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
