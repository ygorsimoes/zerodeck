from __future__ import annotations

import ast
import asyncio
import json
import re
import unittest
from pathlib import Path
from typing import cast

from zerodeck_py_host import ipc
from zerodeck_py_host.ipc import JsonLineTransport


class _FakeReader:
    """Returns queued lines then EOF, counting how many reads the transport performs."""

    def __init__(self, lines: list[str]) -> None:
        self._pending = [line.encode("utf-8") + b"\n" for line in lines]
        self.reads = 0

    async def readline(self) -> bytes:
        self.reads += 1
        if self._pending:
            return self._pending.pop(0)
        return b""


class _FakeWriter:
    def __init__(self) -> None:
        self.writes: list[bytes] = []
        self.closed = False

    def write(self, data: bytes) -> None:
        self.writes.append(data)

    async def drain(self) -> None:
        return None

    def close(self) -> None:
        self.closed = True

    async def wait_closed(self) -> None:
        return None


def _transport(
    reader: _FakeReader,
    writer: _FakeWriter,
    *,
    max_in_flight: int = 32,
) -> JsonLineTransport:
    return JsonLineTransport(
        cast(asyncio.StreamReader, reader),
        cast(asyncio.StreamWriter, writer),
        max_in_flight=max_in_flight,
    )


class JsonLineTransportConcurrencyTests(unittest.IsolatedAsyncioTestCase):
    async def test_dispatch_concurrency_never_exceeds_max_in_flight(self) -> None:
        reader = _FakeReader([json.dumps({"id": index}) for index in range(6)])
        writer = _FakeWriter()
        transport = _transport(reader, writer, max_in_flight=2)

        release = asyncio.Event()
        all_started = asyncio.Event()
        active = 0
        peak = 0
        started = 0

        async def on_message(_line: str) -> str | None:
            nonlocal active, peak, started
            active += 1
            started += 1
            peak = max(peak, active)
            if started == 2:
                all_started.set()
            try:
                await release.wait()
            finally:
                active -= 1
            return None

        serve_task = asyncio.create_task(transport.serve(on_message))
        await asyncio.wait_for(all_started.wait(), timeout=1)
        for _ in range(5):
            await asyncio.sleep(0)
        self.assertEqual(peak, 2)
        self.assertEqual(started, 2)
        self.assertEqual(reader.reads, 2)

        release.set()
        await asyncio.wait_for(serve_task, timeout=1)
        self.assertEqual(peak, 2)
        self.assertEqual(started, 6)

    async def test_blocked_dispatch_stops_the_reader_at_the_cap(self) -> None:
        reader = _FakeReader([json.dumps({"id": index}) for index in range(4)])
        writer = _FakeWriter()
        transport = _transport(reader, writer, max_in_flight=1)

        release = asyncio.Event()
        started = asyncio.Event()

        async def on_message(line: str) -> str | None:
            started.set()
            await release.wait()
            return line

        serve_task = asyncio.create_task(transport.serve(on_message))
        await asyncio.wait_for(started.wait(), timeout=1)
        for _ in range(5):
            await asyncio.sleep(0)
        self.assertEqual(reader.reads, 1)

        release.set()
        await asyncio.wait_for(serve_task, timeout=1)
        # Four dispatched lines plus the final EOF read.
        self.assertEqual(reader.reads, 5)

    async def test_eof_waits_for_in_flight_dispatch(self) -> None:
        reader = _FakeReader([json.dumps({"id": "slow"})])
        writer = _FakeWriter()
        transport = _transport(reader, writer, max_in_flight=4)

        started = asyncio.Event()
        release = asyncio.Event()

        async def on_message(_line: str) -> str | None:
            started.set()
            await release.wait()
            return json.dumps({"id": "slow"})

        serve_task = asyncio.create_task(transport.serve(on_message))
        await asyncio.wait_for(started.wait(), timeout=1)
        for _ in range(5):
            await asyncio.sleep(0)
        self.assertFalse(serve_task.done())

        release.set()
        await asyncio.wait_for(serve_task, timeout=1)
        self.assertEqual(writer.writes, [b'{"id": "slow"}\n'])

    async def test_send_json_rejects_non_finite_values_without_writing(self) -> None:
        payloads = [
            {"type": 2, "event": "tick", "args": [float("nan")]},
            {"type": 2, "event": "tick", "args": [float("inf")]},
            {"type": 2, "event": "tick", "args": [float("-inf")]},
            {"type": 2, "event": "nested", "args": [{"values": [1, float("nan")]}]},
        ]
        for payload in payloads:
            with self.subTest(payload=payload):
                writer = _FakeWriter()
                transport = _transport(_FakeReader([]), writer)
                with self.assertRaises(ValueError):
                    await transport.send_json(payload)
                self.assertEqual(writer.writes, [])

    async def test_dispatch_failure_is_logged_and_reader_keeps_reading(self) -> None:
        reader = _FakeReader(["boom", "ok"])
        writer = _FakeWriter()
        transport = _transport(reader, writer, max_in_flight=1)

        async def on_message(line: str) -> str | None:
            if line == "boom":
                raise RuntimeError("dispatch boom")
            return json.dumps({"line": line})

        with self.assertLogs("zerodeck_py_host.ipc", level="ERROR") as logs:
            await asyncio.wait_for(transport.serve(on_message), timeout=1)

        self.assertTrue(any("IPC dispatch failed" in line for line in logs.output))
        self.assertEqual(writer.writes, [b'{"line": "ok"}\n'])


