"""As much HTTP/2 as a fake Apple needs: a server without TLS (prior knowledge)
that reads whole requests and answers each with a status and a small body.

Apple's push service speaks HTTP/2 only and Python's library does not have it.
RFC 9113 for the frames, RFC 7541 for the headers.
"""

from __future__ import annotations

import contextlib
import socket
import threading
from typing import Callable

PREFACE = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"
DATA, HEADERS, RESET, SETTINGS, PING, GOAWAY, WINDOW, CONTINUATION = 0, 1, 3, 4, 6, 7, 8, 9
END_STREAM, ACK, END_HEADERS, PADDED, PRIORITY = 1, 1, 4, 8, 32
MOST = 1 << 16  # a request's headers or body; Apple allows 4 KiB
Headers = list[tuple[str, str]]
Answer = Callable[[dict[str, str], bytes], tuple[int, dict[str, str], bytes]]

STATIC: Headers = [tuple(word.replace("_", " ").partition("=")[::2]) for word in """
:authority :method=GET :method=POST :path=/ :path=/index.html :scheme=http :scheme=https :status=200
:status=204 :status=206 :status=304 :status=400 :status=404 :status=500 accept-charset
accept-encoding=gzip,_deflate accept-language accept-ranges accept access-control-allow-origin age allow
authorization cache-control content-disposition content-encoding content-language content-length
content-location content-range content-type cookie date etag expect expires from host if-match
if-modified-since if-none-match if-range if-unmodified-since last-modified link location max-forwards
proxy-authenticate proxy-authorization range referer refresh retry-after server set-cookie
strict-transport-security transfer-encoding user-agent vary via www-authenticate
""".split()]  # type: ignore[misc]
# The code of RFC 7541, appendix B, is canonical: the lengths say it all. One
# letter per byte value, "A" for 5 bits; the end mark is the last with 30 bits.
LENGTHS = ("ISXXXXXXXTZXXZXXXXXXXXZXXXXXXXXXBFFHIBDGFFDGDBBBAAABBBBBBBCDKBHFIBCCCCCCCCCCCCCCCCCCCCCCDCDIOIJBKABAB"
           "ABBBACCBBBABCBAABCCCCCKGJIXPRPPRRRSRSSSSSTSTTRSTSSSSQRSRSSTRQPRRSSQSRRTQRSSQQRQSRSSPRRRSRRSVVPORSRUVVV"
           "WWVTUOQVWWVWTQQVVXWWWPTPQRQQSRRUUTTVSVWVVWWWWWXWWWWWV")


class Broken(Exception):
    """The other side did not speak HTTP/2 as this file knows it."""


def _codes() -> dict[tuple[int, int], int]:
    order = sorted((ord(letter) - ord("A") + 5, value) for value, letter in enumerate(LENGTHS))
    codes, code, before = {}, 0, 0
    for length, value in order:
        code <<= length - before
        codes[length, code], before = value, length
        code += 1
    return codes


CODES = _codes()


def huffman(data: bytes) -> bytes:
    out, code, length = bytearray(), 0, 0
    for byte in data:
        for shift in range(7, -1, -1):
            code, length = code << 1 | byte >> shift & 1, length + 1
            if (length, code) in CODES:
                out.append(CODES[length, code])
                code = length = 0
            elif length > 30:
                raise Broken("a code that does not exist")
    if length > 7 or code != (1 << length) - 1:
        raise Broken("wrong padding")
    return bytes(out)


class HeaderReader:
    """One connection's decoder. It keeps every field the client told it to keep."""

    def __init__(self, limit: int = 4096):
        self.kept: Headers = []
        self.limit = limit

    def _number(self, data: bytes, at: int, bits: int) -> tuple[int, int]:
        most = (1 << bits) - 1
        value, at, shift = data[at] & most, at + 1, 0
        if value < most:
            return value, at
        while True:
            byte, at = data[at], at + 1
            value, shift = value + ((byte & 127) << shift), shift + 7
            if byte < 128:
                return value, at
            if shift > 28:
                raise Broken("a number that is too long")

    def _text(self, data: bytes, at: int) -> tuple[str, int]:
        packed = data[at] & 128
        length, at = self._number(data, at, 7)
        raw = data[at:at + length]
        if len(raw) != length:
            raise Broken("a text that ends early")
        return (huffman(raw) if packed else raw).decode("latin-1"), at + length

    def _field(self, index: int) -> tuple[str, str]:
        both = index - 1 - len(STATIC)
        if index < 1 or both >= len(self.kept):
            raise Broken("an index outside the table")
        return STATIC[index - 1] if both < 0 else self.kept[both]

    def _trim(self) -> None:
        size = sum(len(name) + len(value) + 32 for name, value in self.kept)
        while size > self.limit:
            name, value = self.kept.pop()
            size -= len(name) + len(value) + 32

    def read(self, data: bytes) -> Headers:
        found, at = [], 0
        try:
            while at < len(data):
                first = data[at]
                if first & 128:
                    index, at = self._number(data, at, 7)
                    found.append(self._field(index))
                elif first & 224 == 32:
                    self.limit, at = self._number(data, at, 5)
                    self._trim()
                else:
                    keep = first & 64
                    index, at = self._number(data, at, 6 if keep else 4)
                    if index:
                        name = self._field(index)[0]
                    else:
                        name, at = self._text(data, at)
                    value, at = self._text(data, at)
                    found.append((name, value))
                    if keep:
                        self.kept.insert(0, (name, value))
                        self._trim()
        except IndexError:
            raise Broken("headers that end early") from None
        return found


