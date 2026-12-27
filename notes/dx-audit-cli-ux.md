# DX audit C — contributor command surface & CLI UX

Read-only audit of `main` at `8d5ca8e` for the commands a contributor meets when working locally.
No production code, tests or existing docs were changed. The only committed file is this note.

**Evidence environment:** Docker image `zerodeck-blood-dev:0.0.24-verify`, Ubuntu 26.04 host,
`just 1.59.0`, Linux x86_64. Built all seven Blood entrypoints with `blood pkg fetch` and
`blood build` (daemon, CLI, controller, installer, recover, release, signer). Also ran as UID 1000
with a mock `sudo`/controller/installer to observe delegation, and ran the TUI under a real PTY
(`100x30`, `TERM=xterm-256color`). All CLI help and error text inspected is English; the only
non-ASCII characters are UI symbols/typography (`·`, `—`, box drawing, arrows), not non-English
text. Reproduction snippets use `./bin/` as shorthand for those built binaries (the same seven
builds live in `.blood/bin/` after `just check-blood`, per `justfile:727-736`); `./mock/zerodeckctl`
is a small executable that echoes its argv for delegation checks.

## Verdict

- **Three competing front doors, 58 public `just` recipes, and seven binaries** expose overlapping
  development operations (`scripts/dev-run.sh`, `just setup|check|dev`, and installed-style
  `zerodeck`/`zerodeckctl`). There is no single contributor entrypoint.
- **Time to first run is not coherent today:** the README path is one command
  (`./scripts/dev-run.sh`) but it produces a daemon with no usable `zerodeckctl`, no built frontend
  and no persisted dev-daemon log; the CONTRIBUTING path is three commands (`just setup`,
  `just check`, `just dev`) and still has no documented contributor `logs` command. Target:
  one command to run, one to check, one to inspect logs.
- **Top blocker (DXC-01):** a fresh dev build only builds `zerodeckd` and `zerodeck`; every
  delegated `zerodeck` command (`status`, `doctor`, `logs`, `backup`, `qam`, `dashboard`, ...)
  fails because `/home/.zerodeck/bin/zerodeckctl` does not exist. README explicitly tells users
  to run `./.dev-home/bin/zerodeck <command>`.
- **Unwired public command (DXC-02):** `zerodeck reset-cef` is advertised in the root help but is
  a hard-coded failure stub (`reset-cef requires daemon HTTP access, which is not enabled for
  the Blood CLI yet`, exit 1), even though the controller already implements `reset-cef`.
- **Flag contract is unreliable (DXC-06–DXC-09):** every subcommand help prints every global flag,
  including flags that subcommand rejects; accepted `--quiet`/`--offline`/`--yes` are often
  silently dropped; unsupported flags and missing repair consent exit `1` instead of usage `2`;
  `logs --lines` validates a different range in wrapper and controller.
- **Security tooling has a silent wrong-action bug (DXC-03):** `zerodeck-signer verfy ...` (or any
  unknown first word) defaults to `sign` and exits `0` instead of reporting an unknown command;
  the binary is named `zerodeck-signer` while help/version/errors call it `zerodeck-sign`.
- **Help/discovery gaps (DXC-10–DXC-12):** `zerodeckctl`, `zerodeck-release`, `zerodeck-install`
  and `zerodeck-signer` return byte-identical root help for any `subcommand --help`;
  `zerodeck-install --help` does not even show a usage line or flags; `zerodeckd --help` and
  `--version` exit `2` as unknown arguments.
- **Positive findings:** `zerodeck --help`, per-subcommand public help, completions, backup
  (`0600` archive), status/doctor/logs/qam on a temp root, and the PTY dashboard all work when a
  controller is available. Targeted native tests passed except two default-30s timeouts that both
  passed when rerun with a 120s timeout.

## Build and test evidence

```text
Docker build: zerodeck-blood-dev:0.0.24-verify
blood pkg fetch: pkg: 6 verified dependencies
blood check: ok: check
Built:
  daemon.main        -> zerodeckd        2.9M
  zerodeck_cli.main  -> zerodeck         878K
  controller.main    -> zerodeckctl      2.5M
  installer.main     -> zerodeck-install 1.6M
  recover.main       -> zerodeck-recover 427K
  release.main       -> zerodeck-release 2.3M
  signer.main        -> zerodeck-signer  328K
```

Targeted native tests (`blood test --engine native` in the pinned image):

| Package | Picked | Passed | Failed | Note |
|---|---:|---:|---:|---|
| `apps/cli` | 44 | 44 | 0 | CLI parser/exec/render/dashboard tests |
| `apps/controller` | 56 | 55 | 1 | `controller.backup and restore stream a file larger than 64 MiB...` timed out at default 30s; passed at 120s |
| `apps/installer` | 25 | 24 | 1 | `installer.W3-1.2 run_host must not extract swapped managed archive...` timed out at default 30s; passed at 120s |
| `apps/recover` | 20 | 20 | 0 | |
| `apps/release` | 52 | 52 | 0 | |
| `apps/signer` | 4 | 4 | 0 | Does not cover the typo-drop bug in DXC-03 |
| `packages/terminal` | 21 | 21 | 0 | Pure TUI state/render tests |

Smoke results:

- `./scripts/dev-run.sh --docker --build-only --home /tmp/.../dev-home` exited `0` and built only
  `bin/zerodeckd` and `bin/zerodeck`.
- `./scripts/dev-run.sh --docker --home ... --port 13487` reached its ready line, served
  `/healthz`, shut down cleanly on `SIGINT` (timeout wrapper reported its own `124`).
- `zerodeck` with the built `zerodeckctl` and a temporary home made a backup archive with mode
  `600` (326 bytes), refused an existing destination with exit `1`, and `zerodeckctl backup --json`
  returned JSON while the public wrapper rejected `--json`.
- `zerodeck` under a real PTY rendered the **Dashboard / Diagnostic / QAM / Logs / Actions** TUI
  tabs and exited `0` on `q`; it showed the public snapshot-unavailable state for an empty root.
- Non-root (`UID 1000`) probes with fake `sudo` confirmed: `status`, `logs`, `backup` invoke the
  controller directly; `update`, `qam`, `switch`, `rollback`, `restore`, `uninstall`, `repair`
  elevate through `sudo`; `--no-color` adds `NO_COLOR=1` (and `--preserve-env=NO_COLOR` for sudo).

## Exit-code contract observed

| Binary | Observed exit codes |
|---|---|
| `zerodeck` | `0` success/help/version; `1` runtime/spawn, unsupported flag, missing repair consent; `2` parse/usage/invalid value; child status propagated (controller `StartRequired` is documented as `75` and covered by `apps/cli/exec_tests.blood`) |
| `zerodeckctl` | `0` success/help/version; `1` operation failures, doctor failures, unsupported flags; `2` parse/usage; `75` for `upgrade`/stage required |
| `zerodeck-install` | `0` success/help/version; `1` runtime; `2` usage |
| `zerodeck-recover` | `0` success/help/version; `1` filesystem/recovery error; `2` usage |
| `zerodeck-release` | `0` success/help/version; `1` operation failure; `2` usage (no args writes the one-line usage to stdout, exit `2`) |
| `zerodeck-signer` | `0` success/help/version and, incorrectly, unknown-command typos (DXC-03); `1` sign/verify failure; `2` usage |
| `zerodeckd` | `0` `--check-config`; `2` any unknown argument, including `--help`, `--version`, `-h`, `-V` |
| `scripts/dev-run.sh` | `0` run/build-only/check/help; `1` validation/build/health error; `130` Ctrl-C |
| `just` | `0` success; `1` recipe failure; Ctrl-C surfaces as `error: recipe ... failed on line ... exit code 130` |

## Full CLI inventory

Legend for **non-root**: `Yes` = ran/expected without root; `Via sudo` = the public wrapper
elevates or the direct binary mutates root-owned paths; `Partial` = read paths work but depend on
readable root state/journal permissions; `No` = root-only/unimplemented.

### Public wrapper: `zerodeck`

Shared/global flags (accepted before or after the subcommand; not all are honored per command):
`--json`, `--quiet`, `--no-color`, `--check`, `--yes`, `--offline`, `--root <ROOT>`,
`--controller <CONTROLLER>`, `-h/--help`, `-V/--version`.
Environment defaults: `ZERODECK_UPDATE_ROOT`, `ZERODECK_CONTROLLER`, `UNPRIVILEGED_PATH`,
`ZERODECK_CONFIG_DIR`, `ZERODECK_READY_URL`, `XDG_STATE_HOME`/`HOME` for install reports.
Aliases: `tui` -> `dashboard`; `help <SUBCOMMAND>` (including `help tui`).

