#!/usr/bin/env python3
"""Stdlib-only loopback HTTP GET and WebSocket RPC transport adapter for ZeroDeck bench.

Protocol: JSON Lines over stdin/stdout (one JSON request per line, one JSON response per line,
flushed immediately). All diagnostics go to stderr with auth tokens redacted. Never logs tokens
or writes non-JSON output to stdout.

Supported ops:
  - http_get: GET over loopback 127.0.0.1 (no redirects, bounded read, Connection: close)
  - open:     WS upgrade GET /ws?auth=<token>&session=<id> with RFC 6455 accept verification
  - call:     Single WS RPC CALL (type 0), matching REPLY (1) or ERROR (-1), sending ACK (3)
  - pipeline: Bounded-concurrency WS RPC calls on a single connection
  - close:    Graceful WS close (idempotent)
  - quit:     Close and exit 0

Run `python3 bench/transport.py --self-test` for the in-process verification suite.
"""

from __future__ import annotations

import base64
import collections
import hashlib
import json
import os
import re
import select
import socket
import struct
import sys
import threading
import time
import urllib.parse
from typing import Any

WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
MAX_HEADER_BYTES = 64 * 1024
MAX_HTTP_BODY_BYTES = 4 * 1024 * 1024
MAX_WS_MESSAGE_BYTES = 4 * 1024 * 1024
MAX_TIMED_OUT_IDS = 1024

WS_TYPE_ERROR = -1
WS_TYPE_CALL = 0
WS_TYPE_REPLY = 1
WS_TYPE_DISCARD = 2
WS_TYPE_ACK = 3
WS_TYPE_FULL_SYNC = 4
WS_TYPE_EVENT = 5

OPCODE_CONT = 0x0
OPCODE_TEXT = 0x1
OPCODE_BINARY = 0x2
OPCODE_CLOSE = 0x8
OPCODE_PING = 0x9
OPCODE_PONG = 0xA

_RE_AUTH_QUERY = re.compile(r"([?&]auth=)[^&\s\"'#]*", re.IGNORECASE)
_RE_TOKEN_PARAM = re.compile(r"(\btoken=)[^&\s\"'#]*", re.IGNORECASE)
_RE_TOKEN_JSON = re.compile(r'("token"\s*:\s*")[^"]*(")', re.IGNORECASE)
_RE_AUTH_HEADER = re.compile(r"(X-Decky-Auth\s*:\s*)\S+", re.IGNORECASE)
_RE_CONTROL_CHARS = re.compile(r"[\r\n\x00]")


def redact(text: str, token: str | None = None) -> str:
    """Redact auth tokens and auth query/header values from diagnostic text."""
    out = text
    if token:
        out = out.replace(token, "[REDACTED]")
        encoded = urllib.parse.quote(token, safe="")
        if encoded and encoded != token:
            out = out.replace(encoded, "[REDACTED]")
    out = _RE_AUTH_QUERY.sub(r"\1[REDACTED]", out)
    out = _RE_TOKEN_PARAM.sub(r"\1[REDACTED]", out)
    out = _RE_TOKEN_JSON.sub(r"\1[REDACTED]\2", out)
    out = _RE_AUTH_HEADER.sub(r"\1[REDACTED]", out)
    return out


class TransportError(Exception):
    """Base categorized transport error carrying `error_class` and a message."""

    def __init__(self, error_class: str, message: str) -> None:
        super().__init__(message)
        self.error_class = error_class
        self.message = message


class WsClosed(TransportError):
    """WebSocket is closed or unusable; maps to `error_class="closed"`."""

    def __init__(self, message: str = "websocket closed") -> None:
        super().__init__("closed", message)


class WsTimeout(TransportError):
    """Operation deadline elapsed; maps to `error_class="timeout"`."""

    def __init__(self, message: str = "timed out") -> None:
        super().__init__("timeout", message)


class WsProtocolError(TransportError):
    """Malformed or unsafe wire data/handshake; maps to `error_class="protocol"`."""

    def __init__(self, message: str) -> None:
        super().__init__("protocol", message)


def _remaining_timeout(deadline_ns: int) -> float:
    rem_ns = deadline_ns - time.monotonic_ns()
    if rem_ns <= 0:
        raise WsTimeout("operation timed out")
    return rem_ns / 1_000_000_000.0


def _validate_port(value: Any) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 1 or value > 65535:
        raise WsProtocolError(f"invalid port: {value!r}")
    return value


def _validate_timeout_ms(value: Any, default_ms: int = 5000) -> int:
    if value is None:
        return default_ms
    if isinstance(value, bool) or not isinstance(value, (int, float)) or value < 0:
        raise WsProtocolError(f"invalid timeout_ms: {value!r}")
    return int(value)


def _ws_accept_value(key: str) -> str:
    digest = hashlib.sha1((key + WS_GUID).encode("ascii")).digest()
    return base64.b64encode(digest).decode("ascii")


def _encode_ws_frame(opcode: int, payload: bytes, *, mask: bool = True) -> bytes:
    """Encode a single RFC 6455 frame. Client frames MUST be masked."""
    length = len(payload)
    header = bytearray()
    header.append(0x80 | (opcode & 0x0F))
    mask_bit = 0x80 if mask else 0x00
    if length < 126:
        header.append(mask_bit | length)
    elif length <= 0xFFFF:
        header.append(mask_bit | 126)
        header.extend(struct.pack("!H", length))
    else:
        header.append(mask_bit | 127)
        header.extend(struct.pack("!Q", length))
    if mask:
        mask_key = os.urandom(4)
        header.extend(mask_key)
        masked = bytearray(length)
        # Chunked XOR is fast in pure Python without external libs.
        for i in range(length):
            masked[i] = payload[i] ^ mask_key[i & 3]
        return bytes(header) + bytes(masked)
    return bytes(header) + payload


def _parse_http_headers(raw_header: bytes) -> tuple[int, dict[str, list[str]]]:
    """Parse HTTP/1.x status line and headers (keys lowercased)."""
    try:
        text = raw_header.decode("latin-1")
    except UnicodeDecodeError as exc:
        raise WsProtocolError(f"invalid HTTP header encoding: {exc}") from exc
    lines = text.split("\r\n")
    if not lines or not lines[0].startswith("HTTP/1."):
        raise WsProtocolError("malformed HTTP status line")
    parts = lines[0].split(" ", 2)
    if len(parts) < 2:
        raise WsProtocolError("malformed HTTP status line")
    try:
        status = int(parts[1])
    except ValueError as exc:
        raise WsProtocolError(f"invalid HTTP status code: {parts[1]!r}") from exc
    if status < 100 or status > 599:
        raise WsProtocolError(f"out-of-range HTTP status code: {status}")
    headers: dict[str, list[str]] = {}
    for line in lines[1:]:
        if not line:
            continue
        colon = line.find(":")
        if colon <= 0:
            raise WsProtocolError("malformed HTTP header line")
        key = line[:colon].strip().lower()
        val = line[colon + 1 :].strip()
        headers.setdefault(key, []).append(val)
    return status, headers


def _read_until_header_end(
    sock: socket.socket, rx_buf: bytearray, deadline_ns: int
) -> tuple[bytes, bytes]:
    """Read HTTP response headers up to \\r\\n\\r\\n, returning (header_bytes, leftover_bytes)."""
    while True:
        idx = rx_buf.find(b"\r\n\r\n")
        if idx >= 0:
            if idx > MAX_HEADER_BYTES:
                raise WsProtocolError("HTTP response headers exceed limit")
            header = bytes(rx_buf[:idx])
            leftover = bytes(rx_buf[idx + 4 :])
            del rx_buf[: idx + 4]
            return header, leftover
        if len(rx_buf) > MAX_HEADER_BYTES:
            raise WsProtocolError("HTTP response headers exceed limit")
        timeout = _remaining_timeout(deadline_ns)
        sock.settimeout(timeout)
        try:
            chunk = sock.recv(4096)
        except TimeoutError as exc:
            raise WsTimeout("timed out reading HTTP headers") from exc
        except OSError as exc:
            raise TransportError("io", f"socket recv error: {exc}") from exc
        if not chunk:
            raise WsProtocolError("connection closed before HTTP headers completed")
        rx_buf.extend(chunk)


def _read_exact_buf(
    sock: socket.socket, rx_buf: bytearray, need: int, deadline_ns: int
) -> None:
    """Fill rx_buf until it has at least `need` bytes without losing partial data on timeout."""
    while len(rx_buf) < need:
        timeout = _remaining_timeout(deadline_ns)
        sock.settimeout(timeout)
        try:
            chunk = sock.recv(max(4096, min(65536, need - len(rx_buf))))
        except TimeoutError as exc:
            raise WsTimeout("timed out reading from socket") from exc
        except OSError as exc:
            raise WsClosed(f"socket recv error: {exc}") from exc
        if not chunk:
            raise WsClosed("socket closed by peer")
        rx_buf.extend(chunk)


