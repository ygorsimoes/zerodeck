<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck — Native. Fast. Built in Rust. The next-generation plugin loader for Steam Deck." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

<br />
<br />

**A native, Rust-powered plugin loader for Steam Deck.<br />Runs Decky plugins on a smaller, safer core.**

[![CI](https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ygorsimoes/zerodeck?style=flat-square&label=release)](https://github.com/ygorsimoes/zerodeck/releases/latest)
[![Rust](https://img.shields.io/badge/rust-1.100-FF5A1F?style=flat-square&logo=rust&logoColor=white)](rust-toolchain.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-111111?style=flat-square)](LICENSE)

[Install](#install-on-steam-deck) · [Gaming Mode](#open-it-in-gaming-mode) · [Compatibility](#compatibility) · [Help](#get-help) · [Develop](#development) · [Docs](docs/README.md)

</div>

> [!IMPORTANT]
> **ZeroDeck is pre-alpha.** The daemon, plugin host and panel run on real releases, but the panel is
> the native QAM adapter is implemented, but physical Steam client verification is still pending;
> the visible document overlay remains the fallback. If you need a verified native tab today, keep
> Decky Loader. The [compatibility matrix](docs/architecture/compatibility-matrix.md) records exactly what
> is tested.

## Install on Steam Deck

The official installer verifies the release before it asks for administrator access and reuses your
existing `~/homebrew` plugins. Stop Decky Loader before installing: both use `127.0.0.1:1337`, and
the daemon refuses to bind while another process owns the port.

1. **Switch to Desktop Mode:** press **STEAM**, open **Power**, choose **Switch to Desktop**.
2. **Download `ZeroDeck-Install.desktop`** from the
   [latest release](https://github.com/ygorsimoes/zerodeck/releases/latest) and open it from
   **Dolphin**. If the latest release predates the installer, follow the Konsole steps in the
   [Steam Deck guide](docs/guides/steamdeck.md#install-from-konsole).
3. **Confirm the launch** if KDE asks whether to execute the file. The installer verifies the signed
   manifest, then shows the installer version, channel and selected release before downloading the
   archives. Approve it once and enter the password of your desktop account (the password is not
   echoed). If you never set one, answer `N`, run `passwd` in Konsole, and start again.
4. **Return to Gaming Mode** and open the panel as described below.

What the installer does:

- Shows the launcher tag, channel and target version before it downloads the archives. Stable can lag
  the newest published release until that release passes the Docker lifecycle qualification; the
  installer says so and never falls back to Testing or Beta silently.
- Detects an existing ZeroDeck install and unsupported systems before changing anything. It does
  not stop or inspect Decky Loader; the daemon refuses to bind if another process owns port `1337`.
- Verifies the signed install manifest, both archives and their build identity. A modified file,
  an expired manifest or a mixed release stops before the first write. `--beta` selects Beta;
  `--version vX.Y.Z` installs that exact signed release descriptor; `--pr N [--full]` installs the
  official baseline and then switches to the approved preview.
- Bounds every download, checks free space before downloading and removes its temporary directory on
  success, failure or interrupt.
- Installs `zerodeckd` as a managed systemd service and confirms the authenticated `/readyz`
  identity before reporting success.
- Installs the public `zerodeck` command at `/home/.zerodeck/bin/zerodeck` and, through `sudo`, a
  `~/.local/bin/zerodeck` link for the installing user. Add `~/.local/bin` to `PATH` if needed. The
  explicit `/home/.zerodeck/bin/zerodeck` path is always supported. `zerodeck repair` delegates
  explicitly to the pinned installer with `--force-reinstall`.
- Never creates a sudo password, never disables the SteamOS read-only root and never edits Steam's
  remote-debugging settings.

**Update:** run `zerodeck upgrade` in Konsole. `zerodeck update` is an advisory signed-channel check
(it reads root-owned state, so it asks for the desktop password); `zerodeck upgrade` performs the
one-shot check, download and activation. With no newer release it
finishes without downloading or restarting anything. `zerodeck switch beta` opts into Beta;
`zerodeck switch back` returns to the retained generation or preview anchor. `zerodeck switch vX.Y.Z`
installs that exact signed release descriptor through the host transaction and pins it; channel
upgrades do not move a pinned selection.

**Uninstall:** run `zerodeck uninstall`. Plugins, settings and data under `~/homebrew` are preserved.

## Open it in Gaming Mode

After returning to Gaming Mode, press **STEAM** and look for the **ZeroDeck** button. It opens the
panel with two areas: **Plugins** and **ZeroDeck** (updates and diagnostics).

The panel resolves the native QAM renderer when the Steam bridge finds one and otherwise mounts into
the visible document as an overlay. The native tab adapter is implemented; physical QAM verification
remains the main integration milestone, so the overlay is the supported fallback.

**The panel did not appear?**

- Run `zerodeck doctor` in Desktop Mode. The
  `steam integration` line reports whether the daemon found Steam and whether the page could load
  the panel.
- If the line says the Steam client uses **native ES modules**, the loader tried to resolve React from
  Steam's module scripts and could not. Restart Steam, run `zerodeckctl doctor` again, and check the
  matrix; plugins and their data are not affected. The diagnostic clears when the Steam context
  changes, so a client update does not leave the loader stuck.
- If the line says `waiting_for_steam`, start Steam, wait for the Gaming Mode UI to load, and open
  the panel again.

## Compatibility

There are three independent things to check. A change in one does not imply a change in the others.

| Layer | What it means | Status |
|---|---|---|
| **SteamOS** | The system image (Stable, Beta, Preview). | Read and reported by the installer and `doctor`. |
| **Steam client** | The UI layer. Stable uses Webpack; recent Beta builds use native ES modules. | Webpack and preinstalled React globals bootstrap synchronously. A native ES module client resolves React from Steam's own module scripts; a physical ESM client is not yet verified. |
| **ZeroDeck** | The loader release channel. Stable follows immutable Stable releases; Beta is the continuous prerelease channel; `testing` remains for older installations. | Signed channels, monotonic sequences, offline rollback, explicit upgrade and optional version pinning. |

Other guarantees:

| Contract | Status |
|---|---|
| Decky plugin discovery (`plugin.json`, `package.json`, ESM and legacy bundles) | ✅ |
| Python backends with `decky`, `settings` and `helpers` compatibility | ✅ |
| Path jail, atomic settings, archive verification, privilege drop, socketpair IPC | ✅ |
| Private plugin IPC, supervised workers and bounded RPC calls | ✅ |
| Plugin install, enable/disable, reload and ordering | ✅ |
| Panel with Plugins and ZeroDeck areas, updates and diagnostics | ✅ |
| Native Steam QAM tab | 🚧 renderer adapter implemented; physical verification pending; overlay fallback |
| QAM lifecycle and typed administration | ✅ plans, check, channel/version/preview, rollback, uninstall; privileged actions default to `cli-only` until Polkit is verified |
| Steam client native ES modules | 🚧 module bridge, hardware verification pending |
| Every published Decky plugin | Not promised; see the [matrix](docs/architecture/compatibility-matrix.md) |

**Do not run ZeroDeck and Decky Loader at the same time.** Both use `127.0.0.1:1337`. Stop Decky
before installing; the daemon refuses to bind while another process owns the port. The installer
does not inspect or modify Decky's files.

### QAM mode and privileged actions

The native QAM tab is attempted in `auto` mode and falls back to the visible overlay. Control the
mode from Konsole:

```bash
zerodeck qam status
zerodeck qam auto   # native attempt, overlay fallback
zerodeck qam off    # force the visible overlay
zerodeck qam on     # QA mode; structural checks still apply
```

Privileged actions (upgrade, Stable/Beta switch, exact version, managed/full preview, rollback,
uninstall) require an OS-mediated authorizer outside the Steam page. The safe default is
`cli-only`: the QAM prepares the plan, shows its confirmed source, target, digests, preview scope and
expiry, and displays the exact `admin authorize --plan <id>` handoff; the external command prints
the plan and requires an explicit confirmation before recording approval. After that approval the
panel applies the same id through the single `apply` route. The Polkit action is restricted to the
root-owned `zerodeck-authorize` wrapper and is advertised only after the physical confirmation
surface is marked verified; a page token or React confirmation is never authorization.

## Everyday commands

Run these in Konsole. `zerodeck` is the supported public command; `zerodeckctl` remains the
administrative interface at `/home/.zerodeck/bin/zerodeckctl`.

```bash
zerodeck status
zerodeck update --check
zerodeck update
zerodeck upgrade
zerodeck switch stable|beta|back
zerodeck qam status
zerodeck qam auto|off|on
zerodeck doctor
zerodeck rollback
zerodeck backup --output ~/zerodeck-settings.tar.gz
zerodeck uninstall
```

### Previews

Maintainers publish a Managed or Full preview from an approved same-repository PR with:

```bash
just preview 123          # managed
just preview 123 --full   # full host transaction, not a sandbox
```

The publisher validates the exact successful CI run/attempt, the current PR head, the tested merge
commit and its approved head parent, and the retained `ci-package` artifact (14-day retention),
rejects fork or unapproved builds, verifies a reused descriptor against the full requested identity,
binds every uploaded archive to the signed descriptor, creates one immutable prerelease,
and updates the signed preview index last. Install one with `zerodeck switch pr 123`;
add `--full` to require the full host-preview transaction.
`zerodeck switch back` restores the official anchor generation, selection and (for Full) the anchor
host from a retained offline backup; with no active preview it falls back to the normal rollback.

The [Steam Deck guide](docs/guides/steamdeck.md) covers first use, channel changes, safe mode,
recovery and the exact uninstall behavior. The [release runbook](deploy/update/RELEASE.md) covers
maintainer operations.

## Development and qualification

The canonical environment is the pinned Docker `dev` service. There is no VM, QEMU, KVM or cloud
image:

```bash
just check
just test-lifecycle       # packaged fixture with the real daemon and controller
just test-recovery        # independent journal and zerodeck-recover tests
just test-qualification   # exact release archives, linux/x86_64 only
just ci                   # full CI set
```

Release qualification is generated by `.github/workflows/qualify-release.yml` from the checked-out
protected `main` harness, with the run itself targeting the release tag (`--ref <tag>`) and the
caller-supplied source ref matching `refs/tags/<tag>`, and records `harnessSha`, the tag, source
SHA/ref, release id, run/attempt, profile, scenarios and every asset digest in
`release-qualification/v2`. A non-linux/x86_64 host fails closed unless
`ZERODECK_LIFECYCLE_ALLOW_NON_X86_64=1` is set for a non-qualifying local run.

## Get help

- Start with the [Steam Deck guide](docs/guides/steamdeck.md) and its troubleshooting table.
- Run `sudo /home/.zerodeck/bin/zerodeckctl doctor`; it is read-only and explains the next step.
- Open an issue with the SteamOS version, the Steam client channel, the ZeroDeck version and the
  `doctor` output. Do not include the `X-Decky-Auth` token or a URL containing `?auth=`.
- Report vulnerabilities privately through [SECURITY.md](SECURITY.md), never in a public issue.

## Why ZeroDeck

[Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) built the Steam Deck plugin
ecosystem, and every plugin author and user owes it a lot. ZeroDeck is the next step: the same
plugin contracts, rebuilt from scratch as a native daemon.

- **Native.** One Rust binary on `tokio` and `axum`. No bundled interpreter in the core.
- **Fast.** Ready to serve in milliseconds and idle in single-digit megabytes. [See the numbers](#performance).
- **Compatible.** Uses the contracts plugins already ship (`plugin.json`, `package.json`,
  `@decky/api`, `@decky/ui`, `main.py` and the `decky` module).
- **Hardened by default.** Path jails, atomic writes, verified downloads and per-plugin isolation are
  part of the design, not add-ons.
- **MIT, clean-room.** Written from public protocols and plugin contracts. No Decky Loader code is
  copied, and [`cargo-deny`](deny.toml) blocks copyleft dependencies in CI.

## Performance

| Metric | `zerodeckd` |
|---|---:|
| Release binary | **9.5 MiB** |
| Launch to first `/healthz` reply | **62 ms p95** |
| Idle memory (RSS) | **9.4 MiB** |

Measured with `ZERODECK_NATIVE=1 just perf` on macOS arm64: release build, empty plugin directory,
p95 over 20 runs. This is a daemon baseline, not a Steam Deck measurement. The separate
`just perf-workload` fixture measures one Python worker under RPC load; it does not render the
Steam panel. Budgets and method are in
[`docs/architecture/performance-budget.md`](docs/architecture/performance-budget.md).

## Development

Docker and [`just`](https://just.systems) are the only requirements. The pinned dev container is the
same toolchain CI uses.

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup      # once: build the dev image and install frontend dependencies
just check      # formatting, lints, rustdoc, tests and licenses
just dev        # run zerodeckd on 127.0.0.1:1337, home in ./.dev-homebrew
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full workflow, commit conventions and the clean-room
rules. AI coding agents should read [AGENTS.md](AGENTS.md).

## Roadmap

- [x] **Foundation:** workspace, protocol, path jail, plugin discovery and HTTP/WebSocket server.
- [x] **Plugin host:** privilege drop, socketpair IPC, supervisor and Python compatibility.
- [x] **Steam integration:** CEF injection, recovery, panel and managed updates.
- [ ] **Next:** verify the native QAM surface and the Steam ESM bridge on a physical client, then
      the plugin store.
- [x] **QAM lifecycle:** typed plans, update/channel/version/preview/rollback/uninstall routes,
      CLI-only authorization fallback and the diagnostics panel.

## FAQ

<details>
<summary><strong>Will my Decky plugins work?</strong></summary>
<br />

ZeroDeck discovers plugins, runs Python backends and loads ESM and legacy frontend bundles. Plugins
that depend on the official `@decky/ui` module/scope search or Steam's internal router receive an
explicit diagnostic. The [matrix](docs/architecture/compatibility-matrix.md) names the tested
contracts and the known gaps.

</details>

<details>
<summary><strong>Can I switch between SteamOS Stable, Beta and Preview?</strong></summary>
<br />

Yes, but the Steam client and SteamOS move independently. ZeroDeck reports both, keeps Stable as
the default loader channel, and never changes your Steam settings. A recent Steam Beta client uses
native ES modules; that integration is still in progress.

</details>

<details>
<summary><strong>Does ZeroDeck update itself?</strong></summary>
<br />

The signed `stable` channel is checked on demand. The daily timer is installed but not enabled by the
installer, so the panel never promises a check that is off. `zerodeck upgrade` installs what was
verified; `zerodeck update` is advisory, and rollback never needs the network.

</details>

<details>
<summary><strong>Is ZeroDeck affiliated with Valve or Decky Loader?</strong></summary>
<br />

No. ZeroDeck is an independent project. Steam, Steam Deck and SteamOS are trademarks of Valve
Corporation.

</details>

## License

ZeroDeck is released under the [MIT License](LICENSE).

Thanks to the [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) team and every plugin
author: you built the ecosystem ZeroDeck is here to carry forward.
