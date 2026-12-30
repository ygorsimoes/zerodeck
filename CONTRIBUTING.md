# Contributing to ZeroDeck

Thank you for helping build ZeroDeck. This guide covers the development environment, the checks that
gate a merge, the commit conventions and the clean-room rules.

## Quick start

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup      # once: build the pinned dev and Blood images and install workspace dependencies
just check      # Blood, policy, Python, frontend, website and release checks
just dev        # build and run zerodeckd via ./scripts/dev run on 127.0.0.1:1337
```

Read [`AGENTS.md`](AGENTS.md) before working as an AI coding agent. For step-by-step local setup,
Steam Deck details and common errors, see the [Quickstart](docs/guides/quickstart.md),
[Development](docs/guides/development.md) and [Troubleshooting](docs/guides/troubleshooting.md)
guides. The [documentation map](docs/README.md) lists the canonical page for every topic.

## Core principles

1. **Clean-room MIT only.** ZeroDeck is licensed under the [MIT License](LICENSE). Do not copy,
   adapt or paste GPL-licensed code or text from `decky-loader` or other copyleft sources. Work from
   the public contracts in [`docs/architecture/`](docs/architecture).
2. **Security by default.** Never weaken `SafePath`, atomic writes, Zip-Slip validation, SHA-256
   enforcement, privilege dropping or CORS/CSRF protections. The
   [threat model](docs/architecture/threat-model.md) explains what each boundary protects.
3. **Minimal FFI.** Blood domain packages stay pure (`caps: []`); native shims live only in
   `packages/platform/*` and the audited `packages/lifecycle/trust_crypto` boundary with explicit
   `ffi.symbols` and `allow_ffi` grants. `pkg/tls`, `pkg/jwt`, `pkg/bls`, `pkg/secp256k1` and
   `std.crypto` are banned across the entire graph (no exceptions); `trust_crypto` holds the
   isolated libsodium Ed25519 boundary (`sodium_ed25519.c`), as enforced by `zerodeck-policy graph`
   (`just check-policy` / `just check-blood`).
4. **Respectful collaboration.** Participation is governed by the
   [Code of Conduct](CODE_OF_CONDUCT.md).

### Comments

- Start every source file with a module header: a `///` block before `namespace` in Blood, a
  module docstring in Python, or a top-of-file comment in TypeScript, JavaScript and shell. State
  the file's responsibility, its public contract, and any invariant or security boundary it owns.
- Document every `pub` item in Blood with `///`, exported TypeScript APIs with JSDoc
  (`/** ... */`), and public Python functions and classes with docstrings.
- Explain **why**, not what: invariants, ordering constraints, protocol or compatibility
  constraints, failure modes and safety reasoning. Keep comments short and precise.
- No commented-out code and no stale references to files or versions that no longer exist (such as
  old Rust-era `crates/...` paths). Do not leave `TODO` or `FIXME` without an owner and a reason,
  and update the comment whenever the code changes.
- Write comments in English. Prefer linking the relevant ADR or architecture page to duplicating a
  long explanation.
- Keep existing good comments: this standard applies to new and edited code and to the sweep, not
  to churning correct comments.

## Development environment

Docker is the default way to develop ZeroDeck. The `dev` stage of the root
[`Dockerfile`](Dockerfile) (`zerodeck-dev:local`) provides Blood 0.0.28 with Clang/lld 21.1.8,
Python 3.14 with `ruff` and `pyright`, Node 26 with pnpm 12.29.0, `git-cliff`, Playwright and `just`.
The Blood-only image built from [`tools/blood/Dockerfile`](tools/blood/Dockerfile)
(`zerodeck-blood-dev:0.0.28`) carries Blood 0.0.28, Clang/lld 21.1.8, Python 3.14, `git` and the
glibc 2.36 link sysroot (the `release` stage adds `gh`); the `blood` CI job and the Blood release
helpers use it. CI runs the
same recipes in the same images, so a green `just check` locally means a green required check in
CI. (`just py-matrix` tests the worker host on Python `3.10`, `3.11`, `3.12` and `3.13`.)

| Tool | Requirement |
|---|---|
| [Docker](https://docs.docker.com/engine/) | Engine or Desktop with Compose v2.20 or newer |
| [`just`](https://just.systems) | 1.59.0 or newer |

That is all. Run `just` to list every recipe.

### Build and test in Blood

Build the pinned image and run the workspace checks directly:

```bash
docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
  -t zerodeck-blood-dev:0.0.28 -f tools/blood/Dockerfile tools/blood

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.28 sh -lc 'blood check'

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.28 sh -lc 'blood test --engine native'

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.28 sh -lc 'mkdir -p .blood/bin && blood build daemon.main -o /workspace/.blood/bin/zerodeckd'
```

The image does not bake fetched Blood packages (`package.lock`). Run `blood pkg fetch` once inside
the container or mount the host cache (`$HOME/.cache/blood` as `/home/dev/.cache/blood`, matching the
`dev` user built with your host UID/GID). Blood 0.0.28 rejects a package cache inside the checkout
and ignores a cache directory owned by another user; keep the mounted cache outside the checkout
and owned by the container user. Privileged tests use their own root-owned cache (`just
test-privileged` mounts a dedicated named volume at `/root/.cache/blood`).

### Everyday commands

```bash
just setup          # once (and after toolchain changes): build the dev and Blood images, install workspace deps
just check          # Blood check/tests/builds, policy tools, Python, frontend, website and release checks
just ci             # everything CI runs: check + Python matrix + infra lint + smoke + test-privileged
just fmt            # format frontend and website code
just lint           # lints only
just test           # tests only (Blood native + VM, Python worker host, frontend; excludes website)
just website         # Astro/Fumadocs development server on 127.0.0.1:4321
just check-website   # website lint, typecheck, build and Playwright tests
just test-website    # website unit and Playwright tests against the static build
just website-build   # build the static website into website/dist
just dev            # run zerodeckd via ./scripts/dev run (dev home ./.dev-home)
just dev-smoke      # smoke-test ./scripts/dev end to end
just shell          # shell inside the dev container
just clean          # stop the dev daemon and remove ./.dev-home, containers, volumes, .blood and .dev-homebrew
```

Focused checks:

```bash
blood check                                   # Blood workspace check
blood test --engine native                    # full native test suite
blood test --engine native packages/runtime/ws_session
blood lint                                    # advisory style checks only (not part of the gate)
blood build daemon.main -o .blood/bin/zerodeckd  # build the daemon binary
blood pkg fetch                               # populate the package cache when missing
just check-policy                             # zerodeck-policy graph/license, versions check, symbol-floor tests, badge check
just check-release-versions                   # declared version markers (zerodeck-release versions check)
just check-protocol                           # regenerate 44 TS DTO files and diff against committed goldens
just test-lifecycle                           # native suites: apps/installer, apps/recover, 13/14 packages/lifecycle/* (omits state)
just test-recovery                            # independent journal and zerodeck-recover tests
just test-qualification                       # exact release archives; linux/x86_64 only
just test-privileged                          # root-only tests (privilege drop, worker reaping, root plugin ownership)
just check-python                             # ruff, strict pyright, unittest
just py-test-on 3.10                          # Python worker host tests on one interpreter
just py-matrix                                # ...on every supported interpreter: 3.10, 3.11, 3.12, 3.13
just check-frontend                           # biome, tsc, build, build:e2e, node tests
just lint-infra                               # version pins, sysroot sync, compose config, actionlint, zizmor, hadolint
blood test --fuzz 10s packages/runtime/ws_session  # seeded fuzz campaign
```

Blood 0.0.28 has no line-coverage tool equivalent to LLVM coverage; coverage is tracked through
the per-package test inventory and `pkg/verify` property/model tests instead.

The shipped runtime image and release archive:

```bash
just up / just down / just logs   # hardened container on 127.0.0.1:1337
just smoke                        # build, wait until healthy, probe /healthz, stop
ZERODECK_BUILD_ID="local-$(git rev-parse --short HEAD)"
docker build --target runtime -t zerodeck:runtime \
  --build-arg ZERODECK_BUILD_ID="${ZERODECK_BUILD_ID}" \
  --build-arg ZERODECK_REQUIRE_BUILD_ID=1 .
