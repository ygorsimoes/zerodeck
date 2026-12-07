# 0005 — The PR VM gate runs a scenario profile

## Context

The `vm` job booted every recovery scenario on each pull request (about seven to nine minutes),
including scenarios that Stable qualification already runs against the exact published digest.

## Decision

`vm.sh` takes `--profile pr|full`. The PR job runs install, update, offline rollback, unhealthy
rollback, one crash recovery and the uninstall contract. `corrupt-rollback` stays in both profiles
because it restores the baseline generation the last scenarios start from. The default `full`
profile adds the remaining recovery and idempotence scenarios, the uninstall reboot proof and the
published-installer flow for `just qualify-stable`.

The uninstall scenario joined the PR profile after a qualification-only run failed seconds from the
end because the harness invoked the uninstall as root while the product validates that `SUDO_UID`
owns the home. The scenario is cheap (seconds, no reboot in the PR profile) and now also covers the
user integration record the published installer writes.

## Consequences

- PR feedback is faster; the removed scenarios still gate Stable releases.
- Scenario ordering is load-bearing and documented in `deploy/update/tests/README.md`.
- A change that only affects a full-profile scenario is verified at qualification, not per PR.

## Status

Superseded by [ADR 0015](0015-ci-vm-recovery-profiles.md).