class JsonLineTransportConfigTests(unittest.TestCase):
    def test_max_in_flight_must_be_positive(self) -> None:
        for value in (0, -1):
            with self.subTest(value=value), self.assertRaises(ValueError):
                _transport(_FakeReader([]), _FakeWriter(), max_in_flight=value)


_BLOOD_U64_CONST_RE = re.compile(
    r"^[ \t]*(?:pub[ \t]+)?const[ \t]+([A-Z0-9_]+)[ \t]*:[ \t]*u64[ \t]*=[ \t]*(.+?)[ \t]*$",
    re.MULTILINE,
)


def _eval_u64_expr(expr: str) -> int:
    cleaned = expr.split("//", 1)[0].strip().replace("_", "")
    cleaned = re.sub(r"(?<=\d)(?:u64|u32|u16|u8|i64|i32|i16|i8)\b", "", cleaned)
    node = ast.parse(cleaned, mode="eval").body

    def walk(n: ast.expr) -> int:
        if isinstance(n, ast.Constant) and isinstance(n.value, int):
            return n.value
        if isinstance(n, ast.UnaryOp) and isinstance(n.op, ast.USub):
            return -walk(n.operand)
        if isinstance(n, ast.BinOp):
            left = walk(n.left)
            right = walk(n.right)
            if isinstance(n.op, ast.Add):
                return left + right
            if isinstance(n.op, ast.Sub):
                return left - right
            if isinstance(n.op, ast.Mult):
                return left * right
            if isinstance(n.op, (ast.Div, ast.FloorDiv)) and left % right == 0:
                return left // right
        raise ValueError(f"unsupported Blood u64 expression: {expr!r}")

    return walk(node)


def _read_blood_u64_constants(path: Path) -> dict[str, int]:
    constants: dict[str, int] = {}
    text = path.read_text(encoding="utf-8")
    for name, expr in _BLOOD_U64_CONST_RE.findall(text):
        constants[name] = _eval_u64_expr(expr)
    return constants


def _find_limits_blood() -> Path | None:
    for parent in Path(__file__).resolve().parents:
        candidate = parent / "packages" / "contracts" / "limits.blood"
        if candidate.is_file():
            return candidate
    return None


class LimitsParityTests(unittest.TestCase):
    def test_ipc_limits_match_blood_contract(self) -> None:
        limits_path = _find_limits_blood()
        if limits_path is None:
            self.skipTest("packages/contracts/limits.blood is outside this isolated test mount")
        constants = _read_blood_u64_constants(limits_path)
        self.assertEqual(constants["WORKER_MAX_IPC_LINE_BYTES"], ipc.IPC_READER_LIMIT)
        self.assertEqual(constants["WORKER_MAX_IN_FLIGHT"], ipc.DEFAULT_MAX_IN_FLIGHT)


if __name__ == "__main__":
    unittest.main()