ZERODECK_EXPECTED_BUILD_ID="${ZERODECK_BUILD_ID}" just check-runtime v0.1.0  # smoke + both release archives
just dist v0.1.0                  # release tarballs + SHA256SUMS into dist/
```

### Dev Containers

[`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json) opens the repository inside the
same `dev` service for VS Code ("Reopen in Container"), GitHub Codespaces or any Dev Containers
client. Biome, ruff, pyright and the Just syntax extension run against the pinned toolchain, and
`just <recipe>` in its terminal runs directly.

### How the container works

- Your checkout is bind-mounted at `/workspace`; `.blood/`, `node_modules/` and the pnpm store live
  in named Docker volumes, so host builds never mix with Linux ones and rebuilds stay incremental.
  `just clean` drops those volumes. CI points the dev cache mounts at cached host directories outside
  the checkout, under `$HOME/.cache/zerodeck-ci`; the `dev-image` action owns those paths, and the
  `blood-image` action caches the Blood package store at `~/.cache/blood` outside the checkout.
  Root containers use a separate root-owned cache volume, never the dev cache.
- The container user takes your UID/GID, so files it writes (formatting, `frontend/dist`) stay yours.
  Dev containers run without Linux capabilities and with `no-new-privileges`.
- Each public recipe forwards to a private `_recipe`: in Docker by default, directly when
  `ZERODECK_NATIVE=1` is set or when already inside the container.