def write_headers(headers: dict[str, str]) -> bytes:
    """Plain texts, nothing kept: any client can read that."""
    out = bytearray()
    for name, value in headers.items():
        out.append(0)
        for text in (name.encode(), value.encode()):
            if len(text) > 126:
                raise ValueError("a header that is too long")
            out += bytes([len(text)]) + text
    return bytes(out)


def frame(kind: int, flags: int, stream: int, payload: bytes = b"") -> bytes:
    return len(payload).to_bytes(3, "big") + bytes([kind, flags]) + stream.to_bytes(4, "big") + payload


class _Connection:
    def __init__(self, link: socket.socket, answer: Answer):
        self.link, self.answer = link, answer
        self.file = link.makefile("rb")
        self.reader = HeaderReader()
        self.open: dict[int, tuple[dict[str, str], bytearray]] = {}

    def _exactly(self, count: int) -> bytes:
        data = self.file.read(count)
        if len(data) != count:
            raise EOFError
        return data

    def _frame(self) -> tuple[int, int, int, bytes]:
        head = self._exactly(9)
        length = int.from_bytes(head[:3], "big")
        if length > MOST:
            raise Broken("a frame that is too long")
        return head[3], head[4], int.from_bytes(head[5:], "big") & 0x7FFFFFFF, self._exactly(length)

    def run(self) -> None:
        if self._exactly(len(PREFACE)) != PREFACE:
            raise Broken("no HTTP/2 preface")
        self.link.sendall(frame(SETTINGS, 0, 0))
        while True:
            kind, flags, stream, payload = self._frame()
            if kind == SETTINGS and not flags & ACK:
                self.link.sendall(frame(SETTINGS, ACK, 0))
            elif kind == PING and not flags & ACK:
                self.link.sendall(frame(PING, ACK, 0, payload))
            elif kind == HEADERS:
                block = self._unpadded(payload, flags)[5 if flags & PRIORITY else 0:]
                while not flags & END_HEADERS:
                    more, end, same, part = self._frame()
                    if more != CONTINUATION or same != stream or len(block) > MOST:
                        raise Broken("headers that do not continue")
                    block, flags = block + part, flags | end & END_HEADERS
                self.open[stream] = dict(self.reader.read(block)), bytearray()
                self._finish(stream, flags)
            elif kind == DATA and stream in self.open:
                body = self.open[stream][1]
                body += self._unpadded(payload, flags)
                if len(body) > MOST:
                    raise Broken("a body that is too long")
                if payload:  # Give the connection's window back, or it fills up after 64 KiB.
                    self.link.sendall(frame(WINDOW, 0, 0, len(payload).to_bytes(4, "big")))
                self._finish(stream, flags)
            elif kind == RESET:
                self.open.pop(stream, None)
            elif kind == GOAWAY:
                return

    @staticmethod
    def _unpadded(payload: bytes, flags: int) -> bytes:
        return payload[1:len(payload) - payload[0]] if flags & PADDED else payload

    def _finish(self, stream: int, flags: int) -> None:
        if not flags & END_STREAM:
            return
        headers, body = self.open.pop(stream)
        status, extra, text = self.answer(headers, bytes(body))
        block = write_headers({":status": str(status), **extra})
        reply = frame(HEADERS, END_HEADERS | (0 if text else END_STREAM), stream, block)
        self.link.sendall(reply + (frame(DATA, END_STREAM, stream, text) if text else b""))


class Server:
    """Listens on a free port of this machine. ``answer`` runs on the
    connection's own thread, so it must be quick."""

    def __init__(self, answer: Answer):
        self.answer = answer
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port: int = self.listener.getsockname()[1]
        self.links: set[socket.socket] = set()
        self.waiting = threading.Thread(target=self._accept, daemon=True)
        self.waiting.start()

    def _accept(self) -> None:
        while True:
            try:
                link, _ = self.listener.accept()
            except OSError:
                return
            link.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.links.add(link)
            threading.Thread(target=self._serve, args=(link,), daemon=True).start()

    def _serve(self, link: socket.socket) -> None:
        try:
            _Connection(link, self.answer).run()
        except (OSError, EOFError, ValueError, Broken):
            pass  # The client sees a closed connection, as with the real one.
        finally:
            self.links.discard(link)
            link.close()

    def close(self) -> None:
        # A thread that waits at a socket hears of `shutdown`, not of `close`. It stayed
        # there, and the servers of later tests in the same process lost connections.
        for waited in (self.listener, *self.links):
            with contextlib.suppress(OSError):
                waited.shutdown(socket.SHUT_RDWR)
            waited.close()
