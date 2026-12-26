<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck — Native. Fast. Built in Blood. The next-generation plugin loader for Steam Deck." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

<br />

**A native, Blood-powered plugin loader for Steam Deck.**<br />
Runs Decky plugins on a smaller, faster, security-first core.

[![CI](https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ygorsimoes/zerodeck?style=flat-square&label=release)](https://github.com/ygorsimoes/zerodeck/releases/latest)
[![Blood](docs/assets/badge-blood.svg)](workspace.blood)
[![License: MIT](https://img.shields.io/badge/license-MIT-111111?style=flat-square)](LICENSE)

[Install](#install-on-steam-deck) · [Commands](#essential-commands) · [Gaming Mode](#gaming-mode) · [Compatibility](#compatibility) · [Performance](#performance) · [Development](#development) · [Docs](docs/README.md)

</div>

> [!IMPORTANT]
> **ZeroDeck is pre-alpha.** The daemon, plugin host, installer and panel run on real releases, and
> the native QAM adapter is implemented. Physical Steam client verification is still pending, so the
> visible overlay remains the fallback. If you need a verified native tab today, keep
> [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader). The
> [compatibility matrix](docs/architecture/compatibility-matrix.md) records exactly what is tested.

## Why ZeroDeck

- **Native core.** One Blood daemon built on `std` and `pkg/http`; no bundled interpreter in the core.
- **Decky compatibility.** Loads existing plugin manifests, ESM and legacy frontend bundles, and
  Python backends with the `decky` module.
- **Hardened by default.** Path jails, atomic writes, verified downloads, signed updates, privilege
  drop and supervised plugin workers are part of the design.
- **Fast and small.** Millisecond startup, single-digit MiB idle memory and a compact release binary.
- **MIT, clean-room.** Built from public protocols and plugin contracts; no Decky Loader code is
  copied, and the required `deny` CI job blocks copyleft or unpinned dependencies by checking every
  `package.lock` entry against the SPDX allowlist and pinned source/commit/hash metadata.
- **Migration complete (runtime & core).** All 43 Blood packages (7 apps, 35 packages,
  `tools/dto-gen`) pass `blood check` and the native test suite; see the
  [final migration report](docs/migration/final-report.md). Release cutting, signed channels,
  previews, qualification, provenance verification and the online `install.sh` channel flow are
  active.

## Install on Steam Deck

Install from **Konsole** in Desktop Mode with the signed channel installer:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh | bash
```

`install.sh` verifies the pinned Blood helper, signed channel metadata and bounded archive
downloads, then runs the journaled host transaction. Run as your normal desktop user, it requests
`sudo` once, prints the verified plan and asks `[y/N]` confirmation before changing the host; pass
`--yes` for noninteractive automation. Use `--channel stable|beta|testing`
(`--beta` is an alias), `--version vX.Y.Z` for an exact signed descriptor, `--pr N [--full]` for
an approved preview, and `--check`/`--dry-run` to inspect the signed plan without changing the
host. From a checkout the same entry point is `./deploy/update/install.sh`.

Local verified archive installs remain supported
(`./deploy/update/install.sh --package <manual.tar.gz> --sha256 <hex> --generation <managed.tar.gz> --generation-sha256 <hex>`,
with optional `--manifest` / `--signature`), as are source development runs via
`./scripts/dev-run.sh` and full Blood verification via `just check-blood`.

Stop Decky Loader before installing: both use `127.0.0.1:1337`, and ZeroDeck refuses to run while
another process owns the port. The installer never modifies Decky's files.

Once you have a verified release archive pair (`manual` and `managed`) and their SHA-256 digests,
install from **Konsole** in Desktop Mode:

```bash
./deploy/update/install.sh \
  --package ./zerodeck-manual.tar.gz --sha256 <manual-sha256> \
  --generation ./zerodeck-managed.tar.gz --generation-sha256 <managed-sha256>
```

To try ZeroDeck directly from a checkout without installing system-wide, run `./scripts/dev-run.sh`
(see [Development](#development) and [`docs/guides/developer-quickstart.md`](docs/guides/developer-quickstart.md)).

The installer verifies the signed manifest (when passed) and both archives before touching the
installation, preflights real disk space on the target and temp filesystems, keeps the previous
generation selectable and preserves `~/homebrew` plugins, settings and data. See the
[Steam Deck guide](docs/guides/steamdeck.md) for Desktop Mode setup, manual installation,
troubleshooting and uninstall details.

## Essential commands

Run these in Konsole. Mutating commands ask for your desktop password through `sudo` unless noted.

| Command | What it does |
|---|---|
| `zerodeck status` | Shows the installed version, channel, active preview and recovery state. |
| `zerodeck update --check` | Advisory signed-channel check; changes nothing. |
| `zerodeck upgrade` | Checks, downloads, verifies and activates the selected channel. |
| `zerodeck switch beta` | Opts into the Beta prerelease channel. |
| `zerodeck switch back` | Returns to the retained generation or preview anchor. |
| `zerodeck doctor` | Read-only diagnostics for the service, Steam integration, plugins and stores. |
| `zerodeck dashboard` | Interactive terminal dashboard for status, diagnostics, QAM, logs and actions (alias `zerodeck tui`). |
| `zerodeck rollback` | Offline return to the previous confirmed generation. |
| `zerodeck uninstall` | Removes managed files; plugins, settings and data stay untouched. |

`zerodeck dashboard` (alias `zerodeck tui`) opens a full-screen terminal dashboard. It requires an
interactive terminal. Status, diagnostics and logs load without `sudo`; the QAM tab only queries
root-owned QAM state through `sudo` after you press `Enter` on that tab, and every action opens a
confirmation modal showing the exact command (including `sudo` and `--root`) before running through
the same controller path as the commands above.

See the [full command table](docs/guides/steamdeck.md#the-zerodeck-command) for authorization and
advanced commands, including previews, QAM mode and administrative plans.

## Gaming Mode

Return to Gaming Mode, press **STEAM**, and open **ZeroDeck**. The panel provides **Plugins** for
plugin management and **ZeroDeck** for updates and diagnostics.

ZeroDeck attempts the native Quick Access Menu tab and falls back to the visible page overlay when
the Steam runtime cannot be patched. Native QAM is implemented but still awaiting physical client
verification; the overlay is the supported surface. If the panel is missing, run `zerodeck doctor`
and follow the [panel troubleshooting steps](docs/guides/steamdeck.md#the-panel-did-not-appear).

## Compatibility

Three independent layers determine whether everything works: SteamOS, the Steam client UI runtime
and the ZeroDeck release channel. A change in one does not imply a change in the others.

| Layer | Status |
|---|---|
| **SteamOS** | Version and update channel are detected and reported by the installer and `doctor`. |
| **Steam client** | Tested with Webpack and preinstalled React globals. Native ES modules are implemented and awaiting physical verification. |
| **ZeroDeck** | Signed Stable/Beta channels, monotonic sequences, explicit upgrades, version pinning and offline rollback. |

| Capability | Status |
|---|---|
| Decky plugin discovery, ESM and legacy frontend bundles | ✅ |
| Python backends with `decky`, `settings` and `helpers` | ✅ |
| Panel with Plugins, updates and diagnostics | ✅ |
| Path jail, atomic writes, verified archives, privilege drop and private IPC | ✅ |
| Native Steam QAM tab | 🚧 adapter implemented; physical verification pending; overlay fallback |
| Every published Decky plugin | Not promised; plugins needing unsupported Steam internals receive a diagnostic |

The [compatibility matrix](docs/architecture/compatibility-matrix.md) lists the tested contracts,
evidence and known gaps.

## Performance

| Metric | `zerodeckd` |
|---|---:|
| Release binary | **9.5 MiB** |
| Launch to first `/healthz` reply | **62 ms p95** |
| Idle memory (RSS) | **9.4 MiB** |

The release baseline was measured on the pre-migration runtime with `just perf` on macOS arm64:
release build, empty plugin directory, p95 over 20 runs. This is a daemon baseline, not a Steam Deck
measurement. Method and budgets are in
[`docs/architecture/performance-budget.md`](docs/architecture/performance-budget.md); Blood native
results are recorded in [`docs/migration/perf-review.md`](docs/migration/perf-review.md).

## Development

Docker and [`just`](https://just.systems) are the only requirements. The pinned Blood dev image
(`zerodeck-blood-dev:0.0.22`) is built from [`tools/blood/Dockerfile`](tools/blood/Dockerfile) and
matches the `Blood 0.0.22` toolchain pinned in [`workspace.blood`](workspace.blood).

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
docker build -t zerodeck-blood-dev:0.0.22 -f tools/blood/Dockerfile tools/blood
docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.22 \
  sh -lc 'blood check'
docker run --rm --user 0:0 -v "$PWD":/workspace -v "$HOME/.cache/blood:/root/.cache/blood" \
  -w /workspace zerodeck-blood-dev:0.0.22 sh -lc 'blood test --engine native'
```

Build the daemon with `blood build daemon.main -o /tmp/zd-daemon`. `just setup`, `just check` and
`just dev` wrap the same pinned image and toolchain; mount `$HOME/.cache/blood` or run
`blood pkg fetch` once when packages are not cached. See [`tools/blood/README.md`](tools/blood/README.md)
for the image, cache and privileged-test details.

Useful next steps:

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — development workflow, CI jobs, commit conventions and PRs.
- [`docs/README.md`](docs/README.md) — complete documentation map.
- [`docs/migration/final-report.md`](docs/migration/final-report.md) — Rust → Blood `0.0.22` migration close-out report.
- [`docs/architecture/`](docs/architecture) — wire protocol, ABI, threat model and ADRs.
- [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md) — release train, signing and qualification.
- [`AGENTS.md`](AGENTS.md) — rules for AI coding agents.

## Help and security

- Start with the [Steam Deck guide](docs/guides/steamdeck.md) and its troubleshooting sections.
- Run `zerodeck doctor` (read-only) and include its output in a
  [GitHub issue](https://github.com/ygorsimoes/zerodeck/issues), along with your SteamOS version,
  Steam client channel and ZeroDeck version. Never include the `X-Decky-Auth` token or a URL carrying
  `?auth=`.
- Report vulnerabilities privately through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new), never in a public issue. See [`SECURITY.md`](SECURITY.md).

## License

ZeroDeck is released under the [MIT License](LICENSE). Steam, Steam Deck and SteamOS are trademarks
of Valve Corporation. ZeroDeck is an independent project, not affiliated with Valve or Decky Loader.

Thanks to the [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) team and every plugin
author who built the ecosystem ZeroDeck carries forward.
