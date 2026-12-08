# Updater VM gate

`just check-release` also exercises the release tooling without a VM: archive/package identity,
release planning/cut/notes with git-cliff, the tag-only candidate and manifest, provenance/profile
policy, bootstrap and publish scripts, Ed25519 channel signing, the signed install manifest and
installer, the Stable qualification gate, and monotonic Stable/Testing channel and OCI alias
selection from immutable release history.

`vm.sh` is the disposable Linux/systemd gate for the managed loader. It boots a caller-provided
image under QEMU with a qcow2 overlay, installs the packaged release with the shipped
`bootstrap.sh`, and drives the production controller and systemd units over SSH.

The source image is never opened for writing. Every run uses a new overlay and QEMU is always
removed by an `EXIT` trap, including on failure or interrupt.

In CI the `vm` job runs it on KVM against a pinned Arch Linux cloud image
(`just test-updater-vm-ci <dist> <tag> <candidate> <candidate-sha256> <candidate-manual>`, see
`vm-ci.sh`). That is a generic systemd VM, not SteamOS;
SteamOS-specific behavior is validated on a real device only if someone chooses to. The harness
itself is exercised without QEMU by `vm.sh --self-test`.

CI splits the inputs: the required `docker` job uploads the exact PR package (smoke-tested, with
`SHA256SUMS.txt`). The parallel `vm-baseline` job packages a `v0.0.0` fixture from the PR's base
commit and caches the package by source SHA, runner OS and architecture. A cache hit skips the
baseline build. The `vm` job checks both
manifests, confirms the candidate build identity, installs the baseline, and updates to
the PR artifact, and then runs the candidate's own manual/bootstrap through the production stdin
handoff.

The VM job summary reports the time to the first SSH connection and to SSH after each reboot,
alongside the per-scenario timings. On failure the job retains the gate output and the available
QEMU and guest logs. The image download uses bounded retries and verifies the pinned SHA-256
before starting QEMU.

## Requirements

- `bash`, `python3`, `qemu-system-x86_64`, `qemu-img`, `ssh`, `scp` on the host.
- An x86_64 Linux image that boots PID 1 as systemd and starts an SSH server. A generic cloud image
  with a known login key is sufficient; UEFI images may need `--firmware` or `--qemu-arg`.
- A private key accepted by that image. The login user must be the desktop account (for example
  `deck`), own its home, and have passwordless `sudo -n`. Root logins work only because the harness
  delegates user-facing steps with `runuser`; CI never logs in as root.
- Release archives built by `just dist` (or equivalent): the manual archive and the managed
  generation archive must share the same version and build ID.
- For a real cross-version update, a managed archive from a genuinely newer release. Without it the
  harness repacks the installed generation into a distinct digest with the same release identity;
  that exercises apply, verification, rollback and crash recovery, but is **not** a version upgrade.
  The harness records this distinction in its log. Pass the matching candidate manual archive with
  `--candidate-manual` to add the clean candidate bootstrap and uninstall scenarios.
- For the published-installer scenario, a bundle with `install.sh`, `metadata/stable-install.json`
  and its `.sig`, and `targets/<stable-tag>/` containing the archives named by that manifest.
  `qualify-stable.sh` builds it automatically; see its `prepare_installer_bundle` function.

KVM is optional. Without it QEMU uses TCG and is significantly slower; allow several minutes per
boot and use `--scenario-timeout`.

## Usage

```bash
just test-updater-vm \
  /var/lib/libvirt/images/steamos-test.qcow2 \
  ~/.ssh/zerodeck-vm \
  deck \
  dist/zerodeck-v0.1.0-linux-x86_64.tar.gz \
  dist/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz
```

The same command with the next release's managed archive:

```bash
just test-updater-vm \
  /var/lib/libvirt/images/steamos-test.qcow2 \
  ~/.ssh/zerodeck-vm \
  deck \
  dist/zerodeck-v0.1.0-linux-x86_64.tar.gz \
  dist/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz \
  dist/zerodeck-v0.2.0-linux-x86_64.managed.tar.gz \
  dist/zerodeck-v0.2.0-linux-x86_64.tar.gz
```

The last positional value is the candidate manual archive. For `vm-ci.sh` directly, pass an empty
string for the candidate digest position when you do not have a pinned digest.

For a pre-change image with an existing loader, add `--mode convert` (or leave the default
`--mode auto`). The conversion path retains the previous generation as the rollback target.

Run the script directly for image digests, checksum manifests, firmware, memory, port and logging
options:

```bash
bash deploy/update/tests/vm.sh \
  --image /images/steamos-test.qcow2 \
  --image-sha256 <expected-sha256> \
  --ssh-key ~/.ssh/zerodeck-vm --ssh-user deck \
  --manual dist/zerodeck-v0.1.0-linux-x86_64.tar.gz \
  --managed dist/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz \
  --sha256sums dist/SHA256SUMS.txt \
  --candidate dist/zerodeck-v0.2.0-linux-x86_64.managed.tar.gz \
  --work-dir .vm-evidence/2026-11-26
```