def _decode_chunked_body(
    sock: socket.socket, rx_buf: bytearray, deadline_ns: int
) -> bytes:
    """Decode HTTP/1.1 Transfer-Encoding: chunked with bounded size."""
    out = bytearray()
    while True:
        while True:
            idx = rx_buf.find(b"\r\n")
            if idx >= 0:
                size_line = bytes(rx_buf[:idx]).decode("latin-1").split(";", 1)[0].strip()
                del rx_buf[: idx + 2]
                break
            if len(rx_buf) > 4096:
                raise WsProtocolError("chunk size line exceeds limit")
            timeout = _remaining_timeout(deadline_ns)
            sock.settimeout(timeout)
            try:
                chunk = sock.recv(4096)
            except TimeoutError as exc:
                raise WsTimeout("timed out reading HTTP chunk size") from exc
            except OSError as exc:
                raise TransportError("io", f"socket recv error: {exc}") from exc
            if not chunk:
                raise WsProtocolError("unexpected EOF in chunked HTTP body")
            rx_buf.extend(chunk)
        try:
            chunk_len = int(size_line, 16)
        except ValueError as exc:
            raise WsProtocolError(f"invalid chunk size: {size_line!r}") from exc
        if chunk_len < 0:
            raise WsProtocolError("negative chunk size")
        if chunk_len == 0:
            # Consume trailing CRLF (or optional trailers up to \r\n\r\n).
            return bytes(out)
        if len(out) + chunk_len > MAX_HTTP_BODY_BYTES:
            raise WsProtocolError("HTTP response body exceeds 4 MiB limit")
        _read_exact_buf(sock, rx_buf, chunk_len + 2, deadline_ns)
        out.extend(rx_buf[:chunk_len])
        if rx_buf[chunk_len : chunk_len + 2] != b"\r\n":
            raise WsProtocolError("missing CRLF after HTTP chunk")
        del rx_buf[: chunk_len + 2]


def http_get_loopback(
    port: int,
    path: str,
    timeout_ms: int,
    extra_headers: dict[str, str] | None = None,
) -> dict[str, Any]:
    """Perform an HTTP/1.1 GET on 127.0.0.1:<port><path> with no redirects."""
    if not isinstance(path, str) or not path.startswith("/") or _RE_CONTROL_CHARS.search(path):
        raise WsProtocolError("invalid http_get path")
    if any(ch.isspace() for ch in path):
        raise WsProtocolError("http_get path must not contain whitespace")
    header_lines: list[str] = []
    if extra_headers is not None:
        if not isinstance(extra_headers, dict):
            raise WsProtocolError("http_get headers must be an object")
        for hk, hv in extra_headers.items():
            if not isinstance(hk, str) or not isinstance(hv, str):
                raise WsProtocolError("http_get header names and values must be strings")
            if not hk or ":" in hk or _RE_CONTROL_CHARS.search(hk) or any(ch.isspace() for ch in hk):
                raise WsProtocolError("invalid http_get header name")
            if _RE_CONTROL_CHARS.search(hv):
                raise WsProtocolError("invalid http_get header value")
            lower_k = hk.lower()
            if lower_k in ("host", "connection", "content-length", "transfer-encoding"):
                raise WsProtocolError(f"http_get header {hk!r} cannot be overridden")
            header_lines.append(f"{hk}: {hv}\r\n")
    t0 = time.monotonic_ns()
    deadline_ns = t0 + timeout_ms * 1_000_000
    sock: socket.socket | None = None
    try:
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        sock.settimeout(_remaining_timeout(deadline_ns))
        try:
            sock.connect(("127.0.0.1", port))
        except TimeoutError as exc:
            raise WsTimeout("HTTP connect timed out") from exc
        except OSError as exc:
            raise TransportError("io", f"HTTP connect failed: {exc}") from exc

        extra_block = "".join(header_lines)
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{port}\r\n"
            f"{extra_block}"
            f"Connection: close\r\n"
            f"\r\n"
        ).encode("utf-8")
        sock.settimeout(_remaining_timeout(deadline_ns))
        try:
            sock.sendall(req)
        except TimeoutError as exc:
            raise WsTimeout("HTTP send timed out") from exc
        except OSError as exc:
            raise TransportError("io", f"HTTP send failed: {exc}") from exc

        rx_buf = bytearray()
        raw_headers, _ = _read_until_header_end(sock, rx_buf, deadline_ns)
        status, headers = _parse_http_headers(raw_headers)

        te_values = [v.lower() for v in headers.get("transfer-encoding", [])]
        is_chunked = any("chunked" in v for v in te_values)
        cl_values = headers.get("content-length", [])

        if status in (204, 304) or (100 <= status < 200):
            body_bytes = b""
        elif is_chunked:
            body_bytes = _decode_chunked_body(sock, rx_buf, deadline_ns)
        elif cl_values:
            if len(cl_values) > 1 and len(set(v.strip() for v in cl_values)) > 1:
                raise WsProtocolError("conflicting Content-Length headers")
            try:
                content_len = int(cl_values[0].strip())
            except ValueError as exc:
                raise WsProtocolError("invalid Content-Length header") from exc
            if content_len < 0 or content_len > MAX_HTTP_BODY_BYTES:
                raise WsProtocolError("Content-Length exceeds 4 MiB limit")
            _read_exact_buf(sock, rx_buf, content_len, deadline_ns)
            body_bytes = bytes(rx_buf[:content_len])
        else:
            body_buf = bytearray(rx_buf)
            if len(body_buf) > MAX_HTTP_BODY_BYTES:
                raise WsProtocolError("HTTP response body exceeds 4 MiB limit")
            while True:
                timeout = _remaining_timeout(deadline_ns)
                sock.settimeout(timeout)
                try:
                    chunk = sock.recv(8192)
                except TimeoutError as exc:
                    raise WsTimeout("HTTP body read timed out") from exc
                except OSError as exc:
                    raise TransportError("io", f"HTTP body read failed: {exc}") from exc
                if not chunk:
                    break
                if len(body_buf) + len(chunk) > MAX_HTTP_BODY_BYTES:
                    raise WsProtocolError("HTTP response body exceeds 4 MiB limit")
                body_buf.extend(chunk)
            body_bytes = bytes(body_buf)

        elapsed_ns = time.monotonic_ns() - t0
        try:
            body_text = body_bytes.decode("utf-8")
        except UnicodeDecodeError as exc:
            raise WsProtocolError(f"HTTP response body is not valid UTF-8: {exc}") from exc
        return {
            "ok": True,
            "status": status,
            "body": body_text,
            "elapsed_ns": elapsed_ns,
        }
    finally:
        if sock is not None:
            try:
                sock.close()
            except OSError:
                pass


