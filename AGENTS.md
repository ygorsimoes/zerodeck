# AGENTS.md — ZeroDeck Contributor & Coding Agent Guide

This file defines mandatory rules, architectural invariants, and verification workflows for AI coding agents and automated contributors working in this repository.

## 1. Project Identity & Hard Legal Boundary

- **ZeroDeck** is a clean-room, **MIT-licensed** Rust replacement for `decky-loader`.
- **NEVER copy GPL-licensed code** (or any copyleft code) from `decky-loader` or external GPL projects. Implement against public wire/IPC contracts documented in `docs/architecture/wire-protocol.md`.
- All Rust dependencies must satisfy `deny.toml` (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CDLA-Permissive-2.0`; no wildcards; no unknown registries/git sources).

## 2. Repository Architecture & Crate Boundaries

Maintain the acyclic Cargo workspace dependency graph in `Cargo.toml`:

```text
zerodeckd
 ├── zerodeck-server ── zerodeck-core, zerodeck-cef, zerodeck-plugin-host, zerodeck-platform, zerodeck-protocol
 ├── zerodeck-cef ───── zerodeck-protocol
 ├── zerodeck-core ──── zerodeck-platform, zerodeck-plugin-host, zerodeck-protocol
 └── zerodeck-plugin-host ── zerodeck-platform, zerodeck-protocol

zerodeck-updater (the `zerodeckctl`, `zerodeck`, `zerodeck-install` binaries)
 └── zerodeck-core, zerodeck-platform, zerodeck-protocol, zerodeck-tui

zerodeck-tui (terminal dashboard leaf; never linked into the daemon)
 └── external crates only (ratatui, serde, serde_json)

zerodeck-release (release/qualification tooling; never linked into runtime binaries)
 └── zerodeck-protocol, external crates

zerodeck-recover (independent recovery binary; never linked into the controller)
 └── external crates only
```

- `zerodeck-protocol` MUST have **zero** internal `zerodeck-*` dependencies.
- `zerodeck-platform` MUST depend only on `zerodeck-protocol` and OS/async primitives.
- `zerodeck-tui` MUST depend only on `ratatui`, `serde` and `serde_json` (never on any internal `zerodeck-*` crate).
- Keep `hosts/python` (`zerodeck-py-host`) free of third-party runtime dependencies (`dependencies = []` in `hosts/python/pyproject.toml`).
- Keep `frontend` (`@zerodeck/frontend`) externalizing `react`, `react/jsx-runtime`, and `react-dom` to Steam CEF globals (`SP_REACT`, `SP_JSX`, `SP_REACTDOM`).

## 3. Toolchain & Code Standards

- **Rust:** Pinned to `1.100.0` (`rust-toolchain.toml`), Edition `2024`, formatted with `rustfmt.toml`.
  - Workspace lints (`Cargo.toml`) enable `unsafe_code = "warn"`, `missing_debug_implementations = "warn"`, `rust_2018_idioms`, `clippy::all`, and `clippy::pedantic`. CI runs `clippy` with `-D warnings`.
  - Minimize `unsafe`; any unavoidable `unsafe` block MUST include a clear `// SAFETY:` invariant comment.
  - Crates without `unsafe` declare `#![forbid(unsafe_code)]`; `zerodeck-cef` uses `deny` (Phase 4 may need a reviewed `#[allow]`); only `zerodeck-plugin-host` may contain `unsafe`.
- **Python (`hosts/python`):** Target `>=3.10`, line length `100`, `ruff` (`E`, `F`, `I`, `UP`, `B`, `SIM`, `RUF`, `ASYNC`, `C4`, `PIE`; `ASYNC` ignored under `tests/`), and `pyright` in `"strict"` mode.
- **Frontend (`frontend/`):** Use **`pnpm` exclusively** (`pnpm@12.16.1`, pinned by `packageManager` in the root `package.json`; workspace in `pnpm-workspace.yaml`; never create `package-lock.json` or `yarn.lock`). TypeScript `^7.0.2` strict mode + `@biomejs/biome` (`biome.json`: 2-space indent, single quotes in JS/TS, line width `100`).
- **Editor defaults:** Follow `.editorconfig` (LF, UTF-8, trailing newline, 4 spaces for `.rs`/`.py`/`.toml`/`justfile`, 2 spaces for `.ts`/`.json`/`.yml`/`.md`).

## 4. Non-Negotiable Security Invariants

Never weaken or bypass these invariants:
- **Path-jail canonicalization:** All plugin static/asset/data routes and file operations must validate paths through `SafePath` (`zerodeck-platform`).
- **Atomic writes:** Config/state persistence must use temp file + `sync_all()` + `rename()` (`atomic_write`).
- **Archive & binary safety:** Enforce `enclosed_name()` Zip-Slip checks, `0755` (never `0777`) permissions, and fail-closed SHA-256 verification on remote downloads unless explicitly overridden by developer opt-in.
- **Privilege & IPC isolation:** Drop `uid`/`gid` to the unprivileged host user for plugins without the `"root"` flag; use inherited Unix `socketpair()` FDs or per-plugin `0700` directories (never predictable `/tmp` socket paths).
- **CORS & Auth:** Restrict CORS to `https://steamloopback.host` and protect mutating/IPC endpoints with the ephemeral `X-Decky-Auth` / `?auth=` token.
- **Monotonic trust:** channel sequences, preview sequences, revocations and trusted time live in a root-owned `state/trust.json`. Recovery and rollback never restore that file. Channel and descriptor renewals authenticate the existing metadata and its `sequence` with the pinned `trusted-root.json` before re-signing.
- **Recovery journal:** write `state/recovery-journal.json` before the first mutation; a transaction is committed only when `state/last-committed` names its id. `zerodeck-recover` canonicalizes the root, requires a canonical UUID transaction id, restores backups independently of the controller and never parses `UpdateState`.
- **Qualification harness:** release qualification runs the protected `main` harness (record the harness commit as `harnessSha`) with the workflow run targeting the release tag, and consumes only the candidate archives. Never weaken the lifecycle tests in a PR to make a candidate qualify.
- **Release selection:** planning and publish reconciliation consider only immutable `v<SemVer>` releases; preview tags and mutable releases are ignored. Channel signing runs only from protected `main`, and release metadata writes are atomic and replace symlinks rather than following them.
- **Preview publisher:** only `preview.yml` publishes previews, manually, from an approved same-repository PR. It never checks out or executes PR code, uses the pinned dev image and `just` recipes, delivers the preview key to the container as a read-only mount outside the workspace, requires the exact successful CI run/attempt, matching PR/head branch, tested merge with the approved head parent, artifact id and a real 14-day retention window, binds every uploaded archive to the signed descriptor, serializes index updates with the other writers of the `channels` branch, creates an immutable prerelease, and updates the signed preview index last. Bundle qualification, when present, is bound into the signed descriptor. Full preview installs use the native host transaction and retain the anchor host/generation/selection for offline return.
- **Public command semantics:** `zerodeck update` is advisory/read-only but authorized (it reads root-owned state); `zerodeck upgrade` is one-shot; `zerodeck repair` explicitly delegates to the pinned installer with the installed endpoints. `zerodeck qam status|off|auto|on` owns the native QAM mode; status is authorized because it reads root-owned state. `zerodeckctl` keeps administrative semantics. Preview environment variables are exactly `ZERODECK_PREVIEW_*`; `switch pr N --full` is the explicit full-preview opt-in, and the host installs `/etc/zerodeck/preview-root.json` when the manual archive carries one.
- **QAM administration boundary:** privileged QAM actions use typed `AdminAction`/`AdminPlan` values, exact-target binding, expiry, single-slot storage and single-use consumption. A page token or React confirmation never authorizes them. `ZERODECK_ADMIN_AUTH` defaults to `cli-only`; plans bind the confirmed runtime generation (not `HostIdentity`), host digests and preview return anchors. Plan creation and the claim/operation reservation share a cross-process execution lock; the daemon refuses a live operation lease, probes the installed controller's admin capabilities before advertising them, validates the exact plan, writes a root-owned `state/admin-apply.env`, and `zerodeck-admin.service` runs `admin apply-env` so it consumes that id rather than re-reading the slot. The service requires `authorized_at` from an OS-mediated authorizer, and the Polkit action is restricted to the root-owned `zerodeck-authorize` wrapper. The daemon never runs the authorizer as root directly.

## 5. Commits, Releases & PR Workflow

- Use **Conventional Commits** (`feat`, `fix`, `perf`, `refactor`, `docs`, `style`, `test`, `build`, `ci`, `chore`, `revert`) — enforced on PR titles by `.github/workflows/pr-lint.yml`.
- Releases are cut by the **Release workflow** (`.github/workflows/release.yml` → `release-pipeline.yml`). The git tag and the GitHub Release are the only source of truth; there is no release pull request and nothing is pushed to `main` or to a branch. Any PATCH to a draft release must resend `tag_name`: GitHub otherwise replaces it with an `untagged-*` placeholder, and publishing that draft creates an immutable release under the wrong tag.
  - Versioning, changelog and release notes are owned by `crates/zerodeck-release` and `cliff.toml`. Do **not** manually bump versions in `Cargo.toml`, `hosts/python/pyproject.toml`, `frontend/package.json`, or `Dockerfile` unless fixing release automation itself.
  - Preserve `# x-zerodeck-version`, `# x-zerodeck-start-version`, and `# x-zerodeck-end` markers in `Cargo.toml` and `Dockerfile`.
  - A release candidate is a GitHub draft; `candidate.json` is the attested identity. Never rebuild a candidate whose digest or attestation disagrees.
  - `PAT_ADM_READ` is a repository-scoped fine-grained token with `Administration: read` only. It is used solely for `GET /repos/{owner}/{repo}/immutable-releases`; every other operation uses `GITHUB_TOKEN`. The signing key stays in the `release-signing` environment.

## 6. Docker-First Workflow

- The pinned `dev` image (`Dockerfile` stage `dev`, `compose.yaml` service `dev`) is the canonical environment. `just <recipe>` runs inside it by default; `ZERODECK_NATIVE=1` opts into the host toolchain, and recipes run natively automatically inside the container (`ZERODECK_IN_CONTAINER=1`).
- Add new tasks as a public recipe that forwards to a private `_recipe` (see `justfile`), so the logic exists once and works in Docker, natively, and in CI.
- CI jobs must call `just` recipes rather than inline tool commands. Keep the required check job ids `rust`, `deny`, `python`, `frontend`, `docker` stable.
- Pin new tools in the `Dockerfile` with a version `ARG` and, for downloaded binaries, a SHA-256 digest (fail closed). Pin GitHub Actions by full commit SHA (version in a trailing comment), declare `permissions` per job (workflow level stays read-only or `{}`), and check out with `persist-credentials: false`.
- Versions duplicated across files must move together: Rust (`rust-toolchain.toml`, every `rust:` image in the `Dockerfile`, `rust-version` in `Cargo.toml`), pnpm (`package.json` `packageManager`, `Dockerfile`), just (`JUST_VERSION`, `just@` pins in `.github/`). `just lint-infra` enforces this.
- Keep the dev services unprivileged (`cap_drop: ALL`, `no-new-privileges`) and keep the host's `target/`/`node_modules/` out of containers (named volumes). `.devcontainer/` reuses the compose `dev` service; do not fork a second environment.
- `just coverage` writes a Rust coverage report (HTML + `lcov.info`) to `./coverage` (git-ignored; `target/` is a Docker volume the host cannot open) with the pinned `cargo-llvm-cov`; CI runs it in the non-required `coverage` job and uploads it as an artifact. Coverage never goes to a third-party service.
- The compose `privileged-test` service (`just test-privileged`, always run in Docker even with `ZERODECK_NATIVE=1`) is the only root container: it keeps `no-new-privileges`, adds back only the capabilities the privilege drop needs, and uses its own `target/`/cargo volumes. Root-only tests are named `privileged_*`, marked `#[ignore = "requires root; run with just test-privileged"]`, start with `assert_eq!(rustix::process::geteuid().as_raw(), 0)`, and drop to the user named by `ZERODECK_TEST_HOST_USER` (compose sets `dev`).

## 7. Required Verification Before Finishing

Always run after your final edit and verify all pass:

```bash
just check
```

If you modify `Dockerfile`, `compose.yaml`, `justfile`, `.devcontainer/`, or `.github/**`, run the full CI set instead (it includes `just check`, the Python version matrix, `just lint-infra`, `just smoke` and `just test-privileged`):

```bash
just ci
```