| Binary | Command | Purpose / flags (aliases) | Works as non-root? | Needs daemon? | Issues |
|---|---|---|---|---|---|
| `zerodeck` | `qam <status\|off\|auto\|on>` | Inspect/change native QAM mode; `--json`; actions: `status`, `off`, `auto`, `on` | Via sudo (all actions, including status) | No for saved mode; active reporting only when daemon runs | Help lists unrelated flags; `--yes` accepted no-op; `--quiet` suppresses stdout locally without forwarding; `--offline` rejected |
| `zerodeck` | `status` | Print installed/staged/pending state; `--json` | Yes | No (reads state) | `--offline`, `--quiet`, `--yes` accepted but ignored; `--check` shown in help then rejected; fails in dev build (DXC-01) |
| `zerodeck` | `restart` | Restart `zerodeck.service` via systemd | Via sudo | No (needs installed systemd unit) | No flags; hard-coded `/usr/bin/systemctl`; no `--json`; any failure becomes exit 1 `daemon restart failed`; help lists unsupported global flags |
| `zerodeck` | `reset-cef` | Intended to reset CEF safe mode via local daemon | No (unimplemented) | Yes | Hard-coded failure stub, exit 1 (DXC-02); controller implementation exists |
| `zerodeck` | `update` | Advisory/read-only signed catalog check; `--channel stable\|beta\|testing`, `--check-only`, `--check`, `--offline`, `--json`, `--quiet` | Via sudo | No | Always forwards `update --check-only --read-only`; `--check` and `--check-only` redundant; `--yes` accepted no-op |
| `zerodeck` | `upgrade` | One-shot activate staged update; `--channel ...`, `--check`, `--json` only with `--check` | Via sudo | No (may start service) | `--json` without `--check` exits 1, not usage 2; `--quiet` not forwarded for apply path; `--offline` rejected even with `--check` |
| `zerodeck` | `switch <TARGET>...` | Select `stable`, `beta`, `back`, exact version or PR preview; up to 2 target words; `--full`, `--offline` only for `back` | Via sudo | No | `--offline` accepted for `back` but dropped; `--json` rejected although controller supports it; `--yes` accepted no-op; target shape not validated in wrapper |
| `zerodeck` | `rollback` | Restore retained rollback generation | Via sudo | No | `--offline` accepted but dropped; `--json` rejected although controller supports it; `--quiet` suppresses stdout only |
| `zerodeck` | `repair` | Check/reinstall via pinned installer; requires `--check` or `--yes` | Via sudo (installer path) | No | Missing consent returns exit 1 (usage-like); installer path derived from controller parent; `--json` rejected; public path calls installer directly rather than controller repair; help lists unsupported flags |
| `zerodeck` | `doctor` | Read-only diagnostics; `--json` | Yes | No | `--offline`/`--quiet` accepted but dropped/ignored; fails in dev build without controller |
| `zerodeck` | `dashboard` (`tui`) | Interactive terminal dashboard; `--json` after subcommand is status-JSON alias | Yes (QAM/actions via sudo) | Partial (state reads; live data needs daemon/controller) | Requires TTY; global `--json dashboard` rejected while `dashboard --json` works; help does not explain the alias; fails in dev build without controller |
| `zerodeck` | `logs` | Show bounded service logs via journalctl; `--install` (latest install report), `--follow`, `--lines <N>` | Partial (journal permissions or sudo) | No (reads journald) | Wrapper accepts `--lines` 0..65535 while controller enforces 1..1000 (DXC-09); `--offline`/`--quiet` dropped; `--json` rejected; no dev-daemon log path |
| `zerodeck` | `backup` | Export settings/data as new `0600` archive; `--output <PATH>` required, `--homebrew <PATH>` | Yes | No | `--json` rejected though controller supports JSON; `--quiet` accepted but ignored; works on temp root |
| `zerodeck` | `restore` | Restore plugin settings/data; `--archive <PATH>` and `--sha256 <HEX>` required, `--homebrew <PATH>` | Via sudo | No | `--json` rejected though controller supports it; no `--check` dry run |
| `zerodeck` | `uninstall` | Remove managed install, keep user data; `--yes` forwarded | Via sudo | No | `--json` rejected though controller supports it; `--quiet` not forwarded, only stdout suppression; default prompts on TTY |
| `zerodeck` | `completions [SHELL]` | Print completion script; shell `bash` (default), `elvish`, `fish`, `powershell`, `zsh` | Yes | No | `--offline`/`--quiet` accepted no-op; generated completions repeat the misleading global flag matrix |
| `zerodeck` | `help [SUBCOMMAND]` | Print root or subcommand help | Yes | No | `help --help` prints root help; `help tui` prints dashboard help; no hidden/internal help |
| `zerodeck` | `--version`, `-V`; `--help`, `-h` | Print `zerodeck 0.1.7`; print root help | Yes | No | Works; root help captured verbatim below |

### Administrative controller: `zerodeckctl`

Shared flags parsed globally (many are command-specific despite the global block):
`--root <ROOT>`, `--json`, `--yes`, `--check`, `--offline`, `--quiet`, `--no-color`, `--verbose`,
`--metadata-url <URL>`, `--targets-url <URL>`, `--pr <N>`, `--controller <PATH>`, plus hidden
command flags including `--channel`, `--output`, `--homebrew`, `--archive`, `--sha256`,
`--retain`, `--systemd-dir`, `--config-dir`, `--keep-list`, `--user-home`, `--systemctl`,
`--lines`, `--ready-url`, `--plugin-root`, `--generation`, `--generation-archive`,
`--generation-sha256`, `--directory`, `--expected-name`, `--plan`, `--authorization`,
`--enable-marker`, `--disable-marker`, `--discard-request`, `--start`, `--full`, `--follow`,
`--install`, `--user-integration`, `--apply`, `--check-only`, `--read-only`, `--manifest`,
`--signature`, `--keys`, `--expected-version`, `--expected-build-id`, `--prepare`, `--confirm`.
All non-help subcommands print byte-identical root help for `zerodeckctl <cmd> --help`.

| Binary | Command | Purpose / flags | Works as non-root? | Needs daemon? | Issues |
|---|---|---|---|---|---|
| `zerodeckctl` | `status` | Print state; `--json` | Partial (root state must be readable) | No | Global flags listed as if all apply; per-command help absent |
| `zerodeckctl` | `doctor` | Read-only diagnostics; `--json` | Partial | No | Exits `1` on failures; flags/flags help invisible |
| `zerodeckctl` | `update` | Verify/stage/check report; `--channel`, `--check-only`, `--read-only`, `--offline`, `--apply`, `--start`, `--json`, `--quiet`, URLs | Via sudo | No | Several command constraints (`--read-only`/`--offline` require `--check-only`, `--start` requires `--apply`) only discoverable from source/error |
| `zerodeckctl` | `upgrade` | Activate staged update; `--channel`, `--check`, `--start`, `--json` (with `--check`), `--quiet` | Via sudo | No | Exit `75` when start required (documented in root help) |
| `zerodeckctl` | `switch` | `stable`, `beta`, `back`, exact version, `pr`; `--pr`, `--full`, `--start`, `--offline`, `--json` | Via sudo | No | `--json` before subcommand rejected while after accepted; per-command help absent |
| `zerodeckctl` | `preview` | Enter signed preview (`--pr N [--full]`) or leave offline; `--json` | Via sudo | No | Listed in root help; action names/usage not in help; hidden positionals |
| `zerodeckctl` | `rollback` | Restore retained generation; `--json`, `--offline` | Via sudo | No | Per-command help absent |
| `zerodeckctl` | `repair` | Check/reinstall via installer; `--check`, `--yes`, `--json`, `--archive`, `--sha256`, `--generation-archive`, `--generation-sha256`, path overrides | Via sudo | No | Requires local archive flags not shown in help; public `zerodeck repair` uses a different installer path |
| `zerodeckctl` | `backup` | Export `0600` archive; `--output` required, `--homebrew`, `--json` | Yes | No | Root help documents `--output`; all other flags hidden |
| `zerodeckctl` | `restore` | Restore archive; `--archive`, `--sha256`, `--homebrew`, `--json` | Via sudo | No | Per-command help absent |
| `zerodeckctl` | `uninstall` | Remove managed install; `--yes`, `--json`, `--retain`, dir/path overrides, hidden `--user-integration` | Via sudo | No | Destructive prompt; flags only in source/global block |
| `zerodeckctl` | `qam <status\|off\|auto\|on>` | Inspect/change QAM mode; `--json` | Via sudo (public wrapper uses sudo for status too) | Partial | Root help gives only action list; no mode semantics |
| `zerodeckctl` | `dashboard` (`tui`) | Interactive dashboard; `--json` after subcommand returns status JSON | Yes | Partial | Requires TTY unless `--json`; global `--json` before rejected |
| `zerodeckctl` | `reset-cef` | Reset CEF safe mode through local daemon | Yes (HTTP) | Yes | Implemented in controller, but public `zerodeck reset-cef` never calls it |
| `zerodeckctl` | `logs` | Bounded redacted journal logs; `--lines`, `--follow`, `--install`, `--json`, `--offline` | Partial (journal permissions) | No | `--install` delegated-out and fails here; per-command help absent |
| `zerodeckctl` | `recover` | Reconcile interrupted activation; `--discard-request`, `--json` | Via sudo | No | Hidden flags/flags help; not listed in command-specific help |
| `zerodeckctl` | `admin ...` | Typed QAM admin plans: `check`, `plan`, `apply`, `apply-env`, `verify`, `operation`, `cancel`, `capabilities`, `authorize`, `status`; `--plan`, `--authorization`, etc. | Via sudo | No | Entire action grammar only in source/errors; root help says one line; no subcommand help |
| `zerodeckctl` | `steam-preflight` | Inspect/configure Steam CEF marker; `--enable-marker`, `--disable-marker`, `--home`/`--steam-home` | Yes (inspect); Via sudo (if system paths) | No | Flags not in help; mutually exclusive flags only in source |
| `zerodeckctl` | `bootstrap` | Install/convert an extracted verified generation; `--generation`, `--generation-archive`, `--prepare`, `--confirm`, `--convert-existing-zerodeck`, `--check`, `--json` | Via sudo | No | Required generation flag and mode rules invisible in help |
| `zerodeckctl` | `unquarantine <DIGEST>` | Remove reviewed digest from quarantine | Via sudo | No | Positional requirement and digest format not in help |
| `zerodeckctl` | `adopt-plugin` | Root-only: verify/publish local plugin archive; `--plugin-root`, `--archive`, `--sha256`, `--directory`, `--expected-name` | No (root-only) | No | Help says root-only but lists none of the five required flags |
| `zerodeckctl` | *hidden/internal* | `exec-current`, `apply`, `recover-after-apply`, `recover-boot`; `completions` rejected; `tui` alias | Via sudo / partial | Varied | Accepted by parser but absent from help; `completions` always fails with "handled by public wrapper" |

