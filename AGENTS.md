# AGENTS.md — ZeroDeck agent entry point

ZeroDeck is a clean-room, MIT-licensed Blood replacement for `decky-loader` on Steam Deck.
This file is the single entry point for coding agents and contributors: it holds the hard rules and routes you to the canonical source.
If this summary conflicts with code, config, workflows, `justfile` or a linked canonical page, the executable source wins — fix the prose in the same change.

## Read this when…

| If you are… | Read |
|---|---|
| starting work or lost in the docs | [`docs/README.md`](docs/README.md) |
| touching architecture, packages or dependency direction | [`docs/architecture/overview.md`](docs/architecture/overview.md) |
| looking for a decision or its rationale | [`docs/architecture/adr/README.md`](docs/architecture/adr/README.md) |
| changing wire/HTTP/WS/IPC/manifests or DTOs | [`docs/architecture/wire-protocol.md`](docs/architecture/wire-protocol.md), `contracts/dto/`, [`frontend/src/protocol/README.md`](frontend/src/protocol/README.md) |
| developing locally or debugging tooling | [`docs/guides/development.md`](docs/guides/development.md) |
| touching security, trust or privilege boundaries | [`SECURITY.md`](SECURITY.md), [`docs/architecture/threat-model.md`](docs/architecture/threat-model.md) |
| cutting releases, signing or qualification | [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md) |
| changing the toolchain, containers or pins | [`tools/blood/README.md`](tools/blood/README.md) |
| checking performance or binary-size budgets | [`docs/architecture/performance-budget.md`](docs/architecture/performance-budget.md) |

## Hard rules

- **Clean room:** MIT only. Never copy GPL/copyleft code or text from `decky-loader` or other GPL
  projects; implement against the public contracts in
  [`docs/architecture/wire-protocol.md`](docs/architecture/wire-protocol.md). `package.lock`
  dependencies must satisfy the repository license policy enforced by `zerodeck-policy license`
  (`just check-policy`).
- **Architecture:** the dependency graph and caps are declared in `workspace.blood` +
  `package.blood` and enforced by `zerodeck-policy graph` (`just check-policy`). Keep domain
  packages pure (`caps: []`), `packages/contracts` dependency-free, `apps/recover` dependent only on
  `packages/lifecycle/recover_reader`, `hosts/python` free of third-party runtime dependencies, and
  `frontend` externalizing React to Steam CEF globals. See
  [`docs/architecture/overview.md`](docs/architecture/overview.md) and the ADRs.
- **FFI & crypto:** do not add FFI outside `packages/platform/*` and the audited
  `packages/lifecycle/trust_crypto` boundary; do not change the crypto/TLS library policy recorded in
  the ADRs.
- **Never weaken security** (detail in [`SECURITY.md`](SECURITY.md),
  [`docs/architecture/threat-model.md`](docs/architecture/threat-model.md), ADRs and
  [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md)):
  - path jails (`SafePath`/`SafePathSet`), durable atomic writes, archive/Zip-Slip/`0755`/fail-closed SHA-256 safety;
  - plugin isolation (uid/gid drop, `socketpair()`), CORS + `X-Decky-Auth`, monotonic trust (`state/trust.json`), recovery journal;
  - user-space bootstrap only: never `steamos-readonly disable`, `pacman -S` or `apt install`, and never stop or modify Decky Loader automatically;
  - QAM admin boundary, preview publisher, qualification harness, and refusal of unsigned updates; never weaken lifecycle tests to qualify a candidate.