class WsSession:
    """Single active RFC 6455 loopback WebSocket session with partial-frame buffering."""

    def __init__(self) -> None:
        self.sock: socket.socket | None = None
        self.rx_buf = bytearray()
        self.frag_opcode: int | None = None
        self.frag_buf = bytearray()
        self.next_ws_id = 1
        self.active_token: str | None = None
        self.closed_sent = False
        self.timed_out_ids: collections.deque[int] = collections.deque(maxlen=MAX_TIMED_OUT_IDS)
        self.timed_out_set: set[int] = set()

    def is_open(self) -> bool:
        """True while a WebSocket socket is currently open."""
        return self.sock is not None

    def _record_timed_out_id(self, ws_id: int) -> None:
        if ws_id in self.timed_out_set:
            return
        if len(self.timed_out_ids) == MAX_TIMED_OUT_IDS:
            evicted = self.timed_out_ids.popleft()
            self.timed_out_set.discard(evicted)
        self.timed_out_ids.append(ws_id)
        self.timed_out_set.add(ws_id)

    def _is_timed_out_id(self, ws_id: int) -> bool:
        return ws_id in self.timed_out_set

    def _alloc_ws_id(self) -> int:
        ws_id = self.next_ws_id
        self.next_ws_id += 1
        return ws_id

    def _reset_socket(self) -> None:
        sock = self.sock
        self.sock = None
        self.rx_buf.clear()
        self.frag_opcode = None
        self.frag_buf.clear()
        self.closed_sent = False
        if sock is not None:
            try:
                sock.close()
            except OSError:
                pass

    def open(self, port: int, token: str, session: str | None, timeout_ms: int) -> int:
        """Connect to loopback `port` and perform a verified RFC 6455 handshake.

        Closes any previous socket first and resets session request/timed-out state. Returns the
        handshake elapsed time in nanoseconds. Raises `WsProtocolError` for invalid parameters or
        failed handshake checks, `WsTimeout` on deadline expiry, and `TransportError` on I/O errors.
        """
        self.close()
        if not isinstance(token, str) or not token or _RE_CONTROL_CHARS.search(token):
            raise WsProtocolError("invalid auth token parameter")
        if session is not None and (not isinstance(session, str) or _RE_CONTROL_CHARS.search(session)):
            raise WsProtocolError("invalid session parameter")

        self.active_token = token
        self.next_ws_id = 1
        self.timed_out_ids.clear()
        self.timed_out_set.clear()

        encoded_token = urllib.parse.quote(token, safe="")
        path = f"/ws?auth={encoded_token}"
        if session:
            encoded_session = urllib.parse.quote(session, safe="")
            path += f"&session={encoded_session}"

        t0 = time.monotonic_ns()
        deadline_ns = t0 + timeout_ms * 1_000_000
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            sock.settimeout(_remaining_timeout(deadline_ns))
            try:
                sock.connect(("127.0.0.1", port))
            except TimeoutError as exc:
                raise WsTimeout("WebSocket connect timed out") from exc
            except OSError as exc:
                raise TransportError("io", f"WebSocket connect failed: {exc}") from exc

            try:
                sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            except OSError:
                pass

            ws_key = base64.b64encode(os.urandom(16)).decode("ascii")
            expected_accept = _ws_accept_value(ws_key)
            req = (
                f"GET {path} HTTP/1.1\r\n"
                f"Host: 127.0.0.1:{port}\r\n"
                f"Upgrade: websocket\r\n"
                f"Connection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {ws_key}\r\n"
                f"Sec-WebSocket-Version: 13\r\n"
                f"\r\n"
            ).encode("ascii")
            sock.settimeout(_remaining_timeout(deadline_ns))
            try:
                sock.sendall(req)
            except TimeoutError as exc:
                raise WsTimeout("WebSocket handshake send timed out") from exc
            except OSError as exc:
                raise TransportError("io", f"WebSocket handshake send failed: {exc}") from exc

            rx_buf = bytearray()
            raw_headers, _ = _read_until_header_end(sock, rx_buf, deadline_ns)
            status, headers = _parse_http_headers(raw_headers)
            if status != 101:
                raise WsProtocolError(f"WebSocket upgrade rejected with HTTP {status}")

            upgrade_vals = [v.lower() for v in headers.get("upgrade", [])]
            if not any(v == "websocket" for v in upgrade_vals):
                raise WsProtocolError("missing or invalid Upgrade: websocket header")

            conn_vals = [v.lower() for v in headers.get("connection", [])]
            if not any("upgrade" in [p.strip() for p in v.split(",")] for v in conn_vals):
                raise WsProtocolError("missing or invalid Connection: Upgrade header")

            accept_vals = headers.get("sec-websocket-accept", [])
            if len(accept_vals) != 1 or accept_vals[0] != expected_accept:
                raise WsProtocolError("Sec-WebSocket-Accept verification failed")

            elapsed_ns = time.monotonic_ns() - t0
            self.sock = sock
            self.rx_buf = rx_buf
            self.frag_opcode = None
            self.frag_buf.clear()
            self.closed_sent = False
            return elapsed_ns
        except Exception:
            try:
                sock.close()
            except OSError:
                pass
            raise

    def _send_frame(self, opcode: int, payload: bytes, deadline_ns: int | None = None) -> None:
        sock = self.sock
        if sock is None:
            raise WsClosed("websocket is not open")
        frame = _encode_ws_frame(opcode, payload, mask=True)
        if deadline_ns is not None:
            sock.settimeout(_remaining_timeout(deadline_ns))
        else:
            sock.settimeout(2.0)
        try:
            sock.sendall(frame)
        except TimeoutError as exc:
            raise WsTimeout("timed out sending WebSocket frame") from exc
        except OSError as exc:
            self._reset_socket()
            raise WsClosed(f"socket send error: {exc}") from exc

    def _send_ack(self, ws_id: int) -> None:
        if self.sock is None:
            return
        payload = json.dumps({"type": WS_TYPE_ACK, "id": ws_id}, separators=(",", ":")).encode("utf-8")
        try:
            self._send_frame(OPCODE_TEXT, payload, deadline_ns=time.monotonic_ns() + 2_000_000_000)
        except TransportError:
            pass

    def _send_close_frame(self) -> None:
        sock = self.sock
        if sock is None or self.closed_sent:
            return
        self.closed_sent = True
        try:
            frame = _encode_ws_frame(OPCODE_CLOSE, struct.pack("!H", 1000), mask=True)
            sock.settimeout(0.5)
            sock.sendall(frame)
        except OSError:
            pass

    def close(self) -> None:
        """Send a best-effort close frame (idempotent) and reset socket/session state."""
        if self.sock is not None:
            self._send_close_frame()
        self._reset_socket()
        self.active_token = None

    def _try_pop_frame_from_buf(self) -> tuple[bool, int, bytes] | None:
        """Attempt to parse one complete RFC 6455 frame from self.rx_buf without discarding partial data."""
        buf = self.rx_buf
        if len(buf) < 2:
            return None
        b0 = buf[0]
        b1 = buf[1]
        fin = (b0 & 0x80) != 0
        rsv = b0 & 0x70
        opcode = b0 & 0x0F
        masked = (b1 & 0x80) != 0
        length = b1 & 0x7F

        if rsv != 0:
            raise WsProtocolError(f"non-zero RSV bits in server frame: {rsv:#x}")
        if masked:
            raise WsProtocolError("server sent masked WebSocket frame")

        offset = 2
        if length == 126:
            if len(buf) < offset + 2:
                return None
            length = struct.unpack("!H", buf[offset : offset + 2])[0]
            offset += 2
        elif length == 127:
            if len(buf) < offset + 8:
                return None
            length = struct.unpack("!Q", buf[offset : offset + 8])[0]
            if length & (1 << 63):
                raise WsProtocolError("invalid 64-bit WebSocket payload length")
            offset += 8

        is_control = opcode >= 0x8
        if is_control:
            if not fin:
                raise WsProtocolError("fragmented control frame from server")
            if length > 125:
                raise WsProtocolError("control frame payload exceeds 125 bytes")
        else:
            if length > MAX_WS_MESSAGE_BYTES:
                raise WsProtocolError("WebSocket frame exceeds 4 MiB limit")

        if len(buf) < offset + length:
            return None

        payload = bytes(buf[offset : offset + length])
        del buf[: offset + length]
        return fin, opcode, payload

    def _recv_frame(self, deadline_ns: int) -> tuple[bool, int, bytes]:
        """Read one complete RFC 6455 frame from socket/buffer while keeping partial bytes on timeout."""
        sock = self.sock
        if sock is None:
            raise WsClosed("websocket is not open")
        while True:
            parsed = self._try_pop_frame_from_buf()
            if parsed is not None:
                return parsed
            timeout = _remaining_timeout(deadline_ns)
            sock.settimeout(timeout)
            try:
                chunk = sock.recv(16384)
            except TimeoutError as exc:
                raise WsTimeout("timed out waiting for WebSocket frame") from exc
            except OSError as exc:
                self._reset_socket()
                raise WsClosed(f"socket recv error: {exc}") from exc
            if not chunk:
                self._reset_socket()
                raise WsClosed("WebSocket connection closed by peer")
            self.rx_buf.extend(chunk)
            if len(self.rx_buf) > MAX_WS_MESSAGE_BYTES + 14:
                self._reset_socket()
                raise WsProtocolError("WebSocket receive buffer exceeded 4 MiB limit")

    def _recv_text_message(self, deadline_ns: int) -> str:
        """Read the next complete text message, answering pings and ignoring pongs/binary."""
        while True:
            fin, opcode, payload = self._recv_frame(deadline_ns)
            if opcode == OPCODE_PING:
                self._send_frame(OPCODE_PONG, payload, deadline_ns=deadline_ns)
                continue
            if opcode == OPCODE_PONG:
                continue
            if opcode == OPCODE_CLOSE:
                self._send_close_frame()
                self._reset_socket()
                raise WsClosed("server sent WebSocket close frame")
            if opcode == OPCODE_CONT:
                if self.frag_opcode is None:
                    self._reset_socket()
                    raise WsProtocolError("unexpected continuation frame")
                if len(self.frag_buf) + len(payload) > MAX_WS_MESSAGE_BYTES:
                    self._reset_socket()
                    raise WsProtocolError("fragmented WebSocket message exceeds 4 MiB limit")
                self.frag_buf.extend(payload)
                if fin:
                    msg_opcode = self.frag_opcode
                    data = bytes(self.frag_buf)
                    self.frag_opcode = None
                    self.frag_buf.clear()
                    if msg_opcode == OPCODE_TEXT:
                        try:
                            return data.decode("utf-8")
                        except UnicodeDecodeError as exc:
                            self._reset_socket()
                            raise WsProtocolError(f"invalid UTF-8 in text frame: {exc}") from exc
                    # Binary message ignored.
                continue
            if opcode in (OPCODE_TEXT, OPCODE_BINARY):
                if self.frag_opcode is not None:
                    self._reset_socket()
                    raise WsProtocolError("new data frame received before previous fragmented message finished")
                if fin:
                    if opcode == OPCODE_TEXT:
                        try:
                            return payload.decode("utf-8")
                        except UnicodeDecodeError as exc:
                            self._reset_socket()
                            raise WsProtocolError(f"invalid UTF-8 in text frame: {exc}") from exc
                    # Binary message ignored.
                    continue
                if len(payload) > MAX_WS_MESSAGE_BYTES:
                    self._reset_socket()
                    raise WsProtocolError("fragmented WebSocket message exceeds 4 MiB limit")
                self.frag_opcode = opcode
                self.frag_buf = bytearray(payload)
                continue
            self._reset_socket()
            raise WsProtocolError(f"unknown WebSocket opcode: {opcode:#x}")

    def service_idle(self) -> None:
        """Process any immediately readable control/ignored frames while idle (e.g. server pings)."""
        sock = self.sock
        if sock is None:
            return
        while True:
            try:
                parsed = self._try_pop_frame_from_buf()
            except TransportError:
                self._reset_socket()
                return
            if parsed is None:
                # Drain any non-blocking bytes currently available on the socket.
                try:
                    sock.settimeout(0.0)
                    chunk = sock.recv(16384)
                except (BlockingIOError, TimeoutError):
                    return
                except OSError:
                    self._reset_socket()
                    return
                if not chunk:
                    self._reset_socket()
                    return
                self.rx_buf.extend(chunk)
                if len(self.rx_buf) > MAX_WS_MESSAGE_BYTES + 14:
                    self._reset_socket()
                    return
                continue

            fin, opcode, payload = parsed
            if opcode == OPCODE_PING:
                try:
                    self._send_frame(OPCODE_PONG, payload)
                except TransportError:
                    return
            elif opcode == OPCODE_CLOSE:
                self._send_close_frame()
                self._reset_socket()
                return
            elif opcode == OPCODE_PONG:
                continue
            elif opcode in (OPCODE_CONT, OPCODE_TEXT, OPCODE_BINARY):
                # Reassemble silently; if complete text frame is an ignored EVENT/DISCARD/FULL_SYNC drop it.
                try:
                    if opcode == OPCODE_CONT:
                        if self.frag_opcode is None:
                            self._reset_socket()
                            return
                        if len(self.frag_buf) + len(payload) > MAX_WS_MESSAGE_BYTES:
                            self._reset_socket()
                            return
                        self.frag_buf.extend(payload)
                        if fin:
                            self.frag_opcode = None
                            self.frag_buf.clear()
                    else:
                        if self.frag_opcode is not None:
                            self._reset_socket()
                            return
                        if not fin:
                            self.frag_opcode = opcode
                            self.frag_buf = bytearray(payload)
                except Exception:
                    self._reset_socket()
                    return
            else:
                self._reset_socket()
                return

    @staticmethod
    def _parse_envelope(text: str) -> tuple[int, dict[str, Any]]:
        try:
            obj = json.loads(text)
        except json.JSONDecodeError as exc:
            raise WsProtocolError(f"malformed JSON in WS text frame: {exc.msg}") from exc
        if not isinstance(obj, dict):
            raise WsProtocolError("WS frame JSON payload must be an object")
        msg_type = obj.get("type")
        if isinstance(msg_type, bool) or not isinstance(msg_type, int):
            raise WsProtocolError("WS frame missing integer 'type'")
        return msg_type, obj

    @staticmethod
    def _require_int_id(obj: dict[str, Any]) -> int:
        msg_id = obj.get("id")
        if isinstance(msg_id, bool) or not isinstance(msg_id, int):
            raise WsProtocolError("WS reply/error frame missing integer 'id'")
        return msg_id

    def call(
        self, caller_id: Any, route: str, args: list[Any], timeout_ms: int
    ) -> dict[str, Any]:
        """Send one RPC call frame and wait for its REPLY/ERROR/DISCARD response.

        Returns an adapter-shaped result dict (`ok`, `id`, measured `elapsed_ns` when a frame
        arrives, plus `value`, `error_class`/`error`, or `error_class`/`message`). Never raises
        for transport/protocol errors (including unexpected reply/error ids); auth tokens in
        messages are redacted.
        """
        if not self.is_open():
            return {
                "ok": False,
                "id": caller_id,
                "error_class": "closed",
                "message": "websocket is not open",
            }
        if not isinstance(route, str) or not route:
            return {
                "ok": False,
                "id": caller_id,
                "error_class": "protocol",
                "message": "route must be a non-empty string",
            }
        if not isinstance(args, list):
            return {
                "ok": False,
                "id": caller_id,
                "error_class": "protocol",
                "message": "args must be a JSON array",
            }

        ws_id = self._alloc_ws_id()
        payload = json.dumps(
            {"type": WS_TYPE_CALL, "id": ws_id, "route": route, "args": args},
            separators=(",", ":"),
        ).encode("utf-8")

        t0 = time.monotonic_ns()
        deadline_ns = t0 + timeout_ms * 1_000_000
        try:
            self._send_frame(OPCODE_TEXT, payload, deadline_ns=deadline_ns)
            while True:
                text = self._recv_text_message(deadline_ns)
                msg_type, obj = self._parse_envelope(text)
                if msg_type in (WS_TYPE_EVENT, WS_TYPE_FULL_SYNC):
                    continue
                if msg_type == WS_TYPE_DISCARD:
                    try:
                        rx_id = self._require_int_id(obj)
                    except WsProtocolError:
                        continue
                    if rx_id != ws_id:
                        if self._is_timed_out_id(rx_id):
                            self._send_ack(rx_id)
                        continue
                    elapsed_ns = time.monotonic_ns() - t0
                    self._send_ack(ws_id)
                    return {
                        "ok": False,
                        "id": caller_id,
                        "elapsed_ns": elapsed_ns,
                        "error_class": "discard",
                        "message": f"call {ws_id} discarded by server",
                    }
                if msg_type == WS_TYPE_REPLY:
                    rx_id = self._require_int_id(obj)
                    if rx_id != ws_id:
                        if self._is_timed_out_id(rx_id):
                            self._send_ack(rx_id)
                            continue
                        raise WsProtocolError(f"unexpected reply id {rx_id} (expected {ws_id})")
                    if "result" not in obj:
                        raise WsProtocolError("REPLY frame missing 'result' field")
                    elapsed_ns = time.monotonic_ns() - t0
                    self._send_ack(ws_id)
                    return {
                        "ok": True,
                        "id": caller_id,
                        "elapsed_ns": elapsed_ns,
                        "value": obj["result"],
                    }
                if msg_type == WS_TYPE_ERROR:
                    rx_id = self._require_int_id(obj)
                    if rx_id != ws_id:
                        if self._is_timed_out_id(rx_id):
                            self._send_ack(rx_id)
                            continue
                        raise WsProtocolError(f"unexpected error id {rx_id} (expected {ws_id})")
                    if "error" not in obj:
                        raise WsProtocolError("ERROR frame missing 'error' field")
                    elapsed_ns = time.monotonic_ns() - t0
                    self._send_ack(ws_id)
                    return {
                        "ok": False,
                        "id": caller_id,
                        "elapsed_ns": elapsed_ns,
                        "error_class": "error_frame",
                        "error": obj["error"],
                    }
                raise WsProtocolError(f"unexpected WS message type: {msg_type}")
        except WsTimeout as exc:
            self._record_timed_out_id(ws_id)
            return {
                "ok": False,
                "id": caller_id,
                "error_class": "timeout",
                "message": redact(exc.message, self.active_token),
            }
        except WsClosed as exc:
            return {
                "ok": False,
                "id": caller_id,
                "error_class": "closed",
                "message": redact(exc.message, self.active_token),
            }
        except TransportError as exc:
            return {
                "ok": False,
                "id": caller_id,
                "error_class": exc.error_class,
                "message": redact(exc.message, self.active_token),
            }

    def pipeline(
        self, requests: list[Any], max_in_flight: int, timeout_ms: int
    ) -> dict[str, Any]:
        """Send calls on this connection with bounded in-flight concurrency.

        Returns `{"ok": True, "results": [...], "window_ns": int}` with one result per request in
        input order. Handles out-of-order replies, per-request timeouts, discard/timeout ACKs and
        stream-level protocol/closed failures; `window_ns` is the measured execution span.
        """
        if not isinstance(requests, list):
            raise WsProtocolError("requests must be a JSON array")
        if isinstance(max_in_flight, bool) or not isinstance(max_in_flight, int) or max_in_flight < 1:
            raise WsProtocolError("max_in_flight must be a positive integer")
        if not requests:
            return {"ok": True, "results": [], "window_ns": 0}

        parsed_reqs: list[tuple[Any, str, list[Any]]] = []
        for idx, req in enumerate(requests):
            if not isinstance(req, dict):
                raise WsProtocolError(f"pipeline request at index {idx} must be an object")
            caller_id = req.get("id", idx + 1)
            route = req.get("route")
            args = req.get("args", [])
            if not isinstance(route, str) or not route:
                raise WsProtocolError(f"pipeline request at index {idx} missing valid route")
            if not isinstance(args, list):
                raise WsProtocolError(f"pipeline request at index {idx} args must be an array")
            parsed_reqs.append((caller_id, route, args))

        n = len(parsed_reqs)
        results: list[dict[str, Any] | None] = [None] * n
        if not self.is_open():
            for idx, (caller_id, _, _) in enumerate(parsed_reqs):
                results[idx] = {
                    "ok": False,
                    "id": caller_id,
                    "error_class": "closed",
                    "message": "websocket is not open",
                }
            return {"ok": True, "results": results, "window_ns": 0}

        # ws_id -> (req_idx, caller_id, send_ns, deadline_ns)
        in_flight: dict[int, tuple[int, Any, int, int]] = {}
        next_to_send = 0
        broken = False
        window_start_ns: int | None = None
        window_end_ns: int | None = None
        stream_protocol_error: str | None = None

        def fail_remaining_closed(msg: str) -> None:
            nonlocal next_to_send, broken, window_end_ns
            if window_end_ns is None:
                window_end_ns = time.monotonic_ns()
            broken = True
            clean_msg = redact(msg, self.active_token)
            for ws_id_k, (r_idx, c_id, _, _) in list(in_flight.items()):
                results[r_idx] = {
                    "ok": False,
                    "id": c_id,
                    "error_class": "closed",
                    "message": clean_msg,
                }
                del in_flight[ws_id_k]
            while next_to_send < n:
                c_id = parsed_reqs[next_to_send][0]
                results[next_to_send] = {
                    "ok": False,
                    "id": c_id,
                    "error_class": "closed",
                    "message": clean_msg,
                }
                next_to_send += 1

        def fail_in_flight_protocol(msg: str) -> None:
            nonlocal stream_protocol_error, window_end_ns
            stream_protocol_error = msg
            window_end_ns = time.monotonic_ns()
            clean_msg = redact(msg, self.active_token)
            for ws_id_k, (r_idx, c_id, _, _) in list(in_flight.items()):
                self._record_timed_out_id(ws_id_k)
                results[r_idx] = {
                    "ok": False,
                    "id": c_id,
                    "error_class": "protocol",
                    "message": clean_msg,
                }
                del in_flight[ws_id_k]

        while (next_to_send < n or in_flight) and not broken:
            if stream_protocol_error is not None:
                clean_msg = redact(stream_protocol_error, self.active_token)
                while next_to_send < n:
                    c_id = parsed_reqs[next_to_send][0]
                    results[next_to_send] = {
                        "ok": False,
                        "id": c_id,
                        "error_class": "protocol",
                        "message": clean_msg,
                    }
                    next_to_send += 1
                break
            # Expire any timed-out in-flight requests first.
            now_ns = time.monotonic_ns()
            expired_any = False
            for ws_id_k, (r_idx, c_id, _, deadline_ns) in list(in_flight.items()):
                if now_ns >= deadline_ns:
                    expired_any = True
                    self._record_timed_out_id(ws_id_k)
                    results[r_idx] = {
                        "ok": False,
                        "id": c_id,
                        "error_class": "timeout",
                        "message": "operation timed out",
                    }
                    del in_flight[ws_id_k]
            if expired_any:
                window_end_ns = time.monotonic_ns()

            # Dispatch up to max_in_flight requests.
            while len(in_flight) < max_in_flight and next_to_send < n:
                c_id, route, args = parsed_reqs[next_to_send]
                ws_id = self._alloc_ws_id()
                payload = json.dumps(
                    {"type": WS_TYPE_CALL, "id": ws_id, "route": route, "args": args},
                    separators=(",", ":"),
                ).encode("utf-8")
                send_ns = time.monotonic_ns()
                if window_start_ns is None:
                    window_start_ns = send_ns
                deadline_ns = send_ns + timeout_ms * 1_000_000
                try:
                    self._send_frame(OPCODE_TEXT, payload, deadline_ns=deadline_ns)
                except WsTimeout:
                    results[next_to_send] = {
                        "ok": False,
                        "id": c_id,
                        "error_class": "timeout",
                        "message": "timed out sending CALL frame",
                    }
                    window_end_ns = time.monotonic_ns()
                    next_to_send += 1
                    continue
                except TransportError as exc:
                    fail_remaining_closed(exc.message)
                    break
                in_flight[ws_id] = (next_to_send, c_id, send_ns, deadline_ns)
                next_to_send += 1

            if broken or not in_flight:
                continue

            earliest_deadline = min(info[3] for info in in_flight.values())
            try:
                text = self._recv_text_message(earliest_deadline)
                recv_ns = time.monotonic_ns()
                msg_type, obj = self._parse_envelope(text)
            except WsTimeout:
                continue
            except WsClosed as exc:
                fail_remaining_closed(exc.message)
                break
            except TransportError as exc:
                fail_in_flight_protocol(exc.message)
                continue

            if msg_type in (WS_TYPE_EVENT, WS_TYPE_FULL_SYNC):
                continue

            if msg_type == WS_TYPE_DISCARD:
                try:
                    rx_id = self._require_int_id(obj)
                except WsProtocolError:
                    continue
                entry = in_flight.get(rx_id)
                if entry is None:
                    if self._is_timed_out_id(rx_id):
                        self._send_ack(rx_id)
                    continue
                r_idx, c_id, send_ns, _ = entry
                del in_flight[rx_id]
                self._send_ack(rx_id)
                results[r_idx] = {
                    "ok": False,
                    "id": c_id,
                    "elapsed_ns": recv_ns - send_ns,
                    "error_class": "discard",
                    "message": f"call {rx_id} discarded by server",
                }
                window_end_ns = recv_ns
                continue

            if msg_type == WS_TYPE_REPLY:
                try:
                    rx_id = self._require_int_id(obj)
                except WsProtocolError as exc:
                    fail_in_flight_protocol(exc.message)
                    continue
                entry = in_flight.get(rx_id)
                if entry is None:
                    if self._is_timed_out_id(rx_id):
                        self._send_ack(rx_id)
                        continue
                    fail_in_flight_protocol(f"unexpected reply id {rx_id}")
                    continue
                r_idx, c_id, send_ns, _ = entry
                if "result" not in obj:
                    fail_in_flight_protocol("REPLY frame missing 'result' field")
                    continue
                del in_flight[rx_id]
                elapsed_ns = recv_ns - send_ns
                window_end_ns = recv_ns
                self._send_ack(rx_id)
                results[r_idx] = {
                    "ok": True,
                    "id": c_id,
                    "elapsed_ns": elapsed_ns,
                    "value": obj["result"],
                }
                continue

            if msg_type == WS_TYPE_ERROR:
                try:
                    rx_id = self._require_int_id(obj)
                except WsProtocolError as exc:
                    fail_in_flight_protocol(exc.message)
                    continue
                entry = in_flight.get(rx_id)
                if entry is None:
                    if self._is_timed_out_id(rx_id):
                        self._send_ack(rx_id)
                        continue
                    fail_in_flight_protocol(f"unexpected error id {rx_id}")
                    continue
                r_idx, c_id, send_ns, _ = entry
                if "error" not in obj:
                    fail_in_flight_protocol("ERROR frame missing 'error' field")
                    continue
                del in_flight[rx_id]
                elapsed_ns = recv_ns - send_ns
                window_end_ns = recv_ns
                self._send_ack(rx_id)
                results[r_idx] = {
                    "ok": False,
                    "id": c_id,
                    "elapsed_ns": elapsed_ns,
                    "error_class": "error_frame",
                    "error": obj["error"],
                }
                continue

            fail_in_flight_protocol(f"unexpected WS message type: {msg_type}")

        window_ns = 0
        if window_start_ns is not None and window_end_ns is not None and window_end_ns >= window_start_ns:
            window_ns = window_end_ns - window_start_ns
        return {"ok": True, "results": results, "window_ns": window_ns}