### Host installer, recovery, signer, daemon

| Binary | Command | Purpose / flags | Works as non-root? | Needs daemon? | Issues |
|---|---|---|---|---|---|
| `zerodeck-install` | `verify` | Verify detached signature + manifest; `--manifest`, `--signature`, `--keys` (required), `--channel`, `--min-sequence`, `--json`, `--report-to-stderr` | Yes | No | `--help` returns root help; no flag list; root help lacks usage line |
| `zerodeck-install` | `plan` | Verify + plan downloads/disk; `--manifest`, `--signature`, `--keys`, `--free-bytes` required; `--installed-version`, `--channel`, `--min-sequence`, `--json`, `--report-to-stderr` | Yes | No | Same help flag omission; required `--free-bytes` not shown anywhere in help |
| `zerodeck-install` | `install` | Download/verify/install signed release or local archives; `--keys` required, `--channel`, `--version`, `--pr`, `--full`, `--check`/`--dry-run`, `--json` (with `--check`), `--beta`, `--quiet` (requires `--yes`), `--verbose`, `--no-color`, `--yes`, `--force-reinstall`, `--root`, `--controller-root`, `--systemd-dir`, `--config-dir`, `--keep-list-dir`, `--data-dir`, `--ready-url`, `--systemctl`, `--allow-http`, `--no-sudo`, `--package`, `--sha256`, `--generation`, `--generation-sha256`, `--expected-version`, `--expected-build-id`, `--manifest`, `--signature`, `--start`, `--convert-existing-zerodeck` | Via sudo / custom root | No | 40+ hidden flags; conflict rules only in source/errors; errors omit `zerodeck-install:` prefix |
| `zerodeck-install` | `host` | Host transaction from local archives; `--package`, `--sha256`, `--generation`, `--generation-sha256` required; path overrides, `--start`, `--convert-existing-zerodeck`, `--expected-*`, `--check`, `--json`, `--report-to-stderr` | Via sudo | No | Help says only a one-line description; flags absent |
| `zerodeck-recover` | *(default)* | Restore interrupted transaction; `--root <ROOT>`, `--check` | Via sudo (root state) | No | No daemon; prints filesystem error exit 1 on missing root; default run real root `/home/.zerodeck` |
| `zerodeck-recover` | `recover-boot` | Boot-time transaction recovery; same `--root`, `--check` | Via sudo | No | Help same as default (acceptable); no separate description |
| `zerodeck-signer` | `sign` (default) | Sign document with Ed25519 private key; `-k/--key`, `-i/--input` (aliases `--document`, `--in`, positional), `-o/--output` | Yes | No | Build name `zerodeck-signer` vs help/version `zerodeck-sign`; unknown first word becomes positional input and still signs (DXC-03) |
| `zerodeck-signer` | `verify` | Verify detached signature; `--input`, `--signature` (or `--output`), `--keys` or `--key` | Yes | No | Same naming/typo problem: `verfy` signs; duplicate flags silently overwrite |
| `zerodeck-signer` | `public-key` | Print hex public key; `--key` required | Yes | No | Same naming; no per-command help |
| `zerodeck-signer` | `keygen` | Generate 32-byte seed key file mode `0600`; `--output` required | Yes | No | Works; outputs public key hex to stdout; no per-command help |
| `zerodeckd` | *(no subcommands)* | Run daemon; `--host`, `--port`, `--python-host`, `--python-bin`, `--check-config`, `--healthcheck`, `--safe-mode`; env `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `DECKY_USER_HOME`, `SERVER_HOST`, `SERVER_PORT`, `ZERODECK_UPDATE_ROOT`, `ZERODECK_CONTROLLER`, `ZERODECK_FRONTEND_DIR`, `ZERODECK_PYTHON_HOST`, `ZERODECK_DISABLE_CEF`, etc. | Yes (desktop user) | Is the daemon | No help/version; unknown args exit 2; flags only discoverable from source/scripts; `--check-config` logs a "starting" line rather than a concise check result |

### Release tool: `zerodeck-release`

All commands are offline/network file tooling, run as non-root, and do not need a daemon. Every
subcommand accepts `--help` only by triggering the same flat 4,149-byte root help; many flags
shown below are parsed but not all are documented in that text.

| Binary | Command | Purpose / flags | Works as non-root? | Needs daemon? | Issues |
|---|---|---|---|---|---|
| `zerodeck-release` | `versions <check\|sync\|bump>` | Version marker check/sync/bump; positionals root/version | Yes | No | Flat help; no per-subcommand help |
| `zerodeck-release` | `archive <validate\|identity\|mutate\|pack>` | Inspect/mutate/pack release archives; positional args + `--current` for validate | Yes | No | Flat help; subcommand-specific usage only from errors |
| `zerodeck-release` | `assets` | List release assets; `--dist`, `--tag`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `body` | Render release body; `--input`, `--assets`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `package` | Package manual/managed/all archives; `--mode`, `--tag`, `--image`, `--outdir` | Yes | No | Flat help; Docker required for image path |
| `zerodeck-release` | `manifest` | Emit manifest; `--tag`, `--version`, `--channel`, `--release-id`, `--source-sha`, `--release-sha`, `--build-id`, `--image-digest`, `--profile`, `--dist`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `plan` | Compute release plan; `--channel`, `--sha`, `--version`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `cut` | Cut release/prepare/publish tag; `--channel`, `--operation`, `--sha`, `--version`, `--tag`, `--offline` | Yes | No | Flat help |
| `zerodeck-release` | `candidate` | Inspect/verify candidate; `--verify`, `--release-id`, `--work-dir`, tag/channel/operation/source fields, `--output` | Yes | No | Usage shown as `candidate [--verify] ...`; flags not listed |
| `zerodeck-release` | `tag` | Create tag; `--tag`, `--target-commitish`, `--channel`, `--body`, `--body-text`, hidden `--name`, `--no-draft`, `--prerelease` | Yes | No | Hidden flags not in help |
| `zerodeck-release` | `publish` | Publish draft/release; `--release-id`, `--tag`, `--dist`, `--publish`, `--prerelease`, `--from-draft`, `--body`, `--profile`, `--source-sha` | Yes | No | Flat help |
| `zerodeck-release` | `attest` | Sign attestation; `--dist`, `--tag`, `--version`, `--build-id`, `--source-sha`, `--sequence`, `--expires`, `--key`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `verify` | Verify operation metadata; `--channel`, `--operation`, `--tag`, `--release-id` | Yes | No | Flat help |
| `zerodeck-release` | `verify-descriptor` | Verify signed descriptor; `--descriptor`/`--input`, `--signature`, `--keys`/`--trusted-root`, `--tag`, `--now`, `--sequence-floor` | Yes | No | Help only shows `--descriptor`/`--keys`; aliases hidden |
| `zerodeck-release` | `provenance verify-build` | Verify build provenance; `--file`, `--tag`, `--source-sha`, `--source-ref` | Yes | No | Flat help |
| `zerodeck-release` | `provenance verify-qualification` | Verify qualification provenance; same + `--profile` | Yes | No | Flat help |
| `zerodeck-release` | `qualify` | Build qualification evidence; `--dist`, `--tag`, `--profile`, `--source-sha`, `--source-ref`, `--release-id`, `--run-id`, `--run-attempt`, `--harness-sha`, expected digests, `--scenarios-file`, `--scenario`, `--completed-at`, `--output` | Yes | No | Help omits `--completed-at` and repeats decisions in one line |
| `zerodeck-release` | `verify-predicate` | Verify predicate file; `--input` | Yes | No | Flat help |
| `zerodeck-release` | `verify-channel` | Verify channel directory; `--channel`, `--directory`, `--trusted-root`, `--expected-tag`, `--remote` | Yes | No | Flat help |
| `zerodeck-release` | `sign-channel` | Sign channel documents; `--archive`, `--manual`, `--tag`, `--channel`, `--repository`, `--source-sha`, `--sequence`, `--key`, `--out`, `--min-updater`, `--expires-days` | Yes | No | Flat help; signing key handling is maintainer-only |
| `zerodeck-release` | `update-channels` | Re-sign channels; `--directory`, `--key`, `--allowlist`, `--trusted-root` | Yes | No | Flat help |
| `zerodeck-release` | `preview-prepare` | Prepare preview descriptor; `--pr`, `--head-sha`, `--tested-sha`, `--base-sha`, `--run-id`, `--run-attempt`, `--artifact-id`, `--scope`, `--version`, `--build-id`, `--managed`, `--manual`, `--installer`, `--recover`, `--qualification`, `--expires-days`, `--key`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `preview-publish` | Publish preview assets/index; `--tag`, `--release-id`, `--descriptor`, `--signature`, `--asset`, `--index`, `--key`, `--output-index`, `--sequence`, `--expires` | Yes | No | Flat help |
| `zerodeck-release` | `preview-revoke` | Revoke preview descriptor; `--pr`, `--digest`, `--index`, `--key`, `--output-index`, `--sequence` | Yes | No | Flat help |
| `zerodeck-release` | `sign-preview-index` | Sign preview index; `--input`, `--key`, `--output` | Yes | No | Flat help |
| `zerodeck-release` | `verify-preview-index` | Verify preview index; `--input`, `--signature`, `--keys`, `--sequence-floor`, `--now` | Yes | No | Flat help |
| `zerodeck-release` | `promote-image-aliases` | Update image aliases; `--tag`, `--digest`, `--image-version` | Yes | No | Flat help |
| `zerodeck-release` | `docs-links check` | Check docs links; `<ROOT>`, `--require` repeated | Yes | No | Flat help (used by `just docs-links`) |
| `zerodeck-release` | `doctor` | Release diagnostics; `--dist`, `--tag`, descriptor/signature/trusted-root, `--json` | Yes | No | Flat help; `--keys` alias also accepted |
| `zerodeck-release` | `--version`, `-V`; `--help`, `-h` | Print version/root help | Yes | No | Works; global options must precede command for recognition |

### Repo scripts and wrappers

| Entrypoint | Purpose / interface | Non-root? | Issues |
|---|---|---|---|
| `scripts/dev-run.sh` | Local build+run; `--home`, `--root`, `--port`, `--build-only`, `--check`, `--docker`, `--native`, `-h/--help` | Yes (Docker or Blood) | Builds only daemon+CLI; no controller/installer, no frontend build, no persisted logs, no status/doctor/logs/clean subcommands; home differs from `just dev`; `--check` duplicates a subset of `just check` |
| `scripts/install.sh` | Forwards to `deploy/update/install.sh`; `--help` works; other flags fail unless rendered release template | `--help` yes; install via sudo | From checkout only `--help` is useful: `--version` reports missing value, `--root DIR` reports "installer tag is not embedded" (template not rendered); keeps developer docs focused on `dev-run.sh` instead |
| `scripts/qam-auth-probe.sh` | Read-only QAM authorization probe; no args; prints `unavailable`/`cli-only`/`polkit` | Non-root desktop user only (explicit root error exit 2) | No `--help`; niche hardware QA utility |
| `just` (default) | `just --list --unsorted` | Yes | 58 public recipes; many multi-line comment descriptions display only their last line (DXC-14) |

### `just` recipe inventory (58 public recipes)

| Group | Count | Recipes | Contributor role / issues |
|---|---:|---|---|
| `dev` | 11 | `setup`, `check`, `ci`, `fmt`, `lint`, `test`, `dev`, `qam-probe`, `shell`, `clean`, `website` | Main contributor surface; overlaps `dev-run.sh`; `dev` uses `.dev-homebrew`; `clean` only removes compose containers/volumes, not `.dev-home`/`.dev-homebrew`; descriptions truncated |
| `checks` | 26 | `test-qam`, `test-lifecycle`, `test-qualification`, `test-recovery`, `check-blood`, `check-protocol`, `update-protocol`, `check-policy`, `check-python`, `check-frontend`, `check-website`, `py-test-on`, `py-matrix`, `docs-links`, `check-release`, `check-release-scripts`, `browser-smoke`, `browser-e2e`, `check-release-versions`, `sync-release-locks`, `preview`, `qualify-release`, `lint-infra`, `test-privileged`, `fuzz`, `fuzz-all` | Good CI granularity, too many for a newcomer; mixed first-party checks, maintainer release actions and preview publishing under one group |
| `portal` | 3 | `website-build`, `website-preview`, `test-website` | Website-only; fine as escape hatch, not first-run |
| `runtime` | 18 | `release`, `preview-prepare`, `preview-publish`, `build`, `up`, `down`, `logs`, `smoke`, `dist`, `perf`, `perf-workload`, `dist-managed`, `check-runtime`, `build-browser-harness`, `test-release-package`, `update-channels`, `promote-image-aliases`, `verify-managed-image` | Packaged/runtime + release maintainer tooling; `logs` here means compose `zerodeckd` container logs, conflicting with contributor expectations and `zerodeck logs` |

## `zerodeck --help` output (verbatim)

```text
ZeroDeck plugin loader

