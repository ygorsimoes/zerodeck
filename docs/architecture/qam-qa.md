# QAM physical QA

This checklist is evidence for the release gate. Record the SteamOS build, Steam client build and
channel, ZeroDeck version, device, date and result for every row. A headless browser or a VM does not
satisfy a row that names a physical Steam Deck.

## Authorization gate

Run `bash scripts/qam-auth-probe.sh` as the desktop user and
`zerodeck qam status` for the effective native mode. Record exactly one authorization result:

| Result | Consequence |
|---|---|
| `polkit` | Phase 4B may be enabled after the controlled authorization test passes. |
| `cli-only` | QAM read-only/plugin management only; privileged actions show the CLI command. |
| `unavailable` | Same as `cli-only`; `zerodeck qam status` and the QAM authorization line must explain the missing mechanism. |

The secure default is `ZERODECK_ADMIN_AUTH=cli-only`. A `polkit` result is not enabled merely by the
probe: `pkexec /home/.zerodeck/bin/zerodeck-authorize admin authorize --plan <uuid>` must display a
prompt outside the Steam page, the QAM must display the same exact plan before the operator invokes
it, and `zerodeck-admin.service` must then accept the exact plan only because `authorized_at` was
recorded. The wrapper passes `--yes` after the `pkexec` prompt authenticated the operator; the
`cli-only` command keeps the interactive plan confirmation.
Polkit is advertised only when the operator has marked the physical confirmation surface verified
with `ZERODECK_POLKIT_CONFIRMED=1`. The service reads the plan id from the root-owned
`state/admin-apply.env` written by the daemon; it never re-reads the single slot. In `cli-only`, run
`sudo /home/.zerodeck/bin/zerodeckctl admin authorize --plan <uuid> --root /home/.zerodeck`, then
retry Apply in the panel.

A session bus alone is not proof. Before enabling Phase 4B, perform one controlled, harmless
authorization with the QAM helper and confirm that the prompt appears outside the Steam page.

`zerodeck qam status` separates the root-owned `saved` preference from the running daemon's
`active` view: `saved` names the configured mode and source (`state` or `default`), `active`
names the mode, surface, phase and CEF state confirmed by the injected frontend (or is `null`
when the daemon is not reporting, including when the recorded daemon PID is no longer alive),
`effective_surface` is the surface currently reported for the active page, and `pending` is true
until the effective mode is confirmed on an active page. `zerodeck qam off|auto|on` writes the
preference and the running supervisor applies it live without restarting the daemon or Steam.

## Matrix

### Steam integration

| # | Scenario | Expected | Evidence |
|---|---|---|---|
| 1 | Fresh Gaming Mode entry | ZeroDeck tab appears without Desktop Mode | screenshot / log |
| 1a | `zerodeck qam off` during a live session (no restart) | native attempt disabled at runtime; visible overlay remains; `saved.mode` is `off` and `pending` clears once `active.mode` is `off` | `zerodeck qam status` |
| 1b | `zerodeck qam auto` during a live session (no restart) | native attempt resumes at runtime with overlay fallback; `active` reports the confirmed mode and `effective_surface` | `zerodeck qam status` |
| 2 | Open and close QAM 5 times | exactly one tab, no duplicate icons | count |
| 3 | D-pad, A, B, scroll, tab switch | full navigation without mouse/touch | video / notes |
| 4 | Restart Steam | one tab, no stale root or listener | log |
| 5 | Sleep/resume | panel still opens, no duplicate | log |
| 6 | Incompatible/renamed renderer | visible overlay fallback, no crash loop | log |
| 7 | Decky installed | no global/patch overwrite; conflict reported | log |
| 8 | QAM closed for 10 minutes | no visual polling, heartbeat remains healthy | metrics |

### ZeroDeck lifecycle

| # | Scenario | Expected | Evidence |
|---|---|---|---|
| 9 | Check updates | signed result persisted with validity | status |
| 10 | Upgrade | reconnect, new version, no duplicate request | operation log |
| 11 | Stable → Beta | channel changes independently of SteamOS/Steam | status |
| 12 | Beta → Stable | returns without touching other channels | status |
| 13 | Exact version + pin | pinned version survives channel upgrades | status |
| 14 | Managed Preview | activates and returns | status |
| 15 | Full Preview | host transaction activates and returns | status |
| 16 | Rollback offline | previous generation starts without network | status |
| 17 | Uninstall | plugins/settings/data preserved; tab and patches gone | filesystem/status |

### Security and reliability

| # | Scenario | Expected | Evidence |
|---|---|---|---|
| 18 | Plugin calls `system/apply` without external approval | `AdminAuthorizationRequired` with the exact command; plan remains unconsumed | test/log |
| 19 | Invalid signature/digest | install blocked before mutation | log |
| 20 | Revoked/expired preview | not installable | status |
| 21 | CLI, QAM, timer concurrency | one operation, others refused | log |
| 22 | Network failure mid-download | no corrupted installation | status |
| 23 | Failed activation | rollback/recovery path | log |
| 24 | Restart during apply | no duplicate operation | operation log |
| 25 | Teardown | third-party patches preserved | inspection |
| 26 | Native close/reopen | reopen landing appears; no empty tab; one tab only | screenshot/log |
| 27 | Expired/abandoned plan | replaced or cancelled; next plan is accepted | operation log |
| 28 | Changed signed target | apply rejected before activation; plan not consumed | log |
| 29 | Structured heartbeat | `qam` reports `surface`, `phase`, `registered`, `mounted`, `visible`; `qam_ready` matches `mounted` | `/cef/status` |

### Performance

