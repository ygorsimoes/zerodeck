# 0023 — The ZeroDeck runtime migrates to Blood in a single pull request

## Context

ZeroDeck is 169 Rust files, 97,213 lines, across eleven crates and one fuzz crate. The Rust
workspace is the product: `zerodeckd`, `zerodeck`, `zerodeckctl`, `zerodeck-install`,
`zerodeck-recover`, `zerodeck-tui`, and the `zerodeck-release` pipeline tool. The managed
installation starts as root (`deploy/systemd/zerodeck.service`), writes a recovery journal
before its first mutation, and enforces a monotonic trust floor in `state/trust.json`.

The migration to Blood (v0.0.22, `toolchain: "0.0.22"` pinned in `workspace.blood`) is one
architectural change, not a set of independent ones: the language decides what a function may
do (`needs { … }`, `fails { … }`), what a package may do (`caps: […]`), and what a test can
prove (`provide { … }`, `pkg/verify`). Splitting the port into one PR per crate would leave
two implementations of every contract alive at once and hide which one is authoritative.

The full analysis, including the measurements taken against Blood 0.0.22 and the corrections
to the earlier draft, is in [`docs/migration/zerodeck-blood-analysis.md`](../../migration/zerodeck-blood-analysis.md).

## Decision

- **One pull request, one branch, one integration decision.** Branch
  `refactor/zerodeck-blood`, title `refactor(core): migrate ZeroDeck runtime and release tooling
  to Blood`. The Rust implementation stays buildable until the last consumer is replaced; the
  final commits remove it.
- **Merge commit, not squash, for this PR only.** `CONTRIBUTING.md` asks for squash merges, and
  the per-commit structure (frozen contracts, bootstrap, spikes, vertical slice, platform,
  plugins, gateway, CLI, state, trust/activation, installer, release, CI, Rust removal, report)
  is the review unit. The commits are `refactor(blood): …`, which the release notes omit.
  This exception ends with this PR.
- **External contract is frozen.** Names on the wire, HTTP routes, WebSocket methods, CLI
  behaviour and exit codes, the two tarballs, the persisted schemas (catalog/trust/data 1,
  update 2, plugin journal 1, host journal 1, restore manifest 1/2) and the 44 generated
  TypeScript files must not change. Any deliberate correction is its own commit with its own
  test.
- **Blood owns decisions; `std.sys` and `pkg/*` do transport.** Domain modules declare
  `caps: []`. I/O sits behind adapters composed in `main`. The package graph is enforced by
  `tools/check_graph.sh`.
- **One native shim, and only one.** `packages/platform/processes/spawn_c` (`ffi` with an
  explicit symbol list) is the only way to start a long-lived worker: `setpgid`, `setgroups`,
  `setgid`, `setuid`, `PR_SET_PDEATHSIG` after the credential change, `getppid` verification,
  inherited socket descriptor and `execve` with a CLOEXEC error pipe. All other decisions and
  I/O stay in Blood.
- **No unaudited cryptography in a production path.** TLS to the outside world uses a native,
  reviewed library behind `packages/platform/tls_native`, and Ed25519 signing/verification uses
  audited `libsodium` behind `packages/lifecycle/trust_crypto/sodium_ed25519.c`; `pkg/tls` and
  `std.crypto` are blocked across the entire production graph by `tools/check-graph.sh`. Release
  signing lives in `apps/signer`, off the network, using the same `trust_crypto` binding.
- **`VERSION` is the single declared version.** The release planner reads historical
  `Cargo.toml` only as text, and a generated constants module replaces every
  `CARGO_PKG_VERSION`. The schema versions do not change because the language did.
- **Prove the invariants instead of describing them.** The ten activation checkpoints, trust
  monotonicity, the 300 s/900 s administrative window and replay never re-executing a mutation
  become models in `tests/models` using `pkg/verify`. Protocol cases use the existing 22
  fixtures and the 44 generated files as goldens.

## Consequences

- `just check` keeps running the Rust suite and the Blood check side by side until the final
  removal commit; the required check names (`rust`, `deny`, `python`, `frontend`, `docker`) stay
  the same. A `blood` job is added, non-required at first.
- `deny.toml` is replaced by a licence/origin policy checked by `tools/check_licenses.sh`.
- The working tree gains `workspace.blood`, `VERSION`, `apps/`, `packages/`, `contracts/`,
  `tests/`, `tools/`; it loses `crates/`, `fuzz/`, `Cargo.toml`, `Cargo.lock`,
  `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml` in the final commit.
- Rootless operation (ADR 0009) and service hardening stay out of scope and remain tracked
  separately; this PR changes the language, not the privilege model.

## Status

Accepted for the duration of the migration PR. Supersedes no prior decision; scopes the
language migration to one reviewable change and records the squash-merge exception.