- The `dev` container uses your machine's native architecture for speed; the Blood `0.0.28` image
  (`tools/blood/Dockerfile`) and `Dockerfile`'s `blood` stage are `linux/amd64` only. The Steam Deck
  is `x86_64`; use `DOCKER_DEFAULT_PLATFORM=linux/amd64 just check` on Apple Silicon.
- Blood builds use Ubuntu 26.04 (Clang/lld 21.1.8, glibc 2.43, OpenSSL 3.5.5) and are gated by
  `tools/check-symbol-floor.sh` (`readelf -V`) against the `debian:bookworm-slim` runtime floor
  (`GLIBC <= 2.36` with `DT_RELR`, `OPENSSL <= 3.0.9`, no `GLIBCXX`).

### CI

[`.github/workflows/ci.yml`](.github/workflows/ci.yml) runs one `just` recipe per job. Jobs use the
`dev` image built by [`.github/actions/dev-image`](.github/actions/dev-image/action.yml) or the
pinned Blood image built by [`.github/actions/blood-image`](.github/actions/blood-image/action.yml);
the `website` and `docker` jobs use [`.github/actions/web-deps`](.github/actions/web-deps/action.yml),
and `infra` needs no dev image. `dev-image` owns the `$HOME/.cache/zerodeck-ci` paths and exports them
to later steps. Jobs marked **required** gate merges into `main`; the existing job ids stay stable
for branch protection, with the `blood` job running the Blood verification.

| Job | Recipe | Required on `main` |
|---|---|:---:|
| `blood` | `just check-blood` — `_blood-lint` (`_policy-check` + `blood check`), `_blood-test` (native + VM lanes), `_dto-check`, `_blood-build` (7 shipped app binaries; `apps/policy` is built in `_policy-check`) and `_release-security-check` | ✅ |
| `infra` | `just lint-infra` — toolchain pins, tool unit tests, sysroot sync, compose config, actionlint, zizmor and hadolint | ✅ |
| `python` (after `python-tests`) | `just check-python` + `just check-release-scripts` + `just dev-smoke` (requires `python-tests` matrix `3.10–3.13`) | ✅ |
| `frontend` | `just check-frontend` | ✅ |
| `docker` | runtime image build, `just build-browser-harness`, `just check-runtime <tag>`, exports the `ci-package` artifact | ✅ |
| `website` | `ZERODECK_NATIVE=1 just check-website` | |
| `lifecycle` (after `docker`) | `just test-lifecycle` (native suites: `apps/installer`, `apps/recover`, 13/14 `packages/lifecycle/*`), `just test-recovery`, and `just test-qualification` on the `ci-package` artifact (extra preview requirement, not a required `main` check) | |
| `privileged` | `just test-privileged` | |

