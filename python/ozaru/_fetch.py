"""Downloading a PDF, only when asked to."""

from __future__ import annotations

import time
import urllib.request

_SCHEMES = ("http://", "https://")


def _is_web(url: str) -> bool:
    return url.lower().startswith(_SCHEMES)


class _WebRedirects(urllib.request.HTTPRedirectHandler):
    # urllib also follows a redirect to ftp.
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not _is_web(newurl):
            raise ValueError(f"The URL redirects to something that isn't http or https: {newurl}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def fetch(url: str, *, max_bytes: int = 256 * 1024 * 1024, timeout: float = 60) -> bytes:
    """The bytes at an `http://` or `https://` URL, to give to any function
    that reads a PDF.

    ozaru never downloads anything by itself. This function asks the address it
    is given, also one inside your network: check a URL that comes from someone
    else before calling it.

    Raises `ValueError` for another kind of URL or more than `max_bytes`,
    `TimeoutError` if it takes longer than `timeout` seconds in all, and
    `OSError` if the server can't be reached or answers with an error.
    """
    if not _is_web(url):
        raise ValueError(f"Only http and https URLs are downloaded, not {url!r}")
    return _ask(url, None, None, max_bytes, timeout)


def _ask(url: str, body: bytes | None, content_type: str | None, max_bytes: int, timeout: float) -> bytes:
    """The answer of the server at `url` to a GET, or to a POST of `body`."""
    if not _is_web(url):
        raise ValueError(f"Only http and https servers are asked, not {url!r}")
    # On Windows before Python 3.13, `monotonic` moves in steps of 16 ms.
    deadline = time.perf_counter() + timeout
    headers = {"User-Agent": "ozaru"}
    if content_type is not None:
        headers["Content-Type"] = content_type
    request = urllib.request.Request(url, data=body, headers=headers)
    data = bytearray()
    with urllib.request.build_opener(_WebRedirects).open(request, timeout=timeout) as response:
        # `read1` returns what has arrived, so a server that sends a byte at a
        # time doesn't hold the call past the deadline.
        while chunk := response.read1(65536):
            data += chunk
            if len(data) > max_bytes:
                raise ValueError(f"The answer of {url} is larger than {max_bytes} bytes")
            if time.perf_counter() > deadline:
                raise TimeoutError(f"{url} took longer than {timeout} seconds to answer")
    return bytes(data)


def _authority(url: str, body: bytes | None = None, content_type: str | None = None) -> bytes:
    """What ozaru asks time stamp authorities and revocation servers."""
    return _ask(url, body, content_type, 16 * 1024 * 1024, 30)
