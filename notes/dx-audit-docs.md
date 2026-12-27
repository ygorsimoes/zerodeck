# DX Audit D — Contributor Documentation Audit

**Commit audited:** `8d5ca8e` (`main`) · **Toolchain:** Blood `0.0.24` · **Mode:** read-only audit

## Verdict

- **Not yet zero-guesswork:** a newcomer cloning `main` on a Steam Deck or desktop Linux hits immediate gaps — `./scripts/dev-run.sh` never builds `frontend/dist` (so the daemon serves no React panel), `.dev-home` is not gitignored, and zero docs explain how to install Docker or Blood `0.0.24` on stock SteamOS's immutable root.
- **Several documented commands fail as written:** `just check-runtime v0.1.7` (`CONTRIBUTING.md:128`) aborts without `ZERODECK_EXPECTED_BUILD_ID` and a prebuilt image; `just qam-probe -- --mode passive` (`docs/architecture/qam-probe.md:23`) passes a literal `--` that `frontend/scripts/qam-probe.ts:260` rejects, runs in container loopback (cannot reach host Steam CEF), and writes `--out` inside an ephemeral `--rm` container.
- **Self-contradicting release status:** nine user-facing pages/templates claim "no version has been published yet", while `deploy/update/RELEASE.md:101-104`, `deploy/update/README.md:12`, `deploy/update/qualification-allowlist.json:5`, and `ADR-0016` cite published `v0.1.8`, and `git tag -l` shows `v0.1.1`–`v0.1.4` and `v0.1.8-beta.{1,2}`.
- **CI & security-policy drift:** `CONTRIBUTING.md` contradicts `AGENTS.md` and `tools/check-graph.sh` on `std.crypto`, mislabels `website` and `lifecycle` as required `main` branch-protection checks, and places `qualify`/`fuzz` inside `ci.yml` when they live in separate workflows.
- **Links are healthy in git, blind spots exist:** **0 broken relative links or GFM anchors** across all 44 tracked `.md` files (0 broken HTML `src`/`href`), and **0 errors** in website `remark-links.ts` across 34 synced pages — however `apps/release/docs_links.blood:5` ignores bare `#anchor` links, `docs/guides/steamdeck.md` hardcodes 3 `github.com/.../blob/main/` URLs, and `docs/guides/developer-quickstart.md` is missing from `website/scripts/sync-docs.mjs` (bouncing website readers to GitHub).
- **Local-dev instructions are fragmented across 6 places** (`README.md`, `developer-quickstart.md`, `steamdeck.md`, `CONTRIBUTING.md`, `tools/blood/README.md`, and `website/` pages) with conflicting dev-home directories (`.dev-home` vs `.dev-homebrew`), incomplete native prerequisites, and no dedicated Troubleshooting page.
- **Live audit verification:** `./tools/check-graph.sh` (43 packages), `./tools/check-version.sh` (`0.1.7`), `./tools/check-license.sh` (6 locked deps), and `just lint-infra` all passed; a containerized `blood check` + `docs-links` run sharing `$HOME/.cache/blood` with sibling containers exited `2` after 5m35s with `error: source was superseded by a newer owner` (a real-world troubleshooting gap not documented anywhere).

### Counts

| Metric | Count |
|---|---:|
| Tracked `.md` files audited | **44** (4,112 lines: 25 non-ADR + 19 ADR/index; plus `website/` Astro pages/scripts) |
| Findings (`DXD-01`–`DXD-18`) | **18** (4 P0, 8 P1, 6 P2) |
| Broken relative links / GFM anchors (44 `.md` files) | **0** (0 HTML `src`/`href` broken; 3 hardcoded GitHub blob URLs bypass `docs-links`) |
| Website `remark-links.ts` errors (34 synced pages) | **0** (70 internal, 25 GitHub fallbacks incl. 3 bounces to `developer-quickstart.md`) |
| Missing `just <recipe>` references (non-ADR docs) | **0** (all cited recipes exist among the 108 `justfile` definitions) |
| Rust-era tool/path hits in non-ADR docs | **0** (`cargo`, `rustc`, `crates/`, `.rs`); **1** stale `.editorconfig:9` (`*.{rs,py,toml}`); frozen golden keys/headers (`rust_name`, `ts-rs`, `zerodeck-protocol`) remain intentionally in `contracts/dto/README.md` |

## Per-Document Audit Matrix