Usage: zerodeck [OPTIONS] <COMMAND>

Commands:
  qam          Inspect or change the native QAM mode
  status       Print the installed, staged and pending state
  restart      Restart the installed daemon via systemd
  reset-cef    Reset CEF safe mode using the local daemon
  update       Check the signed catalog without staging an update (advisory/read-only)
  upgrade      Activate the staged update
  switch       Select stable, beta, back, an exact version or a preview
  rollback     Restore the retained rollback generation
  repair       Check the installation and report repair guidance
  doctor       Print read-only diagnostics
  dashboard    Open the interactive terminal dashboard [alias: tui]
  logs         Show bounded service logs
  backup       Export plugin settings and data to a new verified archive (mode 0600)
  restore      Restore plugin settings and data
  uninstall    Remove the managed installation and keep user data
  completions  Print a shell completion script
  help         Print this message or the help of the given subcommand(s)

Options:
      --json                     Print machine-readable JSON where supported (`status`, `doctor`, `update`, `upgrade --check`, `qam`)
      --quiet                    Suppress human-oriented status lines; JSON output is preserved
      --no-color                 Disable color in delegated output
      --check                    Verify only (supported by `update`, `upgrade` and `repair`)
      --yes                      Assume yes for confirmations
      --offline                  Stay offline (supported by `update`, `status`, `doctor`, `logs`, `rollback`, `completions` and `switch back`)
      --root <ROOT>              Root-owned update root [env: ZERODECK_UPDATE_ROOT=] [default: /home/.zerodeck]
      --controller <CONTROLLER>  Controller executable [env: ZERODECK_CONTROLLER=] [default: /home/.zerodeck/bin/zerodeckctl]
  -h, --help                     Print help
  -V, --version                  Print version