- **Repo language:** English only in every tracked file (code, comments, docs, commit messages, script output).
- **Commits & PRs:** Conventional Commits only (enforced on PR titles by pr-lint); target `main` only; fill in the PR template and keep CI green.
- **Releases:** do not hand-bump versions in `VERSION`, `package.blood`, `hosts/python/pyproject.toml`, `frontend/package.json` or `Dockerfile`; the Release workflow is the only release path (see [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md)). Preserve the `# x-zerodeck-*` Dockerfile markers.
- **Docs & plans:** contributor and architecture docs live under `docs/` and are indexed in [`docs/README.md`](docs/README.md); link new pages from the map. Do not commit scratch, plan or audit notes to the repo. Durable multi-session plans live in `docs/plans/` (follow its README when present); accepted decisions live under [`docs/architecture/adr/`](docs/architecture/adr/README.md).
- **CI & tests:** tests and checks run in Docker, never on the host. CI jobs call `just` recipes only, pin GitHub Actions by full commit SHA (version in a trailing comment), declare minimal per-job `permissions`, check out with `persist-credentials: false`, and pin downloaded tools with a version `ARG` + SHA-256 digest. Keep required job ids `blood`, `infra`, `python`, `frontend`, `docker` stable. Add tasks as a public recipe forwarding to a private `_recipe` so Docker, native and CI share one implementation.

## Toolchain

- The pinned Blood version lives in [`tools/blood/toolchain.env`](tools/blood/toolchain.env); Node
  and pnpm live in [`tools/node-toolchain.env`](tools/node-toolchain.env). Never hand-edit copied pin
  literals. Show the pin with `just blood-pin`; upgrade with `just blood-upgrade <version>` (see
  [`tools/blood/README.md#re-pinning-the-toolchain`](tools/blood/README.md#re-pinning-the-toolchain)).
- `just lint-infra` (via `zerodeck-release pin check`) verifies every toolchain-pin consumer;
  `zerodeck-release versions check` verifies product `VERSION` markers; `just docs-links` checks
  relative Markdown links and anchors.
- `just setup` builds the pinned Docker images and installs workspace dependencies; run it once, or
  after a toolchain change. Most `just` recipes run in Docker; `ZERODECK_NATIVE=1` opts into a native
  Blood toolchain (see [`CONTRIBUTING.md#running-natively`](CONTRIBUTING.md#running-natively)).
  Formatting, comment and language standards: [`.editorconfig`](.editorconfig) and
  [`CONTRIBUTING.md`](CONTRIBUTING.md).
- Do not quote versions, counts or measured sizes here: follow the canonical pages, e.g. [`docs/architecture/performance-budget.md`](docs/architecture/performance-budget.md).

## Verify before finishing

Run after your final edit; all must pass:

```bash
just setup            # once, or after a toolchain change
just check-policy     # graph/caps, license and version policy
just check-blood      # Blood policy, native + VM tests, DTOs, builds, release security
just docs-links       # relative links and anchors
just check            # fast local contributor gate (not all of CI)
```

`just check` is the fast PR gate and `just ci` is a local infra/privileged subset; neither equals full CI.
`.github/workflows/ci.yml` is authoritative for required checks. Changes to `Dockerfile`,
`compose.yaml`, `justfile`, `.devcontainer/` or `.github/**` require the full CI set (see
[`CONTRIBUTING.md`](CONTRIBUTING.md) and [`docs/guides/development.md`](docs/guides/development.md)).
Native commands and `blood pkg fetch`/`.blood/bin` prerequisites are in [`CONTRIBUTING.md#running-natively`](CONTRIBUTING.md#running-natively).

**Destructive / mutating commands:** `just clean` (and `./scripts/dev clean --yes`) destroys local dev state and Docker volumes; `just blood-upgrade` and protocol/DTO update recipes rewrite tracked files. Run them only when intended and review the resulting diff.

## Agent-agnostic workflow

Any coding agent or human may work here; this file is the single entry point and no specific agent, IDE or plugin is required.
Use the repository commands (`./scripts/dev`, `just …`) documented in [`CONTRIBUTING.md`](CONTRIBUTING.md);
keep tool-specific config, model pins, plugin lists and local settings in your own untracked files
— never commit agent-specific configuration.
When instructions conflict with code, config, workflows or `justfile`, the executable source wins; fix the prose in the same change.