| doc | audience | verified OK? | issues (`file:line`) |
|---|---|---|---|
| `README.md` | Newcomers / users / contributors | Partial | `DXD-01` (`:52`), `DXD-02` (`:55`), `DXD-04` (`:25`), `DXD-05` (`:56,:73`), `DXD-16` (`:68`), `DXD-18` (`:50-59,:70-84`) |
| `CONTRIBUTING.md` | Contributors | No | `DXD-03` (`:128`), `DXD-06` (`:27-30`), `DXD-07` (`:167-178`), `DXD-11` (`:38-40,:230-233`), `DXD-13` (`:83-94,:192-195`), `DXD-14` (`:70`), `DXD-18` (`:6-18,:235-256`) |
| `AGENTS.md` | AI agents / automated contributors | Partial | `DXD-06` (`:39`), `DXD-11` (`:84-90`), `DXD-15` (`:37,:42,:43` vs `.editorconfig:9` and `pnpm-workspace.yaml:9`) |
| `docs/README.md` | All readers (doc map) | Partial | `DXD-08` (`:22,:62` bounce to GitHub on website) |
| `docs/guides/developer-quickstart.md` | New contributors / Steam Deck devs | No | `DXD-01` (`:12-27`), `DXD-02` (`:7-10,:40-48`), `DXD-04` (`:40`), `DXD-05` (`:24`), `DXD-08` (missing from `website/scripts/sync-docs.mjs`), `DXD-13` (`:32`), `DXD-18` |
| `docs/guides/steamdeck.md` | Steam Deck users / local testers | No | `DXD-01` (`:51-64`), `DXD-02` (`:57`), `DXD-04` (`:8,:47,:239,:348`), `DXD-05` (`:60,:338`), `DXD-08` (`:64`), `DXD-10` (`:31-35,:95-115,:187,:209`), `DXD-12` (`:343,:387,:410`), `DXD-18` (`:247` vs `update --check-only`) |
| `docs/architecture/overview.md` | Contributors | Yes | Verified 43 workspace members (7 apps, 35 packages, `tools/dto-gen`). |
| `docs/architecture/wire-protocol.md` | Daemon / plugin contributors | Partial | `DXD-09` (`:31` wrong `frontend_dir` resolution chain vs `apps/daemon/config.blood:135-146`). Bare anchors verified OK under GFM. |
| `docs/architecture/compatibility-matrix.md` | Users / plugin authors / contributors | Yes | Test names and contracts match; large (129 lines, >50 KB table). |
| `docs/architecture/performance-budget.md` | Contributors / release engineers | Partial | `DXD-14` (`:81` omits `--release` in manual `blood build` command) |
| `docs/architecture/plugin-frontend-abi.md` | Frontend / plugin authors | Yes | Matches `frontend/src/` globals and routes (`frontend/bootstrap.js` and `frontend/fallback.js` are built outputs, not source paths). |
| `docs/architecture/preview-descriptors.md` | Maintainers / preview testers | Yes | Matches `ZERODECK_PREVIEW_*` env vars and `just preview`. Uses `update --check-only` (`:135`) vs `steamdeck.md:247` `update --check`. |
| `docs/architecture/qam-probe.md` | Steam Deck / QAM developers | No | `DXD-03` (`:23-24` broken `--` arg, container loopback, ephemeral `/tmp` output) |
| `docs/architecture/qam-qa.md` | Hardware QA testers | Yes | Matrix has exactly 60 rows (`1`–`58`, `1a`, `1b`) matching exit criterion `:139`. |
| `docs/architecture/steam-ui-bridge.md` | Frontend contributors | Yes | Consistent with `ZERODECK_QAM_NATIVE` and bridge design. |
| `docs/architecture/threat-model.md` | Security reviewers / contributors | Yes | Consistent with `tools/check-graph.sh` and `SECURITY.md`. |
| `docs/architecture/adr/README.md` + 18 ADRs | Architects / contributors | Partial | `DXD-04` (`0016-container-qualification.md:27` cites published `v0.1.8`). No Rust-era tool/path hits in ADRs. Note numbering skips 0005, 0014, 0015, 0020 (accepted historical gaps). |
| `deploy/update/README.md` | Maintainers / release tooling | Partial | `DXD-04` (`:12` cites historical `v0.1.8`) |
| `deploy/update/RELEASE.md` | Maintainers | No | `DXD-04` (`:19,:146-147` contradict `:101-104` in the same file!) |
| `tools/blood/README.md` | Blood / Docker contributors | Partial | `DXD-02` (no native Blood `0.0.24` install instructions), `DXD-14` (`:38,:44,:48` omit cache mount; no concurrent-cache note), `DXD-16` (`:54` stale `.blood/` note; `:101` "43/44 TS files") |
| `frontend/src/protocol/README.md` | Frontend / protocol contributors | Partial | `DXD-17` (`:10-13` omits `just check-protocol` / `just update-protocol`, Docker, and copy step from `.blood/dto-gen-out`) |
| `contracts/dto/README.md` | Protocol contributors | Yes | Frozen `rust_name`, `ts-rs`, and `zerodeck-protocol` headers are explicitly documented as intentional golden compatibility keys (`:37,:71,:76`). |
| `packages/terminal/README.md` | Contributors | Yes | 5-line accurate leaf package note. |
| `SECURITY.md` | Users / reporters | Yes | Matches `check-graph.sh` and `threat-model.md`. |
| `CODE_OF_CONDUCT.md` | All | Yes | Standard Contributor Covenant 2.1. |
| `.github/pull_request_template.md` | Contributors | Yes | Matches `just check` / `just ci` and Blood `0.0.24` rules. |
| `website/src/pages/{index,download}.astro`, `llms*.txt.ts`, `components/InstallSelector.astro` | Web visitors | Partial | `DXD-04` (all assert "no ZeroDeck version has been published yet"), `DXD-08` (missing `developer-quickstart.md` in `website/scripts/sync-docs.mjs:8-17`) |

## Findings

### DXD-01 (P0) — Quickstart never builds `frontend/dist`, leaving a daemon with no React panel
- **Location:** `scripts/dev-run.sh:156-208`, `README.md:50-59`, `docs/guides/developer-quickstart.md:12-27`, `docs/guides/steamdeck.md:51-64`
- **Evidence:** `scripts/dev-run.sh` builds only `daemon.main` and `zerodeck_cli.main` (`:156-160`) and exports `DECKY_USER_HOME`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `SERVER_HOST`, `SERVER_PORT`, `PYTHONPATH`, `ZERODECK_PYTHON_HOST` (`:199-206`). It never runs `pnpm --dir frontend build` and never sets `ZERODECK_FRONTEND_DIR`. In `apps/daemon/config.blood:135-146`, when `ZERODECK_FRONTEND_DIR` is unset it falls back to `frontend/dist` or `/workspace/frontend/dist`, which do not exist after `git clone` (`.gitignore:3`). None of the three quickstarts mention `pnpm`, Node 26, or building `frontend/dist`.
- **Suggested fix:** Either have `scripts/dev-run.sh` optionally build `frontend/dist` (via the pinned `dev` image or host `pnpm`) and document it clearly, **or** explicitly state in the Quickstart that `dev-run.sh` starts an API-only daemon until `frontend/dist` is built (and give the exact command using `just _fe-deps-filtered _fe-build` inside `dev` / `pnpm --dir frontend build`).