```

## Bugs and defects

### DXC-01 — P1 — Dev build omits controller/installer; every delegated `zerodeck` command fails

**Reproduction:**

```console
$ ./scripts/dev-run.sh --docker --build-only --home /tmp/zd-dev
dev-run: built /tmp/zd-dev/bin/zerodeckd and /tmp/zd-dev/bin/zerodeck
$ /tmp/zd-dev/bin/zerodeck status --root /tmp/zd-dev
zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory
[exit 1]
$ /tmp/zd-dev/bin/zerodeck doctor --root /tmp/zd-dev
zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory
[exit 1]
```

The same failure was reproduced for `logs`, `update`, `dashboard --json`, `backup`, and
`--controller` was required to make any of them work. `--root` does not derive the controller
from that root.

**Where:** `scripts/dev-run.sh:156-162` builds only `daemon.main` and `zerodeck_cli.main`;
`scripts/dev-run.sh:197-207` starts the daemon without exporting `ZERODECK_CONTROLLER` for later
shell use; `apps/cli/commands.blood:7-8` hard-codes default root/controller; `apps/cli/main.blood:42-48`
reads `ZERODECK_CONTROLLER` but nothing in the dev flow sets it; `README.md:73` promises
`./.dev-home/bin/zerodeck <command>`; `docs/guides/developer-quickstart.md:20-25` says the script
builds `daemon.main` and `zerodeck_cli.main` and lists only those binaries; `justfile:727-736`
does build all seven, but only into `.blood/bin`, not the dev home.

**Impact:** A contributor following the front-page quickstart gets a running daemon but almost
no working companion CLI; `status`, `doctor`, `logs`, `backup`, `qam`, `dashboard` and all update
commands fail with a path error pointing at an installation that does not exist.

---

### DXC-02 — P1 — `zerodeck reset-cef` is advertised but always fails as an unwired stub

**Reproduction:**

```console
$ ./bin/zerodeck reset-cef
zerodeck: reset-cef requires daemon HTTP access, which is not enabled for the Blood CLI yet
[exit 1]
```

`zerodeck --help` advertises `reset-cef Reset CEF safe mode using the local daemon`, and
`zerodeck reset-cef --help` documents it as a command. The controller already has
`op_reset_cef` and dispatch (`apps/controller/main.blood:921`), so the capability exists one layer
down.

**Where:** `apps/cli/exec.blood:425-427` returns the hard-coded failure; `apps/cli/exec.blood:188-191`
routes it to that in-process stub instead of controller; `apps/cli/render.blood:25,29` advertises
it; `apps/cli/exec_tests.blood:476-504` currently asserts the gap; controller implementation at
`apps/controller/operations_qam.blood:316`.

**Impact:** Documented recovery command is unusable for public CLI users and silently hides a
working controller path.

---

### DXC-03 — P1 — `zerodeck-signer` silently signs on unknown commands/typos, and its name is inconsistent

**Reproduction:**

```console
$ ./bin/zerodeck-signer --help
ZeroDeck offline release document signer
Usage: zerodeck-sign [COMMAND] [OPTIONS]
...
$ ./bin/zerodeck-signer --version
zerodeck-sign 0.1.7
$ echo hello >/tmp/doc && ./bin/zerodeck-signer keygen --output /tmp/key >/dev/null
$ ./bin/zerodeck-signer verfy --key /tmp/key --input /tmp/doc
/tmp/doc.sig
[exit 0]
$ ./bin/zerodeck-signer bogus --key /tmp/key --input /tmp/doc
/tmp/doc.sig
[exit 0]
```

A misspelled `verify` command (or any unknown first word) defaults to `sign`. If `--input` is also
given, the stray positional word is silently ignored; if no `--key` exists it reports the
misleading `zerodeck-sign: sign requires --key <PATH>` instead of an unknown-subcommand error.

**Where:** `apps/signer/cli.blood:45,55-58` defaults `command` to `"sign"`; `apps/signer/cli.blood:149-170`
only recognizes known commands as commands and treats every other bare word as a positional
input; `apps/signer/cli.blood:174-183` prefers `--input` and runs `.Sign`; help/version/error
strings use `zerodeck-sign` at `apps/signer/cli.blood:31-37` and `apps/signer/main.blood:19-41`,
while the build artifact is `zerodeck-signer` (`justfile:721-736`) and the performance doc uses
`zerodeck-signer` (`docs/architecture/performance-budget.md:33`).

**Impact:** Wrong action with success exit code in offline signing tooling is a security/UX risk;
scripts cannot distinguish a valid sign from a typo.

---

### DXC-04 — P1 — `just setup` + `just dev` does not build `frontend/dist`, so a fresh checkout runs without the panel

**Reproduction / inspection:**

```console
$ test -d frontend/dist || echo 'frontend/dist missing'
frontend/dist missing
$ just --dry-run setup
docker compose build dev
docker build --build-arg DEV_UID="${DEV_UID}" --build-arg DEV_GID="${DEV_GID}" -t zerodeck-blood-dev:0.0.24 -f tools/blood/Dockerfile tools/blood
docker compose run --rm $( [ -t 0 ] && [ -t 1 ] || echo -T ) dev just _deps
$ just --dry-run dev
docker compose run --rm --service-ports daemon
```

**Where:** `justfile:43-48` `setup` runs `_deps` only; `justfile:949-950` `_deps` runs
`pnpm install --frozen-lockfile`, never `pnpm --dir frontend build` (the build script is
`frontend/package.json:11`; `justfile:982-983` runs it only from `just check`/`check-frontend`);
`compose.yaml:106` points `ZERODECK_FRONTEND_DIR` at `/workspace/frontend/dist`;
`justfile:95-98` `dev` depends on that path; `apps/daemon/config.blood:135-149` resolves the
frontend directory to `.None` when missing; `apps/daemon/assets.blood:456-460` returns no asset
when `frontend_dir` is `.None`.

**Impact:** CONTRIBUTING's quickstart (`just setup`, `just check`, `just dev`) only works if
`just check` has previously built the frontend; a newcomer who stops after `just setup` and runs
`just dev` starts a daemon that cannot serve the React panel. The README quickstart
`./scripts/dev-run.sh` also never builds frontend/dist.

---

### DXC-05 — P1 — Two dev workflows use different homes and neither provides dev-daemon logs

**Reproduction / inspection:**

```console
$ grep -n 'dev-home' scripts/dev-run.sh justfile
scripts/dev-run.sh:73:if [[ "${HOME_SET}" -eq 0 ]]; then HOME_DIR="${ROOT}/.dev-home"; fi
justfile:95:# Run zerodeckd from source on 127.0.0.1:1337, using ./.dev-homebrew as its home
justfile:98: UNPRIVILEGED_PATH="$PWD/.dev-homebrew" ...
$ just --dry-run logs
docker compose logs -f zerodeckd
$ just --dry-run dev
docker compose run --rm --service-ports daemon
```

`scripts/dev-run.sh` creates `.dev-home`; `just dev` uses `.dev-homebrew`; `just clean` only runs
`docker compose ... down --volumes` and does not remove either checkout directory. `just logs`
follows the `zerodeckd` runtime container, not the `daemon` container started by `just dev`.
`dev-run.sh` writes daemon output only to the terminal; there is no `logs` file. The public
`zerodeck logs` delegates to `zerodeckctl logs`, which calls `journalctl` for installed systemd
units (`apps/controller/operations_logs.blood:188-250`), not the foreground dev daemon.

**Where:** `scripts/dev-run.sh:19-38,73,194-206`; `justfile:95-99,110-113,373-376`;
`compose.yaml:98-111`; `docs/guides/developer-quickstart.md:24-35`; `README.md:55-57`.

**Impact:** A contributor switching between README and CONTRIBUTING sees different state
directories and has no supported way to inspect logs from the dev daemon after it is backgrounded
or after a failure; `just logs` appears to be the log command but shows a different process.

---

### DXC-06 — P2 — Per-subcommand help advertises global flags that the subcommand rejects

**Reproduction:**

```console
$ ./bin/zerodeck status --help | grep -E -- '--check|--json|--offline'
      --json                     Print machine-readable JSON where supported ...
      --check                    Verify only (supported by `update`, `upgrade` and `repair`)
      --offline                  Stay offline (supported by `update`, `status`, ...)
$ ./bin/zerodeck status --check
zerodeck: --check is not supported by this command; use `--help`
[exit 1]
$ ./bin/zerodeck backup --help | grep -E -- '--check|--json'
      --json ... (same global text)
      --check ... (same global text)