### Other workflows

| Workflow | Purpose |
|---|---|
| [`.github/workflows/qualify-release.yml`](.github/workflows/qualify-release.yml) | Generates `release-qualification/v2` evidence from the protected `main` harness for candidate archives |
| [`.github/workflows/fuzz-nightly.yml`](.github/workflows/fuzz-nightly.yml) | Runs `just fuzz-all 300` nightly (`packages/platform/archives`, `packages/runtime/ws_session`) |
| [`.github/workflows/release.yml`](.github/workflows/release.yml) → `release-pipeline.yml` | Tag-based release train (`prepare`, `release`, `publish`) |
| [`.github/workflows/channels.yml`](.github/workflows/channels.yml) | Signs and publishes `stable`, `beta` and `testing` channel documents from protected `main` |
| [`.github/workflows/preview.yml`](.github/workflows/preview.yml) | Manual preview publisher for approved same-repository PRs |
| [`.github/workflows/pages.yml`](.github/workflows/pages.yml) | Builds and deploys the documentation website on `main` |
| [`.github/workflows/pr-lint.yml`](.github/workflows/pr-lint.yml) | Validates Conventional Commit PR titles |

`just check-runtime` starts the packaged image with a disposable home owned by the image's own
unprivileged user, checks the authenticated `/readyz` build identity and frontend, calls a Python
worker over the same WebSocket route the frontend uses, then repeats with a fixture whose handler
must fail with its own exception. Daemon logs are printed when it fails. Archive packaging,
qualification and the release / preview / channel publishing jobs are wired to `apps/release`.
The CI `docker` job exports the packaged archives as the `ci-package` artifact; the `lifecycle`
job downloads it, verifies `SHA256SUMS.txt`, and runs `just test-lifecycle` (unit/integration
suites on `apps/installer`, `apps/recover`, and 13/14 `packages/lifecycle/*`, omitting `state`),
`just test-recovery`, and `just test-qualification` (the packaged harness consuming `ci-package`). Packaged qualification also runs in `qualify-release.yml` on the
candidate archives. The online `install.sh` channel/exact/preview selection is active and verifies
signed metadata and bounded downloads before the host transaction.

The `infra` job runs `just lint-infra` (Blood pin check, tool unit tests, glibc-sysroot sync,
compose config, actionlint, zizmor and hadolint) without building a dev image. The `blood` job runs
`just check-blood`: `_blood-lint` (`_policy-check` = `zerodeck-policy graph`,
`zerodeck-policy license`, `zerodeck-release versions check` and `tools/test-check-symbol-floor.py`,
plus `blood check`), `_blood-test` (native **and** VM lanes via `tools/test-harness.py`),
`_dto-check` (44-file TS parity), `_blood-build` (7 shipped app binaries; `apps/policy` is built in `_policy-check`) and `_release-security-check`
(`deploy/update/tests/security_w4_install_manifest_binding.sh`). The local `just check-policy` recipe
runs the same `_policy-check` plus the website badge check. `blood lint` is advisory only
and outside the gate: Blood 0.0.28 reports style advisories and exits non-zero, so do not use it
as a merge gate.
Because `package.lock` (Blood 0.0.28) has no license field, `package-licenses.json` is the reviewed
metadata snapshot for each locked dependency; `zerodeck-policy license` fails closed if a locked
entry has no license, a license outside the AGENTS §1 SPDX allowlist (`MIT`, `Apache-2.0`,
`BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CDLA-Permissive-2.0`), an unknown
source URL, a non-40-hex commit, a non-`blake3` 64-hex hash, a mutable/wildcard ref, or metadata
that disagrees with the lock.

### Updating tools and dependencies

- **Dependabot** opens weekly PRs (after a 7-day cooldown) for npm, pip, GitHub Actions and Docker
  base images. It does not bump the Blood toolchain, `just` or the pinned tools.