class Adapter:
    """JSONL request dispatcher over one `WsSession` shared across adapter operations."""

    def __init__(self) -> None:
        self.ws = WsSession()

    def handle(self, req: dict[str, Any]) -> tuple[dict[str, Any], bool]:
        """Handle one JSONL request dict. Returns (response_dict, should_quit)."""
        op = req.get("op")
        if op == "quit":
            self.ws.close()
            return {"ok": True}, True
        if op == "close":
            self.ws.close()
            return {"ok": True}, False
        if op == "http_get":
            extra_headers = req.get("headers")
            auth_secret = self.ws.active_token
            if isinstance(extra_headers, dict):
                for hk, hv in extra_headers.items():
                    if isinstance(hk, str) and hk.lower() == "x-decky-auth" and isinstance(hv, str):
                        auth_secret = hv
            try:
                port = _validate_port(req.get("port"))
                path = req.get("path", "/")
                timeout_ms = _validate_timeout_ms(req.get("timeout_ms"), 2000)
                return http_get_loopback(port, path, timeout_ms, extra_headers), False
            except TransportError as exc:
                return {
                    "ok": False,
                    "error_class": exc.error_class,
                    "message": redact(exc.message, auth_secret),
                }, False
        if op == "open":
            token = req.get("token")
            try:
                port = _validate_port(req.get("port"))
                if not isinstance(token, str) or not token:
                    raise WsProtocolError("missing or invalid token")
                session = req.get("session")
                timeout_ms = _validate_timeout_ms(req.get("timeout_ms"), 5000)
                elapsed_ns = self.ws.open(port, token, session, timeout_ms)
                return {"ok": True, "elapsed_ns": elapsed_ns}, False
            except TransportError as exc:
                return {
                    "ok": False,
                    "error_class": exc.error_class,
                    "message": redact(exc.message, token if isinstance(token, str) else None),
                }, False
        if op == "call":
            caller_id = req.get("id", 0)
            try:
                route = req.get("route")
                args = req.get("args", [])
                timeout_ms = _validate_timeout_ms(req.get("timeout_ms"), 5000)
                return self.ws.call(caller_id, route, args, timeout_ms), False
            except TransportError as exc:
                return {
                    "ok": False,
                    "id": caller_id,
                    "error_class": exc.error_class,
                    "message": redact(exc.message, self.ws.active_token),
                }, False
        if op == "pipeline":
            try:
                requests = req.get("requests")
                max_in_flight = req.get("max_in_flight", 1)
                timeout_ms = _validate_timeout_ms(req.get("timeout_ms"), 5000)
                return self.ws.pipeline(requests, max_in_flight, timeout_ms), False
            except TransportError as exc:
                return {
                    "ok": False,
                    "error_class": exc.error_class,
                    "message": redact(exc.message, self.ws.active_token),
                }, False
        return {
            "ok": False,
            "error_class": "protocol",
            "message": redact(f"unknown op {op!r}", self.ws.active_token),
        }, False


