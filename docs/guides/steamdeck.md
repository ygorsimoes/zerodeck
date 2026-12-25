# ZeroDeck on Steam Deck

This is the complete user guide for stock SteamOS on a Steam Deck: installation, first use, updates,
recovery and removal. Other Linux systems work for development, but they are not the supported device
path.

> [!IMPORTANT]
> ZeroDeck is pre-alpha. The native QAM adapter is implemented but not yet verified on a physical
> Steam client; the visible-document overlay is the fallback. Read
> [Compatibility and known limits](#compatibility-and-known-limits) before installing, and keep Decky
> Loader if you need its tab today.

**Jump to:** [Before you start](#before-you-start) · [Install](#install) · [Commands](#the-zerodeck-command) ·
[Gaming Mode](#open-it-in-gaming-mode) · [Updates](#update-channels-and-rollback) ·
[Recovery](#diagnostics-and-recovery) · [Uninstall](#uninstall) · [Help](#getting-help)

## Before you start

- **Desktop Mode:** press **STEAM**, open **Power**, then **Switch to Desktop**.
- **Administrator access:** the installer asks once for the password of your desktop account (usually
  `deck`) and the input stays invisible. If you never set one, cancel, run `passwd` in Konsole and
  start again. ZeroDeck never creates or changes your password and never enables passwordless sudo.
- **Decky Loader:** ZeroDeck and Decky both listen on `127.0.0.1:1337`. Stop Decky before installing;
  ZeroDeck refuses to bind while another process owns the port. The installer never inspects or
  modifies Decky's files.
- **Your data:** plugins, settings and plugin data live in `~/homebrew`. ZeroDeck preserves that
  directory on install, update, rollback and uninstall. Back it up if it matters to you:

  ```bash
  sudo /home/.zerodeck/bin/zerodeckctl backup --output ~/zerodeck-settings-$(date +%F).tar.gz
  ```

  The archive is always written with mode `0600` because settings can contain tokens. Under
  `sudo` it is owned by `root:root` and is not readable by the `deck` user; change its ownership
  (`sudo chown deck: ~/zerodeck-settings-*.tar.gz`) if you need to copy it as `deck`. Existing
  destinations are refused, including symlinks and directories, so choose a new file name for
  every backup (for example with a timestamp).

## Install

### Online channel install (Konsole)

Open **Konsole** in Desktop Mode as your normal desktop user and run the signed channel installer:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh | bash
```

The installer defaults to **Stable**. Use `--channel stable|beta|testing` (or `--beta`),
`--version vX.Y.Z` to pin one exact signed release descriptor, and `--pr N [--full]` to install
the official baseline and switch to an approved preview. Add `--check`/`--dry-run` to verify the
signed metadata and print the plan without changing the host. `install.sh` verifies the pinned
Blood helper and signed channel/install metadata, bounds every archive download by its signed
size, verifies SHA-256 before extraction and delegates the host transaction to
`zerodeck-install`.

### Local verified archive install (Konsole)

For offline or manual installs, pass both verified release archives and their SHA-256 digests to
the checkout entry point:

```bash
./deploy/update/install.sh \
  --package ./zerodeck-manual.tar.gz --sha256 <manual-sha256> \
  --generation ./zerodeck-managed.tar.gz --generation-sha256 <managed-sha256>
```

You can also pass `--manifest` and `--signature` together to verify the signed local manifest
before installation.

### With the desktop launcher

The release train publishes `ZeroDeck-Install.desktop` with each release. It runs the signed
online `install.sh` flow from the release assets.

### What the installer verifies

- The trusted root, signed channel or exact-release metadata and signatures, monotonic sequence
  and expiry before trusting any release target.
- Both archives' bytes and hashes, including their shared build identity, before changing anything.
- Free space on the update and temporary filesystems, including extraction and recovery copies.
- The managed systemd service and the authenticated `/readyz` identity before reporting success.
- A journaled rollback on failure: the previous generation stays selectable and every journaled
  controller/unit/config path is restored before the error is returned.

It never stops or edits Decky Loader, never changes Steam's settings, never disables the SteamOS
read-only root and never creates a sudo password.

### Stable can lag the newest release

A launcher downloaded from one release can install an older Stable release, because Stable only moves
after the newer release passes Docker lifecycle qualification. That is intentional: a newer launcher
is not a newer payload. The installer prints stages such as verification, the selected plan,
downloads, package checks, daemon readiness and commit. Failures include a stage, stable error code,
detail and next action:

```text
zerodeck-install: Not enough free disk space to install safely. (space, INSUFFICIENT_SPACE)
  next: Free space on the target and temporary filesystems, then retry. Managed files were not changed.
```

Stable remains the default. Testing is used only when you pass `--channel testing`; there is no
silent fallback. The installer refuses to continue when the manifest signature is invalid, expired
or for another channel, when an archive is missing, modified or from another build, or when the
system is not x86_64 systemd Linux.

The installer targets the stock layout: update root `/home/.zerodeck`, plugins and data
`~/homebrew`. A custom `PRIVILEGED_PATH`, `UNPRIVILEGED_PATH` or update root is an administrative
layout; use the packaged `bin/zerodeck-install` and `zerodeckctl` directly as described in the
[release runbook](https://github.com/ygorsimoes/zerodeck/blob/main/deploy/update/RELEASE.md).

### Install from Konsole (manual archive)

Use this path if your release predates `install.sh` or you prefer the terminal. Download the manual
archive, the managed archive and `SHA256SUMS.txt` from the release, verify the digests, then run the
packaged helper as root:

```bash
cd ~/Downloads
sha256sum -c --ignore-missing SHA256SUMS.txt
tar -xzf zerodeck-v<version>-linux-x86_64.tar.gz
cd zerodeck-v<version>-linux-x86_64
sudo ./bin/zerodeck-install host \
  --package ../zerodeck-v<version>-linux-x86_64.tar.gz \
  --sha256 <manual-sha256-from-SHA256SUMS> \
  --generation ../zerodeck-v<version>-linux-x86_64.managed.tar.gz \
  --generation-sha256 <managed-sha256-from-SHA256SUMS> \
  --start
```

The hashes must come from the release page or another trusted source, not from the downloaded files
alone.

## The zerodeck command

Use the public `zerodeck` command in Konsole. `zerodeckctl` remains the administrative interface at
`/home/.zerodeck/bin/zerodeckctl`. Mutating commands request `sudo`; read-only diagnostics never do.

| Command | Needs `sudo`? | Effect |
|---|---|---|
| `zerodeck status`, `zerodeck status --json` | No | Read-only summary; private state is reported as not verified instead of guessed. |
| `zerodeck doctor`, `zerodeck doctor --json` | No | Read-only diagnostics; exits `1` only when a check fails. |
| `zerodeck dashboard`, `zerodeck tui` | No (QAM status and actions use `sudo` on demand) | Interactive terminal dashboard: status, diagnostics, QAM, logs and actions. Requires an interactive terminal. |
| `zerodeck update`, `zerodeck update --json`, `zerodeck update --offline` | Authorized | Advisory signed-channel check; reads root-owned state but changes nothing. `--json` prints one object with `kind` `pinned`, `available`, `unavailable`, `preview` or `error`; `--quiet` keeps the JSON object and suppresses human text. |
| `zerodeck upgrade` | Yes | One-shot check, download and activation of the selected channel. |
| `zerodeck switch ...`, `zerodeck rollback` | Yes | Changes selection or restores a generation. `switch pr N --full` requires a full-scope preview. |
| `zerodeck qam status` | Authorized | Reads native QAM mode: `off`, `auto` or `on`. |
| `zerodeck qam auto\|off\|on` | Yes | Changes native QAM mode. `off` keeps the overlay; `auto` tries the native tab and falls back. |
| `zerodeckctl admin plan ...` | Yes | Resolves a typed action into a single-use plan. |
| `zerodeckctl admin authorize --plan <id>` | Yes | Prints the exact plan and requires interactive confirmation before recording approval. |
| `zerodeckctl admin capabilities --json` | Yes | Reports whether the installed controller implements the admin contract. |
| `zerodeckctl admin apply --plan <id>` | Yes | Applies exactly that plan, including uninstall. |
| `zerodeckctl admin cancel --plan <id>` | Yes | Removes an unconsumed plan so a fresh one can be prepared. |
| `zerodeck repair` | Yes | Explicitly delegates to the pinned installer with `--force-reinstall`. |
| `zerodeck logs --follow` | Usually not | Bounded recent service log; reading the journal may require `adm` or `sudo`. |
| `zerodeck completions bash` | No | Prints a completion script for the public command. |
| `zerodeck uninstall` | Yes | Removes managed files and preserves plugins, settings and data. |

The installer publishes `/home/.zerodeck/bin/zerodeck` and a `~/.local/bin/zerodeck` link for the
installing user. If `~/.local/bin` is missing from `PATH`, the installer may add one marked,
reversible block to an existing `~/.bashrc` or `~/.zshrc` and records it in
`~/.local/state/zerodeck/install-integration.json` for uninstall; it never creates a shell profile
from scratch. The absolute `/home/.zerodeck/bin/zerodeckctl` path always works.

`uninstall` removes the link only while it still resolves to the managed controller. A link or file
you created yourself is left alone.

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
and dim attributes instead of colors. `zerodeck dashboard --json` prints the controller status
snapshot as JSON; placing global `--json` before the subcommand is rejected.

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
`zerodeckctl admin authorize --plan <id>` handoff; the external command prints the plan and asks for
explicit confirmation before approval. The Polkit action is restricted to the root-owned
`zerodeck-authorize` wrapper and is advertised only after physical confirmation is verified. A page
token or React confirmation is never authorization.

## Open it in Gaming Mode

1. Return to Gaming Mode.
2. Press **STEAM** and open **ZeroDeck** — a native tab when the Steam bridge resolves a renderer, or
   the visible overlay button otherwise.
3. Use **Plugins** to manage plugins and **ZeroDeck** for updates, diagnostics and recovery.

The panel's ZeroDeck area shows signed update status, channel/version/preview/rollback controls,
collapsed plan details and diagnostics. A preview shows **Sair do preview**; a retained generation
shows **Rollback offline**. The exact-version field accepts `0.1.8` or `v0.1.8`. Privileged actions
show the exact `admin authorize --plan <id>` command while in `cli-only` mode; after external
approval, **Aplicar plano** applies that exact id. Closing the native panel reopens in the tab instead
of an empty surface; hiding the tab stops polling. Escape or the close button returns focus to Steam.

### Steam CEF debugging

ZeroDeck attaches to Steam's loopback CEF endpoint. On native Steam clients that requires the
user-owned `~/.steam/steam/.cef-enable-remote-debugging` marker. The installer never edits Steam's
settings. Run `zerodeckctl steam-preflight` as the desktop user to inspect the marker; it creates or
removes only a marker this tool recorded, after an explicit decision, and never exposes CDP outside
loopback or replaces an existing marker. Restart Steam after changing the marker.

A running daemon does not prove Steam loaded the panel. `/cef/status` reports the marker separately
from the Steam PID and debugger, so `doctor` distinguishes "Steam is not running", "debugging is not
enabled", "debugger refused or timed out" and "Steam is reachable but no GamepadUI target exists".
Declining CEF debugging does not fail installation; the overlay stays unavailable until debugging is
enabled and Steam restarts.

### The panel did not appear

Run the read-only diagnosis first:

```bash
sudo /home/.zerodeck/bin/zerodeckctl doctor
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
| `safe_mode` | The supervisor stopped after repeated failures. Fix the cause, then call authenticated `POST /cef/reset` or stop the service, remove `~/homebrew/settings/cef-safe-mode.json` as the desktop user and start again. |
| `disabled` | `ZERODECK_DISABLE_CEF=1` is set in a drop-in. Remove it and restart the service. |
| native ES modules reported | The loader detected Steam's ES module runtime but could not resolve React from its module scripts. Restart Steam and run `zerodeckctl doctor`; plugins and data are unaffected. |

```bash
sudo journalctl -u zerodeck -f
```

Do not paste the `X-Decky-Auth` token or a URL carrying `?auth=` into an issue.

## Update, channels and rollback

The default channel is **Stable**. Beta is the continuous prerelease channel; `testing` remains for
older installations. Previews are explicit, approved PR builds and are not a sandbox in Full scope.

```bash
# Advisory check: verifies the signed channel and records the result.
zerodeck update --check

# One-shot check, download, verify and activate. No-op when already current.
zerodeck upgrade

# Explicit channel and pin operations.
zerodeck switch beta
zerodeck switch v0.1.9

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
sudo /home/.zerodeck/bin/zerodeckctl doctor
sudo /home/.zerodeck/bin/zerodeckctl doctor --json   # support report
sudo /home/.zerodeck/bin/zerodeckctl status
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

### One command (Konsole)

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/uninstall.sh | bash
```

The script delegates to the installed `zerodeck uninstall` command, prints the removal plan and asks
you to type `yes` in the terminal before changing anything. Use `| bash -s -- --yes` only for
automation. For a custom installation where the CLI is not in a default path, set `ZERODECK_CLI` to
the installed `zerodeck` binary.

### Direct controller command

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

The [compatibility matrix](https://github.com/ygorsimoes/zerodeck/blob/main/docs/architecture/compatibility-matrix.md)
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

The installer and `doctor` never change your SteamOS or Steam update channel.

## Getting help

1. Run `sudo /home/.zerodeck/bin/zerodeckctl doctor` and keep the output.
2. Collect `sudo journalctl -u zerodeck -n 200 --no-pager`.
3. Open an issue with the SteamOS version, Steam client channel, ZeroDeck version and what you
   expected to happen.

Security reports go through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new),
not public issues. See [SECURITY.md](https://github.com/ygorsimoes/zerodeck/blob/main/SECURITY.md).
