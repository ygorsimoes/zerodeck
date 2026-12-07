# 0014 — The VM gate logs in as the desktop user

## Context

The updater harness logged in as `root` (or as the cloud image's `arch` account with `sudo`) and ran
every command through root. The product has since grown two user-facing contracts that root cannot
represent:

- `install.sh` refuses to run as root: the public command, PATH blocks, Desktop entries and the
  integration record belong to the desktop user, and only the verified host transaction escalates.
- `zerodeckctl uninstall` validates that the home passed to the privileged removal is owned by the
  user recorded in `SUDO_UID`, then removes the recorded user integration as that user.

A qualification run against `v0.1.7` reached the uninstall scenario and failed with
`/home/deck is not owned by the sudo user`, because the SSH account was `arch` while the home
belonged to `deck`. The PR profile did not run that scenario, so the failure surfaced only at
release time, after the build, attestation and upload stages had already passed.

## Decision

`vm-ci.sh` provisions a `deck` account from cloud-init with the SSH key and passwordless `sudo`, and
logs in as that account. `vm.sh` gains `desktop_script`/`desktop_cmd` helpers that run user-facing
steps as `deck`. A local run with another SSH login delegates through `runuser`, using `sudo -n`
when the login is unprivileged. Preflight supplies passwordless sudo for the desktop account in
local disposable guests. The published-installer scenario no longer sets
`ZERODECK_INSTALL_ALLOW_ROOT=1`, and the uninstall scenario runs through `sudo` as the desktop user
with a recorded Desktop entry, so both contracts are exercised as they ship.

The PR profile now includes the uninstall contract (without the reboot proof).

## Consequences

- Ownership and privilege boundaries are tested by the same code path users run, not bypassed.
- Root-only local images keep working through `runuser`; CI never logs in as root.
- The PR VM job includes the uninstall scenario to catch a
  class of release-time failures before merge.

## Status

Accepted.
