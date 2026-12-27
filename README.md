<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck — Native. Fast. Built in Blood." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

<p><strong>A native, security-first Decky plugin loader for Steam Deck — built in Blood.</strong></p>

<p>
  <sub><strong>Build &amp; Stack</strong></sub><br />
  <a href="https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&amp;style=for-the-badge&amp;logo=githubactions&amp;logoColor=f4e9ea&amp;label=CI&amp;labelColor=0a0507" /></a>&nbsp;
  <a href="workspace.blood"><img alt="Blood 0.0.24" src="https://img.shields.io/badge/Blood-0.0.24-c1121f?style=for-the-badge&amp;logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZD0iTTEyIDIuMkMxMiAyLjIgNSAxMC4xIDUgMTQuOGE3IDcgMCAwIDAgMTQgMEMxOSAxMC4xIDEyIDIuMiAxMiAyLjJ6IiBmaWxsPSIjZjRlOWVhIi8%2BPC9zdmc%2B&amp;labelColor=0a0507" /></a>&nbsp;
  <a href="docs/guides/steamdeck.md"><img alt="SteamOS: Steam Deck" src="https://img.shields.io/badge/SteamOS-Steam_Deck-c1121f?style=for-the-badge&amp;logo=steamdeck&amp;logoColor=f4e9ea&amp;labelColor=0a0507" /></a>
</p>

<p>
  <sub><strong>Project</strong></sub><br />
  <a href="https://ygorsimoes.github.io/zerodeck/"><img alt="Docs: website" src="https://img.shields.io/badge/docs-website-c1121f?style=for-the-badge&amp;logo=astro&amp;logoColor=f4e9ea&amp;labelColor=0a0507" /></a>&nbsp;
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-c1121f?style=for-the-badge&amp;logo=opensourceinitiative&amp;logoColor=f4e9ea&amp;labelColor=0a0507" /></a>&nbsp;
  <a href="docs/guides/steamdeck.md"><img alt="Status: pre-alpha" src="https://img.shields.io/badge/status-pre--alpha-6b4f54?style=for-the-badge&amp;logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0ibm9uZSIgc3Ryb2tlPSIjZjRlOWVhIiBzdHJva2Utd2lkdGg9IjIuMiIgc3Ryb2tlLWxpbmVjYXA9InJvdW5kIiBzdHJva2UtbGluZWpvaW49InJvdW5kIj48cGF0aCBkPSJNMTAgMnY3LjNMNC43IDE5LjVBMS41IDEuNSAwIDAgMCA2LjEgMjEuN2gxMS44YTEuNSAxLjUgMCAwIDAgMS40LTIuMkwxNCA5LjNWMiIvPjxwYXRoIGQ9Ik04LjUgMmg3Ii8%2BPHBhdGggZD0iTTcgMTZoMTAiLz48L3N2Zz4%3D&amp;labelColor=0a0507" /></a>
</p>

<p>
  <a href="#-why-zerodeck">Why</a> &nbsp;·&nbsp;
  <a href="#-quick-start">Quick Start</a> &nbsp;·&nbsp;
  <a href="#-at-a-glance">At a Glance</a> &nbsp;·&nbsp;
  <a href="#-commands">Commands</a> &nbsp;·&nbsp;
  <a href="#-documentation">Docs</a> &nbsp;·&nbsp;
  <a href="#-contributing">Contributing</a>
</p>

</div>

> [!IMPORTANT]
> **Pre-release:** no version has been published yet. Build from `main` with `./scripts/dev-run.sh`.
> Native QAM awaits physical Steam Deck verification; the visible overlay is the fallback.
> See the [Steam Deck guide](docs/guides/steamdeck.md) for current limits.

---

## ✨ Why ZeroDeck

- ⚡ **Single native core:** one Blood `0.0.24` daemon on `std` and `pkg/http` — no bundled interpreter in the core.
- 🧩 **Decky ecosystem subset:** runs compatible manifests, ESM/legacy frontend bundles and Python `decky` backends.
- 🛡️ **Hardened by default:** path jails, atomic writes, verified archives, privilege drop and monotonic signed updates.
- 📜 **Clean-room MIT:** built from public wire and plugin contracts; no Decky Loader code is copied.

## 🚀 Quick Start

