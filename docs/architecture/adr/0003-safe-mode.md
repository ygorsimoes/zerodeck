# 0003 — Safe mode is a process flag, not a persisted setting

## Context

An operator needs to bring the loader up without executing third-party code while diagnosing a
broken plugin, without editing files owned by the unprivileged user.

## Decision

`--safe-mode` / `ZERODECK_SAFE_MODE=1` makes the daemon discover plugins but not start backends or
load frontends. `/readyz` reports `safe_mode`; install, enable and reload answer `SafeModeError`.
It is read only from the daemon's own command line or environment, which root controls, and is never
read from `loader.json`. `zerodeckctl doctor` is read-only and reports the same view for support.

## Consequences

- Recovering a plugin setup needs a restart without the flag.
- The authenticated UI cannot leave safe mode by itself.
- CEF safe mode remains a separate, persisted marker for Steam injection failures.

## Status

Accepted.
