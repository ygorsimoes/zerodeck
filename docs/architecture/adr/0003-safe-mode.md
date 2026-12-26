# 0003 — Safe mode is a process flag, not a persisted setting

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

An operator needs to bring the loader up without executing third-party code while diagnosing a
broken plugin, without editing files owned by the unprivileged user.

## Decision

`--safe-mode` / `ZERODECK_SAFE_MODE=1` makes the daemon discover plugins but not start backends or
load frontends. `/readyz` reports `safe_mode`; install, enable and reload answer `SafeModeError`.
It is read only from the daemon's own command line or environment, which root controls, and is never
read from `loader.json`. `zerodeckctl doctor` is read-only and reports the same view for support.

The plugin inventory (`loader/get_plugins` and `loader/plugins_changed`) keeps `disabled` as the
persisted `loader.json` preference and adds `loadable` as the effective permission to execute the
plugin now. In safe mode every entry has `loadable: false` while `disabled` is unchanged. The
frontend `PluginLoader` unloads instances whose `loadable` is false, refuses to import on reload
events, and dismounts already-loaded plugins when a safe-mode inventory arrives. Plugin bundle
routes (`frontend_bundle`, `load_main`, `dist`, `assets`, and the relative asset fallback) return
`403 Forbidden` unless the plugin is loadable; in normal mode a plugin disabled in `loader.json` is
denied there too. The debug hot-reload watcher is not started in safe mode and never emits
`FrontendReloaded` or plugin reload events while safe mode is active.

## Consequences

- Recovering a plugin setup needs a restart without the flag.
- The authenticated UI cannot leave safe mode by itself.
- CEF safe mode remains a separate, persisted marker for Steam injection failures.

## Status

Accepted.
