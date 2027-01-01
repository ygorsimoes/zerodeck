<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck: A stupidly fast plugin loader for Steam Deck." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

**A stupidly fast plugin loader for Steam Deck.**

**NATIVE · SIGNED UPDATES · MIT**

[![CI](https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=f2f2f2&label=CI&labelColor=0a0a0a)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Blood](docs/assets/badge-blood.svg)](workspace.blood)
[![SteamOS: Steam Deck](https://img.shields.io/badge/SteamOS-Steam_Deck-dc1f3a?style=flat-square&logo=steamdeck&logoColor=f2f2f2&labelColor=0a0a0a)](docs/guides/steamdeck.md)
[![Plugins: Decky-compatible](https://img.shields.io/badge/Plugins-Decky--compatible-242424?style=flat-square&labelColor=0a0a0a)](docs/architecture/compatibility-matrix.md)
[![Docs: Website](https://img.shields.io/badge/Docs-Website-242424?style=flat-square&labelColor=0a0a0a)](https://ygorsimoes.github.io/zerodeck/)
[![License: MIT](https://img.shields.io/badge/License-MIT-dc1f3a?style=flat-square&logo=opensourceinitiative&logoColor=f2f2f2&labelColor=0a0a0a)](LICENSE)

[Why](#-why-zerodeck) · [Quick Start](#-quick-start) · [Features](#-features) · [Commands](#-commands) · [Documentation](#-documentation) · [Contributing](#-contributing)

</div>

> [!IMPORTANT]
> **Pre-release:** no Blood-based ZeroDeck release has been published yet; historical `v0.1.x` tags
> predate the Blood rewrite. The single supported route today is running from `main` with
> `./scripts/dev`. Stop Decky Loader first (both listen on `127.0.0.1:1337`); ZeroDeck never
> modifies or deletes Decky files without consent, and live Decky-to-ZeroDeck migration validation
> on hardware is still pending. Native QAM awaits physical Steam Deck verification; the visible
> overlay is the fallback. See the [Steam Deck guide](docs/guides/steamdeck.md) for current limits,
> backups and recovery.

---

## ✨ Why ZeroDeck

ZeroDeck is a clean-room plugin loader built as one native Blood `0.0.30` daemon. It serves
the authenticated gateway on `127.0.0.1:1337`, renders a React panel in Steam CEF and supervises
plugin workers without embedding an interpreter in the core.

- 🩸 **One native daemon.** One Blood `0.0.30` binary on `std` and `pkg/http`; no interpreter embedded in the core.
- 🧱 **Explicit capabilities.** Pure domain packages declare `caps: []`; file, clock and network access live in adapters at the edge.
- 🛡️ **Least privilege by default.** `SafePath` jails around plugin static, asset and data routes; workers drop root when the plugin does not need it.
- 🔐 **Verified or refused.** Archives must match SHA-256 (unless developer opt-in); updates are signed and monotonic; rollback works offline.
- 🧩 **Decky-compatible subset.** Manifests, ESM/legacy bundles and Python `decky` backends that pass the compatibility matrix run unchanged.
- 📜 **Clean-room MIT.** Built from public wire and plugin contracts; no Decky Loader code copied.

## 🚀 Quick Start

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup      # once on Docker-only hosts: builds the pinned dev and Blood images and installs deps
./scripts/dev
```

On a Docker-only host, run `just setup` (or the two `docker build` commands from the `setup`
recipe) once before the first `./scripts/dev`: the script reuses the pinned images but does not
build them, and `./scripts/dev bootstrap --docker` does not build them either. A host with Blood
`0.0.30` on `PATH` can run `./scripts/dev` directly.

`./scripts/dev` (backed by the native Blood dev CLI in `apps/dev`) builds `zerodeckd`, `zerodeck`,
`zerodeckctl` and `frontend/dist`, installs the
`ci-echo` demo plugin, runs a Steam/CEF preflight line, writes `./.dev-home/dev.env` and
`./.dev-home/bin/zd`, and launches `zerodeckd` on `127.0.0.1:1337`. It requires no root, keeps dev
state in gitignored `./.dev-home`, and stops cleanly with `Ctrl-C`. Common commands and flags:
`./scripts/dev bootstrap`, `./scripts/dev doctor`, `--docker`, `--native`, `--port 1338`,
`logs -f`, `check`, and `clean --yes` (`./scripts/dev --help` lists every flag).

**Local dev on Steam Deck:** run as your normal desktop user in Konsole and stop Decky Loader first
(or pass `--port 1338`). Do **not** disable `steamos-readonly` or install packages with
`pacman -S`: stock SteamOS has neither Docker nor Blood `0.0.30` nor a C/crypto compiler toolchain,
so building from source needs a compiler or Docker (otherwise use the prebuilt bundle path). HTTP/WS
endpoints work without Steam; the in-Steam QAM tab requires Steam CEF debugging. Back up
`~/homebrew` before changing an existing setup (see the
[Steam Deck guide](docs/guides/steamdeck.md#back-up-and-restore-settings)); ZeroDeck never deletes
Decky files without consent.

More: [Quickstart](docs/guides/quickstart.md) · [Development](docs/guides/development.md) · [Troubleshooting](docs/guides/troubleshooting.md) · [Steam Deck install](docs/guides/steamdeck.md#install).

## 🧩 Features

- Runs Decky manifests, ESM and legacy frontend bundles, and Python `decky` backends.
- Serves a React panel to Steam CEF, with the visible overlay fallback until native QAM is verified on hardware.
- Jails every plugin static, asset and data route through `SafePath` and `SafePathSet`.
- Persists settings and state with durable temp file, `fsync` and rename; remote archives fail closed on SHA-256.
- Drops workers without the `root` flag to the host user over inherited `socketpair()` file descriptors.
- Current release binary (Blood `0.0.30`, Linux x86_64, `--release --opt z`, unstripped): **1.90 MiB** `zerodeckd` (`1,994,824` bytes); smoke benchmark and full baseline methodology are documented in [performance budgets](docs/architecture/performance-budget.md).

## 🎮 Commands

**From a source checkout (`./scripts/dev`):** use `./scripts/dev doctor` for local environment
checks, `./scripts/dev logs -f` for the dev daemon log, and `./.dev-home/bin/zd status`,
`./.dev-home/bin/zd url`, or `./.dev-home/bin/zd token` (the wrapper sources `./.dev-home/dev.env`
automatically).

**From a future managed install (not yet published):** packaged releases will place `zerodeck` at
`/home/.zerodeck/bin/zerodeck`; `update`, `upgrade`, `rollback`, and root-owned `doctor` checks
apply only to managed installs:

```bash
zerodeck status               # state
zerodeck doctor               # diagnostics (managed install)
zerodeck dashboard            # TUI
zerodeck update --check-only  # advisory
zerodeck upgrade              # activate
zerodeck rollback             # recover
```

Full reference: [Steam Deck guide](docs/guides/steamdeck.md#the-zerodeck-command).

## 📚 Documentation

- **Start here:** [Documentation map](docs/README.md) · [Quickstart](docs/guides/quickstart.md) · [Development](docs/guides/development.md) · [Troubleshooting](docs/guides/troubleshooting.md) · [Steam Deck guide](docs/guides/steamdeck.md)
- **Architecture:** [Overview](docs/architecture/overview.md) · [Wire protocol](docs/architecture/wire-protocol.md) · [Threat model](docs/architecture/threat-model.md) · [Compatibility matrix](docs/architecture/compatibility-matrix.md)
- **Reference:** [Performance budgets](docs/architecture/performance-budget.md) · [Plugin frontend ABI](docs/architecture/plugin-frontend-abi.md) · [ADR index](docs/architecture/adr/README.md)
- **Operations:** [Security policy](SECURITY.md) · [Release runbook](deploy/update/RELEASE.md) · [Documentation website](https://ygorsimoes.github.io/zerodeck/)

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) before opening a PR; clean-room MIT rules and security invariants are mandatory. Participation follows the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new).

```bash
just setup  # setup images and workspace deps
just check  # verify Blood, policy, Python, frontend, website, release
just dev    # run ./scripts/dev run
```

<div align="center">

## 📄 License

<img src="docs/assets/logo.svg" alt="ZeroDeck" width="40" />

Released under the [MIT License](LICENSE). Not affiliated with Valve or Decky Loader.

</div>