```

The generated shell completions also offer all these flags for every subcommand.

**Where:** `apps/cli/render.blood:17-19` defines one shared `global_options_block()`; every
subcommand help at `apps/cli/render.blood:25-41` concatenates `${globals}`; the actual acceptance
matrix is narrower in `apps/cli/cli.blood:8-39` and `apps/cli/parser.blood:89-151`; completion
templates under `apps/cli/completions/` repeat the same global option list.

**Impact:** `--help` is the discoverability contract; it currently tells users flags are valid
that fail at runtime, and the failure exits `1` rather than a usage code.

---

### DXC-07 — P2 — Accepted `--quiet`, `--offline`, and `--yes` are dropped or become no-ops

**Reproduction with a mock controller that prints its argv** (no root/install needed):

```console
$ MOCK_LOG=/tmp/mock.log ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/zd-root status --quiet
{"mock":"controller"}
$ MOCK_LOG=/tmp/mock.log ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/zd-root backup --output /tmp/b.tar.gz --homebrew /tmp/hb --quiet
{"mock":"controller"}
$ MOCK_LOG=/tmp/mock.log ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/zd-root status --offline
{"mock":"controller"}
$ cat /tmp/mock.log
MOCK_CONTROLLER argv: [status] [--root] [/tmp/zd-root] NO_COLOR=<unset>
MOCK_CONTROLLER argv: [backup] [--output] [/tmp/b.tar.gz] [--homebrew] [/tmp/hb] [--root] [/tmp/zd-root] NO_COLOR=<unset>
MOCK_CONTROLLER argv: [status] [--root] [/tmp/zd-root] NO_COLOR=<unset>
```

Also observed: `root rollback --offline`, `switch back --offline`, `status --yes`, and
`upgrade --quiet` do not forward those flags to the controller. In contrast `update --offline`
and `update --json --channel beta` do forward correctly. `zerodeck status --quiet` and
`zerodeck backup --quiet` still print stdout because `keeps_stdout` is true; `qam off --quiet`
drops stdout locally without forwarding `--quiet`, so controller stderr/human diagnostics remain.

**Where:** `apps/cli/cli.blood:27-39` (`supports_offline` includes `status`, `doctor`, `logs`,
`rollback`, `completions`, `switch back`); `apps/cli/cli.blood:103-229` only forwards
`flags.offline` in the `.Update` branch and only forwards `flags.quiet` in `.Update`/`.Upgrade
--check`; `apps/cli/cli.blood:68-78` `keeps_stdout`; `apps/cli/exec.blood:92-96` local stdout
suppression; `apps/cli/parser.blood:129-138` only rejects `--yes` for `backup`, accepts it
everywhere else.

**Impact:** Scripts and users cannot rely on advertised flags. `--quiet` on status/backup is
easy to misread as no-op, and `--offline` on rollback/switch back looks honored while doing
nothing (those commands happen to be offline, so the inconsistency is hidden until flags change).

---

### DXC-08 — P2 — Unsupported flags and missing confirmation use exit `1` instead of usage exit `2`

**Reproduction:**

```console
$ ./bin/zerodeck status --check
zerodeck: --check is not supported by this command; use `--help`
[exit 1]
$ ./bin/zerodeck upgrade --json
zerodeck: --json with `upgrade` requires --check
[exit 1]
$ ./bin/zerodeck --json dashboard
zerodeck: --json is not supported by this command
[exit 1]
$ ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/r repair
zerodeck: repair reinstalls the currently installed build; rerun with --yes after reviewing `zerodeck repair --check`
[exit 1]
```

The CLI's own documented contract (`apps/cli/commands.blood:17-21,51-58`) reserves `2` for usage
errors and `1` for runtime errors. `zerodeckctl` has the same pattern: unsupported flags use
`op_fail`/exit `1` in `apps/controller/main.blood:562-569,598-612` rather than `op_usage`/exit
`2` (e.g. `zerodeckctl --json ...` placement/unsupported combinations).

**Where:** `apps/cli/parser.blood:101-147` constructs `CliError` with `.Error` for
`UnsupportedFlag`, `UpgradeJsonRequiresCheck`, and related validation; `apps/cli/cli.blood:81-88`
returns `.Error` for `RepairRequiresYes`; `apps/controller/main.blood:560-612` uses `op_fail` for
flag validation paths; `apps/controller/operations.blood:18-32` maps `op_fail` to exit `1` and
`op_usage` to exit `2`.

**Impact:** Automation cannot distinguish "bad invocation" from "operation failed". Help
instructions (`--help`) become the only way to tell a flag is invalid after it already failed.

---

### DXC-09 — P2 — `zerodeck logs --lines` accepts values the controller rejects

**Reproduction:**

```console
$ MOCK_LOG=/dev/null ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/r logs --lines 0
{"mock":"controller"}
[exit 0]
$ ./bin/zerodeckctl logs --lines 0 --root /tmp/empty-root
zerodeckctl: invalid value '0' for '--lines <LINES>': expected 1..=1000
[exit 2]
$ ./bin/zerodeckctl logs --lines 1001 --root /tmp/empty-root
zerodeckctl: invalid value '1001' for '--lines <LINES>': expected 1..=1000
[exit 2]
```

`zerodeck logs --help` shows only `--lines <LINES> [default: 100]`, with no valid range. The
wrapper accepts `0..65535`; the controller accepts only `1..=1000`.

**Where:** `apps/cli/parser.blood:67-87` (`parse_u16_strict` checks only `<= 65535` and hands
the raw value to controller at `apps/cli/cli.blood:192-202`); `apps/cli/render.blood:37` omits
range; `apps/controller/main.blood:179-193` rejects outside `1..=1000`.

**Impact:** Invalid input passes public validation and produces a controller-prefixed error only
after process spawn; mock/alternate controllers may accept it silently. The valid range is
undocumented.

---

### DXC-10 — P2 — Sibling binaries have no per-subcommand help; `zerodeck-install` help omits usage and all flags

**Reproduction:**

```console
$ ./bin/zerodeckctl status --help | wc -c; ./bin/zerodeckctl --help | wc -c
2622
2622
$ ./bin/zerodeckctl admin --help | wc -c; ./bin/zerodeckctl --help | wc -c
2622
2622
$ ./bin/zerodeck-release archive --help | wc -c; ./bin/zerodeck-release --help | wc -c
4149
4149
$ ./bin/zerodeck-signer sign --help | wc -c; ./bin/zerodeck-signer --help | wc -c
765
765
$ ./bin/zerodeck-install install --help | wc -c; ./bin/zerodeck-install --help | wc -c
418
418
$ ./bin/zerodeck-install --help
Verify and plan a signed ZeroDeck install

Commands:
  verify  Verify the detached signature and print the normalized manifest
  plan    Verify and plan downloads/disk use without changing anything
  install Download, verify and install a signed release
  host    Install the host transaction (controller, units, recovery binary and one generation)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

`zerodeck-install --help` has no `Usage:` line and mentions none of the 40+ flags accepted by
`install` (e.g. `--package`, `--sha256`, `--keys`, `--root`, `--systemctl`). `zerodeck-release`
help lists commands but no per-command options; `archive`, `candidate`, `provenance`, and
`signer` subcommands are only described by one-line/ellipsis text.

**Where:** `apps/controller/main.blood:217-220` sets a single `cli.help` flag, and
`apps/controller/main.blood:974-976` always returns `main_help_text()`; `apps/controller/main.blood:520-523`
contains only root help. `apps/installer/cli.blood:208-224,243-245,309-311,418-420,646-648`
route every subcommand `--help` to the same `help_text()` and omit flags; `apps/release/main.blood:277-335`
parses global `--help` and emits one flat `help_text()`; `apps/signer/cli.blood:55-58` similarly
returns `.Help` without considering the command.

**Impact:** Contributors and maintainers cannot discover flags from the binary; they must read
Blood source or run commands to trigger error messages. This is especially bad for
`zerodeckctl admin` and release preview tooling.

---

### DXC-11 — P2 — `zerodeckd` has no `--help`/`--version`; those flags fail with parse errors

**Reproduction:**

```console
$ ./bin/zerodeckd --help
zerodeckd: unknown argument: --help
[exit 2]
$ ./bin/zerodeckd --version
zerodeckd: unknown argument: --version
[exit 2]
$ ./bin/zerodeckd -h
zerodeckd: unknown argument: -h
[exit 2]
$ ./bin/zerodeckd -V
zerodeckd: unknown argument: -V
[exit 2]
```

**Where:** `apps/daemon/config.blood:185-238` is a hand-written argv loop that recognizes only
`--check-config`, `--healthcheck`, `--safe-mode`, `--host`, `--port`, `--python-host`, and
`--python-bin`, and returns `unknown argument: ${arg}` for everything else;
`apps/daemon/main.blood:1082-1083` only handles healthcheck separately. There is no help/version
text or exit-0 path.

**Impact:** A binary a contributor will encounter in scripts and crash logs has no built-in
usage or version, and `--help` exits as a usage error rather than printing available flags.

---

### DXC-12 — P2 — `dashboard --json` is asymmetric and undocumented in dashboard help

**Reproduction:**

```console
$ ./bin/zerodeck --json dashboard
zerodeck: --json is not supported by this command
[exit 1]
$ ./bin/zerodeck --controller ./mock/zerodeckctl --root /tmp/r dashboard --json
{"mock":"controller"}
[exit 0]
$ ./bin/zerodeck dashboard --help | grep json
      --json                     Print machine-readable JSON where supported (`status`, `doctor`, `update`, `upgrade --check`, `qam`)
```

`dashboard --json` works only after the subcommand and implicitly becomes `status --json`;
`--json dashboard` fails. The `dashboard` help text lists `--json` only as part of the generic
global block and does not say it aliases status or that placement matters.

