"""Bounded, single-origin HTTP. No redirects, filesystem URLs or implicit credentials."""

import http.client
import json
import socket
import threading
import time
from urllib.parse import urlsplit


class UploadLimit(Exception):
    """The next request would exceed the document byte budget."""


def _connect(conn, deadline):
    """Bound DNS, connection and TLS together. Only the calling thread may send content."""
    done = threading.Event()
    abandoned = threading.Event()
    errors = []

    def connect():
        try:
            conn.connect()
        except Exception as exc:  # noqa: BLE001 - transfer a connection failure to the caller
            errors.append(exc)
        finally:
            done.set()
            if abandoned.is_set():
                conn.close()

    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError
    worker = threading.Thread(target=connect, daemon=True)
    worker.start()
    try:
        if not done.wait(remaining):
            raise TimeoutError
        if errors:
            raise OSError("Connection failed") from errors[0]
    except BaseException:
        abandoned.set()
        raise


class Rejected(Exception):
    def __init__(self, status):
        self.status = status


def _json_body(data):
    return json.dumps(data, ensure_ascii=False, allow_nan=False).encode()


def _size(body):
    if isinstance(body, dict):
        return len(_json_body(body))
    if isinstance(body, tuple):
        return sum(map(len, body))
    return len(body or b"")


class Transport:
    def __init__(self, base, headers, timeout, budget):
        self.budget = budget
        self.uploaded = 0
        self.media_sent = False
        self.requests = 0
        self.base = base
        self.url = urlsplit(base)
        self.headers = headers
        self.timeout = timeout
        self.until = time.monotonic() + timeout

    def reserve(self, *bodies):
        """Check the whole upload sequence before disclosing its first byte."""
        if sum(map(_size, bodies)) > self.budget - self.uploaded:
            raise UploadLimit

    def request(
        self,
        path,
        *,
        method="POST",
        body=None,
        headers=None,
        upload=False,
        cleanup=False,
        media=False,
        model=False,
    ):
        deadline = time.monotonic() + min(self.timeout, 10) if cleanup else self.until
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError
        prefix = self.base
        if path.startswith(("https://", "http://")):
            url = urlsplit(path)
        else:
            if upload:
                prefix = prefix.removesuffix("/v1beta")
            if not path.startswith("/"):
                raise ValueError("Invalid upload URL.")
            url = urlsplit(prefix + path)
        if (url.scheme, url.netloc) != (self.url.scheme, self.url.netloc):
            raise ValueError("Cross-origin upload refused.")
        connect = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
        conn = connect(url.hostname, url.port, timeout=remaining)
        timer = None
        try:
            target = url.path + ("?" + url.query if url.query else "")
            fields = {} if upload and not path.startswith("/") else dict(self.headers)
            if isinstance(body, dict):
                body = _json_body(body)
                fields["Content-Type"] = "application/json"
            length = _size(body)
            self.reserve(body)
            # A socket timeout alone restarts with every byte. Shutdown the
            # connected socket at the absolute deadline, including while
            # parsing response headers or a chunked transfer.
            _connect(conn, deadline)
            sock = conn.sock

            def expire():
                try:
                    sock.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass

            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError
            timer = threading.Timer(remaining, expire)
            timer.daemon = True
            timer.start()
            # Charge the submitted body even if only part of the reply arrives.
            self.uploaded += length
            self.media_sent |= media
            self.requests += int(model)
            conn.request(method, target, body, headers={**fields, **(headers or {})})
            res = conn.getresponse()
            if res.status < 200 or res.status >= 300:
                raise Rejected(res.status)
            # A model reply and its tool calls must fit independently of the input.
            raw = bytearray()
            while len(raw) <= 4 << 20:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError
                part = res.read1(65536)
                if time.monotonic() >= deadline:
                    raise TimeoutError
                if not part:
                    break
                raw.extend(part)
            if len(raw) > 4 << 20:
                raise ValueError("Reply too large.")
            return (json.loads(raw) if raw else {}), res.headers
        except (OSError, http.client.HTTPException) as exc:
            if time.monotonic() >= deadline:
                raise TimeoutError from None
            raise OSError("HTTP transport error") from exc
        finally:
            if timer is not None:
                timer.cancel()
            conn.close()
