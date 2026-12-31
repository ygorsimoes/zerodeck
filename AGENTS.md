# AGENTS.md — ZeroDeck Contributor & Coding Agent Guide

This file defines mandatory rules, architectural invariants, and verification workflows for AI coding agents and automated contributors working in this repository.

## 1. Project Identity & Hard Legal Boundary

- **ZeroDeck** is a clean-room, **MIT-licensed** Blood replacement for `decky-loader`.
- **NEVER copy GPL-licensed code** (or any copyleft code) from `decky-loader` or external GPL projects. Implement against public wire/IPC contracts documented in `docs/architecture/wire-protocol.md`.
- All Blood dependencies in `package.lock` must satisfy the repository license policy (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CDLA-Permissive-2.0`; no wildcards or unknown sources). Pin `.Blood` packages in `package.lock` with `blood pkg lock`. Because Blood 0.0.28's lock has no license field, record the reviewed SPDX license and pinned source/commit/hash metadata for every locked entry in `package-licenses.json`; `zerodeck-policy license` (`apps/policy`, run by `just check-policy` and by the `blood` CI job via `just check-blood`) fails closed on any missing, disallowed, unpinned or mismatched entry.

## 2. Repository Architecture & Package Boundaries

Maintain the acyclic Blood workspace graph in `workspace.blood` (members: `apps/*`, `packages/**`, `tools/dto-gen`, `bench`):

```text
apps/daemon (zerodeckd) ── packages/contracts, packages/lifecycle/*, packages/platform/*, packages/runtime/*
apps/cli (zerodeck) ────── packages/contracts, packages/lifecycle/*, packages/runtime/*
apps/controller (zerodeckctl), apps/installer (zerodeck-install), apps/recover (zerodeck-recover)
apps/release (zerodeck-release, offline release tooling), apps/signer (zerodeck-signer, offline signing helper)
apps/dev (zerodeck-dev, developer CLI replacing Bash dev tooling; invoked via thin ./scripts/dev shim)
apps/policy (zerodeck-policy, Blood package graph and license policy verifier)
packages/contracts ── no dependencies, caps: [] (wire DTOs, routes, limits, error codes)
packages/lifecycle/* ── pure decisions (caps: []); host_fs/boot_fs are adapters
packages/platform/* ── storage, archives, network policy, notify, processes, hash, native TLS/DNS
packages/runtime/* ── replay, ws_session, steam, steam_bundle, cef_cdp, plugins, inventory, gateway_*, http_policy
tools/dto-gen ── contracts/dto/*.json → frontend/src/protocol/generated/*.ts
bench ── non-shipped benchmark suite (contracts version dep only; never linked into daemon/release)
```

- `bench` is a non-shipped root workspace package for development benchmarking; it depends only on `contracts`, is admitted by `zerodeck-policy graph` with minimal `caps`/`test_caps` ceilings, and must never enter the runtime image or release archives.
- `packages/contracts` MUST have **zero** internal dependencies and `caps: []`.
- Pure domain packages (`packages/contracts`, `packages/lifecycle/*` decision packages including `lifecycle/state`, `packages/runtime/replay`, `ws_session`, `steam`, `steam_bundle`, `plugins`, `inventory`, `http_policy`, `packages/platform/storage/pure`, `platform/network/policy`, `platform/hash`, and `packages/terminal`) declare `caps: []` and no service `needs`.
- `apps/recover` MUST depend only on `packages/lifecycle/recover_reader` (never the controller, `journal`, or `contracts`) so controller regressions cannot break recovery.
- `packages/platform/*` and the audited `packages/lifecycle/trust_crypto` boundary are the only packages with `ffi`; `ffi.symbols` lists every imported symbol and `spawn.c`/`safe_open.c`/`tls_native.c`/`dns_native.c`/`sodium_ed25519.c` are the only C shims. `pkg/tls`, `pkg/jwt`, `pkg/bls`, `pkg/secp256k1` and `std.crypto` are blocked across the entire graph (no exceptions); `zerodeck-policy graph` enforces this.
- The terminal dashboard is a UI leaf and never linked into the daemon.
- Keep `hosts/python` (`zerodeck-py-host`) free of third-party runtime dependencies (`dependencies = []` in `hosts/python/pyproject.toml`).
- Keep `frontend` (`@zerodeck/frontend`) externalizing `react`, `react/jsx-runtime`, and `react-dom` to Steam CEF globals (`SP_REACT`, `SP_JSX`, `SP_REACTDOM`).

## 3. Toolchain & Code Standards

- **Blood:** Pinned to `0.0.28` (`toolchain: "0.0.28"` in `workspace.blood`; the single pin is `tools/blood/toolchain.env`, bumped with `just blood-upgrade <version>` — see [Upgrading the pinned Blood toolchain](CONTRIBUTING.md#upgrading-the-pinned-blood-toolchain)), formatted with 4-space indentation per `.editorconfig`; package manifests use `package.blood` with explicit `caps`/`test_caps`, `deps`, `test_deps`, `batches` and `unloaded`.
  - Use `needs { … }`, `fails { … }` and explicit `caps`; keep domain packages pure (`caps: []`) and put I/O behind adapters composed in `main`.
  - Enforce FFI only in `packages/platform/*` and the audited `packages/lifecycle/trust_crypto` boundary, with explicit `ffi.symbols` and an `allow_ffi: true` grant; keep `std.Unsafe` inside the adapter package.
  - Run `blood check`, `blood test --engine native`, `zerodeck-policy graph`, `zerodeck-policy license` and `zerodeck-release versions check` in CI (the gate is `just check-blood`, which runs `_blood-lint` = `_policy-check` + `blood check`, `_blood-test` native + VM lanes, `_dto-check`, `_blood-build` and `_release-security-check`; `blood lint` is advisory only and exits non-zero on Blood 0.0.28 style advisories). `blood build <entry>` must succeed for every app entry.
- **Python (`hosts/python`):** Target `>=3.10`, line length `100`, `ruff` (`E`, `F`, `I`, `UP`, `B`, `SIM`, `RUF`, `ASYNC`, `C4`, `PIE`; `ASYNC` ignored under `tests/`), and `pyright` in `"strict"` mode.
- **Frontend (`frontend/`):** Use **`pnpm` exclusively** (`pnpm@12.29.0`, pinned by `packageManager` in the root `package.json`; workspace in `pnpm-workspace.yaml`; never create `package-lock.json` or `yarn.lock`). TypeScript `^7.1.2` strict mode + `@biomejs/biome` (`biome.json`: 2-space indent, single quotes in JS/TS, line width `100`).
- **Editor defaults:** Follow `.editorconfig` (LF, UTF-8, trailing newline, 4 spaces for `.blood`/`.py`/`.toml`/`justfile`, 2 spaces for `.ts`/`.tsx`/`.js`/`.jsx`/`.json`/`.yml`/`.yaml`/`.md`).
- **Comments:** Follow the [comment standard](CONTRIBUTING.md#comments) — module headers, docs on every `pub`/exported/public API, explain why rather than what, and no commented-out code or stale references.

## 4. Non-Negotiable Security Invariants

Never weaken or bypass these invariants:
- **Path-jail canonicalization:** All plugin static/asset/data routes and file operations must validate paths through `SafePath`/`SafePathSet` (`packages/platform/storage`).
- **Atomic writes:** Config/state persistence must use durable temp file + `sync_all()` + `rename()` (`std.sys.Fs.write_durable`/`write_private_atomic`, `packages/lifecycle/host_fs`).
- **Archive & binary safety:** Enforce `packages/platform/archives` path-guard, Zip-Slip/TAR checks, `0755` (never `0777`) permissions, and fail-closed SHA-256 verification on remote downloads unless explicitly overridden by developer opt-in.
- **Bootstrap & Steam Deck safety:** Never recommend or invoke `steamos-readonly disable`, `pacman -S`, or `apt install` as contributor paths; user-space bootstrap (`./scripts/dev`, `./scripts/dev bootstrap` — a thin shell shim dispatching to `apps/dev` `zerodeck-dev` once Blood is available) lives strictly under XDG user directories and verifies pinned SHA-256 digests fail-closed before execution. Never stop or modify Decky Loader automatically on port `1337`; detect and report conflicts only.
- **Privilege & IPC isolation:** Drop `uid`/`gid` to the unprivileged host user for plugins without the `"root"` flag; use inherited Unix `socketpair()` FDs or per-plugin `0700` directories (never predictable `/tmp` socket paths). Long-lived workers spawn only through `packages/platform/processes` (`spawn_c`).
- **CORS & Auth:** Restrict CORS to `https://steamloopback.host` and protect mutating/IPC endpoints with the ephemeral `X-Decky-Auth` / `?auth=` token.
- **Monotonic trust:** channel sequences, preview sequences, revocations and trusted time live in a root-owned `state/trust.json`. Recovery and rollback never restore that file. Channel and descriptor renewals authenticate the existing metadata and its `sequence` with the pinned `trusted-root.json` before re-signing. Only `packages/lifecycle/trust_crypto` holds the isolated Ed25519 boundary.
- **Recovery journal:** write `state/recovery-journal.json` before the first mutation; a transaction is committed only when `state/last-committed` names its id. `zerodeck-recover` (`apps/recover`) canonicalizes the root, requires a canonical UUID transaction id, restores backups independently of the controller and never parses `UpdateState`.
- **Qualification harness:** release qualification runs the protected `main` harness (record the harness commit as `harnessSha`) with the workflow run targeting the release tag, and consumes only the candidate archives. Never weaken the lifecycle tests in a PR to make a candidate qualify.
- **Release selection:** planning and publish reconciliation consider only immutable `v<SemVer>` releases; preview tags and mutable releases are ignored. Channel signing runs only from protected `main`, and release metadata writes are atomic and replace symlinks rather than following them.
- **Preview publisher:** only `preview.yml` publishes previews, manually, from an approved same-repository PR. It never checks out or executes PR code, uses the pinned Blood image and `just` recipes, delivers the preview key to the container as a read-only mount outside the workspace, requires the exact successful CI run/attempt, matching PR/head branch, tested merge with the approved head parent, artifact id and a real 14-day retention window, binds every uploaded archive to the signed descriptor, serializes index updates with the other writers of the `channels` branch, creates an immutable prerelease, and updates the signed preview index last. Bundle qualification, when present, is bound into the signed descriptor. Full preview installs use the native host transaction and retain the anchor host/generation/selection for offline return.
- **Public command semantics:** `zerodeck update` is advisory/read-only but authorized (it reads root-owned state); `zerodeck upgrade` is one-shot; `zerodeck repair` explicitly delegates to the pinned installer with the installed endpoints. `zerodeck qam status|off|auto|on` owns the native QAM mode; status is authorized because it reads root-owned state. `zerodeckctl` keeps administrative semantics. Preview environment variables are exactly `ZERODECK_PREVIEW_*`; `switch pr N --full` is the explicit full-preview opt-in, and the host installs `/etc/zerodeck/preview-root.json` when the manual archive carries one.
- **QAM administration boundary:** privileged QAM actions use typed `AdminAction`/`AdminPlan` values, exact-target binding, expiry, single-slot storage and single-use consumption. A page token or React confirmation never authorizes them. `ZERODECK_ADMIN_AUTH` defaults to `cli-only`; plans bind the confirmed runtime generation (not `HostIdentity`), host digests and preview return anchors. Plan creation and the claim/operation reservation share a cross-process execution lock; the daemon refuses a live operation lease, probes the installed controller's admin capabilities before advertising them, validates the exact plan, writes a root-owned `state/admin-apply.env`, and `zerodeck-admin.service` runs `admin apply-env` so it consumes that id rather than re-reading the slot. The service requires `authorized_at` from an OS-mediated authorizer, and the Polkit action is restricted to the root-owned `zerodeck-authorize` wrapper. The daemon never runs the authorizer as root directly.

## 5. Commits, Releases & PR Workflow

- Use **Conventional Commits** (`feat`, `fix`, `perf`, `refactor`, `docs`, `style`, `test`, `build`, `ci`, `chore`, `revert`) — enforced on PR titles by `.github/workflows/pr-lint.yml`.
- Releases are cut by the **Release workflow** (`.github/workflows/release.yml` → `release-pipeline.yml`). The git tag and the GitHub Release are the only source of truth; there is no release pull request and nothing is pushed to `main` or to a branch. Any PATCH to a draft release must resend `tag_name`: GitHub otherwise replaces it with an `untagged-*` placeholder, and publishing that draft creates an immutable release under the wrong tag.
  - Versioning, changelog and release notes are owned by `apps/release` and `cliff.toml`. Do **not** manually bump versions in `VERSION`, `package.blood`, `hosts/python/pyproject.toml`, `frontend/package.json`, or `Dockerfile` unless fixing release automation itself.
  - Preserve the `# x-zerodeck-version`, `# x-zerodeck-start-version`, and `# x-zerodeck-end` markers in `Dockerfile` (and historical manifest text read by the release planner).
  - A release candidate is a GitHub draft; `candidate.json` is the attested identity. Never rebuild a candidate whose digest or attestation disagrees.
    - `PAT_ADM_READ` is a repository-scoped fine-grained token with `Administration: read` only. It is used solely for `GET /repos/{owner}/{repo}/immutable-releases`; every other operation uses `GITHUB_TOKEN`. The signing key stays in the `release-signing` environment.
- **Documentation location:** Keep contributor and architecture docs under `docs/` (and link new pages from `docs/README.md`). Do not store or commit plans or notes under `docs/superpowers/plans/` (`docs/superpowers/` is gitignored and skipped by `docs-links`).

## 6. Docker-First Workflow

- The pinned `dev` image (`Dockerfile` `dev` stage, `zerodeck-dev:local`) is the canonical environment for `just`; the Blood-only image (`tools/blood/Dockerfile`, `zerodeck-blood-dev:0.0.28`) runs the `blood` CI job and the Blood release helpers. `just <recipe>` runs inside the `dev` container by default; `ZERODECK_NATIVE=1` opts into the host toolchain (Blood 0.0.28), and recipes run natively automatically inside the container (`ZERODECK_IN_CONTAINER=1`).
- Add new tasks as a public recipe that forwards to a private `_recipe` (see `justfile`), so the logic exists once and works in Docker, natively, and in CI.
- CI jobs must call `just` recipes rather than inline tool commands. Keep the required check job ids `blood`, `infra`, `python`, `frontend`, `docker` stable for branch protection; the `blood` job runs the Blood verification (including the package graph, license and version policy) and `infra` runs `just lint-infra` (toolchain pins, compose config, actionlint, zizmor and hadolint).
- Pin new tools in `Dockerfile` or `tools/blood/Dockerfile` with a version `ARG` and, for downloaded binaries, a SHA-256 digest (fail closed). Pin GitHub Actions by full commit SHA (version in a trailing comment), declare `permissions` per job (workflow level stays read-only or `{}`), and check out with `persist-credentials: false`.
- Versions duplicated across files must move together: Blood (`tools/blood/toolchain.env` is the single pin consumed by `Dockerfile`, `tools/blood/Dockerfile`, `justfile`, `scripts/dev.sh`, `.github/actions/blood-image` and checked by `zerodeck-release pin check`; `workspace.blood` keeps `toolchain` in sync; bump via `just blood-upgrade <version>`, never by hand), pnpm (`package.json` `packageManager`, `Dockerfile`), just (`JUST_VERSION`, `just@` pins in `.github/`). `just lint-infra` and `zerodeck-release versions check` enforce this.
- Blood 0.0.28 has no line-coverage tool; use the per-package native test inventory, `pkg/verify` property/model tests, seeded `--fuzz` campaigns and ASan/TSan/UBSan builds instead.
- The compose `privileged-test` service (`just test-privileged`, always run in Docker even with `ZERODECK_NATIVE=1`) is the only root container: it keeps `no-new-privileges`, adds back only the capabilities the privilege drop needs, and uses its own volumes. Root-only tests check `euid == 0` up front and drop to the user named by `ZERODECK_TEST_HOST_USER` (compose sets `dev`).

## 7. Required Verification Before Finishing

Always run after your final edit and verify all pass. On Docker-first hosts (the default, no host
Blood toolchain required):

```bash
just check-policy
just check-blood
just docs-links
```

With native Blood `0.0.28` (`ZERODECK_NATIVE=1` or inside the `dev` / `zerodeck-blood-dev:0.0.28`
container):

```bash
./.blood/bin/zerodeck-policy graph
./.blood/bin/zerodeck-policy license
./.blood/bin/zerodeck-release versions check
blood check
blood test --engine native packages/runtime/ws_session
just docs-links
```

Build the policy and release binaries first (`blood build policy.main -o .blood/bin/zerodeck-policy`
and `blood build release.main -o .blood/bin/zerodeck-release`) if `.blood/bin/` is empty, or run
`just check-policy` to build and invoke them automatically. `just docs-links` is required after
changing documentation or navigation. For the full Blood suite in Docker or natively:

```bash
just check-blood              # Docker (default)
# or, natively with Blood 0.0.28:
blood check
blood test --engine native
```

If you modify `tools/blood/Dockerfile`, `compose.yaml`, `justfile`, `.devcontainer/`, or `.github/**`, run the full CI set instead (`just ci`, including the Python matrix, `just lint-infra`, `just smoke` and `just test-privileged`).
