"""Newline-delimited JSON transport between the plugin host/daemon and a plugin worker.

Messages are single JSON lines over an inherited socket FD or Unix socket path. Outbound writes
are serialized under one lock, and inbound dispatch is bounded by `max_in_flight` so a slow
plugin applies backpressure instead of growing tasks without limit.
"""

from __future__ import annotations

import asyncio
import json
import logging
import socket
from collections.abc import Awaitable, Callable
from contextlib import suppress
from typing import Any

IPC_READER_LIMIT = 4 * 1024 * 1024  # 4 MiB line buffer for large plugin IPC payloads
DEFAULT_MAX_IN_FLIGHT = 32

_LOGGER = logging.getLogger(__name__)


class JsonLineTransport:
    """Newline-delimited JSON transport over an inherited FD or Unix socket path."""

    def __init__(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
        *,
        max_in_flight: int = DEFAULT_MAX_IN_FLIGHT,
    ) -> None:
        if max_in_flight < 1:
            raise ValueError("max_in_flight must be at least 1")
        self._reader = reader
        self._writer = writer
        self._write_lock = asyncio.Lock()
        self._max_in_flight = max_in_flight

    @classmethod
    async def from_fd(
        cls,
        fd: int,
        *,
        max_in_flight: int = DEFAULT_MAX_IN_FLIGHT,
    ) -> JsonLineTransport:
        """Takes ownership of an inherited socket FD; closing the transport closes it."""
        # `socket.fromfd` would dup() the descriptor and leak the inherited original.
        sock = socket.socket(fileno=fd)
        sock.setblocking(False)
        reader, writer = await asyncio.open_connection(sock=sock, limit=IPC_READER_LIMIT)
        return cls(reader, writer, max_in_flight=max_in_flight)

    @classmethod
    async def from_socket_path(
        cls,
        socket_path: str,
        *,
        max_in_flight: int = DEFAULT_MAX_IN_FLIGHT,
    ) -> JsonLineTransport:
        """Connects to an existing Unix domain socket path and takes ownership of the connection."""
        reader, writer = await asyncio.open_unix_connection(
            socket_path,
            limit=IPC_READER_LIMIT,
        )
        return cls(reader, writer, max_in_flight=max_in_flight)

    async def send_json(self, payload: dict[str, Any]) -> None:
        """Sends one JSON line, rejecting non-finite numbers before taking the write lock.

        Event payloads with NaN/Infinity raise ValueError to `decky.emit`, which fails the plugin
        call that emitted them with a normal error response carrying its original id instead of
        emitting a line the host would silently drop.
        """
        line = json.dumps(payload, ensure_ascii=False, allow_nan=False) + "\n"
        async with self._write_lock:
            self._writer.write(line.encode("utf-8"))
            await self._writer.drain()

    async def serve(self, on_message: Callable[[str], Awaitable[str | None]]) -> None:
        """Reads lines until EOF, dispatching concurrently up to `max_in_flight` calls.

        A slot is reserved before reading the next line, so a slow handler applies
        backpressure to the socket instead of accumulating unbounded tasks.
        """
        in_flight: set[asyncio.Task[None]] = set()
        slots = asyncio.Semaphore(self._max_in_flight)

        async def dispatch(line: str) -> None:
            reply = await on_message(line)
            if reply is not None:
                if not reply.endswith("\n"):
                    reply += "\n"
                async with self._write_lock:
                    self._writer.write(reply.encode("utf-8"))
                    await self._writer.drain()

        def release_slot(task: asyncio.Task[None]) -> None:
            in_flight.discard(task)
            slots.release()
            if task.cancelled():
                return
            exc = task.exception()
            if exc is not None:
                # Never leave a dispatch failure on an unobserved task.
                _LOGGER.error(
                    "IPC dispatch failed: %s",
                    exc,
                    exc_info=(type(exc), exc, exc.__traceback__),
                )

        try:
            while True:
                await slots.acquire()
                try:
                    raw = await self._reader.readline()
                except BaseException:
                    slots.release()
                    raise
                if not raw:
                    slots.release()
                    break
                line = raw.decode("utf-8").strip()
                if not line:
                    slots.release()
                    continue
                task = asyncio.create_task(dispatch(line))
                in_flight.add(task)
                task.add_done_callback(release_slot)
            if in_flight:
                # EOF: wait for every accepted line to finish before returning.
                await asyncio.gather(*in_flight, return_exceptions=True)
        finally:
            pending = tuple(in_flight)
            for task in pending:
                task.cancel()
            if pending:
                with suppress(asyncio.CancelledError):
                    await asyncio.gather(*pending, return_exceptions=True)

    async def close(self) -> None:
        """Closes the writer and waits for the socket shutdown, ignoring already-closed errors."""
        self._writer.close()
        with suppress(OSError):
            await self._writer.wait_closed()
