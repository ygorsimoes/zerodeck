# Contributing to ZeroDeck

Thank you for helping build ZeroDeck. This guide covers the development environment, the checks that
gate a merge, the commit conventions and the clean-room rules.

## Quick start

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup      # once: build the pinned dev image and install frontend dependencies
just check      # formatting, lints, rustdoc, tests, licenses and frontend checks
just dev        # run zerodeckd on 127.0.0.1:1337 with home in ./.dev-homebrew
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
3. **Minimal `unsafe`.** Every `unsafe` block must be necessary and carry a `// SAFETY:` comment that
   names the invariant it relies on.
4. **Respectful collaboration.** Participation is governed by the
   [Code of Conduct](CODE_OF_CONDUCT.md).

## Development environment

Docker is the default way to develop ZeroDeck. Every `just` recipe runs inside the pinned `dev`
container (the `dev` stage of the [`Dockerfile`](Dockerfile)): Rust 1.100, cargo-deny, Node 26 with
pnpm 12.29.0, Python 3 with ruff and pyright, and `just`. CI runs the same recipes in the same image,
so a green `just check` locally means a green required check in CI.

| Tool | Requirement |
|---|---|
| [Docker](https://docs.docker.com/engine/) | Engine or Desktop with Compose v2.20 or newer |
| [`just`](https://just.systems) | 1.59.0 or newer |

That is all. Run `just` to list every recipe.

### Everyday commands

```bash
just setup          # once (and after toolchain changes): build the dev image, install workspace deps
just check          # fmt, clippy, rustdoc, tests, Python lint/tests, cargo-deny, frontend, website
just ci             # everything CI runs: check + Python matrix + lint-infra + smoke + test-privileged
just fmt            # format Rust and frontend code
just lint           # lints only
just test           # tests only (Rust, Python worker host, frontend)
just website         # Astro/Fumadocs development server on 127.0.0.1:4321
just check-website   # website lint, typecheck, build and Playwright tests
just website-build   # build the static website into website/dist
just dev            # run zerodeckd from source on 127.0.0.1:1337, home in ./.dev-homebrew
just shell          # shell inside the dev container
just clean          # drop the dev containers and their cache volumes
```

Focused checks:

```bash
just check-rust          # rustfmt, clippy -D warnings, rustdoc -D warnings, cargo test
just test-lifecycle      # packaged fixture with the real daemon and controller
just test-recovery       # independent journal and zerodeck-recover tests
just test-qualification  # exact release archives; linux/x86_64 only
just test-privileged     # root-only tests (privilege drop, worker reaping, root plugin ownership)
just coverage            # Rust coverage report (HTML + lcov) in ./coverage
just deny                # deny.toml: licenses, advisories, sources
just check-python        # ruff, strict pyright, unittest
just py-test-on 3.10     # Python worker host tests on one interpreter
just py-matrix           # ...on every supported interpreter: 3.10, 3.11, 3.12, 3.13
just check-frontend      # biome, tsc, vite build, node tests
just lint-infra          # version pins, compose config, actionlint, zizmor, hadolint
just fuzz zip_extract 120  # fuzz one untrusted-input parser
just fuzz-all 30           # every fuzz target
```

The shipped runtime image and release archive:

```bash
just up / just down / just logs   # hardened container on 127.0.0.1:1337
just smoke                        # build, wait until healthy, probe /healthz, stop
just check-runtime v0.1.7   # packaged smoke (WebSocket RPC) + both release archives
just dist v0.1.7            # release tarballs + SHA256SUMS into dist/
```

### Dev Containers

[`.devcontainer/devcontainer.json`](.devcontainer/devcontainer.json) opens the repository inside the
same `dev` service for VS Code ("Reopen in Container"), GitHub Codespaces or any Dev Containers
client. rust-analyzer, ruff, pyright and Biome run against the pinned toolchain, and `just <recipe>`
in its terminal runs directly.

### How the container works

- Your checkout is bind-mounted at `/workspace`; `target/`, `node_modules/` and the cargo/pnpm caches
  live in named Docker volumes, so host builds never mix with Linux ones and rebuilds stay
  incremental. `just clean` drops those volumes. CI points the Cargo mounts at cached host
  directories under `.ci-cache`; the shared `dev-image` action owns those paths.
- The container user takes your UID/GID, so files it writes (formatting, `frontend/dist`) stay yours.
  Dev containers run without Linux capabilities and with `no-new-privileges`.
- Each public recipe forwards to a private `_recipe`: in Docker by default, directly when
  `ZERODECK_NATIVE=1` is set or when already inside the container.
- Containers use your machine's native architecture for speed. The Steam Deck is `x86_64`; use
  `DOCKER_DEFAULT_PLATFORM=linux/amd64 just check` to test that architecture on Apple Silicon.
- Rust is built on Debian bookworm on purpose: a binary linked against its older glibc runs on
  SteamOS's newer one, but not the other way around.

### CI

[`.github/workflows/ci.yml`](.github/workflows/ci.yml) runs one `just` recipe per job inside the
`dev` image built by [`.github/actions/dev-image`](.github/actions/dev-image/action.yml). The action
owns the `.ci-cache` Cargo paths and exports them to later steps; workflows must not duplicate the
`ZERODECK_CARGO_*` values. Jobs marked **required** gate merges into `main`.

| Job | Recipe | Required |
|---|---|:---:|
| `rust` | `just check-rust` | ✅ |
| `deny` | `just deny` | ✅ |
| `python` (after `python-tests`) | `just check-python` + `just py-test-on <3.10–3.13>` | ✅ |
| `frontend` | `just check-frontend` | ✅ |
| `website` | `just check-website` | ✅ |
| `docker` | `just lint-infra`, runtime image build, `just check-runtime <tag>` | ✅ |
| `lifecycle` | `just test-lifecycle` + `just test-recovery` in the Docker dev image | |
| `qualify` | `just test-qualification` + `just qualify-release` on exact release archives (release pipeline) | |
| `privileged` | `just test-privileged` | |
| `coverage` | `just coverage` (artifact only; never uploaded to a third party) | |
| `fuzz` | `just fuzz-all 30` | |

`just check-runtime` starts the packaged image with a disposable home owned by the image's own
unprivileged user, checks the authenticated `/readyz` build identity and frontend, calls a Python
worker over the same WebSocket route the frontend uses, then repeats with a fixture whose handler
must fail with its own exception. It also packages and validates both release archives. Daemon logs
are printed when it fails.

### Updating tools and dependencies

- **Dependabot** opens weekly PRs (after a 7-day cooldown) for Cargo, npm, GitHub Actions and Docker
  base images. It does not bump the Rust toolchain, `just` or the pinned release tools.
- **Tools pinned in the `Dockerfile`** (cargo-deny, just, ruff, pyright, cargo-fuzz) are bumped by
  hand: change the `ARG …_VERSION` and, for downloaded binaries, the matching `ARG …_SHA256_*`
  digest. The build fails closed on a mismatch.
- **Rust:** change `rust-toolchain.toml`, every `rust:<version>` image in the `Dockerfile`, and
  `rust-version` in `Cargo.toml` together. **pnpm:** `package.json` (`packageManager`) and the
  `Dockerfile`. **just:** `JUST_VERSION` and the `just@` pins in `.github/`. `just lint-infra` fails
  when these drift.
- GitHub Actions are pinned by full commit SHA with the version in a comment, and workflow
  permissions are granted per job (`zizmor` enforces it).

### Running natively

Set `ZERODECK_NATIVE=1` to run the same recipes on your own toolchain:

```bash
ZERODECK_NATIVE=1 just check
```

You then need Rust (via `rustup`; [`rust-toolchain.toml`](rust-toolchain.toml) selects the version),
Node 26+ with `pnpm@12.16.1` (never `npm` or `yarn`), Python >=3.10, and optionally
[`uv`](https://docs.astral.sh/uv/) and `cargo-deny`. Without them those steps warn and are skipped,
which is one reason Docker is the recommended path. Recipes that are Docker by nature (`lint-infra`,
`py-test-on`, `py-matrix`, `smoke`, `up`, `dist`) still need Docker.

## Documentation

- [`README.md`](README.md) is the project landing page; [`docs/README.md`](docs/README.md) is the
  documentation map. Add a link there when you add a page.
- User-facing procedures belong in the [Steam Deck guide](docs/guides/steamdeck.md); architecture,
  wire contracts and security details belong under [`docs/architecture/`](docs/architecture) and
  [`SECURITY.md`](SECURITY.md). Do not duplicate a procedure across the README, guide and runbook.
- `just docs-links` (the `crates/zerodeck-release/tests/docs_links.rs` test) checks relative links,
  local anchors and required pages, including the documentation packaged inside a manual archive. Run
  it after moving, renaming or adding a heading referenced from another page.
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

Do not edit version numbers in `Cargo.toml`, `hosts/python/pyproject.toml`, `frontend/package.json`
or `Dockerfile` by hand. The release train owns the version, the tag and the changelog.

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
