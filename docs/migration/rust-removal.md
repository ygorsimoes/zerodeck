# Rust Workspace Removal Audit (Block 15)

- **Date:** 2026-12-24
- **Base commit:** `d16e1f5` (`origin/refactor/zerodeck-blood`, PR #127)
- **Commits:**
  1. `refactor(blood): remove crates/ and Cargo manifests` (`ed2b243`)
  2. `ci(blood): drop the last Rust toolchain references` (`3546ead`)
  3. `docs(blood): Rust removal audit` (this document and migration doc updates)

This document records the disposition of every Rust crate, manifest, fuzz target, tool reference,
frontend consumer, and documentation reference removed or updated in the final cut of the Blood
migration.

## Summary counts

| Category | Count | Disposition |
| --- | ---: | --- |
| `crates/**` files | 178 | **(a) Removed** (11 crates: 165 `.rs`, 11 `Cargo.toml`, 1 `bootstrap-page.js`, 1 `found04_fault.c`) |
| Root Rust manifests & config | 5 | **(a) Removed** (`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml`) |
| `fuzz/` Rust files | 7 | **(a) Removed** (`fuzz/Cargo.toml`, `fuzz/Cargo.lock`, `fuzz/.gitignore`, 4 `fuzz/fuzz_targets/*.rs`) and replaced by `docs/migration/fuzz-mapping.md` |
| Total `.rs` files removed | 169 | 165 under `crates/` + 4 under `fuzz/fuzz_targets/` |
| Total deleted files | 190 | 178 + 5 + 7 |
| Replaced/updated consumers | 13 | 5 `frontend/`, 2 `tools/`, 2 `deploy/`, 1 `justfile`, 1 `.gitignore`, 1 `.dockerignore`, 1 `biome.json` (plus `packages/terminal/package.blood` version sync) |

## (a)/(b) Removed crates and Blood replacements

| Former path | Files (`.rs` / other) | Disposition | Blood replacement |
| --- | --- | --- | --- |
| `crates/zerodeck-cef` | 6 `.rs` + `Cargo.toml` + `src/bootstrap-page.js` | Removed | `packages/runtime/steam`, `packages/runtime/steam_bundle` (`BOOTSTRAP_PAGE_JS`), `packages/runtime/cef_cdp` |
| `crates/zerodeck-core` | 21 `.rs` + `Cargo.toml` | Removed | `packages/platform/archives`, `packages/platform/network/policy`, `packages/runtime/plugins`, `packages/runtime/inventory`, `packages/lifecycle/staging` |
| `crates/zerodeck-platform` | 11 `.rs` + `Cargo.toml` | Removed | `packages/platform/storage`, `packages/platform/storage/pure`, `packages/platform/hash`, `packages/platform/notify` |
| `crates/zerodeck-plugin-host` | 6 `.rs` + `Cargo.toml` | Removed | `packages/platform/processes` (`spawn.c` shim), `packages/runtime/plugins` |
| `crates/zerodeck-protocol` | 15 `.rs` + `Cargo.toml` | Removed | `packages/contracts`, `contracts/dto/*.json`, `tools/dto-gen` |
| `crates/zerodeck-recover` | 1 `.rs` + `Cargo.toml` | Removed | `apps/recover`, `packages/lifecycle/recover_reader` |
| `crates/zerodeck-release` | 22 `.rs` + `Cargo.toml` | Removed | `apps/release`, `apps/signer`, `packages/lifecycle/trust_crypto` |
| `crates/zerodeck-server` | 20 `.rs` + `Cargo.toml` | Removed | `packages/runtime/gateway_http`, `packages/runtime/gateway_fetch`, `packages/runtime/ws_session`, `packages/runtime/replay`, `packages/lifecycle/admin` |
| `crates/zerodeck-tui` | 6 `.rs` + `Cargo.toml` | Removed | `packages/terminal` (pure state machine, models, key decoder, renderer) |
| `crates/zerodeck-updater` | 51 `.rs` + `Cargo.toml` + `tests/fixtures/found04_fault.c` | Removed | `apps/cli`, `apps/controller`, `apps/installer`, `packages/lifecycle/{activation,admin,backup,boot_fs,host,host_fs,journal,journal_fs,selection,staging,trust}` |
| `crates/zerodeckd` | 6 `.rs` + `Cargo.toml` | Removed | `apps/daemon` |

### Notes on non-`.rs` files inside `crates/`

- `crates/zerodeck-cef/src/bootstrap-page.js`: removed. Its exact runtime content already lives
  in `packages/runtime/steam_bundle/bundle.blood` (`pub const BOOTSTRAP_PAGE_JS`). Both frontend
  tests that previously read the file from `crates/` now extract it from `bundle.blood`.
- `crates/zerodeck-updater/tests/fixtures/found04_fault.c`: removed with the legacy Rust
  `LD_PRELOAD` fault-injection test (`backup_found04.rs`). Durable journal/backup recovery in Blood
  is tested directly in `packages/lifecycle/backup`, `packages/lifecycle/journal`,
  `packages/lifecycle/journal_fs`, and `apps/recover`.

## (a)/(b) Root manifests, toolchain configs, and `fuzz/`

| Former path | Disposition | Replacement / rationale |
| --- | --- | --- |
| `Cargo.toml` | Removed (no stub) | `workspace.blood` (Blood `0.0.22` workspace) |
| `Cargo.lock` | Removed | `package.lock` (Blood lockfile) |
| `rust-toolchain.toml` | Removed | `toolchain: "0.0.22"` in `workspace.blood` and `tools/blood/Dockerfile` |
| `rustfmt.toml` | Removed | `.editorconfig` (4-space indent for `.blood`/`.py`/`.toml`/`justfile`) |
| `deny.toml` | Removed | `tools/check-graph.sh` (package graph, caps, crypto, FFI policy) + `tools/check-license.sh` with the `package-licenses.json` metadata sidecar (SPDX allowlist and pinned source/commit/hash policy) |
| `fuzz/Cargo.toml`, `fuzz/Cargo.lock`, `fuzz/.gitignore` | Removed | Replaced by [`fuzz-mapping.md`](fuzz-mapping.md) pointing to `blood test --fuzz` |
| `fuzz/fuzz_targets/ws_client_message.rs` | Removed | `packages/runtime/ws_session` (`properties_tests.blood` seeded fuzz) + `packages/contracts` |
| `fuzz/fuzz_targets/ipc_from_worker.rs` | Removed | `packages/contracts` (`contracts_property_tests.blood`) |
| `fuzz/fuzz_targets/manifests.rs` | Removed | `packages/runtime/plugins` + `packages/contracts` tests |
| `fuzz/fuzz_targets/zip_extract.rs` | Removed | `packages/platform/archives` (`zip_reader_tests.blood` seeded path-jail fuzz) |

## Updated consumers, tooling, and configs

| File | Change |
| --- | --- |
| `frontend/tests/finding-12-mode.test.ts` | Reads `BOOTSTRAP_PAGE_JS` from `packages/runtime/steam_bundle/bundle.blood` instead of `crates/zerodeck-cef/src/bootstrap-page.js` |
| `frontend/tests/cef-bootstrap.test.ts` | Reads `BOOTSTRAP_PAGE_JS` from `packages/runtime/steam_bundle/bundle.blood` instead of `crates/zerodeck-cef/src/bootstrap-page.js` |
| `frontend/tests/validation-find13-timeouts.test.ts` | Reads `RPC_TIMEOUT_NS` and `INSTALL_TIMEOUT_NS` from `packages/contracts/limits.blood` instead of `crates/zerodeck-server/src/state.rs` |
| `frontend/tests/protocol-validation.test.ts` | Updated test description (`Rust-serialized` → `serialized`) |
| `frontend/src/qam/system/types.ts` | Updated doc comment (`Rust` → `Blood`) |
| `tools/check-version.sh` | Dropped `Cargo.toml` check and updated header comment |
| `tools/gen-version.sh` | Removed `crates/zerodeck-release/src/versions.rs` comment reference |
| `deploy/update/tests/release.sh` | Invokes Blood `.blood/bin/zerodeck-release` (building via `just _blood-build-release` if missing) instead of `cargo run` |
| `deploy/perf/measure.sh` | Default binary `.blood/bin/zerodeckd`, dropped `RUST_LOG`, replaced `cargo test` line with `blood test --engine native packages/runtime/steam` |
| `justfile` | Removed unused `check-rust` and `_protocol-contracts` aliases; updated `check-release-versions` comment |
| `.gitignore` | Removed `# Rust`, `/target/`, `/coverage/`, `*.profraw`, `**/*.rs.bk` |
| `.dockerignore` | Replaced `target`, `coverage`, `**/*.profraw`, `fuzz/{target,corpus,artifacts,coverage}` with `.blood` |
| `biome.json` | Replaced `!**/target` ignore entry with `!**/.blood` |
| `packages/terminal/package.blood` | Synced `version` from `0.1.0` to `0.1.7` via `tools/gen-version.sh` (pre-existing drift from Merge 16a) |
| `docs/migration/layout.md` | Marked `crates/*` as removed in block 15 |
| `docs/migration/ci-status.md` | Marked Rust manifests/crates/configs as removed in block 15 |

## (c) Audited and kept with justification

| Path | Justification |
| --- | --- |
| `hosts/python/**` | Python 3.10+ plugin worker host (`dependencies = []`); no Rust imports |
| `frontend/**` | TypeScript/React UI for Steam CEF; 3 tests and 2 comments updated to drop `crates/` / Rust wording |
| `website/**` | Astro/Fumadocs documentation site; no Rust references |
| `deploy/**` | systemd, Polkit, install/update scripts, and fixtures; `release.sh` and `measure.sh` updated to Blood |
| `scripts/*.sh` | `dev-run.sh`, `install.sh`, `qam-auth-probe.sh`; zero Rust references |
| `tests/**` | Language-neutral JSON/TXT compatibility and journal/state/terminal fixtures used by Blood and frontend tests |
| `contracts/dto/*.json` | Language-neutral DTO schema definitions consumed by `tools/dto-gen`. The `source` and `rust_name` keys are parsed directly by `tools/dto-gen/dto_parse.blood` as schema provenance fields and are kept intact |
| `apps/release/{bump,doctor_tests,lockfile,sync,version,version_tests}.blood` | Reads/rewrites `Cargo.toml` and `Cargo.lock` **purely as text** when present so release planning and tests remain compatible with historical tag fixtures (per `AGENTS.md` and ADR 0023) |
| `.github/workflows/{ci,fuzz-nightly}.yml` | Required check job id `rust` is retained for branch protection (runs Blood verification). Comments note the former Rust jobs/crate; zero `cargo`/`.rs`/`crates/` matches |
| `.github/CODEOWNERS`, `.devcontainer/devcontainer.json`, `opencode.json` | Audited; zero Rust references (`CLAUDE.md` does not exist) |
| `Dockerfile`, `compose.yaml` | Already migrated to Blood `0.0.22` in block 14; zero Rust/Cargo references |
| `CHANGELOG.md` | Historical release notes owned by the release train; untouched |
| `docs/architecture/adr/0017-*.md`, `docs/architecture/adr/0023-*.md`, `docs/architecture/adr/0024-*.md` | Accepted ADRs are immutable history (`CONTRIBUTING.md`). ADR 0017 already carries an implementation note pointing to ADR 0023 |
| `docs/migration/{docs-audit,perf-review,test-inventory,zerodeck-blood-analysis}.md`, `notes/**` | Historical migration logs and pre-cut analysis records |
| `docs/architecture/preview-descriptors.md`, `deploy/update/RELEASE.md` | Mention `rust` solely as the retained GitHub branch-protection required check id running Blood verification |

## Verification results

Executed in `zerodeck-blood-dev:0.0.22-verify` with `/root/.cache/blood` mounted and `BLOOD_OFFLINE=1`
after removing `crates/`, Cargo manifests, and Rust fuzz files:

- `./tools/check-graph.sh` → `check-graph: ok (41 pacotes)`
- `./tools/check-version.sh` → `check-version: ok (0.1.7)`
- `BLOOD_OFFLINE=1 blood check` → `ok: check`
- `BLOOD_OFFLINE=1 blood test --engine native` →
  `ok listed=0 picked=585 executed=585 passed=585 failed=0 skipped=0 refused=0`
- `BLOOD_OFFLINE=1 blood build` (7 apps):
  - `daemon.main` → `.blood/bin/zerodeckd` (1.8M)
  - `zerodeck_cli.main` → `.blood/bin/zerodeck` (872K)
  - `controller.main` → `.blood/bin/zerodeckctl` (1.8M)
  - `installer.main` → `.blood/bin/zerodeck-install` (970K)
  - `recover.main` → `.blood/bin/zerodeck-recover` (372K)
  - `release.main` → `.blood/bin/zerodeck-release` (1.6M)
  - `signer.main` → `.blood/bin/zerodeck-signer` (480K)
- `node --test frontend/tests/cef-bootstrap.test.ts frontend/tests/validation-find13-timeouts.test.ts frontend/tests/protocol-validation.test.ts` → `15/15 pass` (`finding-12-mode.test.ts` could not resolve `react` because `node_modules` is not installed in this worktree; its bootstrap extraction logic is identical to `cef-bootstrap.test.ts`)
- `grep -rnE "cargo|\.rs\b|crates/" --include='*.yml' --include='*.yaml' --include='justfile' --include='Dockerfile' --include='*.sh' . --exclude-dir=.git --exclude-dir=node_modules --exclude-dir=dist | grep -v CHANGELOG` → **0 matches**
- `find . \( -name 'Cargo.toml' -o -name 'Cargo.lock' -o -name '*.rs' \) -not -path './.git/*'` → **empty**
- `find . \( -name 'rust-toolchain*' -o -name 'rustfmt.toml' -o -name 'deny.toml' \) -not -path './.git/*'` → **empty**
- `grep -rn "crates/" docs README.md` → historical entries only (`docs/migration/*`, ADR 0017, ADR 0023)
