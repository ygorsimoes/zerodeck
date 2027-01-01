# ZeroDeck on Steam Deck

This is the complete user guide for stock SteamOS on a Steam Deck: installation, first use, updates,
recovery and removal. Other Linux systems work for development, but they are not the supported device
path.

> [!IMPORTANT]
> **Pre-release — No Blood-era ZeroDeck release has been published yet; legacy pre-Blood `v0.1.x`
> builds are historical only.** There are no Blood-era signed release archives or channel installers.
> Build and run [`main`](https://github.com/ygorsimoes/zerodeck) with `./scripts/dev`; see
> [Install](#install). ZeroDeck is also pre-alpha: the native QAM adapter is implemented but not yet
> verified on a physical Steam client, and the visible-document overlay is the fallback. Read
> [Compatibility and known limits](#compatibility-and-known-limits) before building, and keep Decky
> Loader if you need its tab today.

**Jump to:** [Before you start](#before-you-start) · [Install](#install) · [Commands](#the-zerodeck-command) ·
[Gaming Mode](#open-it-in-gaming-mode) · [Updates](#update-channels-and-rollback) ·
[Recovery](#diagnostics-and-recovery) · [Uninstall](#uninstall) · [Help](#getting-help)

## Before you start

- **Desktop Mode:** press **STEAM**, open **Power**, then **Switch to Desktop**.
- **Administrator access:** `./scripts/dev` runs as your normal desktop user and needs no root. A
  packaged Blood-era release installer (not yet available) asks once for the password of your
  desktop account (usually `deck`) and the input stays invisible. If you never set one, cancel, run
  `passwd` in Konsole and start again. ZeroDeck never creates or changes your password and never
  enables passwordless sudo.
- **Decky Loader:** ZeroDeck and Decky both listen on `127.0.0.1:1337`. Stop Decky before running;
  ZeroDeck does not detect or stop a running Decky process automatically and fails to bind while
  another process owns the port. Install, update and uninstall never modify or delete Decky's files
  without consent. Live Decky-to-ZeroDeck migration validation on a physical Steam Deck is still
  pending.
- **Your data:** plugins, settings and plugin data live in `~/homebrew`. ZeroDeck preserves that
  directory on install, update, rollback and uninstall. See
  [Back up and restore settings](#back-up-and-restore-settings) before making changes.

## Install

### Build from main (pre-release)

No Blood-era ZeroDeck release has been published yet; legacy pre-Blood `v0.1.x` builds are historical
only. There are no Blood-era release archives, signed channels or `install.sh` downloads. Run
ZeroDeck from the current `main` checkout. Open **Konsole** in Desktop Mode as your normal
desktop user, stop Decky Loader (or add `--port 1338`), and run:

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev
```

> **Warning:** Do **not** run `steamos-readonly disable` or `pacman -S` on SteamOS; system packages
> are wiped across SteamOS updates.

**What works on stock SteamOS without root:**

- Stock SteamOS ships neither Docker nor Blood `0.0.29` nor Clang/lld/OpenSSL/libsodium dev headers.
  Building from source requires a compiler toolchain or Docker (`linux/amd64` images); without
  either, use a prebuilt user-space runtime payload (`zerodeckd`, `zerodeck`, `zerodeckctl`,
  `hosts/python`, `frontend/dist`) built on another Linux `x86_64` host; see
  [Performance budgets](../architecture/performance-budget.md) for measured sizes.
- Use `./scripts/dev bootstrap` to verify compiler prerequisites and install the pinned,
  SHA-256-verified user-space Blood tarball (and, with `--native`, the pinned Node.js tarball and
  `pnpm@12.29.0`), `./scripts/dev doctor` for grouped diagnostics (`[ok]`/`[warn]`/`[fail]`/`[info]`
  with `fix:` lines), `--docker` to force container mode, `--native` to never start Docker,
  `--port 1338` to coexist with Decky Loader, and `./scripts/dev logs -f` to follow the daemon log.
- HTTP/WS endpoints run without Steam; the in-Steam QAM tab requires Steam CEF debugging
  (`~/.steam/steam/.cef-enable-remote-debugging`) and a Steam restart.
- Plugins, settings, data, logs, binaries, `dev.env` and the `bin/zd` CLI wrapper live in
  `./.dev-home` inside the checkout (no root, nothing installed system-wide). Press `Ctrl-C` to
  stop, or `./scripts/dev clean --yes` to remove local dev state.

See the [Quickstart](quickstart.md) for the complete self-contained guide, prerequisites, disk
footprint and `doctor` format, and the [Troubleshooting guide](troubleshooting.md) for common
setup issues.

### Release installer (not yet available)

The release train defines `install.sh`, `uninstall.sh`, `ZeroDeck-Install.desktop`, local verified
archive installs and signed channel updates, but no Blood-era release has been published yet; legacy
pre-Blood `v0.1.x` builds are historical only. Those artifacts and the `--channel`, `--version`,
`--pr`/`--full` and `--beta` online options are not downloadable today; see the
[release runbook](../../deploy/update/RELEASE.md) for the maintainer workflow. When a Blood-era
release is published, the installer will verify the trusted root, signed metadata and both archives,
preflight disk space, keep the previous generation selectable and journal rollback on failure.

### What the release installer will verify

- The trusted root, signed channel or exact-release metadata and signatures, monotonic sequence
  and expiry before trusting any release target.
- Both archives' bytes and hashes, including their shared build identity, before changing anything.
- Free space on the update and temporary filesystems, including extraction and recovery copies.
- The managed systemd service and the authenticated `/readyz` identity before reporting success.
- A journaled rollback on failure: the previous generation stays selectable and every journaled
  controller/unit/config path is restored before the error is returned.

It will never stop or edit Decky Loader, never change Steam's settings, never disable the SteamOS
read-only root and never create a sudo password.

## The zerodeck command

Use the public `zerodeck` command in Konsole (`/home/.zerodeck/bin/zerodeck` until you add that
directory to `PATH`). `zerodeckctl` remains the administrative interface at
`/home/.zerodeck/bin/zerodeckctl`. Mutating commands request `sudo`; read-only diagnostics that do not read root-owned state never do.
`--json` is supported by every controller-backed command except `repair`; `restart`, `completions`
and `help` do not accept it. Exit codes are `0` for success, `1` for an operational failure, `2` for
a usage error and `75` when a staged update requires starting the service.

| Command | Needs `sudo`? | Effect |
|---|---|---|
| `zerodeck status`, `zerodeck status --json` | No | Read-only summary; private state is reported as not verified instead of guessed. |
| `zerodeck url`, `zerodeck url --json` | No | Prints the resolved loopback daemon URL and health/ready/token endpoints (`ZERODECK_READY_URL`, then `ZERODECK_DEV_PORT`, then `http://127.0.0.1:1337`). |
| `zerodeck token`, `zerodeck token --json` | No | Fetches the live daemon's ephemeral `X-Decky-Auth` token from `/auth/token`. |
| `zerodeck restart` | Yes | Restarts the installed `zerodeck.service` through systemd. |
| `zerodeck reset-cef`, `zerodeck reset-cef --json` | No | Resets CEF safe mode through the local daemon; accepts `--quiet` and `--json`. |
| `zerodeck doctor`, `zerodeck doctor --json` | No | Read-only diagnostics; exits `1` only when a check fails. |
| `zerodeck dashboard`, `zerodeck tui` | No (QAM status and actions use `sudo` on demand) | Interactive terminal dashboard: status, diagnostics, QAM, logs and actions. Requires an interactive terminal. |
| `zerodeck update`, `zerodeck update --json`, `zerodeck update --offline` | Authorized | Advisory signed-channel check; reads root-owned state but changes nothing. `--json` prints one object with `kind` `pinned`, `available`, `unavailable`, `preview` or `error`; `--quiet` keeps the JSON object and suppresses human text. |
| `zerodeck upgrade`, `zerodeck upgrade --check --json` | Yes | One-shot check, download and activation of the selected channel; `--json` requires `--check`. |
| `zerodeck switch ...`, `zerodeck rollback` | Yes | Changes selection or restores a generation; both accept `--json`. `switch pr N --full` requires a full-scope preview. |
| `zerodeck qam status`, `zerodeck qam status --json` | Authorized | Reads native QAM mode: `off`, `auto` or `on`. |
| `zerodeck qam auto\|off\|on` | Yes | Changes native QAM mode; accepts `--json`. `off` keeps the overlay; `auto` tries the native tab and falls back. |
| `/home/.zerodeck/bin/zerodeckctl admin plan ...` | Yes | Resolves a typed action into a single-use plan. |
| `/home/.zerodeck/bin/zerodeckctl admin authorize --plan <id>` | Yes | Prints the exact plan and requires interactive confirmation before recording approval. |
| `/home/.zerodeck/bin/zerodeckctl admin capabilities --json` | Yes | Reports whether the installed controller implements the admin contract. |
| `/home/.zerodeck/bin/zerodeckctl admin apply --plan <id>` | Yes | Applies exactly that plan, including uninstall. |
| `/home/.zerodeck/bin/zerodeckctl admin cancel --plan <id>` | Yes | Removes an unconsumed plan so a fresh one can be prepared. |
| `zerodeck repair` | Yes | Explicitly delegates to the pinned installer with `--force-reinstall`; requires `--check` or `--yes`. |
| `zerodeck logs --follow` | Usually not | Bounded recent service log; accepts `--follow`, `--install`, `--lines <N>` and `--json`; reading the journal may require `adm` or `sudo`. |
| `zerodeck backup --output <PATH>` | No | Exports `~/homebrew` plugins, settings and data to a new `0600` archive; accepts `--homebrew <PATH>` and `--json`. |
| `zerodeck restore --archive <PATH> --sha256 <HEX>` | Yes | Restores plugins, settings and data from a backup after verifying its SHA-256; accepts `--homebrew <PATH>` and `--json`. |
| `zerodeck completions bash` | No | Prints a completion script for the public command. |
| `zerodeck uninstall` | Yes | Removes managed files and preserves plugins, settings and data; accepts `--yes` and `--json`. |

The installer places the public command at `/home/.zerodeck/bin/zerodeck` and the controller at
`/home/.zerodeck/bin/zerodeckctl`. It does not create a `~/.local/bin` link or edit shell profiles,
so add `/home/.zerodeck/bin` to your `PATH` yourself if you want the short command. The absolute
paths always work, and `uninstall` leaves user-created links or files alone.

### Back up and restore settings

Backups cover the plugins, settings and plugin data under `~/homebrew`. Run `zerodeck backup` as your
desktop user (no `sudo`); the archive is always written with mode `0600` because settings can contain
tokens. Existing destinations are refused, including symlinks and directories, so choose a new file
name for every backup (for example with a timestamp):

```bash
zerodeck backup --output ~/zerodeck-settings-$(date +%F).tar.gz
```

Restoring verifies the archive against its SHA-256, writes back into `~/homebrew`, and requires
`sudo`:

```bash
sha256sum ~/zerodeck-settings-<date>.tar.gz
zerodeck restore --archive ~/zerodeck-settings-<date>.tar.gz --sha256 <hex>
```

### Terminal dashboard

`zerodeck dashboard` (alias `zerodeck tui`) opens a full-screen terminal dashboard with tabs for
**Dashboard**, **Diagnostic**, **QAM**, **Logs** and **Actions**. It requires an interactive terminal;
without one it fails with a pointer to `zerodeck status --json`.

Status and diagnostics load asynchronously without `sudo`, so the dashboard paints its loading state
immediately; logs load on demand when you open the **Logs** tab, and automatic controller queries have
a bounded timeout. QAM status reads root-owned state, so the QAM tab starts in an
authorization-required state and only runs `sudo <controller> qam status --json` after you press
`Enter` on that tab; failure details stay visible and `Enter` retries. Every action opens a
confirmation modal showing the exact command (including `sudo`, `--preserve-env=NO_COLOR` when set,
and `--root`) and runs through the same privileged controller path as the commands above without
leaving and re-entering the alternate screen. An interactive terminal is required for any `sudo`
prompt.

| Key | Action |
|---|---|
| `Tab` / `Shift-Tab` / `←` `→` | Switch tabs (no mouse required; redraws immediately). |
| `↑` `↓` / `j` `k` | Select an action or scroll logs. |
| `Home` / `End` / `PgUp` / `PgDn` | Scroll the logs tab; `Home`/`End` jump in the Actions tab. |
| `Enter` | Open the confirmation modal for the selected action; on the QAM tab, load QAM status via `sudo`. |
| `y` / `n` | Confirm or cancel the open confirmation modal (`Enter`/`Esc` also work). |
| `Esc` | Cancel the modal or close help. |
| `r` | Reload status and diagnostics (and logs when the Logs tab is open). |
| `?` | Toggle the key help overlay. |
| `q` / `Ctrl-C` | Quit the dashboard. |

`NO_COLOR=1` (or `zerodeck --no-color dashboard`) uses a monochrome fallback with reversed, bold
and dim attributes instead of colors. `zerodeck dashboard --json` (or `zerodeck --json dashboard`)
prints the controller status snapshot as JSON.

### QAM mode

The native QAM tab is attempted in `auto` mode and falls back to the visible overlay:

```bash
zerodeck qam status
zerodeck qam auto   # native attempt, overlay fallback
zerodeck qam off    # force the visible overlay
zerodeck qam on     # QA mode; structural checks still apply
```

Privileged actions require an OS-mediated authorizer outside the Steam page. The default
`ZERODECK_ADMIN_AUTH=cli-only` lets the QAM prepare a plan and show the exact
`/home/.zerodeck/bin/zerodeckctl admin authorize --plan <id>` handoff; the external command prints
the plan and asks for explicit confirmation before approval. The Polkit action is restricted to the
root-owned `zerodeck-authorize` wrapper and is advertised only after physical confirmation is
verified. A page token or React confirmation is never authorization.

## Open it in Gaming Mode

1. Return to Gaming Mode.
2. Press **STEAM** and open **ZeroDeck** — a native tab when the Steam bridge resolves a renderer, or
   the visible overlay button otherwise.
3. Use **Plugins** to manage plugins and **ZeroDeck** for updates, diagnostics and recovery.

The panel's ZeroDeck area shows signed update status, channel/version/preview/rollback controls,
collapsed plan details and diagnostics. A preview shows **Leave preview**; a retained generation
shows **Offline rollback**. The exact-version field accepts `0.1.0` or `v0.1.0`. Privileged actions
show the exact `admin authorize --plan <id>` command while in `cli-only` mode; after external
approval, **Apply plan** applies that exact id. Closing the native panel reopens in the tab instead
of an empty surface; hiding the tab stops polling. Escape or the close button returns focus to Steam.

### Steam CEF debugging

ZeroDeck attaches to Steam's loopback CEF endpoint. On native Steam clients that requires the
user-owned `~/.steam/steam/.cef-enable-remote-debugging` marker. The installer never edits Steam's
settings. Run `/home/.zerodeck/bin/zerodeckctl steam-preflight` as the desktop user to inspect the
marker; `--enable-marker` and `--disable-marker` create or remove only a marker this tool recorded,
and never expose CDP outside loopback or replace an existing marker. Restart Steam after changing the
marker.

A running daemon does not prove Steam loaded the panel. `zerodeck doctor` reports host OS, Steam
marker and Steam integration checks separately, including the CEF state, so it distinguishes
"Steam is not running", "debugging is not enabled", "debugger refused or timed out" and "Steam is
reachable but no GamepadUI target exists". Declining CEF debugging does not fail installation; the
overlay stays unavailable until debugging is enabled and Steam restarts.

### The panel did not appear

Run the read-only diagnosis first:

```bash
zerodeck doctor
sudo /home/.zerodeck/bin/zerodeck qam status
```

A controller older than `0.1.1` can still be diagnosed with manual checks:

```bash
systemctl status zerodeck --no-pager -l
journalctl -u zerodeck -b -n 40 --no-pager
TOKEN="$(curl -sS http://127.0.0.1:1337/auth/token)"
curl -sS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/readyz
curl -sS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/cef/status
```

`/readyz` answers for the daemon generation; `/cef/status` answers for the Steam integration. Then
match the `steam integration` line:

| State | What to do |
|---|---|
| `active` | The panel was confirmed. If hidden, open the ZeroDeck button or press `Ctrl+Shift+Z`. |
| `waiting_for_steam` | Start Steam, wait for Gaming Mode UI, then open the panel again. |
| `attaching`, `bootstrapping`, `backoff` | Wait a few seconds. Repeated failures enter safe mode; see [Diagnostics and recovery](#diagnostics-and-recovery). |
| `safe_mode` | The supervisor stopped after repeated failures. Fix the cause, then run `zerodeck reset-cef` (or call authenticated `POST /cef/reset`) or restart the service (safe mode is in-memory per daemon process). |
| `disabled` | `ZERODECK_DISABLE_CEF=1` is set in a drop-in. Remove it and restart the service. |
| native ES modules reported | The loader detected Steam's ES module runtime but could not resolve React from its module scripts. Restart Steam and run `zerodeck doctor`; plugins and data are unaffected. |

```bash
sudo journalctl -u zerodeck -f
```

Do not paste the `X-Decky-Auth` token or a URL carrying `?auth=` into an issue.

## Update, channels and rollback

These commands apply to a managed installation created by the release installer. No Blood-era
ZeroDeck release has been published yet; legacy pre-Blood `v0.1.x` builds are historical only, so a
main build from `./scripts/dev` has no signed channel to check.

The default channel is **Stable**. Beta is the continuous prerelease channel; `testing` remains for
older installations. Previews are explicit, approved PR builds and are not a sandbox in Full scope.

```bash
# Advisory check: verifies the signed channel and records the result.
zerodeck update --check

# One-shot check, download, verify and activate. No-op when already current.
zerodeck upgrade

# Explicit channel and pin operations.
zerodeck switch beta
zerodeck switch v0.1.0

# Approved preview; switch back restores the anchor offline.
zerodeck switch pr 123
zerodeck switch pr 123 --full
zerodeck switch back

# Legacy installations may still use zerodeckctl.
sudo /home/.zerodeck/bin/zerodeckctl update --channel testing
sudo /home/.zerodeck/bin/zerodeckctl upgrade --channel testing --start

# Offline return to the retained confirmed generation.
sudo /home/.zerodeck/bin/zerodeckctl rollback
```

Updates are verified against the signed channel before extraction and activated by a separate systemd
unit. The previous generation is retained for rollback. A failed candidate is quarantined and the
previous generation restored; rollback never needs the network.

### Previews

Maintainers publish managed or full previews from an approved same-repository PR:

```bash
just preview 123          # managed
just preview 123 --full   # full host transaction, not a sandbox
```

A full preview uses the same host transaction as an upgrade: the anchor controller, units and update
endpoints are retained under `/home/.zerodeck/previews/`, and `switch back` restores the anchor
generation, selection and host as one journaled operation. The pinned preview keyring is
`/etc/zerodeck/preview-root.json`; the manual archive ships it when packaging is configured with
`ZERODECK_PREVIEW_PUBLIC_KEY` and local development can point `ZERODECK_PREVIEW_ROOT` at a copied
keyring.

The publisher validates the exact successful CI run/attempt, PR head, tested merge commit and
approved head parent, and the retained `ci-package` artifact (14-day retention). It rejects fork or
unapproved builds, binds every uploaded archive to the signed descriptor, creates one immutable
prerelease and updates the signed preview index last.

### Automatic checks

The installer prepares a daily `zerodeck-check.timer` but does **not** enable it:

```bash
sudo systemctl enable --now zerodeck-check.timer
```

The panel's update area is read-only. Installing, changing channels and rolling back stay explicit.

## Diagnostics and recovery

`doctor` is read-only and prints one `ok`/`warn`/`fail` line per check: SteamOS version, Steam client
channel, active generation, integrity, systemd units, daemon and plugin store.

```bash
zerodeck doctor
zerodeck doctor --json   # support report
zerodeck status
```

Safe mode starts the daemon without executing plugin backends or loading frontends. Use a systemd
drop-in and remove it when finished:

```bash
sudo systemctl edit zerodeck.service
# [Service]
# Environment=ZERODECK_SAFE_MODE=1
sudo systemctl restart zerodeck
```

An interrupted activation is reconciled automatically on the next start. If a request is left behind:

```bash
sudo systemctl start zerodeck-apply.service
sudo /home/.zerodeck/bin/zerodeckctl recover
sudo /home/.zerodeck/bin/zerodeckctl recover --discard-request   # only when nothing is pending
```

## Uninstall

### Remove a main build

`./scripts/dev` does not install anything system-wide. Stop it with `Ctrl-C`; run
`./scripts/dev clean` (pass `--yes` to skip the prompt) to stop the dev daemon and remove
`./.dev-home`, including its dev plugins, settings and data.

### Release uninstall helper

The release uninstall entry point lives in the repository at
[`deploy/update/uninstall.sh`](../../deploy/update/uninstall.sh). It delegates to the installed
`zerodeck uninstall` command, prints the removal plan and asks you to type `yes` in the terminal
before changing anything. Use `--yes` (`| bash -s -- --yes` when piped) only for automation. For a
custom installation where the CLI is not in a default path, set `ZERODECK_CLI` to the installed
`zerodeck` binary. It applies only to a managed installation created by the release installer. No
Blood-era ZeroDeck release has been published yet; legacy pre-Blood `v0.1.x` builds are historical
only, so there is no downloadable `uninstall.sh` asset today.

### Direct controller command

For a managed installation, the direct controller command is:

```bash
sudo /home/.zerodeck/bin/zerodeckctl uninstall
```

The command prints what it removes and asks you to type `yes`; `--yes` skips the prompt for
automation. It waits for an in-flight activation, disables and stops the daemon and recovery units,
removes packaged units, drop-ins, the keep-list entry and `/etc/zerodeck`, then renames the update root
to `/home/.zerodeck.removed-<timestamp>`. `--retain <dir>` chooses another retained path.

| Preserved | Removed or retained |
|---|---|
| `~/homebrew` plugins, settings and data | `/etc/systemd/system/zerodeck*.service`, `zerodeck-check.timer` |
| Your Steam and SteamOS configuration | `/etc/zerodeck` (trusted keys and update endpoints) |
| Decky Loader files, if installed | `/etc/atomic-update.conf.d/zerodeck.conf` |
| The retained generations at the printed path | ZeroDeck systemd drop-ins |
| | The active unit and update root (moved, not deleted) |

The retained directory is the only destructive cleanup and is intentionally manual. To reinstall
later, use the verified installer again; do not recreate `/etc/zerodeck` or the units by hand.

## What is preserved across SteamOS updates

SteamOS replaces `/usr` and keeps only allow-listed `/etc` files. The installer keeps the controller
and generations under `/home/.zerodeck` (persistent), lists units, enablement symlinks and
`/etc/zerodeck` files in `/etc/atomic-update.conf.d/zerodeck.conf` when that directory exists, and
never touches `/usr/local` or the read-only root.

If a SteamOS update removes menu entries but the service still runs, reinstall the same release; the
installer repairs the existing installation without touching plugins or data.

## Compatibility and known limits

The [compatibility matrix](../architecture/compatibility-matrix.md)
is the source of truth. In short:

- **Steam client Stable (Webpack):** the tested integration.
- **Steam client Beta with native ES modules:** detected; React is resolved from Steam module scripts.
  A physical ESM client is not yet verified.
- **SteamOS Beta/Preview:** the OS version is reported; it does not decide whether the panel works. The
  Steam client is the layer that changes the UI.
- **Plugins:** ESM and legacy bundles are supported. Plugins requiring the official `@decky/ui`
  module/scope search or Steam's internal router receive a diagnostic.
- **Native QAM tab:** partial. Renderer adapter, tab, readiness and fallback are implemented; physical
  verification is pending. The visible overlay is the supported surface.
- **Decky-to-ZeroDeck migration:** live migration and return validation on a physical Steam Deck is
  still pending. Keep Decky stopped while running ZeroDeck and back up `~/homebrew` first.

The installer and `doctor` never change your SteamOS or Steam update channel.

## Getting help

1. Run `zerodeck doctor` (or `/home/.zerodeck/bin/zerodeck doctor --json` for a support report) and
   keep the output.
2. Collect `sudo journalctl -u zerodeck -n 200 --no-pager`.
3. Open an issue with the SteamOS version, Steam client channel, ZeroDeck version and what you
   expected to happen. For a main build, include `./scripts/dev doctor` output.

Security reports go through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new),
not public issues. See [SECURITY.md](../../SECURITY.md).
