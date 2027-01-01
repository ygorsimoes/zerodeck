# 0025 — Kept-custom codecs and low-level OS boundaries

## Context

The Blood `0.0.28` native-first audit (area F, `EXT-01`..`EXT-44`) evaluated every custom codec,
parser, and native boundary against Blood's `std` library and `pkg/*` catalog. Several components
were migrated directly (`pkg/tar`, `pkg/semver`, `pkg/toml`, `pkg/md`, `pkg/binfmt`, `pkg/http` in
`bench`, `std.cli`, and `packages/platform/hash` consolidation). The remaining items listed below
could **not** be replaced cleanly on Blood `0.0.28` without violating ZeroDeck's purity,
capability, security, or streaming invariants.

This ADR records each kept-custom boundary, the exact Blood `0.0.28` gap that keeps it custom, and
the condition under which it should be revisited.

## Decision

Keep the following custom implementations and narrow OS boundaries on Blood `0.0.28`:

| ID | Component (line count at the 2026-12-31 snapshot; non-normative) | Blood `0.0.28` alternative | Why it stays custom | Revisit condition |
|---|---|---|---|---|
| `EXT-40` | `packages/terminal/` (4,599 lines across `*.blood`) | `pkg/terminal`, `pkg/tui`, `pkg/ansi` | `packages/terminal` must stay pure (`caps: []`, zero runtime `deps`). `pkg/terminal` and `pkg/tui` require `[Env, ffi]` capabilities, which would break the UI-leaf purity boundary. (`pkg/ansi` is locked transitively for `pkg/md` in `apps/release`; it is **not** imported by `packages/terminal`, where commit `f28c76d` instead reused the canvas buffer and encoded UTF-8 cells directly.) | A pure `caps: []` slice of `pkg/ansi` measurably removes non-trivial parsing/scanning code without pulling caps or duplicating invariants. |
| `EXT-42` | `packages/runtime/ws_session/frame.blood` (609 lines) | `pkg/http` `ws_encode_frame` / `ws_decode_frame` | `ws_session` must stay pure (`caps: []`, depending only on `contracts`) with no `pkg/http` dependency (which pulls `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]`). The `pkg/http` WebSocket helpers are also non-streaming relative to `frame.blood`'s incremental header-bounded decoder. | Blood splits a pure, streaming RFC 6455 codec out of `pkg/http` (zero caps, incremental partial-frame decode with bounded pre-allocation). |
| `EXT-41` | `apps/policy/graph_parse.blood` (1,109 lines) + `apps/policy/lock_parse.blood` (582 lines) | Compiler manifest/lock API or `blood map --json` | Blood `0.0.28` does not expose a library API for parsing `package.blood`, `workspace.blood`, or `package.lock`. `apps/policy` already shells out to `blood map` as an extra check, but `graph_parse.blood`/`lock_parse.blood` still parse fields that policy enforces independently (caps, `source:`, `ffi.symbols`, `via` grants, and pinned lock metadata). | Blood ships a stable machine-readable manifest/lock parser API (or `blood map --json` covering every field `zerodeck-policy` validates, including negative/synthetic unit fixtures). |
| `EXT-44` | `packages/platform/archives/zip_reader.blood` (415 lines) | `pkg/zip` (`Archive.from_bytes`) | `pkg/zip` in Blood `0.0.28` is whole-buffer only. [ADR 0006](0006-streaming-plugin-archives.md) requires streaming `pread`-based extraction from an open descriptor to avoid 128 MiB+ memory spikes during plugin installs (it already reuses `std.compress.gzip`/`deflate` and `std.hash.crc32_from`). | `pkg/zip` supports streaming descriptor-based (`pread`) central-directory parsing and incremental entry decompression with CRC/size verification. |
| `EXT-27` | `packages/platform/processes/spawn.c` (483 lines) | `std.sys.Process` | `std.sys.Process` spawns via `posix_spawn` and cannot express ZeroDeck's worker isolation contract: new process group, dropping to target `uid`/`gid` with explicit supplementary `setgroups`, `PR_SET_PDEATHSIG` armed *after* credential drop, `getppid` race check, single inherited `socketpair()` FD, and a `CLOEXEC` error pipe before `execve`. | `std.sys.Process` exposes an async-signal-safe equivalent covering credential drop, `setgroups`, `PR_SET_PDEATHSIG`, parent-PID check, and single inherited FD. |
| `EXT-28` | `packages/platform/storage/safe_open.c` (107 lines) | `std.os.openat` + `std.sys.Fs` | While `std.os.openat` exists in `0.0.26+`, `std.sys.Fs` does not expose `statvfs` or `umask`, and `safe_open.c` centralizes the `O_NOFOLLOW \| O_DIRECTORY` component walk (`SafePath.open`) so a writable parent cannot swap a symlink between validation and use. | `std.sys.Fs` wraps `openat`, `statvfs`, and `umask` directly, or `safe_open.c` is shrunk to only the calls `std.sys.Fs` still lacks. |
| `EXT-29` | `packages/platform/notify/notify.blood` (123 lines of raw libc externs) | `std.sys.Unix` | `std.sys.Unix` supports stream sockets (`listen`/`connect`/`accept`/`pair`), not `AF_UNIX` `SOCK_DGRAM` `sendto` (including Linux abstract `@name` addresses) needed for systemd `sd_notify(3)` under `Type=notify`. | `std.os` / `std.sys.Unix` adds `AF_UNIX` `SOCK_DGRAM` send/bind support with `SOCK_CLOEXEC` and abstract-socket handling. |

## Related boundaries

- TLS (`tls_native.c`, `EXT-24`) and Ed25519 (`sodium_ed25519.c`, `EXT-25`) are covered in
  [ADR 0023](0023-tls-and-crypto-boundary.md).
- Async DNS (`dns_native.c`, `EXT-26`) is covered in [ADR 0024](0024-native-dns-resolver.md).
- Streaming plugin archive installs are covered in [ADR 0006](0006-streaming-plugin-archives.md).
- The full `std`/`pkg` catalog matrix and language-construct snapshot live in
  [Blood catalog and language survey](../blood-catalog.md).

## Consequences

- `packages/terminal` and `packages/runtime/ws_session` keep `caps: []` and minimal dependency
  surfaces.
- `zerodeck-policy` keeps independent, fail-closed manifest and lock parsing alongside its
  `blood map` cross-check.
- `archives/zip_reader.blood` preserves bounded memory usage during plugin installs (ADR 0006).
- The five allowed C shims in `apps/policy/graph.blood` remain `spawn.c`, `safe_open.c`,
  `tls_native.c`, `dns_native.c`, and `sodium_ed25519.c`; `notify.blood` continues to bind raw
  libc symbols behind its private `NotifySys` extern service (no `.c` shim).
- Line counts above are a dated snapshot at `e8506a0` (2026-12-31), not current line counts; they
  have drifted since (for example `safe_open.c` is now 53 lines) and are not enforced by CI.

## Status

Accepted. Records audit decisions `EXT-27`, `EXT-28`, `EXT-29`, `EXT-40`, `EXT-41`, `EXT-42`, and
`EXT-44`.
