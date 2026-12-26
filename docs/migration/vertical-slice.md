# ZeroDeck Blood — Daemon vertical slice

Date: 2026-12-24  
Branch: `refactor/zerodeck-blood` (PR #127)

## What runs

`apps/daemon` (`zerodeckd`) is now a working vertical slice composed from the existing Blood
packages:

- **Composition (`main.blood`, `config.blood`)**: `127.0.0.1` by default, `--host` / `--port`
  overrides (port `0` binds an ephemeral port and logs the bound port), `UNPRIVILEGED_PATH`,
  `PRIVILEGED_PATH`, `DECKY_USER_HOME`, `ZERODECK_SAFE_MODE`, `INVOCATION_ID`,
  `--check-config` / `--healthcheck` / `--safe-mode`. A 256-bit `X-Decky-Auth` token is generated
  from `std.sys.Random`. The daemon sends `READY=1` via `sd_notify` after binding and `STOPPING=1`
  when draining begins.
- **HTTP through `gateway_http`**: `GET /healthz`, `GET /readyz`, `GET /auth/token`,
  `GET /plugins/{name}/{*path}` (through `storage.SafePath` + `FsPluginAssetLoader`), and
  `GET /ws` with `?auth=` or `X-Decky-Auth`, RFC 6455 upgrade, and optional `?session=`.
- **WebSocket loop + replay**: `ws_loop` drives upgraded connections from `WsDetachQueue`;
  `replay.ReplayCache` provides admission/dedup/ACK. Live routes are `utilities/ping`,
  `zerodeck/health`, `loader/get_plugins`, and `loader/call_plugin_method`. Known-but-unimplemented
  routes return wire error `type: -1` / `BackendError`; unknown routes return
  `RouteNotFoundError`. IDs admitted without an execution permit wait in `CallCoordinator`
  FIFO and survive a disconnect; `FULL_SYNC` joins the in-flight record, ACK evicts the
  completed entry, and a second `FULL_SYNC` after ACK fails with `IndeterminateCallOutcome`.
- **Real Python worker**: `processes.spawn_c` starts `python3 -m zerodeck_py_host` with the
  inherited `--fd` socketpair, performs the `type: 3` startup probe, forwards
  `loader/call_plugin_method` to the `ci-echo` fixture plugin, returns its reply, and reaps
  the child on shutdown (parent-death signal is armed by the shim).
- **Shutdown**: `SIGTERM`/`SIGINT` starts draining within the 12 s budget, stops admitting new
  work, closes the HTTP reactor and WS loop, stops workers, and exits `0`.

## What does not run yet

- The other 21 WS routes (they fail closed with the wire `BackendError` error) — including
  plugin install/uninstall/update, settings, filepicker, logs, QAM administration, and host
  lifecycle operations.
- Full HTTP route parity (18 routes): `/fetch`, `/methods`, streaming/SSE, and the full CORS/CSRF
  matrix beyond `/healthz`, `/readyz`, `/auth/token`, `/plugins/*`, and `/ws`.
- CEF/CDP runtime, frontend injection, and the full plugin lifecycle; only the repository's
  `ci-echo` fixture is exercised through the unchanged `hosts/python` host.
- TLS/`pkg/tls` and native outbound networking; trust, admin, generation, backup/recovery, and
  installer flows remain outside this slice.

## Verification

Command (the pinned dev image has no pre-seeded Blood package cache or git, so the host's
already-fetched package cache from `tools/blood/README.md` is mounted read-only at
`/root/.cache/blood`):

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace \
  -v /root/.cache/blood:/root/.cache/blood -w /workspace \
  zerodeck-blood-dev:0.0.22 sh -lc \
  'export PATH=/opt/blood/bin:$PATH; blood check && blood test --engine native && ./tools/check-graph.sh'
```

Real output at that snapshot (2026-12-24):

```text
ok: check
ok listed=0 picked=275 executed=275 passed=275 failed=0 skipped=0 refused=0
check-graph: ok (26 pacotes)
```

> Later merges grew the workspace to 394 listed tests across 42 test files and 37 Blood
> manifests (7 apps, 29 packages, 1 tool); `check-graph.sh` now fails on three `std.crypto`
> references outside the `trust_crypto` adapter. See `docs/migration/ci-status.md` and
> `docs/migration/layout.md`.

`apps/daemon` alone runs 9 tests (5 unit + 4 real end-to-end tests in
`apps/daemon/vertical_slice_tests.blood`):

```text
ok listed=0 picked=9 executed=9 passed=9 failed=0 skipped=0 refused=0
```

The end-to-end tests cover real loopback HTTP, WS auth/handshake, `utilities/ping`,
`zerodeck/health`, `loader/get_plugins`, `loader/call_plugin_method` → real `ci-echo` worker,
the ID 41 disconnect/FULL_SYNC/ACK/indeterminate march (including an admitted mutation waiting
without a permit), and a real `kill -TERM` shutdown with the worker stopped.

Measured with the built `daemon.main` binary and the `ci-echo` worker (`--port 0`):

| Measurement | Value |
| --- | ---: |
| Start (spawn to "listening on" with worker ready) | ~105 ms |
| SIGTERM shutdown (signal to exit 0) | ~65 ms |
| Worker alive after shutdown | no |
