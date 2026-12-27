# Contributing to ZeroDeck

Thank you for helping build ZeroDeck. This guide covers the development environment, the checks that
gate a merge, the commit conventions and the clean-room rules.

## Quick start

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup      # once: build the pinned dev image and install frontend dependencies
just check      # Blood, Python, frontend, website and release checks
just dev        # run zerodeckd from source on 127.0.0.1:1337
```

Read [`AGENTS.md`](AGENTS.md) before working as an AI coding agent. The
[documentation map](docs/README.md) lists the canonical page for every topic.

## Core principles

1. **Clean-room MIT only.** ZeroDeck is licensed under the [MIT License](LICENSE). Do not copy,
   adapt or paste GPL-licensed code or text from `decky-loader` or other copyleft sources. Work from
   the public contracts in [`docs/architecture/`](docs/architecture).
2. **Security by default.** Never weaken `SafePath`, atomic writes, Zip-Slip validation, SHA-256
   enforcement, privilege dropping or CORS/CSRF protections. The
   [threat model](docs/architecture/threat-model.md) explains what each boundary protects.
3. **Minimal FFI.** Blood domain packages stay pure (`caps: []`); native shims live only in
   `packages/platform/*` with explicit symbols and `allow_ffi` grants. Keep `std.crypto` isolated to
   `packages/lifecycle/trust_crypto` and `pkg/tls` out of production paths, as enforced by
   `tools/check-graph.sh`.
4. **Respectful collaboration.** Participation is governed by the
   [Code of Conduct](CODE_OF_CONDUCT.md).

## Development environment

Docker is the default way to develop ZeroDeck. The `dev` stage of the root
[`Dockerfile`](Dockerfile) (`zerodeck-dev:local`) provides Blood 0.0.24 with Clang/lld 21.1.8,
Python 3.14 with `ruff` and `pyright`, Node 26 with pnpm 12.29.0, `git-cliff`, Playwright and `just`.
The Blood-only image built from [`tools/blood/Dockerfile`](tools/blood/Dockerfile)
(`zerodeck-blood-dev:0.0.24`) carries Blood 0.0.24, Clang/lld 21.1.8, Python 3.14, `git`, `gh` and
the glibc 2.36 link sysroot; the `blood` CI job and the Blood release helpers use it. CI runs the
same recipes in the same images, so a green `just check` locally means a green required check in
CI.

| Tool | Requirement |
|---|---|
| [Docker](https://docs.docker.com/engine/) | Engine or Desktop with Compose v2.20 or newer |
| [`just`](https://just.systems) | 1.59.0 or newer |

That is all. Run `just` to list every recipe.

### Build and test in Blood

Build the pinned image and run the workspace checks directly:

```bash
docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
  -t zerodeck-blood-dev:0.0.24 -f tools/blood/Dockerfile tools/blood

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood check'

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood test --engine native'

docker run --rm -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD":/workspace -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood build daemon.main -o /tmp/zd-daemon'
```

The image does not bake fetched Blood packages (`package.lock`). Run `blood pkg fetch` once inside
the container or mount the host cache (`$HOME/.cache/blood` as `/home/dev/.cache/blood`, matching the
`dev` user built with your host UID/GID). Blood 0.0.24 rejects a package cache inside the checkout
and ignores a cache directory owned by another user; keep the mounted cache outside the checkout
and owned by the container user. Privileged tests use their own root-owned cache (`just
test-privileged` mounts a dedicated named volume at `/root/.cache/blood`).

### Everyday commands

```bash
just setup          # once (and after toolchain changes): build the dev image, install workspace deps
just check          # Blood check, Python lint/tests, frontend, website and release checks
just ci             # everything CI runs: check + Python matrix + infra lint + lifecycle/recovery + smoke + test-privileged
just fmt            # format frontend code
just lint           # lints only
just test           # tests only (Blood, Python worker host, frontend)
just website         # Astro/Fumadocs development server on 127.0.0.1:4321
just check-website   # website lint, typecheck, build and Playwright tests
just website-build   # build the static website into website/dist
just dev            # run zerodeckd from source on 127.0.0.1:1337
just shell          # shell inside the dev container
just clean          # drop the dev containers and their cache volumes
```

Focused checks:

```bash
blood check                                   # Blood workspace check
blood test --engine native                    # full native test suite
blood test --engine native packages/runtime/ws_session
blood lint                                    # advisory style checks only (not part of the gate)
blood build daemon.main -o /tmp/zd-daemon     # build the daemon binary
blood pkg fetch                               # populate the package cache when missing
./tools/check-graph.sh                        # package graph, capabilities and FFI policy
./tools/check-version.sh                      # declared version markers
just test-lifecycle                           # packaged fixture with the real daemon and controller
just test-recovery                            # independent journal and zerodeck-recover tests
just test-qualification                       # exact release archives; linux/x86_64 only
just test-privileged                          # root-only tests (privilege drop, worker reaping, root plugin ownership)
just check-python                             # ruff, strict pyright, unittest
just py-test-on 3.10                          # Python worker host tests on one interpreter
just py-matrix                                # ...on every supported interpreter: 3.10, 3.11, 3.12, 3.13
just check-frontend                           # biome, tsc, vite build, node tests
just lint-infra                               # version pins, sysroot sync, compose config, actionlint, zizmor, hadolint
blood test --fuzz 10s packages/runtime/ws_session  # seeded fuzz campaign
```

Blood 0.0.24 has no line-coverage tool equivalent to LLVM coverage; coverage is tracked through
the per-package test inventory and `pkg/verify` property/model tests instead.

The shipped runtime image and release archive:

```bash
just up / just down / just logs   # hardened container on 127.0.0.1:1337
just smoke                        # build, wait until healthy, probe /healthz, stop
just check-runtime v0.1.7   # packaged smoke (WebSocket RPC) + both release archives
just dist v0.1.7          # release tarballs + SHA256SUMS into dist/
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
- Containers use your machine's native architecture for speed. The Steam Deck is `x86_64`; use
  `DOCKER_DEFAULT_PLATFORM=linux/amd64 just check` to test that architecture on Apple Silicon.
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

| Job | Recipe | Required |
|---|---|:---:|
| `blood` | Blood check and native tests, including package graph, version markers and lock license/source policy | ✅ |
| `infra` | `just lint-infra` — toolchain pins, sysroot sync, compose config, actionlint, zizmor and hadolint | ✅ |
| `python` (after `python-tests`) | `just check-python` + `just check-release-scripts` + `just py-test-on <3.10–3.13>` | ✅ |
| `frontend` | `just check-frontend` | ✅ |
| `website` | `just check-website` | ✅ |
| `docker` | runtime image build, `just check-runtime <tag>`, exports the `ci-package` artifact | ✅ |
| `lifecycle` | `just test-lifecycle`, `just test-recovery` and `just test-qualification` on the `ci-package` artifact | ✅ |
| `qualify` | `just test-qualification` + `just qualify-release` on exact archives (release train) | |
| `privileged` | `just test-privileged` | |
| `fuzz` | `blood test --fuzz 30s packages/runtime/ws_session` | |

`just check-runtime` starts the packaged image with a disposable home owned by the image's own
unprivileged user, checks the authenticated `/readyz` build identity and frontend, calls a Python
worker over the same WebSocket route the frontend uses, then repeats with a fixture whose handler
must fail with its own exception. Daemon logs are printed when it fails. Archive packaging,
qualification and the release / preview / channel publishing jobs are wired to `apps/release`.
The CI `docker` job exports the packaged archives as the `ci-package` artifact; the `lifecycle`
job downloads it, verifies `SHA256SUMS.txt`, and runs `just test-lifecycle`, `just test-recovery`
and `just test-qualification`. Packaged qualification also runs in `qualify-release.yml` on the
candidate archives. The online `install.sh` channel/exact/preview selection is active and verifies
signed metadata and bounded downloads before the host transaction.

The `infra` job runs `just lint-infra` (toolchain pin sync, glibc-sysroot sync, compose config,
actionlint, zizmor and hadolint) without building a dev image. The `blood` job runs the package
graph, license and version policy through `just check-blood` (`_blood-lint` = `blood check`,
`tools/check-graph.sh`, `tools/check-license.sh` and `tools/check-version.sh`) plus the native
suite; the local `just check-policy` recipe checks the same policy. `blood lint` is advisory only
and outside the gate: Blood 0.0.24 reports style advisories and exits non-zero, so do not use it
as a merge gate.
Because `package.lock` (Blood 0.0.24) has no license field, `package-licenses.json` is the reviewed
metadata snapshot for each locked dependency; `tools/check-license.sh` fails closed if a locked
entry has no license, a license outside the AGENTS §1 SPDX allowlist (`MIT`, `Apache-2.0`,
`BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CDLA-Permissive-2.0`), an unknown
source URL, a non-40-hex commit, a non-`blake3` 64-hex hash, a mutable/wildcard ref, or metadata
that disagrees with the lock.

### Updating tools and dependencies

- **Dependabot** opens weekly PRs (after a 7-day cooldown) for npm, pip, GitHub Actions and Docker
  base images. It does not bump the Blood toolchain, `just` or the pinned tools.
- **Tools pinned in `Dockerfile` and `tools/blood/Dockerfile`** (Blood 0.0.24, just, git-cliff,
  ruff, pyright, pnpm, Playwright and gh) are bumped by hand: change the `ARG …_VERSION` and, for
  downloaded binaries, the matching `ARG …_SHA256_*` digest. The build fails closed on a mismatch.
  The duplicated `glibc-sysroot` stage and sysroot copy/rewrite block must stay in sync;
  `tools/check-sysroot-sync.sh` (run by `just lint-infra`) fails if they diverge.
- **Blood:** change `toolchain` in [`workspace.blood`](workspace.blood) and `BLOOD_VERSION` /
  `BLOOD_SHA256_AMD64` in `Dockerfile` and `tools/blood/Dockerfile` together, then re-run
  `blood pkg update` and the native suite. **pnpm:** `package.json` (`packageManager`) and the
  `Dockerfile`. **just:** `JUST_VERSION` and the `just@` pins in `.github/`. `just lint-infra` fails
  when these drift.
- GitHub Actions are pinned by full commit SHA with the version in a comment, and workflow
  permissions are granted per job (`zizmor` enforces it).

### Running natively

Set `ZERODECK_NATIVE=1` to run the same recipes on your own toolchain:

```bash
ZERODECK_NATIVE=1 just check
```

You then need Blood 0.0.24 (see [`tools/blood/README.md`](tools/blood/README.md)), Clang >= 16, Node
26+ with `pnpm@12.29.0` (never `npm` or `yarn`), and Python >=3.10. Run `blood pkg fetch` once to
populate `$HOME/.cache/blood`. Recipes that are Docker by nature (`lint-infra`, `py-test-on`,
`py-matrix`, `smoke`, `up`, `dist`) still need Docker.

## Documentation

- [`README.md`](README.md) is the project landing page; [`docs/README.md`](docs/README.md) is the
  documentation map. Add a link there when you add a page.
- User-facing procedures belong in the [Steam Deck guide](docs/guides/steamdeck.md); architecture,
  wire contracts and security details belong under [`docs/architecture/`](docs/architecture) and
  [`SECURITY.md`](SECURITY.md). Do not duplicate a procedure across the README, guide and runbook.
- `just docs-links` checks relative links, local anchors and required pages. Run it after moving,
  renaming or adding a heading referenced from another page. `just test-release-package <archive>`
  runs the same link check against the documentation packaged inside a manual archive.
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
