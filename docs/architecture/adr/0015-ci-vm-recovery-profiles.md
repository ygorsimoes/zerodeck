# 0015 — CI checks the updater lifecycle in one boot on pull requests

## Context

In the reference PR run, a deliberately unhealthy candidate consumed 63 seconds waiting for the
production readiness deadline. Cutting power and waiting for SSH again consumed 57 seconds.
The ordinary install, update, offline rollback and uninstall checks fit in a single boot.

## Decision

- The `pr` profile keeps the packaged lifecycle, including port collision, offline rollback,
  candidate bootstrap and desktop-user uninstall.
- The `recovery` profile additionally runs unhealthy-candidate rollback and hard power loss.
  CI selects it on pushes to `main` and offers it before merge through manual workflow dispatch.
- Stable qualification always selects `full`. It keeps the remaining crash, reboot and recovery
  scenarios and the signed installer scenario when its bundle is available.

## Consequences

The default PR run avoids the deliberately exhausted readiness deadline and the second guest boot.
Maintainers can select a recovery profile on a branch before merging an updater change. Stable
qualification still verifies the same scenario set against the release archives.

## Status

Accepted.