Build and run `main` as your normal desktop user in **Konsole** (Desktop Mode). Stop Decky Loader first — both listen on `127.0.0.1:1337`.

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev-run.sh
```

- Uses host Blood `0.0.24` or the pinned `zerodeck-blood-dev:0.0.24` Docker image; no root required.
- Keeps plugins, settings, data, logs and binaries in `./.dev-home`; press `Ctrl-C` to stop.
- Useful flags: `--check` (checks + native tests), `--build-only`, `--port 1338`, `--docker`, `--native`.

Flags and troubleshooting: [developer quickstart](docs/guides/developer-quickstart.md) · Device setup: [Steam Deck guide](docs/guides/steamdeck.md#install).

## 🧭 At a Glance

```mermaid
flowchart LR
    Steam["Steam CEF<br/>panel / overlay"] <-->|"HTTP/WS + X-Decky-Auth<br/>127.0.0.1:1337"| Daemon["zerodeckd<br/>Blood 0.0.24"]
    Daemon <-->|"JSON lines<br/>socketpair"| Worker["Plugin workers<br/>Python / native"]
    Daemon --> Jail["SafePath jail<br/>plugins · settings · data"]
```

| Area | Highlights | Reference |
| :--- | :--- | :--- |
| **Core** | Single Blood `0.0.24` daemon; pure domain packages (`caps: []`) with isolated I/O adapters | [Architecture](docs/architecture/overview.md) |
| **Plugins** | Decky manifests, ESM/legacy bundles, Python `decky` backends | [Compatibility](docs/architecture/compatibility-matrix.md) |
| **Steam UI** | CEF panel with overlay fallback; native QAM awaits physical verification | [Steam Deck guide](docs/guides/steamdeck.md#open-it-in-gaming-mode) |
| **Security** | Path jails, atomic writes, verified archives, privilege drop, signed updates | [Threat model](docs/architecture/threat-model.md) |
| **Performance** | Pre-Blood baseline: 9.5 MiB binary, 62 ms p95 launch, 9.4 MiB idle RSS | [Performance budgets](docs/architecture/performance-budget.md) |
| **Recovery** | Root-owned recovery journal and independent `zerodeck-recover` tool | [ADR 0017](docs/architecture/adr/0017-native-host-transaction-and-recovery.md) |

## 🎮 Commands

Managed installs provide `zerodeck` on `PATH`; a `main` build runs `./.dev-home/bin/zerodeck <command>`.

```bash
zerodeck status          # version, channel, preview and recovery state
zerodeck doctor          # read-only diagnostics
zerodeck dashboard       # interactive TUI (alias: zerodeck tui)
zerodeck update --check  # advisory signed-channel check
zerodeck upgrade         # verify and activate the selected channel
zerodeck rollback        # offline return to the previous generation
```

Full command reference: [Steam Deck guide](docs/guides/steamdeck.md#the-zerodeck-command).

## 📚 Documentation

| Start here | Architecture & reference | Project & operations |
| :--- | :--- | :--- |
| [Documentation map](docs/README.md) | [Architecture overview](docs/architecture/overview.md) | [Security policy](SECURITY.md) |
| [Steam Deck guide](docs/guides/steamdeck.md) | [Wire protocol](docs/architecture/wire-protocol.md) | [Release runbook](deploy/update/RELEASE.md) |
| [Developer quickstart](docs/guides/developer-quickstart.md) | [Compatibility matrix](docs/architecture/compatibility-matrix.md) | [Final migration report](docs/migration/final-report.md) |
| [Performance budgets](docs/architecture/performance-budget.md) | [Threat model](docs/architecture/threat-model.md) | [ADR 0023 (Blood migration)][adr23] |

## 🤝 Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) (mandatory clean-room MIT rules and invariants). Participation follows the [Code of Conduct](CODE_OF_CONDUCT.md).

```bash
just setup   # build the pinned dev image and install dependencies
just check   # Blood checks, Python/frontend/website tests and licenses
just dev     # run zerodeckd on 127.0.0.1:1337 with home in ./.dev-homebrew
```

Report security vulnerabilities privately via [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new) — see [SECURITY.md](SECURITY.md).

---

<div align="center">
  <img src="docs/assets/logo.svg" alt="ZeroDeck" width="36" />
  <p>
    <sub>
      Released under the <a href="LICENSE">MIT License</a> ·
      Not affiliated with Valve or Decky Loader ·
      Thanks to the <a href="https://github.com/SteamDeckHomebrew/decky-loader">Decky Loader</a> team and plugin authors.
    </sub>
  </p>
</div>

[adr23]: docs/architecture/adr/0023-blood-migration-in-one-pull-request.md
