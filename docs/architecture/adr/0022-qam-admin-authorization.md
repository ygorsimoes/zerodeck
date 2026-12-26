# 0022 — QAM administration requires authorization outside the Steam page

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

The daemon runs as root under systemd. The QAM and plugin frontends share Steam's JavaScript page.
The threat model records that the ephemeral token is available to any local process and that a
plugin frontend is equivalent to a page compromise. Consequently:

- `X-Decky-Auth` authenticates a request, not a human or a trusted UI;
- a React confirmation, a button click or a DOM event is not an authorization boundary;
- a WebSocket route that accepts `zerodeckctl` arguments would become a local privilege-escalation
  path for plugins.

At the same time, the QAM should expose the loader's lifecycle without forcing Desktop Mode for
every operation.

## Decision

- Separate **presentation**, **validation** and **execution**:
  - the QAM requests typed actions;
  - the daemon validates identity, plan, rate limits and single-flight;
  - the updater executes the transaction.
- Accept only closed enums and exact targets. No route accepts a command, executable path, release
  URL, shell argument or free-form `zerodeckctl` string.
- Bind every privileged action to a single-use plan containing the exact source, target, channel,
  managed and host digests, preview identity, rollback source generation, preview return anchor,
  creation time and expiry. The source is the confirmed runtime generation, never `HostIdentity`:
  a managed update can replace the generation while the controller bundle stays unchanged.
- Require OS-mediated authorization outside the Steam page for `apply`, `uninstall`, channel change,
  exact-version selection, preview install, rollback and `qam` mode changes.
- Use a narrowly scoped Polkit action when a working agent exists in Gaming Mode. The action points
  at the root-owned `zerodeck-authorize` wrapper, which accepts only
  `admin authorize --plan <uuid>` and delegates to the installed controller. The authorizer is
  invoked outside the page; the daemon never treats its own root identity as user consent.
- When Polkit is unavailable, advertise `cli-only`: the QAM shows the exact safe command and does
  not execute the privileged action. Read-only status, plugin management and signed update checks
  remain available in the QAM.
- Persist operation state before each phase. A daemon restart must not duplicate an operation; the
  QAM reconnects and reads the persisted result.
- `prepare_apply` distinguishes the operator-run CLI from the daemon-triggered root service. The
  latter requires `authorized_at`; the daemon rejects an unapproved plan before starting any root
  unit. It then writes `<root>/state/admin-apply.env` with the exact plan id and starts the unit,
  which runs `admin apply-env`. The service consumes that id under the plan lock instead of
  re-reading the single slot. The secure default is `ZERODECK_ADMIN_AUTH=cli-only`.
- `authorize` is idempotent: once the external command recorded `authorized_at`, the route returns
  the plan and the QAM can apply it. Before that it returns the exact `pkexec` or `sudo` command.
  The external CLI prints the root-owned plan (action, source, target, digests, preview and expiry)
  before recording approval. In the `cli-only` path it requires an explicit interactive `yes` (or
  `--yes` when non-interactive); in the Polkit path the OS prompt is the consent surface and the
  narrow wrapper passes `--yes` only after `pkexec` authenticated the operator, while the QAM has
  already displayed the same exact plan. Polkit is advertised only when the operator has marked the
  physical prompt as verified (`ZERODECK_POLKIT_CONFIRMED=1`); the default remains `cli-only`.
- One execution route (`apply`) handles every plan; the plan's `AdminAction` selects the operation.
  Plan creation and the claim/operation reservation take one cross-process execution lock; the
  operation is reserved before the plan is consumed. A live operation lease blocks new plans and a
  second service start. The lease is a bounded fallback for a killed oneshot, not a second state
  machine. The authorized source generation is carried into the activation request, so a managed
  update between authorization and commit is rejected by the existing `expected_active` check.
- Uninstall uses an executor independent of the daemon, preserves `~/homebrew` and removes only
  ZeroDeck-owned units, links, policies and files.

## Residual risk

A plugin that shares the page can consume a plan **already authorized by the user** for its exact
target. It cannot create a new authorized target, change the target, or authorize itself. The window
is bounded by single-use consumption, expiry and rate limiting. This is recorded as an accepted
residual risk, not a claim that the page is a security boundary.

## Alternatives rejected

- **React confirmation only:** forgeable by plugin JavaScript.
- **Token-only admin RPC:** any local process can read the token.
- **Generic `zerodeckctl` bridge:** arbitrary command execution from the page.
- **Root daemon calling `pkexec` directly:** that would run as root without a user prompt.
- **Password in React:** exposes the credential to plugin JavaScript.
- **`NOPASSWD` sudo:** grants broad root execution to any local process.

## Consequences

- The complete QAM experience is conditional on the Polkit proof in Gaming Mode; the CLI fallback
  is a supported, explicit product state.
- The installer must install and remove the Polkit action, the narrow `zerodeck-authorize` wrapper,
  the exact-plan environment file and the `zerodeck-admin.service` unit ownership-aware, and the
  SteamOS atomic-update allowlist must include them.
- `doctor` and `zerodeck/system/status` must report the effective authorization capability.
- The threat model gains a new administrative boundary and must be updated with this ADR.

## Status

Accepted. Phase 4B is gated by the authorization probe; Phase 4A and the CLI fallback ship
regardless.