**Where:** `apps/cli/cli.blood:8-16` excludes `Dashboard` from `supports_json`;
`apps/cli/parser.blood:95-106` special-cases only `Dashboard` with `!f.json_before`;
`apps/cli/main.blood:65-78` routes `flags.json` to `execute_command(.Status)`;
`apps/cli/render.blood:36` has no dashboard-specific explanation. `docs/guides/steamdeck.md:148-150`
documents the behavior, but is not in CLI help.

**Impact:** Global flags normally work before or after the subcommand (`status --json` and
`--json status` both work); the dashboard exception is surprising and the error message does
not point to the correct syntax.

---

### DXC-13 — P2 — Public `zerodeck --json` is narrower than the controller, forcing text parsing or direct `zerodeckctl`

**Reproduction:**

```console
$ ./bin/zerodeck --controller ./bin/zerodeckctl --root /tmp/r backup --output /tmp/b3.tar.gz --homebrew /tmp/hb --json
zerodeck: --json is not supported by this command
[exit 1]
$ ./bin/zerodeckctl backup --output /tmp/b4.tar.gz --homebrew /tmp/hb --json --root /tmp/r
{
  "path": "/tmp/b4.tar.gz",
  "sha256": "232eb991...",
  "bytes": 326
}
[exit 0]
```

The wrapper's allowlist rejects `--json` for `backup`, `restore`, `rollback`, `switch`, `logs`,
`uninstall`, `reset-cef`, while `apps/controller/main.blood:542-548` explicitly lists most of
those as JSON-capable (`switch`, `rollback`, `preview`, `backup`, `restore`, `uninstall`,
`reset-cef`, `logs`, ...). `zerodeck doctor --json`, `status --json`, `update --json`,
`upgrade --check --json`, `qam --json` do work.

**Where:** `apps/cli/cli.blood:8-17` (`supports_json`); `apps/cli/parser.blood:95-106`
(unsupported flag error); controller support at `apps/controller/main.blood:542-548` and
`main_json_supported`; public help at `apps/cli/render.blood:18` claims `--json` is available
"where supported".

**Impact:** Scripts needing JSON for rollback, logs, backup, restore, uninstall or switch are
pushed to the administrative `zerodeckctl` binary (and its global-flag/root semantics) or must
parse human text; the public CLI does not state which commands are excluded from JSON.

---

### DXC-14 — P2 — `just --list` displays clipped/misleading recipe descriptions

**Reproduction:**

```console
$ just --list --unsorted | grep -E 'ci |browser-e2e|preview-prepare|release \*args|update-channels'
    ci                                          # root-only tests
    browser-e2e base="http://127.0.0.1:1337"    # serving `e2e.html`/`harness.js`. Requires a running daemon and `playwright install chromium`.
    preview-prepare key *args                   # key is mounted read-only at a fixed container path; it never enters the workspace.
    release *args                               # `promote-image-aliases`, `docs-links`, `doctor`.
    update-channels repository channels_dir key # expiry. Runs in the pinned Blood dev image; the private key is mounted read-only at a fixed path.
```

`ci`'s displayed description is only its second comment line (`# root-only tests`), and several
other multi-line comments drop their first line, starting mid-sentence on line two. `release`
looks like it only supports three commands even though the comment above it lists 28.

**Where:** `justfile:54-57` (`ci`), `justfile:220-224` (`browser-e2e`), `justfile:236-242`
(`release`), `justfile:261-265` (`preview-prepare`), `justfile:440-461` (`update-channels`) —
multi-line `#` comments before recipes; `justfile:37-39` default recipe calls
`just --list --unsorted`.

**Impact:** The documented command-discovery path (`just` with no arguments) gives incomplete
or confusing descriptions, making the 58-recipe surface harder to learn.

---

### DXC-15 — P2 — `just clean` does not clean checkout dev state; `dev-run.sh` has no clean/status/logs

**Reproduction / inspection:**

```console
$ just --dry-run clean
docker compose --profile dev --profile fuzz --profile privileged down --volumes --remove-orphans
```

After `dev-run.sh` has run, `.dev-home` exists; after `just dev` has run, `.dev-homebrew`
exists. Running `just clean` executes only the Compose teardown above and leaves both checkout
directories and `.blood/bin` binaries untouched. The docs tell users to remove `.dev-home`
manually for a clean reset (`docs/guides/steamdeck.md:333-338`).

**Where:** `justfile:110-113`; `scripts/dev-run.sh:73,74`; `justfile:364-366,382`; docs at
`README.md:55-57`, `CONTRIBUTING.md:93-94`, `docs/guides/steamdeck.md:337-338`.

**Impact:** New contributors expect `just clean` to reset local state, but must discover and
remove multiple hidden directories manually; no single "clean" owner exists.

## Proposed contributor command model

Today (minimum commands to clone → running → logs):

| Stage | README path | CONTRIBUTING path | Developer quickstart | Steam Deck guide |
|---|---|---|---|---|
| Clone | `git clone` + `cd` | `git clone` + `cd` | `git clone` + `cd` | `git clone` + `cd` |
| Bootstrap | implicit in `dev-run.sh` | `just setup` | implicit in `dev-run.sh` | implicit in `dev-run.sh` |
| Check | not in quickstart | `just check` (or `just test`, `just check-blood`) | `./scripts/dev-run.sh --check` or `just check-blood` | not contributor-focused |
| Run | `./scripts/dev-run.sh` | `just dev` | `./scripts/dev-run.sh` | `./scripts/dev-run.sh` |
| Status/diagnostics | `zerodeck status` / `doctor` (broken in dev home) | not documented | not documented | `zerodeck status` / `doctor` |
| Logs | not documented | `just logs` = runtime container only | not documented | `zerodeck logs --follow` = journald |
| Clean | `Ctrl-C` + `rm -rf .dev-home` | `just clean` (does not remove dev homes) | `Ctrl-C` | `Ctrl-C` + manual remove |

Minimum commands today: **1** for the README run path (`dev-run.sh`), **3** for the
CONTRIBUTING path (`just setup`, `just check`, `just dev`), but **no** documented command that
returns logs for the dev daemon; **5+** once status/doctor/backup or `zerodeckctl` paths are
needed. The README and `just` paths also disagree on the dev home and binary location.

Target surface: **one repo-local entrypoint, `./scripts/dev.sh <command>`**, using the same
host-Blood-or-Docker detection as today and working without `just` or root. Keep `scripts/dev-run.sh`
as a compatibility wrapper for `./scripts/dev.sh run` during migration. The six commands cover
the actual contributor loop; CI's larger `just` matrix remains available as an advanced escape
hatch.

| Target command | Replaces / collapses | Behavior | Owner |
|---|---|---|---|
| `./scripts/dev.sh setup` | `just setup`, image build in `dev-run.sh`, implicit dependency step | Build/resolve pinned image or verify host Blood, fetch packages, install workspace deps; idempotent; report tool choices. | `scripts/dev.sh`, `justfile` (`setup` forwards), `Dockerfile`/`tools/blood/Dockerfile` |
| `./scripts/dev.sh run [--home DIR] [--port N] [--docker\|--native]` | `scripts/dev-run.sh` (default), `just dev`, `just shell` when debugging | Bootstrap if needed; build `zerodeckd`, `zerodeck`, `zerodeckctl`, `zerodeck-install` into `<home>/bin`; build `frontend/dist` if absent/stale; start daemon in foreground, health-poll `/healthz`, tee daemon stdout/stderr to `<home>/logs/daemon.log`; print ready line plus exact dev CLI invocation; clean signal shutdown. | `scripts/dev.sh`/`scripts/dev-run.sh`; `justfile` `dev` forwarding; `compose.yaml` daemon service aligned or removed from contributor path; build list from `justfile:727-736` |
| `./scripts/dev.sh check [--full] [--target PATH]` | `scripts/dev-run.sh --check`, `just check`, `just test`, `just check-blood`, `just check-python`, `just check-frontend`, `just check-website`, `just lint` (when not `--full`) | Default: `blood check` + `blood test --engine native` (current dev-run `--check`); `--full`: full `just check` gate; `--target`: focused Blood package (replaces repeated long `blood test` invocations). | `scripts/dev.sh`; `justfile` private `_check`/`_blood-test`; existing `tools/test-harness.py` |
| `./scripts/dev.sh doctor [--json]` | ad-hoc `zerodeck doctor`, `zerodeck status`, `just` warnings, manual port/image/frontend checks | Preflight environment (Docker/Blood, cache/image, writable checkout/home, port, `frontend/dist`, binary/controller/installer presence, optional running daemon health); then invoke `<home>/bin/zerodeck --controller <home>/bin/zerodeckctl --root <home> doctor --json` when built; exit nonzero on failures. | `scripts/dev.sh`; `apps/controller/doctor.blood`; `apps/cli/main.blood` controller resolution; `apps/daemon/config.blood` `--check-config` |
| `./scripts/dev.sh logs [--follow] [--install] [--runtime]` | `just logs` (runtime), `zerodeck logs --follow`/`logs --install` for dev, manual terminal scrolling | Default: tail `<home>/logs/daemon.log` (written by `run`), `--follow` like `tail -f`; `--install` prints latest install report from `$XDG_STATE_HOME/zerodeck/logs` / `$HOME/.local/state/zerodeck/logs` (reuse `zerodeck logs --install` semantics); `--runtime` keeps current `docker compose logs -f zerodeckd` behavior. | `scripts/dev.sh`; `justfile` `logs`; `apps/cli/exec.blood` install-report reader; `apps/controller/operations_logs.blood` for installed-mode logs |
| `./scripts/dev.sh clean [--all]` | `just clean`, manual `rm -rf .dev-home` / `.dev-homebrew`, `Ctrl-C` cleanup | Default: stop any dev daemon started from the home marker, remove dev logs and generated scratch binaries while preserving plugin settings/data; `--all`: also remove `.dev-home`/`.dev-homebrew` and run Compose down with volumes (current `just clean`). Document what is preserved before deleting. | `scripts/dev.sh`; `justfile:110-113`; `scripts/dev-run.sh:73-76,179-192` |

