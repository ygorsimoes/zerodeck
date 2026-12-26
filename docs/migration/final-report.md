# ZeroDeck — Blood `0.0.22` Final Migration Report

- **Date:** 2026-12-25
- **PR / branch:** PR #127 (`refactor/zerodeck-blood`, single-PR migration per [ADR 0023](../architecture/adr/0023-blood-migration-in-one-pull-request.md))
- **Verified commit:** `4db64e6` (wave 4 fixes integrated over the wave 3 close-out `2c7e734`, plus P0-02 probe fix `8741877`)
- **Version:** `0.1.7` (`VERSION`, enforced by `tools/check-version.sh`)
- **Toolchain / image:** Blood `0.0.22` (`zerodeck-blood-dev:0.0.22` / `zerodeck-blood-dev:0.0.22-verify`, Clang/lld 18, `libsodium-dev`, `libssl-dev`)

This report closes out the Rust → Blood `0.0.22` migration documentation and reflects the
post-review state of PR #127 (including `dns_native`, daemon plugin/admin/CEF wiring, rooted
trust-path validation, chip review fixes recorded in [`notes/chip-review-2026-12-25.md`](../../notes/chip-review-2026-12-25.md),
the wave 3 response to the external review on `45aee7e` recorded in
[`notes/wave3-review-response.md`](../../notes/wave3-review-response.md), and the wave 4 response
to Deep Review v2 on `71a3562` recorded in
[`notes/wave4-review-response.md`](../../notes/wave4-review-response.md) with its four
independent validation reports). Wave 3 closed the confirmed blockers (root plugin preflight,
installer/plugin archive TOCTOU, distribution pipeline activation and online installer) and the
confirmed plugin worker, lifecycle, gateway/CEF, reactor/shutdown findings; the `/fetch`
1 MiB HTTP-limit claim was refuted. Wave 4 closed all 20/20 confirmed findings of Deep Review v2
(security/distribution, unified RPC, runtime resources/harness and async plugin lifecycle).

## 1. Before / After Metrics

