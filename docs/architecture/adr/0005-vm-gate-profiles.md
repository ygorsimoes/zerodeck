# 0005 — The PR VM gate runs a scenario profile

## Context

The `vm` job booted every recovery scenario on each pull request (about seven to nine minutes),
including scenarios that Stable qualification already runs against the exact published digest.

## Decision

`vm.sh` takes `--profile pr|full`. The PR job runs install, update, offline rollback, unhealthy
rollback and one crash recovery. `corrupt-rollback` stays in both profiles because it restores the
baseline generation the last two scenarios start from. The default `full` profile adds the remaining
recovery and idempotence scenarios for `just qualify-stable`.

## Consequences

- PR feedback is faster; the removed scenarios still gate Stable releases.
- Scenario ordering is load-bearing and documented in `deploy/update/tests/README.md`.
- A change that only affects a full-profile scenario is verified at qualification, not per PR.

## Status

Accepted.