Other commands map cleanly rather than expanding the front door:

- `zerodeck` remains the **installed/end-user** CLI. Its dev behavior should work because
  `./scripts/dev.sh run` builds `zerodeckctl` and resolves `ZERODECK_CONTROLLER` (for example,
  export the path in a generated `<home>/env` / wrapper or default `--controller` from `--root`
  when `ZERODECK_CONTROLLER` is unset). `zerodeck` does not gain `dev`/`build` subcommands.
- `just` remains the CI/maintainer task runner. Top-level docs point contributors to
  `scripts/dev.sh`; `just check`, `just ci`, release recipes and fuzzing stay available but are
  not part of the first-run path. `just dev`, `just clean`, `just logs` forward to
  `scripts/dev.sh` (with `logs --runtime` for the packaged/runtime container) and `just setup`
  forwards to `scripts/dev.sh setup` so the logic exists once.
- `scripts/install.sh` stays a release-asset wrapper; contributor docs stop presenting it as a
  local install path.
- Current `zerodeck dashboard`/`tui` is the only interactive TUI and stays an integrated
  subcommand of `zerodeck`; it gains no duplicate dev launcher. `scripts/dev.sh run` should
  ensure the controller path is available so the TUI works out of the box.

**Target command count:** clone + `cd` + `./scripts/dev.sh run` = **1 project command** to get a
running daemon with a usable dev CLI and panel; `./scripts/dev.sh logs` = **1** to inspect logs;
`./scripts/dev.sh check` = **1** for the fast check. No `just` install, `npm`/`yarn`, manual
controller wiring or `.dev-home` cleanup knowledge required.

## Prioritized implementation bullets (ready as worker specs)

1. **Unify dev bootstrap and fix DXC-01/DXC-04/DXC-05** (`scripts/` + `justfile` + `compose.yaml`):
   Add `scripts/dev.sh` with `setup`, `run`, `check`, `doctor`, `logs`, `clean`; make
   `scripts/dev-run.sh` a shim to `dev.sh run`. In `run`, build the four dev binaries
   (`daemon.main`, `zerodeck_cli.main`, `controller.main`, `installer.main`) into
   `<home>/bin`, build `frontend/dist` when missing/stale (`pnpm --dir frontend build`), store
   daemon logs at `<home>/logs/daemon.log`, and print an invocation that sets or passes the
   controller path. Make `apps/cli/main.blood`/`commands.blood` resolve the default controller
   from an explicit/dev `--root` (or generated wrapper) when `ZERODECK_CONTROLLER` is unset.
   Add a container smoke test asserting `dev-run.sh --build-only` produces all dev binaries and
   `dev.sh run` reaches `/healthz` with a non-empty `frontend/dist` and `status` working.
2. **Wire or remove `reset-cef` (DXC-02)** (`apps/cli/exec.blood`, `apps/cli/render.blood`,
   `apps/cli/exec_tests.blood`): replace the failure stub with the existing controller
   invocation (`zerodeckctl reset-cef [--json]`), preserving `--quiet`/`--no-color`; make
   `exec_tests` exercise a mock server/controller success and failure. If HTTP access truly
   cannot be shipped, remove the command from `render.blood` and completion templates until it
   is implemented.
3. **Make signer fail closed on typos and pick one binary name (DXC-03)**
   (`apps/signer/cli.blood`, `apps/signer/main.blood`, `apps/signer/signer_tests.blood`,
   `justfile:721-736`, `docs/architecture/performance-budget.md`): only accept recognized
   commands as commands; treat the first bare token as input only after `sign`/`verify` (or
   reject unknown first words with exit `2`), reject a second positional when `--input` is
   already set, reject duplicate flags, and use one name consistently. Add tests for
   `verfy -> exit 2`, `bogus -> exit 2`, `sign doc --key K`, `verify --input doc ...`, and
   `keygen --output` mode `0600`.
4. **Fix public flag validation, forwarding, and exit codes (DXC-06–DXC-09, DXC-12)**
   (`apps/cli/parser.blood`, `apps/cli/cli.blood`, `apps/cli/render.blood`,
   `apps/cli/cli_tests.blood`, `apps/cli/exec_tests.blood`): generate per-command option help
   from the accepted flag sets instead of one global block; make unsupported flags and missing
   `repair` consent `.Usage`/exit `2`; either forward `--quiet`/`--offline`/`--yes` where the
   controller honors them or reject them consistently; make `logs --lines` validate `1..=1000`
   in the public parser and document the range; decide `dashboard --json` placement and state it
   in help (prefer accepting both or a clear "put --json after dashboard" error).
5. **Expose controller JSON through `zerodeck` where scripts need it (DXC-13)**
   (`apps/cli/cli.blood`, `apps/cli/cli_tests.blood`, `apps/cli/render.blood`): allow `--json`
   for `backup`, `restore`, `rollback`, `switch`, `logs`, `uninstall` and `reset-cef` once the
   controller path is wired, or explicitly list the exclusion in help. Add matrix tests for
   every command's `--json` acceptance and each stream being valid RFC 8259 JSON.
6. **Add real subcommand help to all sibling binaries (DXC-10, DXC-11)**
   (`apps/controller/main.blood` + `apps/controller/main_tests.blood`;
   `apps/installer/cli.blood` + installer tests; `apps/release/main.blood` + release tests;
   `apps/daemon/config.blood` + `apps/daemon/daemon_tests.blood` or a new config test): make
   `<binary> <command> --help` print command-specific usage and flags; include `Usage:` and the
   complete `install`/`host`/`admin`/`bootstrap`/`adopt-plugin` flags in `zerodeck-install` and
   `zerodeckctl` help; add `-h/--help` and `-V/--version` to `zerodeckd` with exit `0` and list
   its supported flags. Snapshot-test help exit `0`, stdout non-empty, and no flag advertised
   that the command rejects.
7. **Clean up the `just` surface and docs (DXC-14, DXC-15 + time-to-first-run)**
   (`justfile`, `README.md`, `CONTRIBUTING.md`, `docs/guides/developer-quickstart.md`,
   `docs/guides/steamdeck.md`, `scripts/install.sh` docs): make every recipe doc single-line (or
   use `[doc(...)]` if supported by `just 1.59.0`) and regenerate `just --list` evidence; prune
   or mark maintainer-only recipes/groups so the default list leads with the six contributor
   actions; make `just setup|dev|clean|logs` forward to `scripts/dev.sh` (or clearly label
   `just logs --runtime`); remove `.dev-homebrew` divergence; update docs to point at
   `./scripts/dev.sh run` and explain `logs`, `doctor`, `clean --all`, controller placement, and
   release-only status. Run `just docs-links` after edits.
8. **Regression coverage for the contributor surface** (`apps/cli/cli_tests.blood`,
   `apps/cli/exec_tests.blood`, `apps/controller/main_tests.blood`, `apps/signer/signer_tests.blood`,
   new script smoke test): add a container test that starts from a clean checkout, runs the
   documented one-command flow, verifies `zerodeck status/doctor/logs --install/backup` and
   `zerodeck dashboard --json`, asserts recorded exit codes (`0/1/2/75`), and asserts no
   `.dev-homebrew` path is created. Keep the two 30s-timeout cases from DXC evidence in mind:
   either raise their explicit test timeout or avoid loading-dependent streaming fixtures so
   the documented `blood test --engine native` command is deterministic on constrained machines.
