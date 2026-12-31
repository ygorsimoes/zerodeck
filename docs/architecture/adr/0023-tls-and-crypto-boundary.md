# 0023 — Keep OpenSSL 3 and libsodium instead of `pkg/tls/awslc` and `pkg/crypto/awslc`

## Context

ZeroDeck terminates outbound HTTPS in `packages/platform/tls_native` (`tls_native.c`, 891 lines,
dynamic OpenSSL 3: `libssl3`/`libcrypto3`) and verifies/signs release and channel metadata in
`packages/lifecycle/trust_crypto` (`sodium_ed25519.c`, 156 lines, dynamic `libsodium23`).
Both boundaries are enforced by `apps/policy/graph.blood` (`allowed_c_shims`, `crypto_packages`,
`tls_capability_packages`), `apps/policy/graph_sources.blood` (source scan banning `std.crypto`,
`http.Tls`, `TlsTransport`, and any `tls.*` token other than `tls.Tls` and `tls.Disabled`),
and `zerodeck-policy symbol-floor` (enforcing `OPENSSL <= 3.0.9`).

Blood `0.0.28` replaced `pkg/crypto/openssl` and `pkg/tls/openssl` with `pkg/crypto/awslc` and
`pkg/tls/awslc`, backed by static, SHA-256-verified, symbol-prefixed AWS-LC `v5.19.0` + Argon2
`20190702` archives fetched via `Ffi.archives`. During the Blood `0.0.28` upgrade audit (area B
`B28-B-05` and area F `EXT-24`/`EXT-25`), we evaluated replacing `tls_native` and `trust_crypto`
with the new AWS-LC packages.

Several gaps prevent migrating now:

- **Audit status:** Blood `0.0.28`'s `UPGRADE.md` explicitly warns: *"Early pre-alpha; no backward
  compatibility before 1.0. Crypto and TLS (`std.crypto`, `pkg/crypto`, `pkg/bls`, `pkg/jwt`,
  `pkg/kzg`, `pkg/merkle`, `pkg/secp256k1`, `pkg/tls`) and their bindings are unaudited; do not use
  in production."*
- **TLS 1.2 gap:** `tls_native.c` sets `TLS1_2_VERSION` as the minimum protocol version for
  outbound `/fetch` requests to arbitrary HTTPS hosts. Blood `0.0.28`'s `pkg/tls/awslc` is TLS 1.3
  only and omits `RsaPssPss*` signature schemes (failing with `IllegalParameter` if requested).
- **Partial dependency removal:** Even if `tls_native` moved to `tls.awslc`, `libsodium` would
  remain for strict Ed25519 verification (`crypto_core_ed25519_is_valid_point` and canonical scalar
  checks in `trust_crypto`) unless ZeroDeck also accepted the unaudited `crypto.awslc` Ed25519
  binding. The `glibc-sysroot` build requirement also stays because Blood's `std-store` references
  glibc symbols (`cfgetispeed`/`cfgetospeed`).
- **Offline supply chain:** `tls.awslc`/`crypto.awslc` fetch platform archives from
  `https://anoma.ly/release/awslc/files/<sha256>/...` on first build/test per target (with no
  `linux-*-musl` archive). Offline or `--frozen` builds fail closed unless prefetched.
- **Policy surface:** Migrating would require relaxing `AGENTS.md §2`/`§4` and
  `apps/policy/graph.blood` to admit `pkg/crypto`, `pkg/crypto/awslc`, `pkg/tls/awslc`, and their
  `allow_ffi: true` grants, plus rewiring `provide { crypto.awslc.*, tls.awslc.* }` at every app
  and test root.

Separately, Blood `0.0.27+` requires the `tls.Tls` capability on `http.Duplex`/`http.StreamApp`.
ZeroDeck satisfies that requirement with a narrow plaintext-only policy exception: `gateway_http`
and `apps/daemon` may declare `Dep { name: "tls", source: .Blood, caps: [.Fs] }`, thread
`tls.Tls` in `needs`, and provide `tls.Disabled` at roots and tests. `tls.io`, `tls.awslc`,
`crypto.awslc`, and `std.crypto` remain blocked.

## Decision

- **Keep `packages/platform/tls_native` (OpenSSL 3 FFI)** for outbound client TLS (`EXT-24`).
- **Keep `packages/lifecycle/trust_crypto` (libsodium FFI)** as the sole Ed25519 signing and
  verification boundary (`EXT-25`).
- **Reject migrating to `pkg/tls/awslc` and `pkg/crypto/awslc`** for the Blood `0.0.28` cycle
  (`B28-B-05`). Keep `tls.io`, `jwt`, `bls`, `secp256k1`, `std.crypto`, and all unaudited crypto
  backends blocked in `zerodeck-policy graph`.
- **Keep the narrow `tls.Tls` / `tls.Disabled` plaintext wiring** in `tls_capability_packages`
  (`packages/runtime/gateway_http` and `apps/daemon`) so `pkg/http` stays usable without enabling
  any Blood TLS backend.
- **Keep `libssl-dev`/`libsodium-dev` at build time, `libssl3`/`libsodium23` at runtime**, and the
  `OPENSSL <= 3.0.9` check in `zerodeck-policy symbol-floor`.

## Revisit triggers

Re-open this decision with a new ADR only when **all** of the following hold:

1. Upstream Blood publishes an independent security audit covering both `pkg/tls/awslc` and
   `pkg/crypto/awslc` (or ZeroDeck explicitly accepts a documented risk transfer for AWS-LC Ed25519).
2. `pkg/tls/awslc` supports TLS 1.2 client negotiation (with `RsaPssPss*` compatibility assessed),
   or ZeroDeck explicitly drops TLS 1.2 support for outbound plugin/release fetches.
3. The `Ffi.archives` native artifacts can be mirrored and SHA-256-verified inside ZeroDeck's
   offline-first build and release pipeline.
4. Certificate-pinning parity (`ca_file` override and leaf SHA-256 fingerprint extraction) and
   `verify_strict` Ed25519 parity (canonical scalar `S < L`, non-small-order `R`, prime-order key)
   are verified by tests.

## Consequences

- The runtime image continues to carry `libssl3` (~6.0 MB) and `libsodium23` (~415 KB), measured
  in the Blood `0.0.28` area F audit.
- `tls_native.c` (891 lines) and `sodium_ed25519.c` (156 lines) remain maintained C shims inside
  `allowed_c_shims`, and `zerodeck-policy symbol-floor` continues to guard the `OPENSSL_3.0.9` ABI
  floor.
- Outbound HTTPS keeps TLS 1.2+ compatibility, strict OpenSSL hostname/IP verification, and zero
  dependency on unaudited pre-alpha crypto bindings or external `anoma.ly` archive downloads.

## Status

Accepted. Records audit decisions `B28-B-05`, `EXT-24`, and `EXT-25`.