### DXD-02 (P0) — SteamOS immutable-root prerequisites are completely missing
- **Location:** `docs/guides/developer-quickstart.md:7-10`, `docs/guides/steamdeck.md:57`, `README.md:55`, `tools/blood/README.md:1-103`
- **Evidence:** Every quickstart says "Requires Docker or Blood `0.0.24` on `PATH` plus `git`", but stock SteamOS ships neither Docker nor Blood `0.0.24`, and its root filesystem is immutable (changes via `steamos-readonly disable` + `pacman` are wiped on SteamOS updates). No document provides: (a) how to install Blood `0.0.24` natively (no download URL, SHA-256, `BLOOD_STD_STORE`, or `Clang >= 16` / `libsodium` / `libssl` requirements — even `tools/blood/README.md` only builds a Docker image), or (b) how to run Docker on SteamOS without weakening the immutable root (e.g., Distrobox vs rootless static Docker vs building on a Linux PC and copying binaries). Also `scripts/dev-run.sh` invokes `docker` directly and has no Podman fallback.
- **Suggested fix:** Add a concise "Steam Deck prerequisites" section at the top of the Quickstart covering the two practical paths on SteamOS (1: build on a Linux/macOS host with Docker and copy binaries, or 2: persistent user-space Docker/toolchain notes + explicit warning not to disable `steamos-readonly` just to run `pacman`). Add the native Blood `0.0.24` install snippet (matching `Dockerfile:74-103`) to `tools/blood/README.md`.

### DXD-03 (P0) — Two documented commands fail as written (`just check-runtime`, `just qam-probe`)
- **Location:** `CONTRIBUTING.md:128`, `docs/architecture/qam-probe.md:23-24`
- **Evidence:**
  1. `CONTRIBUTING.md:128` tells contributors to run `just check-runtime v0.1.7`. `justfile:599` immediately fails unless `ZERODECK_EXPECTED_BUILD_ID` is exported (`expected="${ZERODECK_EXPECTED_BUILD_ID:?set ZERODECK_EXPECTED_BUILD_ID to the build id embedded in the image}"`), and `justfile:541` requires `zerodeck:runtime` to already be built with that matching `ZERODECK_BUILD_ID`.
  2. `docs/architecture/qam-probe.md:23-24` prescribes `just qam-probe -- --mode passive` and `just qam-probe -- --mode active --out /tmp/qam-report.json`. Running `just --dry-run _qam-probe -- --mode passive` outputs:
     ```text
     pnpm --dir frontend exec node scripts/qam-probe.ts -- --mode passive
     ```
     And `frontend/scripts/qam-probe.ts:260` throws `Error: unknown argument: --`. Additionally, `compose.yaml` `dev` has no `network_mode: host`, so `127.0.0.1:8080`/`8081` inside the container cannot reach Steam's CEF debugger on the host, and `--out /tmp/qam-report.json` writes inside an ephemeral `--rm` container (deleted on exit).
- **Suggested fix:** Fix `CONTRIBUTING.md:128` to show building the runtime image with `ZERODECK_BUILD_ID` first and exporting `ZERODECK_EXPECTED_BUILD_ID`. Fix `qam-probe.md` (and `justfile:102-103` if desired) to run without `--`, to note host execution (`pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive`) when targeting host Steam CEF, and to write `--out` under `/workspace/...` if invoked in Docker.

### DXD-04 (P0) — Contradictory release-publication status across repo docs and website
- **Location:**
  - Claim "no version has been published yet": `README.md:25`, `docs/guides/steamdeck.md:8,47,239,348`, `docs/guides/developer-quickstart.md:40`, `deploy/update/RELEASE.md:19,146-147`, `website/src/pages/download.astro:23,41`, `website/src/pages/index.astro:206`, `website/src/components/InstallSelector.astro:12`, `website/src/pages/llms.txt.ts:13`, `website/src/pages/llms-full.txt.ts:18`.
  - Claim `v0.1.8` was published: `deploy/update/RELEASE.md:101-104`, `deploy/update/README.md:12`, `deploy/update/qualification-allowlist.json:5`, `docs/architecture/adr/0016-container-qualification.md:27`.
- **Evidence:** `git tag -l` shows `v0.1.1`, `v0.1.2`, `v0.1.3`, `v0.1.4`, `v0.1.8-beta.1`, `v0.1.8-beta.2`. `deploy/update/release-migration.json:4` states: `"0.1.5-0.1.7 were reserved by the previous release workflow but never published; 0.1.7 is the version floor and this commit is the changelog baseline."` `VERSION` is `0.1.7`. `deploy/update/RELEASE.md` contradicts itself between line 19/146 and line 101.
- **Suggested fix:** Clarify the exact distinction once (e.g., "pre-Blood/historical `v0.1.x` releases existed prior to the Blood rewrite; no Blood-based ZeroDeck release has been published yet, so use `./scripts/dev-run.sh`") and align `README.md`, `steamdeck.md`, `developer-quickstart.md`, `RELEASE.md`, and `website/` to one consistent statement.

### DXD-05 (P1) — `.dev-home` is not gitignored and conflicts with `.dev-homebrew`
- **Location:** `.gitignore:18`, `scripts/dev-run.sh:25,73`, `compose.yaml:84,103-104`, `justfile:95,98,365,382`, `README.md:56,73`, `docs/guides/developer-quickstart.md:24`, `docs/guides/steamdeck.md:60,338`
- **Evidence:** `.gitignore:18` ignores `.dev-homebrew/`, NOT `.dev-home/`. Every contributor running `./scripts/dev-run.sh` pollutes `git status` with untracked `.dev-home/` (compiled binaries, plugins, settings, logs, data). Meanwhile `just dev`, `just up`, `just smoke`, and `compose.yaml` all use `.dev-homebrew`.
- **Suggested fix:** Add `.dev-home/` to `.gitignore` (and consider unifying `.dev-home` / `.dev-homebrew` or documenting which command uses which directory in a single table).