- **Tools pinned in `Dockerfile` and `tools/blood/Dockerfile`** (Blood 0.0.28, just, git-cliff,
  ruff, pyright, pnpm, Playwright and gh) are bumped by hand: change the `ARG …_VERSION` and, for
  downloaded binaries, the matching `ARG …_SHA256_*` digest. The build fails closed on a mismatch.
  The duplicated `glibc-sysroot` stage and sysroot copy/rewrite block must stay in sync;
  `tools/check-sysroot-sync.sh` (run by `just lint-infra`) fails if they diverge.
- **Blood:** bump the single pin in [`tools/blood/toolchain.env`](tools/blood/toolchain.env) with
  `just blood-upgrade <version>` (see
  [Upgrading the pinned Blood toolchain](#upgrading-the-pinned-blood-toolchain)); never edit the
  version or digest literals in `Dockerfile`, `tools/blood/Dockerfile`, `justfile`, `scripts/dev.sh`
  or `.github/actions/blood-image` by hand. **pnpm:** `package.json` (`packageManager`) and the
  `Dockerfile`. **just:** `JUST_VERSION` and the `just@` pins in `.github/`. `just lint-infra` fails
  when these drift.
- GitHub Actions are pinned by full commit SHA with the version in a comment, and workflow
  permissions are granted per job (`zizmor` enforces it).

### Upgrading the pinned Blood toolchain

[`tools/blood/toolchain.env`](tools/blood/toolchain.env) is the single source of truth for the
pinned Blood compiler (version, x86_64/aarch64 SHA-256 digests and commit). Every consumer reads it
and `just lint-infra` fails closed on drift. Bump it with the tested tool:

```bash
just blood-pin                    # show the pinned version, digests, commit and image tag
just blood-upgrade 0.0.28         # rewrite the pin, workspace.blood and the prose allowlist
# offline: python3 tools/blood-pin.py upgrade 0.0.28 --sums-file SHA256SUMS.txt
```

Then follow the printed next steps: rebuild both images (`just setup` or the two `docker build`
commands), run `blood pkg update` in the new image, run
`python3 tools/blood-pin.py sync-licenses`, run `just check-blood`, `just check-policy` and
`just lint-infra`, and regenerate the badge (`node website/scripts/generate-badge.mjs`). See
[`tools/blood/README.md`](tools/blood/README.md#re-pinning-the-toolchain) for what the tool rewrites,
skips and reports as leftovers.

### Running natively

If you prefer not to use Docker (`just setup`), set `ZERODECK_NATIVE=1` to run the same recipes on
your own toolchain:

```bash
ZERODECK_NATIVE=1 just check
```

Native prerequisites:

- **Blood `0.0.28`** (`blood-0.0.28-linux-x86_64.tar.gz`, verified against `BLOOD_SHA256_AMD64` in
  `tools/blood/toolchain.env`; export `BLOOD_STD_STORE` pointing at the extracted `std-store`, see
  [`tools/blood/README.md`](tools/blood/README.md) and [`tools/blood/Dockerfile`](tools/blood/Dockerfile))
- **`git`** (required by `blood pkg fetch`/`update`/`lock`)
- **Clang >= 16** (with `lld`)
- **`libsodium-dev` and `libssl-dev`** (OpenSSL 3 headers; `libsodium` is required by `zerodeckctl`,
  `zerodeck-install`, `zerodeck-release` and `zerodeck-signer`)
- **`just` >= 1.59.0** (optional for `./scripts/dev`; required for `just` recipes)
- **Node 26+** with **`pnpm@12.29.0`** (never `npm` or `yarn`)
- **Python >= 3.10** (`just py-matrix` tests `3.10`, `3.11`, `3.12` and `3.13`; the dev image ships `3.14`)

Run `blood pkg fetch` once to populate `$HOME/.cache/blood`. Recipes that are Docker by nature
(`lint-infra`, `py-test-on`, `py-matrix`, `smoke`, `up`, `dist`) still need Docker.

## Documentation

- [`README.md`](README.md) is the project landing page; [`docs/README.md`](docs/README.md) is the
  documentation map. Add a link there when you add a page.
- User-facing procedures belong in the [Steam Deck guide](docs/guides/steamdeck.md); architecture,
  wire contracts and security details belong under [`docs/architecture/`](docs/architecture) and
  [`SECURITY.md`](SECURITY.md). Do not duplicate a procedure across the README, guide and runbook.
- `just docs-links` (which runs `zerodeck-release docs-links check`) checks relative Markdown links,
  fragments against local Markdown headings, and required pages. It ignores fenced code, inline
  code, HTML comments, absolute URLs and bare `#anchor` links — verify in-page TOC anchors manually
  when renaming headings. Run it after moving, renaming or adding a referenced page or heading.
  `just test-release-package <archive>` runs the same link check against the documentation packaged
  inside a manual archive.
- Architecture decisions are recorded as ADRs in [`docs/architecture/adr/`](docs/architecture/adr).
  Do not rewrite an accepted ADR; add a new one and list it in the ADR index.
- The published site (`website/`) is an Astro + Fumadocs build that copies the canonical markdown
  through `website/scripts/sync-docs.mjs` and groups it with `meta.json` files next to the
  sources (`docs/meta.json`, `docs/guides/meta.json`, `docs/architecture/meta.json`,
  `docs/architecture/adr/meta.json`). A `meta.json` supports `title`, `icon`, `defaultOpen`,
  `pagesIndex` and an ordered `pages` list — a name selects a sibling page or folder, `...` keeps
  the remaining entries in alphabetical order, `!name` hides one, and `---Label---` inserts a
  separator. Keep `"..."` in folders where new pages should appear automatically. Sidebar icons
  come from the small allowlist in `website/src/lib/source.ts` (`book-open`, `layers`,
  `scroll-text`); add an SVG path list there to use a new one. Page slugs come from the file
  paths, so moving a page changes its URL — update links and the manifest tests.

## Pull requests and commits

This repository uses squash merging and [Conventional Commits](https://www.conventionalcommits.org).
A maintainer cuts a release on demand from the **Release** workflow; there is no release PR.

### PR titles

Every PR title follows `<type>(<optional scope>): <short imperative summary>` and is validated by
[`pr-lint`](.github/workflows/pr-lint.yml). Common types:

- `feat(server): add plugin hot-reload endpoint` — feature release
- `fix(core): reject symlink escapes in archive extraction` — patch release
- `perf(platform): avoid an extra stat in SafePath` — patch release
- `docs(readme): document the Steam Deck installer` — documentation
- `refactor`, `test`, `build`, `ci`, `chore` — kept out of user-facing release notes
- A breaking change appends `!` (for example `feat(protocol)!: ...`) or includes a
  `BREAKING CHANGE:` footer.

### Before opening a PR

1. Search [existing issues](https://github.com/ygorsimoes/zerodeck/issues) and read the relevant
   reference page before changing a wire or IPC contract.
2. Run `just check` and confirm every check passes. If you touched the `Dockerfile`, `compose.yaml`,
   the `justfile` or `.github/`, run `just ci`.
3. Fill in the [pull request template](.github/pull_request_template.md), including the exact
   commands you ran and any optional on-device evidence.
4. Keep the PR focused and small enough to review clearly.

## Releases

No Blood-based ZeroDeck release has been published yet; historical `v0.1.x` tags/releases predate
the Blood rewrite.

Do not edit version numbers in `VERSION`, `package.blood`, `hosts/python/pyproject.toml`,
`frontend/package.json` or `Dockerfile` by hand. The release train owns the version, the tag and the
changelog.

A maintainer runs **Actions → Release** with an operation and a channel:

- `prepare` builds and qualifies a draft candidate without publishing it;
- `release` builds, qualifies and publishes;
- `publish` publishes an already prepared candidate without rebuilding.

The cut creates a tag-only release commit (nothing is pushed to `main`), a GitHub draft and an
attested `candidate.json`; the pipeline only accepts a dispatch at `refs/tags/<tag>`, reuses valid
candidates, records the release profile, publishes only immutable qualified bytes and promotes
`stable`/`beta`/`testing` monotonically. Release planning ignores preview tags and mutable releases,
and channel signing runs only from protected `main`. The complete contract, including retries,
provenance and recovery, is in [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md).