`--help` lists every option. Important ones:

| Option | Meaning |
|---|---|
| `--image-sha256` | Fail before QEMU if the image does not match the supplied digest. |
| `--sha256sums` | Check the release archives against the adjacent `SHA256SUMS.txt`. |
| `--manual-sha256`, `--managed-sha256`, `--candidate-sha256` | Explicit trusted digests; they override/complete the manifest. |
| `--candidate-manual` | Candidate manual archive; adds the clean candidate bootstrap and candidate uninstall scenarios. |
| `--installer-bundle` | Published installer plus a signed Stable manifest and archives; adds the published-installer scenario. |
| `--mode auto\|clean\|convert` | Auto-detect an existing ZeroDeck installation and pass `--convert-existing-zerodeck`, or force clean/convert. Use `convert` for a pre-change image with an old loader already installed. |
| `--work-dir` | Keep the overlay, console log, QEMU log and scenario output in this directory. |
| `--accel auto\|tcg\|kvm\|hvf` | Default picks KVM only when `/dev/kvm` is writable, otherwise TCG. |
| `--firmware` / `--qemu-arg` | UEFI/BIOS or other machine-specific QEMU setup. |
| `--boot-timeout`, `--scenario-timeout` | Boot and recovery waits in seconds. |
| `--keep-work` | Keep the default temporary directory instead of deleting it. |

The script computes release digests itself and passes them to `bootstrap.sh`; when a checksum
manifest or explicit digest is supplied, a mismatch fails closed. The source image digest is
re-checked in the cleanup trap on success and failure, and must be unchanged.

For a pre-change systemd image that already has an old ZeroDeck controller, units or
`/home/.zerodeck/current`, `--mode auto` (the default) detects that installation and passes
`--convert-existing-zerodeck`; `--mode convert` forces that path. A clean image uses `--mode clean`.

## Scenarios

| Profile | Used by | Scenarios |
|---|---|---|
| `pr` | Pull requests | One boot for clean baseline install, port collision, update, corrupt/offline rollback, candidate clean install when supplied, and desktop-user uninstall. |
| `recovery` | Pushes to `main` and manual CI by default | Adds unhealthy-candidate rollback and hard power loss during apply. |
| `full` | Stable qualification and direct harness runs by default | Adds killing the apply helper, reboot during recovery, a second recovery pass, reboot after uninstall and signed installer installation when its bundle is supplied. |

Use **Run workflow** in GitHub Actions and select a branch and `vm_profile` to run the recovery
or full profile before merge. Stable qualification always selects `full`.

`corrupt-rollback` restores the baseline before the recovery scenarios. The clean candidate install
then tests the candidate's own bootstrap and controller through the production stdin handoff. It
clears the disposable guest root without invoking the baseline controller's uninstall. The uninstall
proves the candidate removes the managed units and recorded user integration and preserves
`~/homebrew`. The signed installer runs last because it leaves Stable installed.

The user-facing scenarios run as the image's desktop user, never as root: `install.sh` refuses a
root caller and `zerodeckctl uninstall` only accepts a home owned by the user that invoked `sudo`.
`vm-ci.sh` provisions that account from cloud-init. A local run with a different SSH login delegates
to `deck` with `runuser`; a non-root login needs passwordless `sudo -n` for that step.

Each scenario verifies the active `current` digest, the running `zerodeckd` executable under
`/home/.zerodeck/generations/<digest>/bin/`, `/readyz` version/build ID, a non-empty systemd
`InvocationID` (and whether it changed for scenarios that must restart the service), root ownership
of `current`, `last_confirmed`, absence of a pending transaction, and `zerodeck.service` state.

| Scenario | What is proven |
|---|---|
| `bootstrap` | Clean or converted install with the packaged bootstrap and systemd readiness. |
| `port-collision` | A daemon that cannot bind 1337 does not start; releasing the port recovers. |
| `successful-update` | Staged candidate applies through `zerodeck-apply.service`; ready identity and `current` switch; rollback target is retained. With a real `--candidate` this is a cross-version update. |
| `corrupt-rollback` | A missing generation directory and a generation without `release.json` are both refused before the service is stopped; restoring the generation allows an offline rollback. |
| `unhealthy-candidate` | A candidate that passes layout validation but cannot serve is quarantined and the previous generation is restored. |
| `hard-poweroff-during-apply` | QEMU `SIGKILL` while the apply transaction is `verifying`; reboot recovery restores the previous generation. |
| `sigkill-apply-helper` | `SIGKILL` of the independent `zerodeckctl apply` process; `ExecStopPost` recovery restores the previous generation. |
| `reboot-during-recovery` | A guest reboot while `zerodeck-recovery.service` is running; the next boot reconciles disk state. |
| `second-recovery` | Repeated boot/after-apply recovery passes do not change `current` or persisted state. |
| `candidate-clean-install` | The candidate manual's `bootstrap.sh` runs through `bash /dev/stdin` (the exact installer handoff) from a cleared guest root and installs a clean generation. |
| `published-installer` | The published `install.sh` runs as the desktop user from a loopback copy of the signed Stable manifest and archives in a clean guest, creates the recorded user integration, explains a launcher/Stable version difference, and confirms the running identity. |
| `uninstall` | Run through `sudo` as the desktop user: managed units, drop-ins, timer enablement, the recorded Desktop entry and integration record, config and the update root are removed; a retained generation and `~/homebrew` data survive a reboot and no unit returns. |