### DXD-06 (P1) — Contradiction on `std.crypto` and `trust_crypto` FFI boundary
- **Location:** `CONTRIBUTING.md:27-30`, `AGENTS.md:30,39`, `tools/check-graph.sh:17,917`
- **Evidence:** `CONTRIBUTING.md:28-29` states: *"Keep `std.crypto` isolated to `packages/lifecycle/trust_crypto` and `pkg/tls` out of production paths."* `tools/check-graph.sh:17,917` enforces the opposite: `std.crypto` is **banned across the entire graph (no exceptions)**; `trust_crypto` uses libsodium via `sodium_ed25519.c`. Separately, `AGENTS.md:39` writes *"Enforce FFI only in `packages/platform/*`"* without mentioning `packages/lifecycle/trust_crypto`, contradicting `AGENTS.md:30`.
- **Suggested fix:** Update `CONTRIBUTING.md:27-30` to state `std.crypto` and unaudited crypto packages are banned across the whole graph and `packages/lifecycle/trust_crypto` holds the isolated libsodium Ed25519 boundary. Align `AGENTS.md:39` with `AGENTS.md:30`.

### DXD-07 (P1) — `CONTRIBUTING.md` CI job table misstates required checks and workflow locations
- **Location:** `CONTRIBUTING.md:167-178` vs `.github/workflows/ci.yml:7-11,40-268`, `.github/workflows/fuzz-nightly.yml:43`, `.github/workflows/qualify-release.yml`, `AGENTS.md:74`, `deploy/update/RELEASE.md:72-75`
- **Evidence:**
  - `CONTRIBUTING.md:173,175` marks **`website`** and **`lifecycle`** as Required ✅. Both `.github/workflows/ci.yml:7-11` and `deploy/update/RELEASE.md:72-75` state branch protection requires only `blood`, `infra`, `python`, `frontend`, and `docker` (`lifecycle` is an extra preview requirement, not a required `main` check).
  - `CONTRIBUTING.md:176` lists `qualify` as a job in `ci.yml`, but it lives in `.github/workflows/qualify-release.yml`.
  - `CONTRIBUTING.md:178` lists `fuzz` as a job in `ci.yml` running `blood test --fuzz 30s packages/runtime/ws_session`, but it lives in `.github/workflows/fuzz-nightly.yml:43` and runs `just fuzz-all 300`.
- **Suggested fix:** Sync the CI table in `CONTRIBUTING.md` with `.github/workflows/ci.yml` (add a separate "Other workflows" subsection for `qualify-release.yml`, `fuzz-nightly.yml`, `release*.yml`, `channels.yml`, `preview.yml`, `pages.yml`, `pr-lint.yml`).

### DXD-08 (P1) — `developer-quickstart.md` is missing from the website build and bounces readers to GitHub
- **Location:** `website/scripts/sync-docs.mjs:8-17`, `docs/guides/meta.json:5`, `docs/guides/steamdeck.md:64`, `docs/README.md:22,62`
- **Evidence:** Running `website/scripts/sync-docs.mjs` + `resolveRelativeLink()` across all 34 synced pages reports:
  ```text
  GH_FALLBACK: docs/guides/steamdeck.md:64 developer-quickstart.md -> https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/developer-quickstart.md
  GH_FALLBACK: docs/README.md:22 guides/developer-quickstart.md -> https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/developer-quickstart.md
  GH_FALLBACK: docs/README.md:62 guides/developer-quickstart.md -> https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/developer-quickstart.md
  { pages: 34, ok: 70, ghFallback: 25, errors: 0 }
  ```
- **Suggested fix:** Add `['docs/guides/developer-quickstart.md', 'guides/developer-quickstart.md']` to `website/scripts/sync-docs.mjs` (or merge it into the new Quickstart/Development structure) and list it in `docs/guides/meta.json`, updating `website/tests/sync-docs.test.ts` if assertions depend on exact file counts.

### DXD-09 (P1) — `wire-protocol.md` misstates `frontend_dir` resolution
- **Location:** `docs/architecture/wire-protocol.md:31` vs `apps/daemon/config.blood:135-146`
- **Evidence:** `wire-protocol.md:31` states: `ZERODECK_FRONTEND_DIR -> /opt/zerodeck/frontend -> <exe_dir>/../frontend, then, in debug builds only, frontend/dist -> <workspace>/frontend/dist`. Actual `apps/daemon/config.blood:135-146` checks `ZERODECK_FRONTEND_DIR` (returning `.None` if set to a non-existent/non-dir path!), then unconditionally checks `["frontend/dist", "/workspace/frontend/dist"]` in **all** builds. It does not check `/opt/zerodeck/frontend` or `<exe_dir>/../frontend`.
- **Suggested fix:** Update `wire-protocol.md:31` to match `apps/daemon/config.blood:135-146` (and note the fail-to-`None` behavior when `ZERODECK_FRONTEND_DIR` points at a missing directory).

### DXD-10 (P1) — `steamdeck.md` has out-of-order backup step and incomplete CLI table
- **Location:** `docs/guides/steamdeck.md:31-35,95-115,187,209,310`
- **Evidence:**
  1. Line 34 (`Before you start`, before install) tells users to run `sudo /home/.zerodeck/bin/zerodeckctl backup --output ~/zerodeck-settings-$(date +%F).tar.gz`, when `/home/.zerodeck/bin/zerodeckctl` does not exist yet! (And `zerodeck backup` requires no `sudo` per `apps/cli/cli.blood:61`.)
  2. The `zerodeck` command table (`:95-115`) omits 4 implemented subcommands present in `apps/cli/render.blood:25-39`: `restart`, `reset-cef`, `backup`, and `restore`.
  3. Line 187 writes bare `zerodeckctl steam-preflight` without `/home/.zerodeck/bin/` (even though `:91-93` notes it is not added to `PATH`), and `steam-preflight` is not wrapped by `zerodeck`.
  4. Line 209 runs `sudo /home/.zerodeck/bin/zerodeckctl doctor` immediately before `zerodeck doctor` (redundant, reversed order).