def _write_json_line(obj: dict[str, Any]) -> None:
    line = json.dumps(obj, separators=(",", ":")) + "\n"
    sys.stdout.write(line)
    sys.stdout.flush()


def _serve_stdio() -> int:
    adapter = Adapter()
    stdin_fd = sys.stdin.fileno()
    in_buf = bytearray()
    stdin_eof = False

    try:
        while True:
            # First process any complete lines already buffered.
            nl = in_buf.find(b"\n")
            if nl >= 0:
                raw_line = bytes(in_buf[:nl])
                del in_buf[: nl + 1]
            elif stdin_eof:
                if in_buf:
                    raw_line = bytes(in_buf)
                    in_buf.clear()
                else:
                    break
            else:
                watch_fds: list[Any] = [stdin_fd]
                ws_sock = adapter.ws.sock
                if ws_sock is not None:
                    watch_fds.append(ws_sock)
                try:
                    readable, _, _ = select.select(watch_fds, [], [], 0.5)
                except (OSError, ValueError):
                    readable = [stdin_fd]
                if ws_sock is not None and ws_sock in readable:
                    adapter.ws.service_idle()
                if stdin_fd in readable:
                    try:
                        chunk = os.read(stdin_fd, 65536)
                    except OSError:
                        break
                    if not chunk:
                        stdin_eof = True
                    else:
                        in_buf.extend(chunk)
                continue

            if not raw_line.strip():
                continue
            try:
                req = json.loads(raw_line.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError) as exc:
                _write_json_line(
                    {
                        "ok": False,
                        "error_class": "protocol",
                        "message": redact(f"invalid request JSON: {exc}", adapter.ws.active_token),
                    }
                )
                continue
            if not isinstance(req, dict):
                _write_json_line(
                    {
                        "ok": False,
                        "error_class": "protocol",
                        "message": "request must be a JSON object",
                    }
                )
                continue

            resp, should_quit = adapter.handle(req)
            _write_json_line(resp)
            if should_quit:
                return 0
    finally:
        adapter.ws.close()
    return 0