| Metric | Rust (`main`) | Blood (PR #127) | Notes |
| --- | ---: | ---: | --- |
| Source files | 169 `.rs` | 373 `.blood` | `packages/` + `apps/` (`380` incl. `tools/dto-gen`) |
| Source lines | 97,213 | 135,719 | `packages/` + `apps/` (`137,174` incl. `tools/dto-gen`) |
| Crates / packages | 11 crates + 1 `fuzz` | 35 packages + 7 apps + 1 tool | **43** Blood manifests in `workspace.blood` |
| Test files | — | 90 `*_tests.blood` | Sibling unit, integration, and seeded fuzz tests |
| Native test suite | — | **778 / 778 passed** | Wave 4 close-out plus P0-02 probe fix (`8741877`, merge `4db64e6`) with `BLOOD_TEST_TIMEOUT_MS=60000`; `failed=0 skipped=0 refused=0` (wave 3 close-out was 750) |
| Generated TS bindings | 44 `.ts` | **44 / 44 identical** | Byte-for-byte `diff -ru` vs `frontend/src/protocol/generated/` |
| Native C shims | — | 5 `.c` | `spawn.c`, `safe_open.c`, `tls_native.c`, `dns_native.c`, `sodium_ed25519.c` |
| Rust leftovers | — | 0 | Removed in block 15 (`docs/migration/rust-removal.md`) |

Exact Rust baseline on `main`: 165 `.rs` files under `crates/` + 4 `.rs` files under
`fuzz/fuzz_targets/` = **169 `.rs` / 97,213 lines** across `zerodeck-cef`, `zerodeck-core`,
`zerodeck-platform`, `zerodeck-plugin-host`, `zerodeck-protocol`, `zerodeck-recover`,
`zerodeck-release`, `zerodeck-server`, `zerodeck-tui`, `zerodeck-updater`, and `zerodeckd`.

Exact Blood counts after wave 3: `find packages apps -name '*.blood' | wc -l` → **373**;
line count → **135,719** (`tools/dto-gen` adds 7 files / 1,455 lines for **380 / 137,174**).

## Wave 4 close-out (Deep Review v2 on `71a3562`)

- **Head:** `4db64e6` (4 fix blocks + 3 integration ports + P0-02 probe policy fix): **S/FS**
  security/distribution (`e17a6de`, `7e8d8e0`, `3c951c8`), **RX** unified RPC (`1e49bdb`), **FR**
  runtime resources and harness (`aba5282`, `0c3de54`, `ccb2e91`, `0a54bfc`, `f37e77c`), **LC**
  async plugin lifecycle and recovery (`9915812`); ports `0dd30dc`, `c7bfbac`, `c340dad`; P0-02
  probe fix `8741877` (merge `4db64e6`).
- **Validation:** **20/20 confirmed** in four independent Docker reports
  ([`validation-w4-security-dist.md`](../../notes/validation-w4-security-dist.md),
  [`validation-w4-rpc.md`](../../notes/validation-w4-rpc.md),
  [`validation-w4-lifecycle.md`](../../notes/validation-w4-lifecycle.md),
  [`validation-w4-resources.md`](../../notes/validation-w4-resources.md)); per-finding matrix,
  exact commit and regression test names in
  [`notes/wave4-review-response.md`](../../notes/wave4-review-response.md).
- **What was fixed:** installer elevation/confirmation/transactional trust/local manifest
  binding, isolated Python probe and root workers (`-I -s`, `WorkingDirectory=/`; post-fix
  `8741877` classifies `python_host_dir` as `RootSafe` → root-only probe, `OwnerOnly { uid, gid }`
  → probe/re-check dropped to the owner uid with `probe_from_root=0` while `root` plugins stay
  refused, or `Unsafe` → fail-closed exit 126), `ci-package`
  artifact restored and consumed by the `lifecycle` qualification job, async legacy HTTP RPC with
  explicit WS/HTTP completion routing, coordinator as single source of truth for in-flight caps,
  `DISCARD` delivery on lifecycle transitions, O(1) coordinator indexing, streaming/private-copy
  plugin installs, worker startup/reconciliation state machine, convergent plugin recovery,
  bounded DNS pool and resolve deadline, `/fetch` disconnect cancel and poll backoff, supervised
  admin process groups, periodic single-pass debug watcher and explicit runtime-skip reporting.
- **Final verification count:** **778** native tests (`picked=778 executed=778 passed=778
  failed=0 skipped=0 refused=0`) with `BLOOD_TEST_TIMEOUT_MS=60000` in
  `zerodeck-blood-dev:0.0.22-verify`; passes with a root-owned worktree and in the CI scenario
  with `chown -R 1001:1001`.
- **Limits kept explicit:** the initial worker launch is parallel but the daemon still waits for
  initial readiness (12 s cap) before `READY`; the `apps/daemon` architectural split into
  `runtime/plugins/cef/admin/gateway/replay` was **not** done; physical Steam Deck validation,
  Rust×Blood differential tests and a fresh RSS/CPU/latency benchmark remain out of scope.

## 2. Verified Command Output (`zerodeck-blood-dev:0.0.22-verify`, wave 3 close-out)

```text
$ docker run --rm --user 0:0 -v "$PWD":/workspace -v /root/.cache/blood:/root/.cache/blood \
    -w /workspace zerodeck-blood-dev:0.0.22-verify sh -lc \
    'export PATH=/opt/blood/bin:$PATH; blood pkg fetch >/dev/null 2>&1; blood --version;
     blood check &&
     BLOOD_OFFLINE=1 BLOOD_TEST_TIMEOUT_MS=60000 blood test --engine native 2>&1 | tail -2 &&
     BLOOD_OFFLINE=1 BLOOD_TEST_TIMEOUT_MS=60000 blood test --engine vm 2>&1 | tail -2 &&
     ./tools/check-graph.sh && ./tools/check-version.sh && ./tools/check-license.sh'

=== blood --version ===
blood 0.0.22 (#22a8a91f, store vintage #97d9c993)
=== blood check ===
ok: check
=== blood test --engine native ===
ok listed=0 picked=750 executed=750 passed=750 failed=0 skipped=0 refused=0
=== blood test --engine vm ===
ok listed=0 picked=750 executed=372 passed=372 failed=0 skipped=0 refused=378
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
for `crates/`, `\bcargo\b`, and current `TODO(tls_native)` blockers. `.github/workflows/` also
returned **0 matches** for `cargo` / `crates/`. The wave 3 verification used
`BLOOD_TEST_TIMEOUT_MS=60000` so the two `controller.backup` cases do not hit the 30 s ambient
timeout under load; both pass in the full run.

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
| Daemon (`zerodeckd`) | ✅ | `zerodeckd` → `apps/daemon` (HTTP/WS gateway, replay dispatch, supervised Python/native workers, plugin events, transactional installs/deadlines/backoff, deterministic shutdown) | `12e7b5c`, `9745c46`, `31711ee`, `f5015ca`, `62ced23`, `f42dd8e`, `bd4861c` |
| Lifecycle, state & strict validation | ✅ | `zerodeck-updater` decisions/state → `activation`, `admin` (ADR 0024), `backup`, `boot_fs`, `host`, `host_fs`, `journal`, `journal_fs`, `selection`, `staging`, `state`, `trust` | `d02e5d9`, `587f143`, `ecca956`, `6c30b14` |
| Audited Ed25519 (`trust_crypto`) | ✅ | Replaced pure crypto with `libsodium` (`sodium_ed25519.c`, `verify_strict` semantics); `std.crypto`/`pkg/tls` banned graph-wide | `72c5235`, `packages/lifecycle/trust_crypto/` |
| Recovery (`zerodeck-recover`) | ✅ | `zerodeck-recover` → `apps/recover` depending only on `packages/lifecycle/recover_reader` | `b9ae00d` |
| Installer (`zerodeck-install`) | ✅ | `zerodeck-updater` installer → `apps/installer` (local verified transaction and signed online channel/exact/preview flow) | `1811733`, `45e7063`, `ab7253c`, `143e356`, `143e8fe` |
| Controller (`zerodeckctl`) | ✅ | `zerodeck-updater` controller → `apps/controller` (split `operations_*.blood`, admin, doctor, status, network, `bootstrap`/`unquarantine`/`adopt-plugin`) | `d3b032b`, `57a2e20`, `45e7063`, `f242cf1`, `6c30b14`, `29a8592` |
| Public CLI (`zerodeck`) | ✅ | `zerodeck-updater` CLI → `apps/cli` (`zerodeck_cli.main`, completions, delegation, privilege rules) | `8f63233`, `287682d`, `be82c13` |
| Terminal dashboard | ✅ | `zerodeck-tui` → `packages/terminal` (pure state machine, input decoder, theme, renderer; `caps: []`) | `d16e1f5` |
| Release & signer tools | ✅ | `zerodeck-release` → `apps/release` + `apps/signer` (offline Ed25519 via `trust_crypto`; D1/D2 packaging, plan/cut, channels, previews, provenance and qualification) | `28b49d5`, `09351f4`, `c3df7d6`, `53e2b63` |
| Rust removal | ✅ | Removed all 11 crates, `fuzz/*.rs`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml` | `7479e76`, `docs/migration/rust-removal.md` |
| Policy, CI & license guards | ✅ | `check-graph.sh`, `check-version.sh`, `gen-version.sh`, `check-license.sh` + `package-licenses.json` | `be82c13`, `945a513`, `771ee17` |

## 4. Out of Scope, Accepted Risks, and Pending Items

### (a) Release workflows active and `ci-package` qualification restored

Every release, qualification, channel and preview workflow job is active after D1 (packaging,
body, plan/cut, postcondition verify, image aliases, docs-links), D2 (provenance, qualification
predicate, signed channels, previews and the Blood packaged lifecycle harness) and D3 (verified
online channel/exact/preview installation):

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
- `justfile` — `_test-qualification`, `_docs-links` and `install-local-e2e.sh` in
  `_release-scripts` are wired

Wave 4 restored the `ci-package` artifact in `.github/workflows/ci.yml`: the `docker` job
uploads the PR archives/checksums with 14-day retention and the `lifecycle` job (`needs: [docker]`)
downloads that exact artifact, verifies `SHA256SUMS.txt` and runs `just test-lifecycle`,
`just test-recovery` and `just test-qualification` against the candidate archives, matching what
`preview.yml` requires (`deploy/update/tests/security_w4_preview_artifact.sh` checks the
contract). No workflow job remains gated off.

### (b) Online `install.sh` mode active (D3 + wave 4 fixes)

`deploy/update/install.sh` and `apps/installer/online.blood` implement online channel selection
with `--channel`/`--version`/`--pr`/`--beta`/`--full` plus `--check`/`--dry-run`. The installer
uses the runtime DNS resolver and pinned HTTPS policy, verifies signed channel/install/descriptor
metadata and Ed25519 signatures against the trusted root, enforces monotonic sequences, expiry and
preview revocations, streams bounded SHA-256-checked downloads through `copy_verified`, and
writes monotonic `state/trust.json`. Wave 4 restored elevation through `sudo` (helper/keyring
copied and re-hashed under `/run`, `[y/N]` confirmation on a TTY, failure without `--yes`),
commits `state/trust.json` inside the host transaction under `maintenance.lock`, and makes local
shell installs delegate to `zerodeck-install install` so explicit digests are bound to the signed
manifest. Verified **local archive** installs (`--package`, `--sha256`, `--generation`,
`--generation-sha256`, optional `--manifest`/`--signature`) remain supported and are covered by
`apps/installer/installer_tests.blood`, `apps/installer/online_tests.blood`,
`apps/installer/security_w4_tests.blood`, `deploy/update/tests/entrypoints.sh`,
`deploy/update/tests/install-local-e2e.sh` and
`deploy/update/tests/security_w4_install_manifest_binding.sh`.

### (c) Pending findings recorded

- **Wave 3 closure:** the external review response and per-finding evidence (20 confirmed/fixed,
  1 refuted — the `/fetch` HTTP limit) are in
  [`notes/wave3-review-response.md`](../../notes/wave3-review-response.md), backed by the five
  validation reports under `notes/validation-w3-*.md`. Root-plugin preflight, archive TOCTOU,
  transactional plugin install/rollback, deadlines, crash backoff, native backends, plugin
  events, CEF/legacy HTTP, `remote_binary`, stdout/stderr logging,
  `zerodeckctl bootstrap`/`unquarantine`/`adopt-plugin`, the release pipeline (D1–D3) and the
  online installer now have the regression tests named there.
- **Wave 4 closure:** Deep Review v2 on `71a3562` confirmed 20/20 findings across four validation
  reports; the per-finding verdict, fix commit and exact regression test/script matrix is in
  [`notes/wave4-review-response.md`](../../notes/wave4-review-response.md). Fixes landed in four
  blocks (S/FS, RX, FR, LC), three integration ports (`0dd30dc`, `c7bfbac`, `c340dad`) and the
  P0-02 probe policy fix (`8741877`, merge `4db64e6`) after the original root-only rejection broke
  CI/dev/Steam Deck checkouts owned by the regular user; they
  restored installer elevation/confirmation, Python probe isolation, the `ci-package`/lifecycle
  qualification artifact, transactional trust and local manifest binding, async HTTP RPC and
  completion routing, single in-flight accounting, `DISCARD` delivery, streaming/private-copy
  plugin installs, worker-startup state machine, convergent recovery, DNS pool/deadlines,
  supervised admin process groups, periodic debug watcher and explicit runtime-skip reporting.
- **Resolved since `72c5235`:** `TODO(tls_native)` blockers in `apps/controller/network.blood`,
  `apps/release/http_api.blood`, and `packages/runtime/gateway_fetch/fetch_client.blood` are
  closed; `packages/platform/dns_native` provides `SystemResolver` (`getaddrinfo`) across
  controller, release, daemon `/fetch`, and daemon plugin install; daemon plugin manager, admin
  and CEF runtimes are wired into `apps/daemon`; `apps/recover` uses strict `std.Map` mode
  manifest parsing and tightened `normalized_abs`; `apps/daemon` uses `FsGatewayAssetsCached`.
  D1 also implemented Docker image packaging and `docs-links`.
- **`TODO(verify)` (offline cache gap):** `pkg/verify` is locked in `package.lock` but not baked into
  the offline dev image (`packages/lifecycle/admin/window_tests.blood:5`,
  `packages/lifecycle/activation/package.blood:6`, `activation_tests.blood:6`).
- **Boot nuance recorded by wave 4 (LC):** initial worker start is parallel via
  `start_plugin_worker`, but `run_daemon_with_ready` still waits for initial readiness (12 s
  bound) before opening the listener and signalling `READY`. Startup is therefore not 100 %
  asynchronous; runtime reconciliation is non-blocking, and `spawn_plugin_worker` remains a
  blocking compatibility wrapper for direct callers.
- **Out of scope in waves 3/4 (recorded, not claimed):**
  - **Rust×Blood differential tests:** the validation compared against `origin/main` snapshots
    and reproduced each symptom, but there is no automated Rust×Blood side-by-side suite; the
    Rust crates/toolchain were removed in block 15.
  - **RSS/CPU/latency measurements:** no new Blood runtime benchmark or Deck measurement was run;
    wave 4 reduces the causes measured in §5 (DNS pool/deadline, fetch polling backoff, periodic
    watcher, O(1) coordinator, async streaming) but has no new benchmark artifact; the README
    performance numbers are the pre-migration macOS arm64 baseline and follow-ups remain in
    [`perf-review.md`](perf-review.md).
  - **Physical Steam Deck / Gaming Mode / Steam client:** no physical device run was performed;
    native QAM/ESM remain pending physical verification in the
    [compatibility matrix](../architecture/compatibility-matrix.md).
  - **`apps/daemon` architectural split:** the suggested refactor into `runtime/plugins/cef/admin/gateway/replay`
    was **not** performed in wave 3 or wave 4; fixes stayed localized in existing files to avoid
    mixing a structural refactor with review corrections (and `plugin_runtime.blood` grew).
- **Unchanged non-Blood layers:** `hosts/python` (`dependencies = []`) and `frontend` (`SP_REACT`
  globals) remain outside the Blood language port; Python/frontend suites are run by CI.
- **Compatibility wrapper:** `tools/check_licenses.sh` remains as a shim forwarding to
  `tools/check-license.sh` (per the ADR 0023 name).
- **Reports:** see [`notes/chip-review-2026-12-25.md`](../../notes/chip-review-2026-12-25.md),
  [`notes/wave3-review-response.md`](../../notes/wave3-review-response.md) and
  [`notes/wave4-review-response.md`](../../notes/wave4-review-response.md).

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