- **Suggested fix:** Move the `backup` note to an existing-install section (and prefer `zerodeck backup` without `sudo`). Add `restart`, `reset-cef`, `backup`, and `restore` to the command table. Consistently use `/home/.zerodeck/bin/zerodeckctl` when calling controller-only commands, and prefer `zerodeck doctor` as primary diagnostic.

### DXD-11 (P1) — Incomplete native prerequisites and Docker-only blind spot in `AGENTS.md`
- **Location:** `CONTRIBUTING.md:38-40,230-233`, `AGENTS.md:84-90`, `justfile:35`
- **Evidence:**
  - `CONTRIBUTING.md:230-233` omits `git` (required by `blood pkg fetch`), `libsodium-dev`, `libssl-dev`, and `just >= 1.59.0` (needed for `ZERODECK_NATIVE=1 just check`).
  - `CONTRIBUTING.md:38-40` cites Python 3.14 inside the images without mentioning `just py-matrix` (`justfile:35`) tests `3.10`, `3.11`, `3.12`, and `3.13` only.
  - `AGENTS.md:84-90` lists bare `blood check` and `blood test --engine native packages/runtime/ws_session` as required verification even though Docker is the default (§6) and bare `blood` is absent on Docker-only machines (e.g., this audit host).
- **Suggested fix:** Complete the native prerequisite list in `CONTRIBUTING.md`, note `py-matrix` covers `3.10–3.13` (while the dev image runs `3.14`), and add the `zerodeck-blood-dev:0.0.24` / `just check-blood` equivalent to `AGENTS.md` §7.

### DXD-12 (P1) — `docs-links` ignores bare `#anchor` links and `steamdeck.md` hardcodes 3 GitHub URLs
- **Location:** `apps/release/docs_links.blood:5`, `docs/guides/steamdeck.md:343,387,410`
- **Evidence:** `apps/release/docs_links.blood:5` explicitly documents: *"The checker ignores fenced code, inline code, HTML comments, absolute URLs and bare anchors."* Thus `just docs-links` cannot catch broken in-page TOC anchors (such as `README.md:20` or `wire-protocol.md:7-9`) or dead links written as full GitHub URLs (`docs/guides/steamdeck.md:343` `uninstall.sh`, `:387` `compatibility-matrix.md`, `:410` `SECURITY.md`). Those 3 links also bounce website visitors off the docs site to GitHub.
- **Suggested fix:** Convert `docs/guides/steamdeck.md:343,387,410` to relative links (matching `docs/README.md` and `CONTRIBUTING.md`). Follow up on `apps/release/docs_links.blood` to validate bare `#anchor` fragments with GFM slug rules.

