<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck: A stupidly fast plugin loader for Steam Deck." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

**A stupidly fast plugin loader for Steam Deck.**

[![CI](https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=f4e9ea&label=CI&labelColor=0a0507)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Blood 0.0.24](https://img.shields.io/badge/Blood-0.0.24-c1121f?style=for-the-badge&logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZD0iTTEyIDIuMkMxMiAyLjIgNSAxMC4xIDUgMTQuOGE3IDcgMCAwIDAgMTQgMEMxOSAxMC4xIDEyIDIuMiAxMiAyLjJ6IiBmaWxsPSIjZjRlOWVhIi8%2BPC9zdmc%2B&logoColor=f4e9ea&labelColor=0a0507)](workspace.blood)
[![SteamOS: Steam Deck](https://img.shields.io/badge/SteamOS-Steam_Deck-c1121f?style=for-the-badge&logo=steamdeck&logoColor=f4e9ea&labelColor=0a0507)](docs/guides/steamdeck.md)
[![Backends: Python](https://img.shields.io/badge/Backends-Python-6b4f54?style=for-the-badge&logo=python&logoColor=f4e9ea&labelColor=0a0507)](docs/architecture/compatibility-matrix.md)
[![Docs: Website](https://img.shields.io/badge/Docs-Website-6b4f54?style=for-the-badge&logo=astro&logoColor=f4e9ea&labelColor=0a0507)](https://ygorsimoes.github.io/zerodeck/)
[![License: MIT](https://img.shields.io/badge/License-MIT-c1121f?style=for-the-badge&logo=opensourceinitiative&logoColor=f4e9ea&labelColor=0a0507)](LICENSE)

[Why](#-why-zerodeck) · [Quick Start](#-quick-start) · [Features](#-features) · [Commands](#-commands) · [Documentation](#-documentation) · [Contributing](#-contributing)

</div>

> [!IMPORTANT]
> **Pre-release:** no version has been published yet. Build from `main` with `./scripts/dev-run.sh`.
> Native QAM awaits physical Steam Deck verification; the visible overlay is the fallback.
> See the [Steam Deck guide](docs/guides/steamdeck.md) for current limits.

---

## ✨ Why ZeroDeck

ZeroDeck is a clean-room plugin loader built as one native Blood `0.0.24` daemon. It serves
the authenticated gateway on `127.0.0.1:1337`, renders a React panel in Steam CEF and supervises
plugin workers without embedding an interpreter in the core.

- 🩸 **One native daemon.** One Blood `0.0.24` binary on `std` and `pkg/http`; no interpreter embedded in the core.
- 🧱 **Explicit capabilities.** Pure domain packages declare `caps: []`; file, clock and network access live in adapters at the edge.
- 🛡️ **Least privilege by default.** `SafePath` jails around plugin static, asset and data routes; workers drop root when the plugin does not need it.
- 🔐 **Verified or refused.** Archives must match SHA-256 (unless developer opt-in); updates are signed and monotonic; rollback works offline.
- 🧩 **Decky-compatible subset.** Manifests, ESM/legacy bundles and Python `decky` backends that pass the compatibility matrix run unchanged.
- 📜 **Clean-room MIT.** Built from public wire and plugin contracts; no Decky Loader code copied.

## 🚀 Quick Start

Run `main` as your normal desktop user in Konsole; stop Decky Loader first, since both listen on
`127.0.0.1:1337`.

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev-run.sh
```

- Uses host Blood `0.0.24` or the pinned `zerodeck-blood-dev:0.0.24` Docker image; no root required.
- Keeps plugins, settings, data, logs and binaries in `./.dev-home`; stop with `Ctrl-C`.
- Flags: `--check`, `--build-only`, `--port`, `--docker`, `--native`.

More: [developer quickstart](docs/guides/developer-quickstart.md) · [Steam Deck install](docs/guides/steamdeck.md#install).

## 🧩 Features

- Runs Decky manifests, ESM and legacy frontend bundles, and Python `decky` backends.
- Serves a React panel to Steam CEF, with the visible overlay fallback until native QAM is verified on hardware.
- Jails every plugin static, asset and data route through `SafePath` and `SafePathSet`.
- Persists settings and state with durable temp file, `fsync` and rename; remote archives fail closed on SHA-256.
- Drops workers without the `root` flag to the host user over inherited `socketpair()` file descriptors.
- Pre-Blood baseline: 9.5 MiB release binary and 9.4 MiB idle RSS ([performance budgets](docs/architecture/performance-budget.md)).

## 🎮 Commands

Managed installs provide `zerodeck` on `PATH`; a `main` build runs `./.dev-home/bin/zerodeck <command>`.

```bash
zerodeck status          # state
zerodeck doctor          # diagnostics
zerodeck dashboard       # TUI
zerodeck update --check  # advisory
zerodeck upgrade         # activate
zerodeck rollback        # recover
```

Full reference: [Steam Deck guide](docs/guides/steamdeck.md#the-zerodeck-command).

## 📚 Documentation

- **Start here:** [Documentation map](docs/README.md) · [Steam Deck guide](docs/guides/steamdeck.md) · [Developer quickstart](docs/guides/developer-quickstart.md)
- **Architecture:** [Overview](docs/architecture/overview.md) · [Wire protocol](docs/architecture/wire-protocol.md) · [Threat model](docs/architecture/threat-model.md) · [Compatibility matrix](docs/architecture/compatibility-matrix.md)
- **Reference:** [Performance budgets](docs/architecture/performance-budget.md) · [Plugin frontend ABI](docs/architecture/plugin-frontend-abi.md) · [ADR index](docs/architecture/adr/README.md) · [Blood migration report](docs/migration/final-report.md)
- **Operations:** [Security policy](SECURITY.md) · [Release runbook](deploy/update/RELEASE.md) · [Documentation website](https://ygorsimoes.github.io/zerodeck/)

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) before opening a PR; clean-room MIT rules and security invariants are mandatory. Participation follows the [Code of Conduct](CODE_OF_CONDUCT.md). Report vulnerabilities privately through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new).

```bash
just setup  # setup
just check  # verify
just dev    # run
```

<div align="center">

## 📄 License

<img src="docs/assets/logo.svg" alt="ZeroDeck" width="40" />

Released under the [MIT License](LICENSE). Not affiliated with Valve or Decky Loader.

</div>
