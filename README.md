<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck — Native. Fast. Built in Blood." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

**A native, Blood-powered Decky plugin loader for Steam Deck.**

[![CI](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml/badge.svg)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Blood 0.0.22](docs/assets/badge-blood.svg)](workspace.blood)
[![License: MIT](https://img.shields.io/badge/license-MIT-c1121f?style=flat-square&labelColor=0a0507)](LICENSE)
[![Docs](https://img.shields.io/badge/docs-website-c1121f?style=flat-square&labelColor=0a0507)](https://ygorsimoes.github.io/zerodeck/)

[Why](#-why-zerodeck) · [Install](#-install) · [Features](#-features)

[Commands](#-everyday-commands) · [Docs](docs/README.md) · [Contributing](#-contributing)

</div>

> **Pre-release:** no version published yet. Build from `main`; see [Steam guide](docs/guides/steamdeck.md).

## 🌟 Why ZeroDeck

- **Native core:** one Blood `0.0.22` daemon on `std` and `pkg/http`, with no bundled interpreter.
- **Decky compatibility:** existing manifests, ESM/legacy bundles and Python `decky` backends.
- **Hardened by default:** path jails, atomic writes, verified archives, privilege drop and signed updates.
- **Fast and small:** millisecond startup, single-digit MiB idle memory and a compact binary.

## 📦 Install

Build and run `main` as your desktop user in Konsole (Desktop Mode):

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev-run.sh
```

Stop Decky Loader first; both use `127.0.0.1:1337`.

Flags and troubleshooting: [developer quickstart](docs/guides/developer-quickstart.md).
Release status and install details: [Steam Deck guide](docs/guides/steamdeck.md#install).

## 🧩 Features

| Area | Highlights | Details |
|---|---|---|
| Plugins | Decky manifests, ESM/legacy bundles, Python `decky` backends | [Compatibility](docs/architecture/compatibility-matrix.md) |
| Core | Blood `0.0.22` daemon; 9.5 MiB binary, 62 ms p95 launch, 9.4 MiB idle RSS | [Performance](docs/architecture/performance-budget.md) |
| Steam UI | CEF panel with overlay fallback; native QAM awaits physical verification | [Steam guide](docs/guides/steamdeck.md#open-it-in-gaming-mode) |
| Safety | Path jails, atomic writes, verified archives, signed updates, privilege drop | [Threat model](docs/architecture/threat-model.md) |

## 🎮 Everyday commands

Managed installs only; a `main` build runs `./.dev-home/bin/zerodeck <command>`.

```bash
zerodeck status          # version, channel, preview and recovery state
zerodeck doctor          # read-only diagnostics
zerodeck dashboard       # interactive TUI (alias: zerodeck tui)
zerodeck update --check  # advisory channel check
zerodeck upgrade         # verify and activate the selected channel
zerodeck rollback        # offline return to the previous generation
```

Full command table: [Steam Deck guide](docs/guides/steamdeck.md#the-zerodeck-command).

## 📚 Documentation

- [Documentation map](docs/README.md) — canonical index for every guide and reference.
- [Steam Deck guide](docs/guides/steamdeck.md) — install, Gaming Mode, commands, updates, recovery, help.
- [Developer quickstart](docs/guides/developer-quickstart.md) — build from `main`, checks and troubleshooting.
- [Architecture overview](docs/architecture/overview.md) — layout, boundaries and [ADR 0023][adr23].
- [Final migration report](docs/migration/final-report.md) — Rust → Blood close-out and numbers.
- [Compatibility matrix](docs/architecture/compatibility-matrix.md) — tested contracts, evidence and gaps.
- [Performance budget](docs/architecture/performance-budget.md) — budgets, method and baseline.
- [Security policy](SECURITY.md) — reporting, protections and residual risks.
- [Release runbook](deploy/update/RELEASE.md) — release train, signing and qualification.

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md), run `just check`, and keep clean-room MIT ([AGENTS.md](AGENTS.md)).

## 📄 License

MIT — see [LICENSE](LICENSE). Not affiliated with Valve or Decky Loader; thanks to the Decky team.

[adr23]: docs/architecture/adr/0023-blood-migration-in-one-pull-request.md
