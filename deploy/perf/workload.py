#!/usr/bin/env python3
"""Measure a controlled runtime workload: one Python worker, repeated RPC calls.

Run through `just perf-workload` (release build, native host). It reports RPC latency percentiles,
idle/peak RSS and file-descriptor counts, so a regression has a comparable record. It is not a
Steam Deck benchmark and is never a required CI gate.
"""

from __future__ import annotations

import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

FIXTURE = "deploy/update/tests/fixtures/ci-echo"
CALLS = int(os.environ.get("ZERODECK_PERF_CALLS", "200"))
PORT = int(os.environ.get("ZERODECK_PERF_PORT", "1340"))


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    index = max(0, min(len(ordered) - 1, round(fraction * (len(ordered) - 1))))
    return ordered[index]


def request(url: str, token: str, payload: dict | None = None) -> tuple[int, bytes]:
    data = None if payload is None else json.dumps(payload).encode()
    req = urllib.request.Request(url, data=data)
    if token:
        req.add_header("X-Decky-Auth", token)
    if data is not None:
        req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req, timeout=30) as response:
        return response.status, response.read()


def wait_healthy(base: str) -> None:
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            if request(f"{base}/healthz", "")[0] == 200:
                return
        except OSError:
            pass
        time.sleep(0.02)
    raise SystemExit("daemon did not become healthy")


def rss_kib(pid: int) -> int:
    if os.path.exists(f"/proc/{pid}/status"):
        for line in open(f"/proc/{pid}/status", encoding="utf-8"):
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    output = subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True)
    return int(output.strip())


def fd_count(pid: int) -> int:
    if os.path.isdir(f"/proc/{pid}/fd"):
        return len(os.listdir(f"/proc/{pid}/fd"))
    output = subprocess.check_output(["lsof", "-p", str(pid)], text=True)
    return max(0, len(output.splitlines()) - 1)


def main() -> int:
    binary = sys.argv[1] if len(sys.argv) > 1 else "target/release/zerodeckd"
    if not os.access(binary, os.X_OK):
        raise SystemExit(f"release binary not found: {binary}")
    home = tempfile.mkdtemp(prefix="zerodeck-perf-workload.")
    try:
        plugins = os.path.join(home, "homebrew", "plugins")
        os.makedirs(plugins)
        shutil.copytree(FIXTURE, os.path.join(plugins, "ci-echo"))
        os.makedirs(os.path.join(home, "home"), exist_ok=True)
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": os.path.join(home, "home"),
            "DECKY_USER_HOME": os.path.join(home, "home"),
            "UNPRIVILEGED_PATH": os.path.join(home, "homebrew"),
            "PRIVILEGED_PATH": os.path.join(home, "homebrew"),
            "ZERODECK_DISABLE_CEF": "1",
            "RUST_LOG": "error",
            # The release binary does not fall back to the source tree or the working directory.
            "PYTHONPATH": os.path.join(os.getcwd(), "hosts", "python"),
        }
        process = subprocess.Popen(
            [binary, "--host", "127.0.0.1", "--port", str(PORT)],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        base = f"http://127.0.0.1:{PORT}"
        try:
            wait_healthy(base)
            time.sleep(0.5)
            token = request(f"{base}/auth/token", "")[1].decode()
            payload = {
                "plugin_name": "CI Echo",
                "method_name": "echo",
                "args": ["workload"],
            }
            deadline = time.monotonic() + 30
            while True:
                try:
                    body = json.loads(
                        request(f"{base}/methods/call_plugin_method", token, payload)[1]
                    )
                except urllib.error.HTTPError as error:
                    body = {"status": error.code, "success": False}
                if body.get("success"):
                    break
                if time.monotonic() > deadline:
                    raise SystemExit(f"worker never answered: {body}")
                time.sleep(0.05)

            idle_rss = rss_kib(process.pid)
            idle_fds = fd_count(process.pid)
            samples: list[float] = []
            for _ in range(CALLS):
                started = time.perf_counter()
                request(f"{base}/methods/call_plugin_method", token, payload)
                samples.append((time.perf_counter() - started) * 1000)
            peak_rss = rss_kib(process.pid)
            peak_fds = fd_count(process.pid)
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
    finally:
        shutil.rmtree(home, ignore_errors=True)

    print("ZeroDeck runtime workload (release build, one Python worker)")
    print(f"  RPC latency p50        : {statistics.median(samples):.1f} ms")
    print(f"  RPC latency p95        : {percentile(samples, 0.95):.1f} ms")
    print(f"  RPC latency p99        : {percentile(samples, 0.99):.1f} ms")
    print(f"  RSS idle -> busy       : {idle_rss} -> {peak_rss} KiB")
    print(f"  file descriptors       : {idle_fds} -> {peak_fds}")
    print(f"  calls                  : {len(samples)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