# ─── Self-test suite (stdlib in-process server, no external network) ───────────────────────────


def _server_recv_frame(conn: socket.socket, rx_buf: bytearray) -> tuple[bool, int, bytes] | None:
    """Decode one masked client frame (for self-test server)."""
    while True:
        if len(rx_buf) >= 2:
            b0 = rx_buf[0]
            b1 = rx_buf[1]
            fin = (b0 & 0x80) != 0
            opcode = b0 & 0x0F
            masked = (b1 & 0x80) != 0
            length = b1 & 0x7F
            offset = 2
            if length == 126:
                if len(rx_buf) < 4:
                    pass
                else:
                    length = struct.unpack("!H", rx_buf[2:4])[0]
                    offset = 4
            elif length == 127:
                if len(rx_buf) < 10:
                    pass
                else:
                    length = struct.unpack("!Q", rx_buf[2:10])[0]
                    offset = 10
            if (length < 126 or offset > 2) and len(rx_buf) >= offset + (4 if masked else 0) + length:
                mask_key = bytes(rx_buf[offset : offset + 4]) if masked else b""
                if masked:
                    offset += 4
                raw_payload = bytes(rx_buf[offset : offset + length])
                del rx_buf[: offset + length]
                if masked:
                    payload = bytes(raw_payload[i] ^ mask_key[i & 3] for i in range(length))
                else:
                    payload = raw_payload
                return fin, opcode, payload
        chunk = conn.recv(65536)
        if not chunk:
            return None
        rx_buf.extend(chunk)


def _server_send_frame(conn: socket.socket, opcode: int, payload: bytes, *, fin: bool = True) -> None:
    length = len(payload)
    header = bytearray()
    header.append((0x80 if fin else 0x00) | (opcode & 0x0F))
    if length < 126:
        header.append(length)
    elif length <= 0xFFFF:
        header.append(126)
        header.extend(struct.pack("!H", length))
    else:
        header.append(127)
        header.extend(struct.pack("!Q", length))
    conn.sendall(bytes(header) + payload)


def _server_handshake(conn: socket.socket, *, corrupt_accept: bool = False) -> tuple[str, bytearray] | None:
    rx_buf = bytearray()
    while b"\r\n\r\n" not in rx_buf:
        chunk = conn.recv(4096)
        if not chunk:
            return None
        rx_buf.extend(chunk)
    idx = rx_buf.find(b"\r\n\r\n")
    raw_headers = bytes(rx_buf[:idx]).decode("latin-1")
    del rx_buf[: idx + 4]
    lines = raw_headers.split("\r\n")
    path = lines[0].split(" ")[1]
    hdrs: dict[str, str] = {}
    for line in lines[1:]:
        if ":" in line:
            k, v = line.split(":", 1)
            hdrs[k.strip().lower()] = v.strip()
    key = hdrs.get("sec-websocket-key", "")
    accept = _ws_accept_value(key)
    if corrupt_accept:
        accept = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
    resp = (
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Accept: {accept}\r\n"
        "\r\n"
    ).encode("ascii")
    conn.sendall(resp)
    return path, rx_buf