The reboot scenario gives `zerodeck-recovery.service` a 20 s `ExecStartPre` delay so the watcher can
observe it `activating`, and overrides the packaged 60 s `TimeoutStartSec` to 180 s: systemd applies
the start timeout to `ExecStartPre` as well as `ExecStart`, so a delay equal to the timeout would
make `recover-boot` never run.

The update scenarios use a local fixture authorization in `state/catalog.json` rather than a live
channel. Channel signature, expiry, replay and selection are covered by the Rust catalog tests, and
channel signing by `sign-channel.sh`. The VM gate focuses on privileged systemd activation and crash recovery.
The harness never fetches a real release, never publishes anything, and never contacts Steam.

## Exit codes and evidence

- `0` — every scenario passed.
- `1` — setup or a scenario failed.
- `77` — prerequisites are missing. The message starts with `skipped:` and includes
  `no qemu/image`. A skip is **not** a pass and must not be copied into release evidence as one.

With `--work-dir`, preserve `qemu.log`, `console.log`, `qemu-command.log` and the scenario output as
evidence. Do not commit private keys or images. The harness does not log the auth token or key
material; guest commands and QEMU arguments are recorded without secrets.

## Self-test

```bash
just test-updater-vm-selftest
# or
bash deploy/update/tests/vm.sh --self-test
```

This uses fake `qemu-system-x86_64`, `qemu-img`, `ssh` and `scp` binaries. It proves that a missing
QEMU exits `77` with `skipped: no qemu/image`, a wrong image digest fails before QEMU starts, the
overlay drive and SSH forward are constructed, a mismatching guest identity propagates as a
failure, QEMU is killed, the temporary work directory is removed, and the source image is
byte-identical afterwards. It is part of `just check`/`just ci` through `_release-scripts`.

## Browser smoke

`deploy/update/tests/browser-smoke.mjs` loads the packaged frontend in headless Chrome against a
running daemon. It opens the panel, opens the `CI Echo UI` fixture, asserts that the fixture's Python
backend answered over WebSocket, and proves that closing and reopening the panel keeps a single host
and a single panel.

```bash
pnpm --dir frontend build
pnpm --dir frontend build:e2e
cp frontend/e2e/e2e.html frontend/dist/
cp frontend/dist-e2e/harness.js frontend/dist-e2e/chunk-*.js frontend/dist/
just browser-smoke http://127.0.0.1:1337
```

The daemon must serve the production bundle and the copied `harness.js`/`e2e.html` from its frontend
directory (`ZERODECK_FRONTEND_DIR`). Set `CHROME_PATH` to select a browser; locally, without one the
script exits `77` with `skipped:` and must not be recorded as a pass. The required `docker` job sets
`ZERODECK_RUNTIME_BROWSER=1`: it copies the built harness into the disposable container and sets
`ZERODECK_BROWSER_REQUIRED=1`, so a missing Chrome fails the gate instead of skipping it. The image
and release archives never contain the harness. This is a browser check, not a Steam client check:
ESM bootstrap and native QAM still require physical-device evidence.

### Packaged Playwright suite

`frontend/e2e/specs/` contains Playwright tests for the same packaged page: mount, fixture worker RPC,
close/reopen with a single host, and the production bundle routes. They are deliberately not a dev
server test:

```bash
# once, or in CI before the run
pnpm --dir frontend exec playwright install chromium

just browser-smoke   # prepare the daemon with e2e assets as above
just browser-e2e http://127.0.0.1:1337
```

`ZERODECK_E2E_URL` selects the daemon; traces and video stay off until a redaction check for auth
tokens and payloads exists. The Playwright suite remains the expanded host entry point, not a
required CI job: the required gate currently runs the CDP smoke above against the packaged daemon.
Failure screenshots go to `frontend/test-results/`, which is git-ignored.

## Optional on-device checks

The VM gate cannot show SteamOS-specific behavior, and it does not need to: physical validation is
optional. If you choose to run a build on a Steam Deck, record the Steam/SteamOS build, the managed
digest you installed, and what you observed (update, offline rollback, SteamOS-update survival,
plugin inventory, Game Mode rendering and resource use) in the pull request or release notes.
Nothing waits on that record.
