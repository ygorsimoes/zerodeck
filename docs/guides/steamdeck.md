# ZeroDeck on Steam Deck

This is the complete user guide: install, first use, updates, recovery and removal. It assumes stock
SteamOS on a Steam Deck. Other Linux systems work for development, but they are not the supported
device path.

> [!IMPORTANT]
> ZeroDeck is pre-alpha. The native QAM adapter is implemented but not yet verified on a physical
> Steam client; the visible-document overlay is the fallback. Read
> [Compatibility](#compatibility-and-known-limits) before installing, and keep Decky Loader if you
> need its tab today.

## Before you start

- **Desktop Mode:** press **STEAM**, open **Power**, then **Switch to Desktop**.
- **Administrator access:** the installer asks once for the password of your desktop account
  (usually `deck`) and the input stays invisible. If you never set one, the installer tells you to
  cancel, run `passwd` in Konsole and start again. ZeroDeck never creates or changes your password
  and never enables passwordless sudo.
- **Decky Loader:** ZeroDeck and Decky both listen on `127.0.0.1:1337`. Stop Decky before installing
  ZeroDeck; the daemon refuses to bind while another process owns the port. The installer does not
  inspect or modify Decky's files.
- **Your data:** plugins, settings and plugin data live in `~/homebrew`. ZeroDeck preserves that
  directory on install, update, rollback and uninstall. Back it up if it matters to you:
  `sudo /home/.zerodeck/bin/zerodeckctl backup --output ~/zerodeck-settings-$(date +%F).tar.gz`.

## Install

### One command (Konsole)

Open Konsole (Desktop Mode) as your normal desktop user and run:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh | bash
```

The script verifies and runs the pinned Rust installer from the release. The installer requests
elevation once, then the elevated helper verifies the signed plan, downloads and checks the
archives, shows the plan, asks for your confirmation and performs the host transaction with the
recovery journal. Extra flags go after `bash -s --`:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh \
  | bash -s -- --channel testing
```

### With the desktop launcher

1. Download `ZeroDeck-Install.desktop` from the
   [latest release](https://github.com/ygorsimoes/zerodeck/releases/latest).
2. Open it from **Dolphin**. If KDE asks whether to execute or open it, choose **Execute**.
3. Read the summary. It shows the installer version, the channel and the release the signed manifest
   selected, then asks for confirmation before downloading the archives. Approve it and enter your
   desktop password (the input is invisible).
4. When it finishes, return to Gaming Mode. The installer publishes the public `zerodeck` command
   and a `~/.local/bin/zerodeck` link for the installing user; use it from Konsole for status,
   upgrades, channel changes and diagnostics.

The elevated helper verifies the signed install manifest and both archives before it changes
anything, and the host transaction preflights root and temporary peak storage first. A failed
install keeps the previous generation selectable and restores every journaled
controller/unit/config path before it returns the error; the desktop report records the stage,
stable error code, target identity, warnings and recovery requirement when one is reported.

### Stable can lag the newest release

A launcher downloaded from one release can install an older Stable release, because Stable only moves
after the newer release passes the Docker lifecycle qualification. That is intentional: a newer launcher is not a
newer payload. The installer prints stages such as verification, the selected plan, downloads,
package checks, daemon readiness and commit. Failures include a stage, stable error code, detail and
next action, for example:

```text
zerodeck-install: Not enough free disk space to install safely. (space, INSUFFICIENT_SPACE)
  next: Free space on the target and temporary filesystems, then retry. Managed files were not changed.
```

Stable remains the default. To opt into Testing at install time, run the same one-command installer
with the flag:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh \
  | bash -s -- --channel testing
```

You can also download `install.sh` and `install.sh.sha256` from the release, verify the checksum and
run `bash install.sh --channel testing` manually.

There is no silent fallback: Testing is used only when you pass `--channel testing`.

The installer refuses to continue when:

- the manifest signature is invalid, expired or belongs to another channel;
- an archive is missing, modified or from a different build;
- the system is not x86_64 systemd Linux, or the release has no managed generation for it.

The installer does not stop or inspect Decky Loader. The daemon refuses to bind when another
process already owns port `1337`; stop the other loader before starting ZeroDeck. Nothing is written
until the signature, archive and host-identity checks pass. A failed start restores the previous
installation from the recovery journal.

The installer targets the stock layout: the update root at `/home/.zerodeck`, plugins and data at
`~/homebrew`. A custom `PRIVILEGED_PATH`, `UNPRIVILEGED_PATH` or update root is an administrative
layout; use the packaged `bin/zerodeck-install` and `zerodeckctl` directly, as described in the
[release runbook](https://github.com/ygorsimoes/zerodeck/blob/main/deploy/update/RELEASE.md).

### Install from Konsole

Use this path if your release predates the installer or you prefer the terminal. Download the manual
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
alone. The full asset and refusal contract is in the
[release runbook](https://github.com/ygorsimoes/zerodeck/blob/main/deploy/update/RELEASE.md).

## The `zerodeck` command

Full previews use the same host transaction as an installer upgrade: the anchor controller,
units and update endpoints are retained under `/home/.zerodeck/previews/`, and `switch back`
restores the anchor generation, selection and host as one journaled operation. The pinned preview
keyring is `/etc/zerodeck/preview-root.json`; the official manual archive ships it when release
packaging is configured with `ZERODECK_PREVIEW_PUBLIC_KEY` (an empty value is ignored), and local
development can point `ZERODECK_PREVIEW_ROOT` at a copied keyring.

The host transaction installs the public command at `/home/.zerodeck/bin/zerodeck`. When the
installer runs it through `sudo`, it also creates `~/.local/bin/zerodeck` as a link to that root-owned
binary for the `SUDO_USER` account. If `~/.local/bin` is missing from `PATH`, the unprivileged
installer may add one marked, reversible block to an existing `~/.bashrc` or `~/.zshrc` and records it
in `~/.local/state/zerodeck/install-integration.json` for uninstall; it never creates a shell
profile from scratch. Add `~/.local/bin` to `PATH` manually if your shell is not supported. The
Desktop entry shipped with the release is the install/update launcher; the supported explicit command
path is `/home/.zerodeck/bin/zerodeck` and is exercised by the packaged lifecycle test.

The link is a convenience, not a privilege grant:

| Command | Needs `sudo`? | Effect |
|---|---|---|
| `zerodeck status`, `zerodeck status --json`, `zerodeck doctor`, `zerodeck doctor --json` | No | Read-only summary and diagnostics; private state is reported as not verified instead of guessed. |
| `zerodeck update` | Authorized (sudo) | Advisory signed-channel check; it reads root-owned state but writes no catalog, trust or update state. |
| `zerodeck update --json` | Authorized (sudo) | Same advisory check with a single clean JSON object on stdout. |
| `zerodeck update --offline` | Authorized (sudo) | Reports the persisted authorization without any network access. |
| `zerodeck upgrade` | Yes | One-shot check, download and activation of the selected channel. |
| `zerodeck switch ...`, `zerodeck rollback` | Yes | Changes the selection or restores a generation. `switch pr N --full` requires a full-scope preview. |
| `zerodeck qam status` | Authorized (sudo) | Reads the root-owned native QAM mode and reports `off`, `auto` or `on`. |
| `zerodeck qam auto\|off\|on` | Yes | Changes the native QAM mode. `off` keeps the visible overlay; `auto` attempts the native tab and falls back. |
| `zerodeckctl admin plan ...` | Yes | Resolves a typed action against the signed catalog or preview index into a single-use plan. |
| `zerodeckctl admin authorize --plan <id>` | Yes | Prints the exact plan and requires an interactive `yes` (or `--yes`) before recording approval; it is idempotent. |
| `zerodeckctl admin capabilities --json` | Yes | Reports whether the installed controller implements the admin contract. |
| `zerodeckctl admin apply --plan <id>` | Yes | Applies exactly that plan (including uninstall); the root service uses `admin apply-env` with the daemon-written id. |
| `zerodeckctl admin cancel --plan <id>` | Yes | Removes an unconsumed plan so a fresh one can be prepared. |
| `zerodeck repair` | Yes | Explicitly delegates to the pinned installer with `--force-reinstall`. |
| `zerodeck logs --follow` | Usually not | Bounded recent service log; reading the journal may require the `adm` group or `sudo`. No token or auth URL is printed. |
| `zerodeck completions bash` | No | Prints a completion script for the public command. |
| `zerodeck uninstall` | Yes | Removes managed files and keeps plugins, settings and data. |

`uninstall` removes the link only while it still resolves to the managed controller. A link or file
you created yourself is left alone, and the absolute path
`/home/.zerodeck/bin/zerodeckctl` keeps working if the link is removed.

## Open it in Gaming Mode

1. Return to Gaming Mode.
2. Press **STEAM** and look for the **ZeroDeck** tab or, when the native tab is unavailable, the
   **ZeroDeck** overlay button.
3. Open **Plugins** to manage plugins, or **ZeroDeck** for updates and diagnostics.

The panel uses the native QAM renderer when the bridge resolves one and falls back to a visible
page overlay. Physical native-QAM verification is still pending. The panel has **Plugins** and
**ZeroDeck** areas; the latter includes signed update status, channel/version/preview/rollback
controls, a collapsed plan-details section and diagnostics. A preview shows **Sair do preview**;
a retained generation shows **Rollback offline**. The exact-version field accepts `0.1.8` or
`v0.1.8`. Privileged actions show the exact `admin authorize --plan
<id>` command while the daemon is in `cli-only` mode; after the external approval, **Aplicar plano**
applies that exact id. The plan summary shows the confirmed source generation, destination, managed
and host digests, preview scope and expiry. The external command prints the same plan and requires
an explicit confirmation before recording approval. Closing the native panel keeps a ZeroDeck reopen landing
in the tab instead of leaving an empty surface; hiding the tab stops panel polling. Escape or the
close button returns focus to Steam, and ZeroDeck does not intercept Steam keys while closed.

### Steam CEF debugging

ZeroDeck attaches to Steam's loopback CEF endpoint. On a native Steam client that endpoint requires
the user-owned `~/.steam/steam/.cef-enable-remote-debugging` marker. The installer never edits
Steam's settings. Run `zerodeckctl steam-preflight` as the desktop user to inspect the marker; it
creates or removes only a marker this tool recorded, after an explicit decision. It never enables
port forwarding, never exposes CDP outside loopback and never replaces a marker you already have.
After enabling it, quit Steam completely and start it again (or reboot).

A running daemon does not prove that Steam loaded the panel. `/cef/status` reports the marker
separately from the Steam PID and the debugger, so `zerodeck doctor` can distinguish "Steam is not
running", "debugging is not enabled", "the debugger refused or timed out", and "Steam is reachable
but no GamepadUI target exists". The installer succeeds even when you decline; the overlay simply
stays unavailable until debugging is enabled and Steam restarts.

### The panel did not appear

Run the read-only diagnosis first. On current controllers this is:

```bash
sudo /home/.zerodeck/bin/zerodeckctl doctor
```

Run `zerodeck doctor` as your desktop user; it is read-only and never elevates. Also check
`sudo /home/.zerodeck/bin/zerodeck qam status` to confirm whether the native attempt is `off`,
`auto` or `on`. A controller that predates `doctor` (0.1.1) can still be diagnosed with the manual
checks below, which print the service state, a bounded recent log and the daemon's `/readyz` and
`/cef/status` responses.

```bash
systemctl status zerodeck --no-pager -l
journalctl -u zerodeck -b -n 40 --no-pager
TOKEN="$(curl -sS http://127.0.0.1:1337/auth/token)"
curl -sS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/readyz
curl -sS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/cef/status
```

A healthy service and a healthy plugin runtime do not prove that the Steam overlay reached the
page. Read the two separately: `/readyz` answers for the daemon generation, `/cef/status` answers
for the Steam integration.

Then match the `steam integration` line:

| State | What to do |
|---|---|
| `active` | The panel was confirmed. If it is hidden, open the ZeroDeck button or press `Ctrl+Shift+Z`. |
| `waiting_for_steam` | Start Steam, wait for the Gaming Mode UI, then open the panel again. |
| `attaching`, `bootstrapping`, `backoff` | Wait a few seconds. Repeated failures enter safe mode; see [Diagnostics and recovery](#diagnostics-and-recovery). |
| `safe_mode` | The supervisor stopped after repeated failures; the reason keeps the last failure. A plain restart re-reads the persisted marker and stays in safe mode. Fix the cause, then call authenticated `POST /cef/reset` (or stop the service, remove `~/homebrew/settings/cef-safe-mode.json` as the desktop user, and start it again). |
| `disabled` | `ZERODECK_DISABLE_CEF=1` is set in a drop-in. Remove it and restart the service. |
| panel reports native ES modules | The loader detected Steam's ES module runtime but could not resolve React from its module scripts. Restart Steam and run `zerodeckctl doctor`; the diagnosis clears when the Steam context changes. Plugins and their data are not affected. |

Logs:

```bash
sudo journalctl -u zerodeck -f
```

Do not paste the `X-Decky-Auth` token or a URL carrying `?auth=` into an issue.

## Update, channels and rollback

The default channel is **Stable**. Beta is the continuous prerelease channel; `testing` remains for
older installations. Previews are explicit, approved PR builds and are not a sandbox in Full scope.
Only the manual preview workflow from protected `main` publishes them; it verifies the exact CI
run/attempt and binds every uploaded archive to the signed descriptor.

```bash
# Check only: verifies the signed channel and records the result for the panel.
zerodeck update --check

# Download, verify and activate. With no newer release this is a no-op.
zerodeck update
zerodeck upgrade

# Explicit Beta opt-in.
zerodeck switch beta

# Approved preview from the signed index; switch back restores the anchor offline.
zerodeck switch pr 123
zerodeck switch pr 123 --full   # require the full host-preview transaction
zerodeck switch back

# legacy installations may still use:
sudo /home/.zerodeck/bin/zerodeckctl update --channel testing
sudo /home/.zerodeck/bin/zerodeckctl upgrade --channel testing --start

# Offline return to the retained confirmed generation.
sudo /home/.zerodeck/bin/zerodeckctl rollback
```

Controller `0.1.1` has no `--apply`; it stages and activates in two steps. The public command uses
this form automatically when it detects that controller:

```bash
zerodeck update
zerodeck upgrade
```

Updates are verified against the signed channel before extraction and activated by a separate
systemd unit. The previous generation is retained for rollback. A failed candidate is quarantined and
the previous generation is restored; rollback never needs the network.

The **ZeroDeck → Updates** area in the panel is read-only. It shows the running version, the last
signed check and whether that authorization is still valid. Installing, changing channels and
rolling back stay explicit commands.

### Automatic checks

The installer prepares a daily `zerodeck-check.timer` but does **not** enable it. If you want the
panel to show automatic checks:

```bash
sudo systemctl enable --now zerodeck-check.timer
```

## Diagnostics and recovery

`doctor` is read-only. It prints one `ok`/`warn`/`fail` line per check, including the SteamOS
release, the Steam client channel, the active generation, systemd units, the daemon and the plugin
store. It exits `1` only when a check fails.

```bash
sudo /home/.zerodeck/bin/zerodeckctl doctor
sudo /home/.zerodeck/bin/zerodeckctl doctor --json   # for a support report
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

An interrupted activation is reconciled automatically on the next start. If a request is left
behind:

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
automation.

### Direct controller command

```bash
sudo /home/.zerodeck/bin/zerodeckctl uninstall
```

The command prints what it will remove and asks you to type `yes`; `--yes` skips the prompt for
automation. It waits for an in-flight activation, disables and stops the daemon and recovery units,
removes the packaged units, their drop-ins, the keep-list entry and `/etc/zerodeck`, and renames the
update root to `/home/.zerodeck.removed-<timestamp>`.
`--retain <dir>` chooses another retained path.

| Preserved | Removed or retained |
|---|---|
| `~/homebrew` plugins, settings and data | `/etc/systemd/system/zerodeck*.service`, `zerodeck-check.timer` |
| Your Steam and SteamOS configuration | `/etc/zerodeck` (trusted keys and update endpoints) |
| Decky Loader files, if installed | `/etc/atomic-update.conf.d/zerodeck.conf` |
| The retained generations at the printed path | ZeroDeck systemd drop-ins |
| | The active unit and the update root (moved, not deleted) |

The retained directory is the only destructive cleanup and is intentionally manual. Review it before
deleting. To reinstall later, use the verified installer again; do not recreate `/etc/zerodeck` or
the units by hand.

## What is preserved across SteamOS updates

SteamOS replaces `/usr` and only keeps allow-listed `/etc` files. The installer:

- keeps the controller and generations under `/home/.zerodeck` (persistent),
- lists its units, enablement symlinks and `/etc/zerodeck` files in
  `/etc/atomic-update.conf.d/zerodeck.conf` when that directory exists,
- never touches `/usr/local` or the read-only root.

If a SteamOS update removes the menu entries but the service still runs, reinstall the same release;
the installer detects the existing installation and repairs it without touching plugins or data.

## Compatibility and known limits

The [compatibility matrix](https://github.com/ygorsimoes/zerodeck/blob/main/docs/architecture/compatibility-matrix.md)
is the source of truth. In short:

- **Steam client Stable (Webpack):** the tested integration.
- **Steam client Beta with native ES modules:** detected; the loader resolves React from Steam's
  module scripts. A physical ESM client is not yet verified.
- **SteamOS Beta/Preview:** the OS version is reported; it does not by itself decide whether the
  panel works. The Steam client is the layer that changes the UI.
- **Plugins:** ESM and legacy plugin bundles are supported. Plugins that require the official
  `@decky/ui` module/scope search or Steam's internal router receive a diagnostic.
- **Native QAM tab:** partial. The renderer adapter, tab, readiness and fallback are implemented;
  physical Steam QAM verification is still pending. The visible overlay is the supported surface.

The installer and `doctor` never change your SteamOS or Steam update channel. Switching channels is
your decision; ZeroDeck only reports what it observes and keeps the loader on the channel you chose.

## Getting help

1. Run `sudo /home/.zerodeck/bin/zerodeckctl doctor` and keep the output.
2. Collect `sudo journalctl -u zerodeck -n 200 --no-pager`.
3. Open an issue with the SteamOS version, the Steam client channel, the ZeroDeck version and what
   you expected to happen.

Security reports go through [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new),
not public issues. See [SECURITY.md](https://github.com/ygorsimoes/zerodeck/blob/main/SECURITY.md).