| # | Scenario | Target | Evidence |
|---|---|---|---|
| 30 | Steam discovery | once per context; no per-render scan | instrumented marks |
| 31 | QAM closed | no visual polling; heartbeat only; status reads state without spawning a controller | CPU/metrics |
| 32 | 10 reinjections | no listener/root growth | counts |
| 33 | Existing budgets | no unjustified regression | `performance-budget.md` |
| 34 | Managed update changes generation, host unchanged | QAM reports the new confirmed generation; old plan is rejected | status/log |
| 35 | Concurrent plan consumption | exactly one apply wins; the other is refused | log |
| 36 | Second plan while an operation is live | refused; no second service start | log |
| 37 | Exact/full target consent | plan shows managed and host digests; execution rejects a changed host archive | plan/log |
| 38 | Uninstall success | `/home/.zerodeck` is not recreated; audit record is in the retained tree | filesystem |
| 39 | CLI and QAM uninstall | both remove the Polkit policy through the shared executor | filesystem |
| 40 | Interrupted operation | lease expiry records a terminal failure; QAM stops showing Applying forever | operation log |
| 41 | External approval then uninstall | `Apply plan` completes the uninstall through the single apply route | operation log |
| 42 | Frontend reinjection | `pending_plan` restores the plan id and details from root state | status |
| 43 | Channel/version/preview controls | Stable, Beta, exact version and managed/full preview are selectable | screenshot/log |
| 44 | Rollback control | offline rollback is reachable from the QAM and returns the expected generation | status |
| 45 | Closed QAM input isolation | Steam keys/Enter/Escape are not intercepted while ZeroDeck is closed | manual |
| 46 | Hidden native tab | Steam visibility stops panel polling; showing it resumes | metrics |
| 47 | Full Preview return | anchor identity is restored offline | status |
| 48 | Exact version contract | QAM plan serializes `{kind:"exact_version",version}` and accepts `0.1.0`/`v0.1.0` | plan/log |
| 49 | Cancel over the real dispatcher | `zerodeck/system/cancel` reaches the handler and removes the plan | WebSocket test |
| 50 | Beta → lower Stable | explicit switch selects the lower stable release; automatic upgrade still refuses it | plan/log |
| 51 | Old controller capability | daemon hides admin controls instead of offering unsupported commands | status/log |
| 52 | Claim/reservation interruption | operation reserved before consumption; lease recovers a killed executor | operation log |
| 53 | Source changed during staging | activation rejects the stale `expected_active` before commit | log |
| 54 | Check during pin/preview | stale check is rejected with a clear message instead of reusing an old snapshot | status |
| 55 | Uninstall from systemd | desktop owner is resolved from `/home/deck` and user integration is cleaned | filesystem |
| 56 | Authorization confirmation | CLI prints the plan and requires explicit confirmation; Polkit stays gated | terminal/log |
| 57 | Journal reconciliation | committed transaction wins over an expired lease; operation id matches the pending/last-committed id | operation log |
| 58 | Polling scope | plugin tab avoids health/update calls; system tab uses the consolidated snapshot | metrics |

## Automated gates

The automated coverage has three separate layers; none replaces the physical rows above:

| Layer | What runs | Where |
|---|---|---|
| File/runtime smoke | `zerodeck-bench runtime-smoke` starts the packaged daemon with the `ci-echo` fixture, verifies `/readyz` build identity, packaged frontend files and one authenticated WebSocket plugin RPC (plus the intentional failure fixture). | Required `docker` job via `just check-runtime`; also `just smoke`. |
| Browser with simulated Steam | `zerodeck-bench browser-smoke` opens the packaged frontend in headless Chrome against the daemon via CDP (`bench/browser_smoke.blood`) and exercises the panel fixture; the packaged Playwright suite (`frontend/e2e/specs/`, 4 specs / 17 tests) drives the `?native=1` fake Webpack QAM renderer through the real daemon bundle, host lifecycle and worker RPC. | Required `docker` job sets `ZERODECK_RUNTIME_BROWSER=1` and `ZERODECK_RUNTIME_PLAYWRIGHT=1` and runs `just check-runtime`; `just browser-e2e` remains the manual local entry point against a running daemon. |
| Physical Steam Deck / Steam | Real Gaming Mode QAM tab, Steam renderer, input isolation and sleep/resume behavior in the matrix above. | Manual only; a headless browser, simulated Webpack harness or VM does not satisfy a physical row. |

Run `pnpm --dir frontend test` for the panel, focus, native adapter, readiness and admin contract.
`blood test --engine native packages/lifecycle/admin` covers expiry, single-use consumption,
external authorization and target changes. The browser layer uses the `?native=1` fake Webpack QAM
renderer, so it proves the packaged bundle and host lifecycle, not real Steam internals. These
automated gates do not replace any physical row above.

## Still physical-deck-only

The packaged Playwright suite runs against a simulated Steam surface, so it proves DOM focus,
keyboard activation, responsive geometry and dialog layering only. These items are not verified
by CI and stay manual rows in the matrix above:

- Steam Input A/B/d-pad mapping (rows 3 and 45).
- Native QAM tab spatial navigation into ZeroDeck content (rows 1 and 3).
- `:focus-visible` behavior when Steam moves focus programmatically.
- On-screen keyboard focus and Escape handling.
- Native tab stacking of fixed dialogs and DFL modals above Steam's QAM.

## Exit criteria

- All 60 rows recorded with pass/fail.
- Any failure has an issue, a workaround or a documented accepted limitation.
- `blood check`, `blood test --engine native` and `just ci` pass on the tested commit.
- The Full Preview is tested on the device and returned with `zerodeck switch back`.