def _run_self_test() -> int:
    checks = 0

    def check(cond: bool, msg: str) -> None:
        nonlocal checks
        if not cond:
            raise AssertionError(msg)
        checks += 1

    # S5: partial-frame byte retention across WsTimeout (no buffered bytes lost)
    unit_payload = b'{"type":1,"id":7,"result":"ok"}'
    unit_frame = _encode_ws_frame(OPCODE_TEXT, unit_payload, mask=False)

    class _PartialSocket:
        def __init__(self) -> None:
            self.calls = 0

        def settimeout(self, _timeout: float | None) -> None:
            return None

        def recv(self, _max_bytes: int) -> bytes:
            self.calls += 1
            if self.calls == 1:
                return unit_frame[:4]
            if self.calls == 2:
                raise TimeoutError("partial frame")
            return unit_frame[4:]

        def close(self) -> None:
            return None

    ws_unit = WsSession()
    ws_unit.sock = _PartialSocket()  # type: ignore[assignment]
    try:
        ws_unit._recv_frame(time.monotonic_ns() + 2_000_000_000)
        check(False, "partial frame should raise WsTimeout")
    except WsTimeout:
        check(bytes(ws_unit.rx_buf) == unit_frame[:4], "partial-frame bytes retained across WsTimeout")
    check(
        ws_unit._recv_frame(time.monotonic_ns() + 2_000_000_000) == (True, OPCODE_TEXT, unit_payload),
        "partial frame reassembled after WsTimeout",
    )

    # 1. Token redaction
    secret = "deadbeef_super_secret_token_999"
    check(secret not in redact(f"error on /ws?auth={secret}&session=s1", secret), "redact query auth")
    check("deadbeef" not in redact(f"bad token={secret}", secret), "redact token=")
    check("deadbeef" not in redact(f'{{"token":"{secret}"}}', secret), "redact json token")
    check("deadbeef" not in redact(f"X-Decky-Auth: {secret}", secret), "redact header")
    check("abc123" not in redact("failed GET /ws?auth=abc123&session=x"), "redact generic auth=")

    # 2. Masked frame encode/decode round-trip for boundary sizes (0, 125, 126, 127, 65535, 65536)
    for size in (0, 1, 125, 126, 127, 1024, 65535, 65536):
        payload = bytes((i * 31 + 7) & 0xFF for i in range(size))
        wire = _encode_ws_frame(OPCODE_BINARY, payload, mask=True)
        check((wire[1] & 0x80) != 0, f"client frame masked for size {size}")
        s_a, s_b = socket.socketpair()
        try:
            def _send_all(sock: socket.socket, data: bytes) -> None:
                sock.sendall(data)
            t = threading.Thread(target=_send_all, args=(s_a, wire), daemon=True)
            t.start()
            got = _server_recv_frame(s_b, bytearray())
            t.join(timeout=5)
            check(got is not None and got[2] == payload, f"frame round-trip size {size}")
        finally:
            s_a.close()
            s_b.close()

    # 3. Handshake bad-accept rejection
    srv_bad = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv_bad.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv_bad.bind(("127.0.0.1", 0))
    srv_bad.listen(4)
    bad_port = srv_bad.getsockname()[1]

    def bad_accept_worker() -> None:
        conn, _ = srv_bad.accept()
        try:
            _server_handshake(conn, corrupt_accept=True)
        finally:
            conn.close()

    t_bad = threading.Thread(target=bad_accept_worker, daemon=True)
    t_bad.start()
    adapter = Adapter()
    resp_bad, _ = adapter.handle(
        {"op": "open", "port": bad_port, "token": secret, "session": "bad", "timeout_ms": 2000}
    )
    t_bad.join(timeout=3)
    srv_bad.close()
    check(resp_bad["ok"] is False and resp_bad["error_class"] == "protocol", "bad accept rejected")
    check(secret not in json.dumps(resp_bad), "token redacted in bad accept error")

    # 4. Main self-test server covering HTTP GET, WS open, ping->pong, ignored frames,
    #    fragmentation, out-of-order pipeline with max_in_flight check, ERROR frame,
    #    malformed JSON, wrong id, timeout, ACK verification, quiet-period ping.
    acks_received: list[int] = []
    acks_lock = threading.Lock()
    quiet_pong_evt = threading.Event()
    max_observed_in_flight = 0
    in_flight_lock = threading.Lock()
    seen_server_token_ok = False
    server_done = threading.Event()

    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen(8)
    port = srv.getsockname()[1]

    def handle_ws_conn(conn: socket.socket, rx_buf: bytearray) -> None:
        nonlocal max_observed_in_flight
        conn.settimeout(10.0)
        pending_pipeline: list[tuple[int, str]] = []
        active_calls = 0

        def record_ack(call_id: int) -> None:
            with acks_lock:
                acks_received.append(call_id)

        def send_text(text: str) -> None:
            _server_send_frame(conn, OPCODE_TEXT, text.encode("utf-8"))

        while True:
            got = _server_recv_frame(conn, rx_buf)
            if got is None:
                return
            _, opcode, payload = got
            if opcode == OPCODE_CLOSE:
                _server_send_frame(conn, OPCODE_CLOSE, struct.pack("!H", 1000))
                return
            if opcode == OPCODE_PONG:
                if payload == b"quiet-ping":
                    quiet_pong_evt.set()
                continue
            if opcode == OPCODE_PING:
                _server_send_frame(conn, OPCODE_PONG, payload)
                continue
            if opcode != OPCODE_TEXT:
                continue
            msg = json.loads(payload.decode("utf-8"))
            mtype = msg.get("type")
            if mtype == WS_TYPE_ACK:
                record_ack(msg["id"])
                if active_calls > 0:
                    active_calls -= 1
                continue
            if mtype != WS_TYPE_CALL:
                continue

            cid = msg["id"]
            route = msg["route"]
            args = msg.get("args", [])

            if route == "utilities/ping":
                # Interleave server ping, EVENT, stale DISCARD, FULL_SYNC, binary, and a pong before replying!
                _server_send_frame(conn, OPCODE_PING, b"keepalive-1")
                pong_got = _server_recv_frame(conn, rx_buf)
                check(pong_got is not None and pong_got[1] == OPCODE_PONG and pong_got[2] == b"keepalive-1", "client pong matches ping")
                _server_send_frame(conn, OPCODE_PONG, b"stray-pong")
                _server_send_frame(conn, OPCODE_BINARY, b"\x00\x01\x02")
                send_text(json.dumps({"type": WS_TYPE_EVENT, "event": "noop", "args": []}))
                send_text(json.dumps({"type": WS_TYPE_DISCARD, "id": 999999}))  # stale unrelated discard must be ignored
                send_text(json.dumps({"type": WS_TYPE_FULL_SYNC, "messages": []}))
                # Send fragmented text reply.
                reply_bytes = json.dumps({"type": WS_TYPE_REPLY, "id": cid, "result": "pong"}).encode("utf-8")
                mid = len(reply_bytes) // 2
                _server_send_frame(conn, OPCODE_TEXT, reply_bytes[:mid], fin=False)
                _server_send_frame(conn, OPCODE_PING, b"mid-frag")
                pong2 = _server_recv_frame(conn, rx_buf)
                check(pong2 is not None and pong2[1] == OPCODE_PONG and pong2[2] == b"mid-frag", "mid-fragment ping->pong")
                _server_send_frame(conn, OPCODE_CONT, reply_bytes[mid:], fin=True)
            elif route == "test/error":
                send_text(json.dumps({"type": WS_TYPE_ERROR, "id": cid, "error": {"name": "Boom", "message": "failed"}}))
            elif route == "test/bad_json":
                send_text("{not valid json")
            elif route == "test/wrong_id":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid + 999, "result": "nope"}))
            elif route == "test/timeout":
                # Intentionally never reply.
                time.sleep(0.05)
            elif route == "test/discard_active":
                send_text(json.dumps({"type": WS_TYPE_DISCARD, "id": cid}))
            elif route == "test/pipe_discard_one":
                # discard first, reply others
                if args[0] == "drop":
                    send_text(json.dumps({"type": WS_TYPE_DISCARD, "id": cid}))
                else:
                    send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid, "result": args[0]}))
            elif route == "test/pipe_bad_json":
                send_text("{not valid json")
            elif route == "test/pipe_missing_result":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid}))
            elif route == "test/pipe_bad_id":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": True, "result": "x"}))
            elif route == "test/pipe_wrong_id":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid + 999, "result": "x"}))
            elif route == "test/missing_result":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid}))
            elif route == "test/bool_id":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": True, "result": "x"}))
            elif route == "test/missing_id":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "result": "x"}))
            elif route == "test/bad_type":
                send_text(json.dumps({"type": 99, "id": cid}))
            elif route == "test/oversized":
                # Declare a payload > 4 MiB without sending all bytes.
                hdr = bytearray([0x81, 127])
                hdr.extend(struct.pack("!Q", MAX_WS_MESSAGE_BYTES + 1))
                conn.sendall(bytes(hdr))
            elif route == "test/pipe_partial_timeout":
                if args[0] == "slow":
                    # Never reply so this single item times out while peers succeed.
                    pass
                else:
                    send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid, "result": args[0]}))
            elif route == "test/pipe":
                active_calls += 1
                with in_flight_lock:
                    if active_calls > max_observed_in_flight:
                        max_observed_in_flight = active_calls
                pending_pipeline.append((cid, args[0]))
                if len(pending_pipeline) == 3:
                    # Reply out of order (reverse).
                    for pcid, pval in reversed(pending_pipeline):
                        send_text(json.dumps({"type": WS_TYPE_REPLY, "id": pcid, "result": pval}))
                    pending_pipeline.clear()
            elif route == "test/trigger_quiet_ping":
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid, "result": "armed"}))
                # Send a ping shortly after reply while client is idle.
                def send_later() -> None:
                    time.sleep(0.08)
                    try:
                        _server_send_frame(conn, OPCODE_PING, b"quiet-ping")
                    except OSError:
                        pass
                threading.Thread(target=send_later, daemon=True).start()
            else:
                send_text(json.dumps({"type": WS_TYPE_REPLY, "id": cid, "result": args}))

    def server_loop() -> None:
        nonlocal seen_server_token_ok
        srv.settimeout(0.2)
        while not server_done.is_set():
            try:
                conn, _ = srv.accept()
            except TimeoutError:
                continue
            except OSError:
                break
            try:
                peek = conn.recv(4096, socket.MSG_PEEK)
                if peek.startswith(b"GET /healthz "):
                    conn.recv(4096)
                    body = b'{"status":"ok"}'
                    conn.sendall(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"
                        + f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode("ascii")
                        + body
                    )
                    conn.close()
                    continue
                if peek.startswith(b"GET /chunked "):
                    conn.recv(4096)
                    conn.sendall(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
                        b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"
                    )
                    conn.close()
                    continue
                if peek.startswith(b"GET /readyz "):
                    raw_req = conn.recv(4096).decode("latin-1")
                    if f"x-decky-auth: {secret}".lower() in raw_req.lower():
                        body = b'{"version":"0.1.7","build_id":"test","python_host_ready":true}'
                        conn.sendall(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"
                            + f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode("ascii")
                            + body
                        )
                    else:
                        conn.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    conn.close()
                    continue
                if peek.startswith(b"GET /ws?auth=badstatus"):
                    conn.recv(4096)
                    conn.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    conn.close()
                    continue
                hs = _server_handshake(conn)
                if hs is not None:
                    path, rx_buf = hs
                    if f"auth={secret}" in path:
                        seen_server_token_ok = True
                    threading.Thread(target=handle_ws_conn, args=(conn, rx_buf), daemon=True).start()
                else:
                    conn.close()
            except OSError:
                conn.close()

    t_srv = threading.Thread(target=server_loop, daemon=True)
    t_srv.start()

    try:
        # HTTP GET normal + chunked
        r_http, _ = adapter.handle({"op": "http_get", "port": port, "path": "/healthz", "timeout_ms": 2000})
        check(r_http["ok"] is True and r_http["status"] == 200 and r_http["body"] == '{"status":"ok"}', "http_get /healthz")
        r_chunk, _ = adapter.handle({"op": "http_get", "port": port, "path": "/chunked", "timeout_ms": 2000})
        check(r_chunk["ok"] is True and r_chunk["body"] == "hello world", "http_get chunked")
        r_rdy_403, _ = adapter.handle({"op": "http_get", "port": port, "path": "/readyz", "timeout_ms": 2000})
        check(r_rdy_403["ok"] is True and r_rdy_403["status"] == 403, "http_get /readyz without auth is 403")
        r_rdy_200, _ = adapter.handle(
            {
                "op": "http_get",
                "port": port,
                "path": "/readyz",
                "timeout_ms": 2000,
                "headers": {"X-Decky-Auth": secret},
            }
        )
        check(r_rdy_200["ok"] is True and r_rdy_200["status"] == 200, "http_get /readyz with auth header is 200")

        # Non-101 handshake rejected
        r_non101, _ = adapter.handle(
            {"op": "open", "port": port, "token": "badstatus", "session": "s", "timeout_ms": 2000}
        )
        check(r_non101["ok"] is False and r_non101["error_class"] == "protocol", "non-101 handshake rejected")

        # Open WS
        r_open, _ = adapter.handle(
            {"op": "open", "port": port, "token": secret, "session": "bench-selftest", "timeout_ms": 2000}
        )
        check(r_open["ok"] is True and r_open["elapsed_ns"] >= 0, "ws open")
        deadline_tok = time.monotonic() + 0.5
        while not seen_server_token_ok and time.monotonic() < deadline_tok:
            time.sleep(0.005)
        check(seen_server_token_ok, "auth token passed in ws query")

        # Call ping with interleaved server ping, EVENT, DISCARD, FULL_SYNC, binary, pong, fragmentation
        r_ping, _ = adapter.handle({"op": "call", "id": 10, "route": "utilities/ping", "args": [], "timeout_ms": 2000})
        check(r_ping["ok"] is True and r_ping["id"] == 10 and r_ping["value"] == "pong", "call ping ok")

        # ERROR frame
        r_err, _ = adapter.handle({"op": "call", "id": 11, "route": "test/error", "args": [], "timeout_ms": 2000})
        check(
            r_err["ok"] is False
            and r_err["id"] == 11
            and r_err["error_class"] == "error_frame"
            and r_err["error"] == {"name": "Boom", "message": "failed"},
            "error frame raw payload",
        )

        # Malformed JSON reply -> failure
        r_bad, _ = adapter.handle({"op": "call", "id": 12, "route": "test/bad_json", "args": [], "timeout_ms": 2000})
        check(r_bad["ok"] is False and r_bad["id"] == 12 and r_bad["error_class"] == "protocol", "malformed json fails")

        # Wrong id -> failure
        r_wid, _ = adapter.handle({"op": "call", "id": 13, "route": "test/wrong_id", "args": [], "timeout_ms": 2000})
        check(r_wid["ok"] is False and r_wid["id"] == 13 and r_wid["error_class"] == "protocol", "wrong id fails")

        # Timeout
        r_to, _ = adapter.handle({"op": "call", "id": 14, "route": "test/timeout", "args": [], "timeout_ms": 150})
        check(r_to["ok"] is False and r_to["id"] == 14 and r_to["error_class"] == "timeout", "call timeout")

        # Impossible message type -> failure
        r_btype, _ = adapter.handle({"op": "call", "id": 15, "route": "test/bad_type", "args": [], "timeout_ms": 2000})
        check(r_btype["ok"] is False and r_btype["id"] == 15 and r_btype["error_class"] == "protocol", "impossible message type fails")

        # S5: REPLY missing/bool id and missing result fail closed in call().
        for rid, route in ((16, "test/missing_result"), (17, "test/bool_id"), (18, "test/missing_id")):
            r_badreply, _ = adapter.handle({"op": "call", "id": rid, "route": route, "args": [], "timeout_ms": 400})
            check(
                r_badreply["ok"] is False
                and r_badreply["id"] == rid
                and r_badreply["error_class"] == "protocol",
                f"call fails closed on {route}",
            )

        # Per-request timeout in pipeline does not abort peers
        pt_reqs = [
            {"id": 50, "route": "test/pipe_partial_timeout", "args": ["slow"]},
            {"id": 51, "route": "test/pipe_partial_timeout", "args": ["fast"]},
        ]
        r_pt, _ = adapter.handle({"op": "pipeline", "requests": pt_reqs, "max_in_flight": 2, "timeout_ms": 150})
        check(
            r_pt["ok"] is True
            and r_pt["results"][0]["ok"] is False
            and r_pt["results"][0]["error_class"] == "timeout"
            and r_pt["results"][1]["ok"] is True
            and r_pt["results"][1]["value"] == "fast",
            "pipeline per-request timeout does not abort peer",
        )

        # Out-of-order pipeline with max_in_flight=3 (6 requests = 2 batches of 3)
        pipe_reqs = [{"id": 100 + i, "route": "test/pipe", "args": [f"v{i}"]} for i in range(6)]
        t_before_pipe = time.monotonic_ns()
        r_pipe, _ = adapter.handle({"op": "pipeline", "requests": pipe_reqs, "max_in_flight": 3, "timeout_ms": 2000})
        t_after_pipe = time.monotonic_ns()
        check(r_pipe["ok"] is True and len(r_pipe["results"]) == 6, "pipeline len 6")
        for i, item in enumerate(r_pipe["results"]):
            check(item["ok"] is True and item["id"] == 100 + i and item["value"] == f"v{i}", f"pipeline order {i}")
        check(max_observed_in_flight <= 3 and max_observed_in_flight > 0, "pipeline max_in_flight respected")
        check(isinstance(r_pipe.get("window_ns"), int) and r_pipe["window_ns"] > 0, "pipeline returns window_ns")
        check(
            r_pipe["window_ns"] <= t_after_pipe - t_before_pipe,
            "pipeline window_ns is socket-bounded (excludes JSONL/JSON batch overhead)",
        )

        # F5: active DISCARD fails the matching call / pipeline request; stale discards ignored.
        r_disc, _ = adapter.handle({"op": "call", "id": 300, "route": "test/discard_active", "args": [], "timeout_ms": 2000})
        check(r_disc["ok"] is False and r_disc["id"] == 300 and r_disc["error_class"] == "discard", "active DISCARD fails call")

        r_pdisc, _ = adapter.handle({
            "op": "pipeline",
            "requests": [
                {"id": 301, "route": "test/pipe_discard_one", "args": ["drop"]},
                {"id": 302, "route": "test/pipe_discard_one", "args": ["keep"]},
            ],
            "max_in_flight": 2,
            "timeout_ms": 2000,
        })
        check(
            r_pdisc["ok"] is True
            and r_pdisc["results"][0]["error_class"] == "discard"
            and r_pdisc["results"][1]["ok"] is True
            and isinstance(r_pdisc.get("window_ns"), int),
            "pipeline active DISCARD fails only matching request",
        )

        # S5/S7: stream-level protocol errors inside pipeline fail all remaining requests.
        for route in ("test/pipe_bad_json", "test/pipe_missing_result", "test/pipe_bad_id", "test/pipe_wrong_id"):
            r_err, _ = adapter.handle({
                "op": "pipeline",
                "requests": [
                    {"id": 310, "route": route, "args": []},
                    {"id": 311, "route": "test/pipe_discard_one", "args": ["keep"]},
                ],
                "max_in_flight": 2,
                "timeout_ms": 2000,
            })
            check(
                r_err["ok"] is True
                and r_err["results"][0]["error_class"] == "protocol"
                and r_err["results"][1]["error_class"] == "protocol",
                f"pipeline stops dispatch on protocol error ({route})",
            )

        # Quiet-period ping->pong
        r_arm, _ = adapter.handle({"op": "call", "id": 200, "route": "test/trigger_quiet_ping", "args": [], "timeout_ms": 2000})
        check(r_arm["ok"] is True and r_arm["value"] == "armed", "quiet ping armed")
        deadline_q = time.monotonic() + 1.5
        while not quiet_pong_evt.is_set() and time.monotonic() < deadline_q:
            adapter.ws.service_idle()
            time.sleep(0.01)
        check(quiet_pong_evt.is_set(), "quiet-period server ping answered with pong")

        # Wait briefly for final ACKs to reach server
        time.sleep(0.05)
        with acks_lock:
            # Terminal frames that are ACKed (stream-level protocol errors intentionally do not ACK).
            base_acks = [1, 2, 11, 12, 13, 14, 15, 16, 17, 18]
            check(all(a in acks_received for a in base_acks), f"missing ACKs in {acks_received}")
            check(len(acks_received) == len(set(acks_received)), f"duplicate ACKs: {acks_received}")

        # Pipeline whose only request times out still reports a bounded positive window.
        t_before_to = time.monotonic_ns()
        r_pto, _ = adapter.handle({
            "op": "pipeline",
            "requests": [{"id": 105, "route": "test/pipe_partial_timeout", "args": ["slow"]}],
            "max_in_flight": 1,
            "timeout_ms": 120,
        })
        t_after_to = time.monotonic_ns()
        check(
            r_pto["ok"] is True
            and r_pto["results"][0]["error_class"] == "timeout"
            and isinstance(r_pto.get("window_ns"), int)
            and 0 < r_pto["window_ns"] <= t_after_to - t_before_to,
            "pipeline timeout window_ns is positive and bounded",
        )

        # Oversized server frame (> 4 MiB) rejected
        r_big, _ = adapter.handle({"op": "call", "id": 201, "route": "test/oversized", "args": [], "timeout_ms": 2000})
        check(r_big["ok"] is False and r_big["error_class"] == "protocol", "oversized frame rejected")

        # Unknown op
        r_unk, _ = adapter.handle({"op": "bogus"})
        check(r_unk["ok"] is False and r_unk["error_class"] == "protocol", "unknown op error")

        # Close is idempotent
        r_c1, _ = adapter.handle({"op": "close"})
        r_c2, _ = adapter.handle({"op": "close"})
        check(r_c1["ok"] is True and r_c2["ok"] is True, "close idempotent")
    finally:
        adapter.ws.close()
        server_done.set()
        srv.close()
        t_srv.join(timeout=3)

    print(f"transport self-test: ok ({checks} checks)")
    return 0


def main() -> int:
    """CLI entry point: run `--self-test` or serve the stdin/stdout JSONL adapter protocol."""
    if len(sys.argv) == 2 and sys.argv[1] == "--self-test":
        return _run_self_test()
    if len(sys.argv) > 1:
        sys.stderr.write("usage: transport.py [--self-test]\n")
        return 2
    return _serve_stdio()


if __name__ == "__main__":
    raise SystemExit(main())
