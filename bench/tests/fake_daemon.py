#!/usr/bin/env python3
"""Tiny loopback listener used by lifecycle tests instead of the real daemon.

It mirrors the one observable contract the lifecycle needs: printing
`zerodeckd listening on http://<host>:<port>` after binding a real LISTEN socket.
Modes: graceful (default), ignore-term, orphan-leader, exit-early, no-listen.
EXT-10 note: the Blood port is blocked because `bench` exposes only one package entry (`bench.main`);
a standalone Blood test daemon binary would require a second workspace package or entry, changing the
44-package policy graph and lock surface (tracked in B11b; kept as the documented Python blocker).
"""

from __future__ import annotations

import signal
import socket
import subprocess
import sys
import time


def arg_value(name: str, default: str) -> str:
    for index, value in enumerate(sys.argv):
        if value == name and index + 1 < len(sys.argv):
            return sys.argv[index + 1]
    return default


def main() -> int:
    mode = arg_value("--mode", "graceful")
    host = arg_value("--host", "127.0.0.1")
    raw_port = arg_value("--port", "0")
    try:
        port = int(raw_port)
    except ValueError:
        port = 0

    if mode == "exit-early":
        print("fake-daemon exiting early", flush=True)
        return 3
    if mode == "no-listen":
        print("fake-daemon no listening line", flush=True)
        time.sleep(600)
        return 0

    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind((host, port))
    listener.listen(8)
    bound_port = listener.getsockname()[1]

    def stop(_signum: int, _frame: object) -> None:
        if mode == "ignore-term":
            return
        try:
            listener.close()
        except OSError:
            pass
        print("zerodeckd stopped", flush=True)
        # `orphan-leader` exits cleanly on SIGTERM and deliberately leaves its child alive in
        # the same process group so stop_target must enumerate/kill the group after the leader
        # has already been reaped (F9).
        raise SystemExit(0)

    signal.signal(signal.SIGTERM, stop)
    child = None
    if mode in ("ignore-term", "orphan-leader"):
        # Inherit our process group so orphan cleanup must enumerate /proc after leader exit.
        child = subprocess.Popen(
            [sys.executable, "-c", "import time; time.sleep(600)"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        print(f"fake-daemon child pid={child.pid}", flush=True)

    print(f"zerodeckd listening on http://{host}:{bound_port}", flush=True)
    try:
        while True:
            time.sleep(1)
    finally:
        if child is not None:
            child.poll()


if __name__ == "__main__":
    raise SystemExit(main())