### DXD-13 (P2) — Docs understate what `just check-blood`, `just check`, `just test`, and `dev-run.sh --check` run
- **Location:** `CONTRIBUTING.md:83-94,192-195`, `AGENTS.md:40`, `docs/guides/developer-quickstart.md:32`, `scripts/dev-run.sh:146-149`
- **Evidence:**
  - `justfile:119-123` shows `just check-blood` runs `_blood-lint`, `_blood-test` (native **and** VM lane via `BLOOD_TEST_VM=1 python3 tools/test-harness.py`), `_dto-check` (44-file parity), and `_blood-build` (all 7 apps) — not just "`_blood-lint` plus the native suite" (`CONTRIBUTING.md:192-195`, `AGENTS.md:40`).
  - `justfile:68-69` `just test` omits website tests (accurate in `CONTRIBUTING.md:88`, worth noting explicitly so contributors don't assume it runs `website`).
  - `scripts/dev-run.sh:146-149` runs bare `blood test --engine native`, bypassing `tools/test-harness.py` (so `BLOOD_TEST_SKIP_V1` skips count as passes) and omitting `check-graph.sh`, `check-license.sh`, and `check-version.sh`.
- **Suggested fix:** Update the descriptions in `CONTRIBUTING.md`, `AGENTS.md`, and `developer-quickstart.md` to match `justfile` exactly.

### DXD-14 (P2) — Missing troubleshooting notes and misleading container/perf snippets
- **Location:** `CONTRIBUTING.md:70,83`, `tools/blood/README.md:38,44,48`, `docs/architecture/performance-budget.md:81`
- **Evidence:**
  1. **Concurrent Blood cache contention (live failure observed in this audit):** running `docker run ... -v "$HOME/.cache/blood:/root/.cache/blood" ... blood check` alongside sibling containers sharing `$HOME/.cache/blood` exited **`2`** after **5m35s** with `error: source was superseded by a newer owner`. Not documented anywhere.
  2. **Disk & RAM footprint undocumented:** `just setup` builds two images (`zerodeck-dev:local` **3.86 GB** + `zerodeck-blood-dev:0.0.24` **1.54 GB** ≈ **5.4 GB**); `blood check` consumed **~934 MiB RSS** during this audit.
  3. **`tools/blood/README.md:38,44,48`** runs `zerodeck-blood-dev:0.0.24` without mounting `-v "$HOME/.cache/blood:/home/dev/.cache/blood"`, forcing repeated GitHub fetches or offline failures (unlike `:78-81`).
  4. **`CONTRIBUTING.md:70`** runs `blood build daemon.main -o /tmp/zd-daemon` inside a `--rm` container, discarding the built binary immediately on exit.
  5. **`docs/architecture/performance-budget.md:81`** omits `--release` (`blood build daemon.main -o /tmp/zd-daemon`), unlike `justfile:518` (`blood build --release daemon.main`), so readers measure a debug binary.
- **Suggested fix:** Consolidate (1)–(3) into a dedicated Troubleshooting page, fix `CONTRIBUTING.md:70` to output into `/workspace/.blood/bin/zerodeckd` (or mount `/tmp`), fix `tools/blood/README.md` examples to mount the cache, and add `--release` to `performance-budget.md:81`.

### DXD-15 (P2) — Toolchain/config drift (`rs` in `.editorconfig`, TypeScript version, dead env var, `dev-run.sh` UID/cache)
- **Location:** `.editorconfig:9`, `AGENTS.md:37,42,43`, `pnpm-workspace.yaml:9`, `Dockerfile:304`, `compose.yaml:108`, `scripts/dev-run.sh:117,122-133`
- **Evidence:**
  - `.editorconfig:9` still says `[*.{rs,py,toml}]` (missing `blood`), contradicting `AGENTS.md:37,43`.
  - `AGENTS.md:42` says `TypeScript ^7.0.2`, while `pnpm-workspace.yaml:9` pins `typescript: ^7.1.2`.
  - `Dockerfile:304` and `compose.yaml:108` export `ZERODECK_ALLOW_NON_LOOPBACK=1`, which is not read anywhere in `apps/` or `packages/`.
  - `scripts/dev-run.sh:117` builds `zerodeck-blood-dev:0.0.24` without `--build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)"` (unlike `justfile:46`), and falls back to `$XDG_CACHE_HOME/zerodeck-blood` instead of `$HOME/.cache/blood`.
- **Suggested fix:** Update `.editorconfig` and `AGENTS.md` (in follow-up PRs), remove or document `ZERODECK_ALLOW_NON_LOOPBACK`, and align `dev-run.sh` `docker build` args/cache path with `justfile`.

### DXD-16 (P2) — Pre-Blood / legacy wording and stale phrasing
- **Location:** `README.md:68`, `tools/blood/README.md:54,101`
- **Evidence:**
  - `README.md:68` juxtaposes Blood `0.0.24` Linux x86_64 size (`2.9 MiB`) with pre-Blood macOS arm64 numbers (`9.5 MiB` binary, `9.4 MiB` idle RSS) on the landing page.
  - `tools/blood/README.md:54` says `dev` cannot write `.blood/`, even though `:72` notes the in-checkout `.blood/` cache was removed in `0.0.23` (`just` only writes scratch binaries to `.blood/bin/`).
  - `tools/blood/README.md:101` writes "43/44 TS files" instead of "43 DTO files + `index.ts` = 44 generated TS files".
- **Suggested fix:** Keep pre-Blood reference numbers inside `performance-budget.md` only (show Blood `0.0.24` `2.9 MiB` on `README.md` with a note that startup/RSS re-measurement is pending), and tighten `tools/blood/README.md:54,101`.

### DXD-17 (P2) — `frontend/src/protocol/README.md` omits `just` DTO recipes
- **Location:** `frontend/src/protocol/README.md:10-16` vs `justfile:125-133,735-752`
- **Evidence:** Tells contributors to manually run `blood build dto_gen.main -o /tmp/zerodeck-dto-gen && /tmp/zerodeck-dto-gen`, omits Docker invocation, omits the 44-file parity assertion, and omits copying `.blood/dto-gen-out/*.ts` back to `frontend/src/protocol/generated/`. Canonical recipes `just check-protocol` and `just update-protocol` exist in `justfile:125-133`.
- **Suggested fix:** Replace the manual snippet with `just check-protocol` and `just update-protocol`, noting `ZERODECK_NATIVE=1` for native runs.

### DXD-18 (P2) — Fragmented quickstart and inconsistent CLI flag phrasing
- **Location:** `README.md`, `docs/guides/developer-quickstart.md`, `docs/guides/steamdeck.md`, `CONTRIBUTING.md`, `tools/blood/README.md`, `website/src/pages/{index,download}.astro`, `website/src/components/InstallSelector.astro`
- **Evidence:** Local-dev setup is repeated with slightly different wording/flags in 6+ files (`zerodeck update --check` in `README.md:79` / `steamdeck.md:247` vs `update --check-only` in `preview-descriptors.md:135`; `.dev-home` vs `.dev-homebrew`; no standalone Troubleshooting page). `docs/guides/steamdeck.md` mixes pre-release build-from-`main` instructions with managed-release commands that are not downloadable yet, increasing newcomer friction.
- **Suggested fix:** Adopt the consolidated documentation structure below.

## Proposed Contributor Documentation Structure

Target: **one canonical page per contributor journey**, synced to the website (`website/scripts/sync-docs.mjs` + `docs/guides/meta.json`), zero duplication, Steam Deck path first.

### Page-by-page plan & disposition

| Page | Status | Audience | Role |
|---|---|---|---|
| `README.md` | Slim | Everyone | Landing page + 3-line Quick Start linking to `docs/guides/quickstart.md` (no duplicated flag tables or pre-Blood metrics). |
| `docs/guides/quickstart.md` | **New** (replaces `developer-quickstart.md`) | Newcomers & Steam Deck contributors | Short, linear clone → build → test → run-locally guide (**Steam Deck section first**, desktop Linux/macOS second). Synced to website. |
| `docs/guides/development.md` | **New** (extracted from `CONTRIBUTING.md` + `tools/blood/README.md`) | Active contributors | Full local dev guide: Docker vs native Blood `0.0.24`, running `zerodeckd` **with** `frontend/dist` and Steam CEF, testing a sample plugin, `.dev-home` vs `.dev-homebrew`, focused `just` checks, DTO regen, QAM probe. Synced to website. |
| `docs/guides/troubleshooting.md` | **New** (consolidated from `developer-quickstart.md`, `steamdeck.md`, `tools/blood/README.md`, `CONTRIBUTING.md`) | Everyone | Symptom → cause → exact fix (SteamOS immutable root, port 1337 busy, missing `frontend/dist`, Blood cache ownership/contention, `source was superseded by a newer owner`, disk/RAM footprint, CEF/QAM debugging, `docs-links` limits). Synced to website. |
| `CONTRIBUTING.md` | Polish | Contributors | Concise PR workflow, clean-room MIT & security rules (aligned `std.crypto` rule), accurate CI table (matching `ci.yml` + separate workflows), links to `quickstart.md`, `development.md`, `troubleshooting.md`. |
| `docs/guides/steamdeck.md` | Trim & fix | Steam Deck end users | Managed-install user guide (fixed backup placement, full CLI table, relative links, clear pre-release banner consistent with `RELEASE.md`). Links to `quickstart.md` for building from `main`. |
| `docs/guides/developer-quickstart.md` | **Merge → delete** | — | Folded into `quickstart.md` + `troubleshooting.md`; update links in `README.md`, `docs/README.md`, `steamdeck.md`, `scripts/install.sh`. |
| `tools/blood/README.md` | Keep (technical image ref) | Toolchain maintainers | Add native Blood `0.0.24` install steps (URL + SHA-256 + `BLOOD_STD_STORE`), fix cache mounts, fix stale `.blood/` and "43/44 TS files" wording. |
| `frontend/src/protocol/README.md` | Keep (technical ref) | Protocol contributors | Point to `just check-protocol` / `just update-protocol`. |
| `AGENTS.md` | Minor fix | AI agents | Fix `trust_crypto` FFI line (`:39`), `TypeScript ^7.1.2` (`:42`), Docker alternative in §7 (`:84-90`), align `.editorconfig` reference (`:37,:43`). |

### Outlines with exact commands (verified to exist)

Every command below is paired with the file proving it exists at `8d5ca8e`:

1. **`docs/guides/quickstart.md`**
   - *Steam Deck (SteamOS) first:* explain immutable root (do not disable `steamos-readonly` for `pacman`), stop Decky Loader (port `1337`), clone, run `./scripts/dev-run.sh` (`scripts/dev-run.sh`), note API-only vs `frontend/dist`, Ctrl-C stop, cleanup of `./.dev-home`.
   - *Desktop Linux / macOS with Docker:*
     - `git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck` (`README.md:50-51`)
     - `just setup` (`justfile:44` — note ~5.4 GB disk for both images)
     - `just check-blood` (`justfile:119`)
     - `just dev` (`justfile:96` — note `./.dev-homebrew`)
     - `./scripts/dev-run.sh --check` (`scripts/dev-run.sh:29`)
     - `./scripts/dev-run.sh --port 1338 --home /tmp/zd-dev` (`scripts/dev-run.sh:25-27`)
   - *Verify it answers:*
     - `curl -fsS http://127.0.0.1:1337/healthz` (`apps/daemon/routes.blood` / `packages/contracts/routes.blood` / `justfile:391`)
     - `./.dev-home/bin/zerodeck --help` (`apps/cli/render.blood:24`)

2. **`docs/guides/development.md`**
   - *Container vs native matrix* (`ZERODECK_NATIVE=1`, `zerodeck-dev:local` vs `zerodeck-blood-dev:0.0.24`, `.dev-home` vs `.dev-homebrew`).
   - *Full local run including React panel:*
     - `just setup` (`justfile:44`)
     - `pnpm --dir frontend build` (`frontend/package.json:11`, run inside `just shell` (`justfile:107`) or with host `pnpm@12.29.0`)
     - `just dev` (`justfile:96`) or `./scripts/dev-run.sh` (`scripts/dev-run.sh`)
     - `just up` / `just logs` / `just down` / `just smoke` (`justfile:364-393`)
   - *Steam CEF & QAM probe (host Steam):*
     - `/home/.zerodeck/bin/zerodeckctl steam-preflight` (`apps/controller/main.blood:935`)
     - `pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive` (`frontend/scripts/qam-probe.ts:226-267`, `--port 8081` on some Deck builds)
   - *Focused checks & tooling:*
     - `just check` (`justfile:51`), `just ci` (`justfile:56`)
     - `just check-blood` (`justfile:119`), `just check-policy` (`justfile:136`), `just lint-infra` (`justfile:312`)
     - `just check-python` (`justfile:141`), `just py-test-on 3.10` (`justfile:180`), `just py-matrix` (`justfile:190`)
     - `just check-frontend` (`justfile:146`), `just check-website` (`justfile:151`), `just website` (`justfile:156`)
     - `just check-protocol` / `just update-protocol` (`justfile:125,130`)
     - `just test-lifecycle` / `just test-recovery` / `just test-privileged` (`justfile:78,89,325`)
     - `just fuzz packages/runtime/ws_session 60` (`justfile:330`), `just fuzz-all 30` (`justfile:335`)
     - `just docs-links` (`justfile:195`), `just perf` (`justfile:403`), `just perf-workload` (`justfile:409`)
     - `just check-runtime` with explicit `ZERODECK_BUILD_ID` & `ZERODECK_EXPECTED_BUILD_ID` (`justfile:420,599`, `.github/workflows/ci.yml:145-186`)
     - `./tools/check-graph.sh`, `./tools/check-license.sh`, `./tools/check-version.sh`, `./tools/check-sysroot-sync.sh` (`tools/`)
     - `docker run --rm --user "$(id -u):$(id -g)" -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood build daemon.main -o /workspace/.blood/bin/zerodeckd'` (`justfile:32,681`)

3. **`docs/guides/troubleshooting.md`**
   - Port `1337` already in use (Decky Loader / existing `zerodeckd`)
   - SteamOS immutable root / missing Docker or Blood `0.0.24`
   - No panel / 404 on `/frontend/bootstrap.js` (`frontend/dist` not built, or invalid `ZERODECK_FRONTEND_DIR`)
   - `error: source was superseded by a newer owner` (concurrent Blood runs sharing `$HOME/.cache/blood`; use isolated cache dir/volume)
   - Blood rejects cache inside checkout or owned by another UID (`DEV_UID`/`DEV_GID`, `ZERODECK_BLOOD_CACHE`)
   - `just check-runtime` fails with `set ZERODECK_EXPECTED_BUILD_ID`
   - `just qam-probe` fails with `unknown argument: --` or cannot reach host Steam CEF from container
   - Disk space (~5.4 GB for both dev images) and RAM (~934 MiB for `blood check`)
   - Untracked `.dev-home/` in `git status`
   - CEF states (`waiting_for_steam`, `safe_mode`, `disabled`, `native ES modules`) — moved/linked cleanly from `steamdeck.md`.

4. **`CONTRIBUTING.md`** — PR workflow, clean-room rules, corrected `std.crypto`/FFI rule, corrected CI table (5 required checks + separate workflows section), link to the 3 guides above.

## Follow-Up Worker Task Specs (disjoint file ownership)

Each bullet owns a non-overlapping set of files so workers can run in parallel without merge conflicts:

- **Task W1 — Quickstart & Troubleshooting guides + website sync**
  - *Owns:* `docs/guides/quickstart.md` (new), `docs/guides/troubleshooting.md` (new), `docs/guides/development.md` (new), `docs/guides/developer-quickstart.md` (delete), `docs/guides/meta.json`, `docs/README.md`, `website/scripts/sync-docs.mjs`, `website/tests/sync-docs.test.ts`.
  - *Scope:* Implement the 3-page layout above with Steam Deck first, full `frontend/dist` run steps, SteamOS immutable-root guidance, and every troubleshooting entry from `DXD-01`, `DXD-02`, `DXD-03`, `DXD-05`, `DXD-08`, `DXD-14`. Add all 3 pages to `sync-docs.mjs` and `meta.json`.
  - *Verify:* `just check-website`, `just docs-links`.

- **Task W2 — `CONTRIBUTING.md`, `README.md`, and `AGENTS.md` alignment**
  - *Owns:* `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `.editorconfig`.
  - *Scope:* Fix `DXD-03` (`just check-runtime`), `DXD-04` (consistent release-status statement), `DXD-06` (`std.crypto` ban + `trust_crypto` FFI), `DXD-07` (CI table vs `ci.yml` + separate workflows), `DXD-11` (native prereqs + Docker alternative in `AGENTS.md` §7 + `py-matrix` 3.10–3.13), `DXD-13` (`just check-blood` scope), `DXD-14` (`-o /workspace/.blood/bin/zerodeckd`), `DXD-15` (`.editorconfig` `blood`, `AGENTS.md` `TypeScript ^7.1.2`), `DXD-16` (drop pre-Blood metrics from `README.md`), link to `quickstart.md` / `development.md` / `troubleshooting.md`.
  - *Verify:* `./tools/check-graph.sh`, `./tools/check-version.sh`, `just docs-links`.

- **Task W3 — `docs/guides/steamdeck.md` & `deploy/update/` release-status consistency**
  - *Owns:* `docs/guides/steamdeck.md`, `deploy/update/README.md`, `deploy/update/RELEASE.md`, `website/src/pages/download.astro`, `website/src/pages/index.astro`, `website/src/components/InstallSelector.astro`, `website/src/pages/llms.txt.ts`, `website/src/pages/llms-full.txt.ts`.
  - *Scope:* Fix `DXD-04` (one consistent statement distinguishing historical pre-Blood `v0.1.x` releases from unpublished Blood releases across all files), `DXD-10` (move `backup` out of `Before you start`, add `restart`/`reset-cef`/`backup`/`restore` to CLI table, use full path for `zerodeckctl steam-preflight`, prefer `zerodeck doctor`), `DXD-12` (replace 3 absolute GitHub URLs with relative links), update `developer-quickstart.md` link to `quickstart.md`.
  - *Verify:* `just check-website`, `just docs-links`.

- **Task W4 — Technical reference docs (`wire-protocol`, `qam-probe`, `performance-budget`, `tools/blood`, `protocol`)**
  - *Owns:* `docs/architecture/wire-protocol.md`, `docs/architecture/qam-probe.md`, `docs/architecture/performance-budget.md`, `tools/blood/README.md`, `frontend/src/protocol/README.md`.
  - *Scope:* Fix `DXD-09` (`frontend_dir` resolution chain), `DXD-03` (`qam-probe` invocation without `--`, host-mode CEF note, `/workspace` output path), `DXD-14` (`--release` in `performance-budget.md:81`, cache mount in `tools/blood/README.md:38,44,48`), `DXD-02` (native Blood `0.0.24` install snippet in `tools/blood/README.md`), `DXD-16` (`.blood/` & "43 DTO files + `index.ts`"), `DXD-17` (`just check-protocol` / `just update-protocol`).
  - *Verify:* `just docs-links`.

- **Task W5 — Small DX script/repo fixes surfaced by the audit (code, not docs)**
  - *Owns:* `.gitignore`, `scripts/dev-run.sh`, `Dockerfile`, `compose.yaml`, `apps/release/docs_links.blood`.
  - *Scope:* Add `.dev-home/` to `.gitignore` (`DXD-05`); align `scripts/dev-run.sh` `DEV_UID`/`DEV_GID` build args, cache dir, optional `frontend/dist` build or clear message, and `--check` harness (`DXD-01`, `DXD-13`, `DXD-15`); remove unused `ZERODECK_ALLOW_NON_LOOPBACK` or wire it (`DXD-15`); validate bare `#anchor` links in `apps/release/docs_links.blood` (`DXD-12`).
  - *Verify:* `just ci` (touches `Dockerfile`/`compose.yaml`).
