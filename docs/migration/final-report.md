# ZeroDeck — Blood `0.0.22` Final Migration Report

- **Date:** 2026-12-25
- **PR / branch:** PR #127 (`refactor/zerodeck-blood`, single-PR migration per [ADR 0023](../architecture/adr/0023-blood-migration-in-one-pull-request.md))
- **Verified commit:** `72c5235` (updated after deep-review fixes and chip review at `f5d2039`+)
- **Version:** `0.1.7` (`VERSION`, enforced by `tools/check-version.sh`)
- **Toolchain / image:** Blood `0.0.22` (`zerodeck-blood-dev:0.0.22` / `zerodeck-blood-dev:0.0.22-verify`, Clang/lld 18, `libsodium-dev`, `libssl-dev`)

This report closes out the Rust → Blood `0.0.22` migration documentation and reflects the
post-review state of PR #127 (including `dns_native`, daemon plugin/admin/CEF wiring, rooted
trust-path validation, and chip review fixes recorded in `notes/chip-review-2026-12-25.md`).

## 1. Before / After Metrics

| Metric | Rust (`main`) | Blood (PR #127) | Notes |
| --- | ---: | ---: | --- |
| Source files | 169 `.rs` | 345 `.blood` | `packages/` + `apps/` (`352` incl. `tools/dto-gen`) |
| Source lines | 97,213 | 111,213 | `packages/` + `apps/` (`112,668` incl. `tools/dto-gen`) |
| Crates / packages | 11 crates + 1 `fuzz` | 35 packages + 7 apps + 1 tool | **43** Blood manifests in `workspace.blood` |
| Test files | — | 78 `*_tests.blood` | Sibling unit, integration, and seeded fuzz tests |
| Native test suite | — | **683 / 683 passed** | `failed=0 skipped=0 refused=0` |
| Generated TS bindings | 44 `.ts` | **44 / 44 identical** | Byte-for-byte `diff -ru` vs `frontend/src/protocol/generated/` |
| Native C shims | — | 5 `.c` | `spawn.c`, `safe_open.c`, `tls_native.c`, `dns_native.c`, `sodium_ed25519.c` |
| Rust leftovers | — | 0 | Removed in block 15 (`docs/migration/rust-removal.md`) |

Exact Rust baseline on `main`: 165 `.rs` files under `crates/` + 4 `.rs` files under
`fuzz/fuzz_targets/` = **169 `.rs` / 97,213 lines** across `zerodeck-cef`, `zerodeck-core`,
`zerodeck-platform`, `zerodeck-plugin-host`, `zerodeck-protocol`, `zerodeck-recover`,
`zerodeck-release`, `zerodeck-server`, `zerodeck-tui`, `zerodeck-updater`, and `zerodeckd`.

Exact Blood counts after chip review: `find packages apps -name '*.blood' | wc -l` → **345**;
line count → **111,213** (`tools/dto-gen` adds 7 files / 1,455 lines for **352 / 112,668**).

## 2. Verified Command Output (`zerodeck-blood-dev:0.0.22-verify`)

```text
$ docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
    -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
    'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood --version;
     blood check && BLOOD_OFFLINE=1 blood test --engine native 2>&1 | tail -2 &&
     ./tools/check-graph.sh && ./tools/check-version.sh && ./tools/check-license.sh'

=== blood --version ===
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
=== blood check ===
ok: check
=== blood test ===
ok listed=0 picked=683 executed=683 passed=683 failed=0 skipped=0 refused=0
=== check-graph ===
check-graph: ok (43 pacotes)
=== check-version ===
check-version: ok (0.1.7)
=== check-license ===
check-license: ok (5 dependencias travadas, licencas e origens verificadas)
```

TypeScript binding parity (`tools/dto-gen` against committed goldens):

```text
ok: built dto_gen.main -> .blood/bin/zerodeck-dto-gen
golden=44 generated=44
dto-parity: ok (44/44 identical)
```

Static contract grep on living documentation (`README.md`, `CHANGELOG.md`, `docs/README.md`,
`docs/guides/developer-quickstart.md`, `docs/architecture/adr/README.md`) returned **0 matches**
for `crates/`, `\bcargo\b`, and `TODO(tls_native)`. `.github/workflows/` also returned **0 matches**
for `cargo` / `crates/`.

## 3. Area-by-Area Summary

| Area | Status | What replaced what | Key reference(s) |
| --- | :---: | --- | --- |
| Workspace, toolchain & image | ✅ | `Cargo.toml`/`rust-toolchain.toml` → `workspace.blood` (`0.0.22`), `tools/blood/Dockerfile` (Clang/lld 18, `libsodium-dev`, `libssl-dev`) | `e68ab35`, `d25112f`, `tools/blood/Dockerfile` |
| Contracts & TS codegen | ✅ | `zerodeck-protocol` → `packages/contracts`, `contracts/dto/*.json`, `tools/dto-gen` (44/44 identical TS files) | `7a5e22a`, `07e8b87`, `tools/dto-gen/` |
| WebSocket & replay core | ✅ | `zerodeck-server` WS/sync → `packages/runtime/ws_session` (seeded fuzz) + `packages/runtime/replay` | `9ae028a`, `b7f80e5`, `151f910` |
| HTTP/WS gateway & `/fetch` | ✅ | `zerodeck-server` HTTP/proxy → `gateway_http`, `gateway_fetch`, `http_policy`, `network_policy` | `2045640`, `441634a`, `6b875e9`, `151f910` |
| Native TLS boundary | ✅ | Audited OpenSSL 3 client shim (`tls_native.c`, TLS 1.2+, `BIO_NOCLOSE`, SNI, mandatory verify) wired via `FetchTls` | `4393f63`, `packages/platform/tls_native/` |
| Storage, archives & hashing | ✅ | `zerodeck-platform`/`core` → `storage` (`safe_open.c`), `storage/pure`, `archives` (seeded Zip-Slip fuzz), `hash` | `4732f62`, `5f025c0`, `cd546f1` |
| Processes & `sd_notify` | ✅ | `zerodeck-plugin-host` → `packages/platform/processes` (`spawn.c`: pgroup, uid/gid drop, `PDEATHSIG`, inherited fd) + `notify` | `8b2c3ef`, `cd546f1` |
| Plugins & inventory | ✅ | `zerodeck-core` plugins → `packages/runtime/plugins`, `packages/runtime/inventory` | `a092fbb`, `cd546f1` |
| Steam CEF & QAM bundle | ✅ | `zerodeck-cef` → `steam`, `steam_bundle` (`BOOTSTRAP_PAGE_JS`), `cef_cdp` (bounded CDP parsing) | `4fc4617`, `eef4648`, `151f910` |
| Daemon (`zerodeckd`) | ✅ | `zerodeckd` → `apps/daemon` (HTTP/WS gateway, replay dispatch, supervised Python workers, deterministic shutdown) | `12e7b5c`, `9745c46` |
| Lifecycle, state & strict validation | ✅ | `zerodeck-updater` decisions/state → `activation`, `admin` (ADR 0024), `backup`, `boot_fs`, `host`, `host_fs`, `journal`, `journal_fs`, `selection`, `staging`, `state`, `trust` | `d02e5d9`, `587f143`, `ecca956`, `6c30b14` |
| Audited Ed25519 (`trust_crypto`) | ✅ | Replaced pure crypto with `libsodium` (`sodium_ed25519.c`, `verify_strict` semantics); `std.crypto`/`pkg/tls` banned graph-wide | `72c5235`, `packages/lifecycle/trust_crypto/` |
| Recovery (`zerodeck-recover`) | ✅ | `zerodeck-recover` → `apps/recover` depending only on `packages/lifecycle/recover_reader` | `b9ae00d` |
| Installer (`zerodeck-install`) | ✅ | `zerodeck-updater` installer → `apps/installer` (local verified transaction and signed online channel/exact/preview flow) | `1811733`, `45e7063`, `ab7253c` |
| Controller (`zerodeckctl`) | ✅ | `zerodeck-updater` controller → `apps/controller` (split `operations_*.blood`, admin, doctor, status, network) | `d3b032b`, `57a2e20`, `45e7063`, `f242cf1`, `6c30b14` |
| Public CLI (`zerodeck`) | ✅ | `zerodeck-updater` CLI → `apps/cli` (`zerodeck_cli.main`, completions, delegation, privilege rules) | `8f63233`, `287682d`, `be82c13` |
| Terminal dashboard | ✅ | `zerodeck-tui` → `packages/terminal` (pure state machine, input decoder, theme, renderer; `caps: []`) | `d16e1f5` |
| Release & signer tools | ✅ | `zerodeck-release` → `apps/release` + `apps/signer` (offline Ed25519 via `trust_crypto`) | `28b49d5`, `09351f4` |
| Rust removal | ✅ | Removed all 11 crates, `fuzz/*.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml` | `7479e76`, `docs/migration/rust-removal.md` |
| Policy, CI & license guards | ✅ | `check-graph.sh`, `check-version.sh`, `gen-version.sh`, `check-license.sh` + `package-licenses.json` | `be82c13`, `945a513`, `771ee17` |

## 4. Out of Scope, Accepted Risks, and Pending Items

### (a) Release workflows active; remaining CI artifact gap

All `if: false` gates were removed after D1 (packaging, body, plan/cut, postcondition verify,
image aliases, docs-links) and D2 (provenance, qualification predicate, signed channels, previews
and the Blood packaged lifecycle harness):

- `.github/workflows/preview.yml` — `preview-prepare` / `preview-publish` /
  `preview-revoke` / `sign-preview-index` / `verify-preview-index`
- `.github/workflows/qualify-release.yml` — `release provenance verify-build`,
  `just test-qualification` (Blood harness over `ZERODECK_LIFECYCLE_MANUAL/MANAGED` only) and
  `just qualify-release`
- `.github/workflows/release.yml` — `just release cut`
- `.github/workflows/release-pipeline.yml` — `prepare`, `build` (`just dist`, `release
  provenance verify-build`), `qualify`, `publish`, `channels`, `aliases`, `verify`
- `.github/workflows/channels.yml` — `just update-channels`, `release verify-channel` local and
  `--remote`
- `justfile` — `_test-qualification` and `_docs-links` are wired

The remaining CI gap is the `docker` job in `.github/workflows/ci.yml`: it does not export a
`ci-package` artifact or run `just test-qualification` on it. Packaged qualification runs in
`qualify-release.yml` on exact candidate archives instead of every PR. No workflow job is gated by
`if: false`.

### (b) Online `install.sh` mode active (D3)

`deploy/update/install.sh` and `apps/installer/online.blood` implement online channel selection
with `--channel`/`--version`/`--pr`/`--beta`/`--full` plus `--check`/`--dry-run`. The installer
uses the runtime DNS resolver and pinned HTTPS policy, verifies signed channel/install/descriptor
metadata and Ed25519 signatures against the trusted root, enforces monotonic sequences, expiry and
preview revocations, streams bounded SHA-256-checked downloads through `copy_verified`, and
writes monotonic `state/trust.json`. Verified **local archive** installs (`--package`,
`--sha256`, `--generation`, `--generation-sha256`, optional `--manifest`/`--signature`) remain
supported and are covered by `apps/installer/installer_tests.blood`,
`apps/installer/online_tests.blood` and `deploy/update/tests/install-local-e2e.sh`.

### (c) Pending findings recorded

- **Resolved since `72c5235`:** `TODO(tls_native)` blockers in `apps/controller/network.blood`,
  `apps/release/http_api.blood`, and `packages/runtime/gateway_fetch/fetch_client.blood` are
  closed; `packages/platform/dns_native` provides `SystemResolver` (`getaddrinfo`) across
  controller, release, daemon `/fetch`, and daemon plugin install; daemon plugin manager, admin
  and CEF runtimes are wired into `apps/daemon`; `apps/recover` uses strict `std.Map` mode
  manifest parsing and tightened `normalized_abs`; `apps/daemon` uses `FsGatewayAssetsCached`.
- **`TODO(verify)` (offline cache gap):** `pkg/verify` is locked in `package.lock` but not baked into
  the offline dev image (`packages/lifecycle/admin/window_tests.blood:5`,
  `packages/lifecycle/activation/package.blood:6`, `activation_tests.blood:6`).
- **`apps/release/archive.blood:12` (`TODO(13b/13c)`):** Docker image extraction / `node --check` follow-up.
- **Hardware validation:** no physical Steam Deck / Gaming Mode run has been executed yet.
- **Performance follow-ups:** remaining non-blocking optimization items are tracked in
  [`perf-review.md`](perf-review.md); release-profile budgets on Deck hardware are not yet measured.
- **Unchanged non-Blood layers:** `hosts/python` (`dependencies = []`) and `frontend` (`SP_REACT`
  globals) remain outside the Blood language port; Python/frontend suites are run by CI.
- **Compatibility wrapper:** `tools/check_licenses.sh` remains as a shim forwarding to
  `tools/check-license.sh` (per the ADR 0023 name).
- **Chip review report:** see [`notes/chip-review-2026-12-25.md`](../../notes/chip-review-2026-12-25.md).

## 5. Run and Validate in One Page

```bash
# Local dev run (auto-selects host Blood 0.0.22 or pinned Docker image, no root required)
./scripts/dev-run.sh                 # builds + runs zerodeckd on http://127.0.0.1:1337
./scripts/dev-run.sh --check         # blood check + blood test --engine native

# Full CI Blood gate in zerodeck-blood-dev:0.0.22
just check-blood                     # _blood-lint + _blood-test + _dto-check + _blood-build

# Build the pinned Blood image manually
docker build -t zerodeck-blood-dev:0.0.22 -f tools/blood/Dockerfile tools/blood

# Policy guards alone (inside container or with ZERODECK_NATIVE=1)
./tools/check-graph.sh && ./tools/check-version.sh && ./tools/check-license.sh
```

What re-enabled CI (`.github/workflows/ci.yml`) executes:

| Job | Required? | What it runs |
| --- | :---: | --- |
| `rust` | Yes (branch protection id) | Builds `zerodeck-blood-dev:0.0.22`, restores `~/.cache/blood`, runs `just check-blood` (`check`, `check-graph`, `check-license`, `check-version`, native + VM tests, 44/44 DTO parity, 7 app builds) |
| `deny` | Yes | `just deny` (`check-graph.sh`, `check-version.sh`, `check-license.sh` against `package-licenses.json`) |
| `python-tests` / `python` | Yes (`python`) | Python 3.10–3.13 matrix, `just check-python` (`ruff`, strict `pyright`, `unittest`), `just check-release` |
| `frontend` | Yes | `just check-frontend` (`biome`, `tsc`, build, E2E build, unit tests) |
| `website` | No | `ZERODECK_NATIVE=1 just check-website` |
| `docker` | Yes | `just lint-infra`, builds `runtime` target (`libsodium23`, `libssl3`), `just check-runtime` smoke + browser harness |
| `lifecycle` | No | `just test-lifecycle` and `just test-recovery` |
| `privileged` | No | `just test-privileged` (root-only privilege-drop and host-transaction suites) |

Further reading: [`ci-status.md`](ci-status.md) · [`layout.md`](layout.md) ·
[`rust-removal.md`](rust-removal.md) · [`perf-review.md`](perf-review.md) ·
[`developer-quickstart.md`](../guides/developer-quickstart.md).
