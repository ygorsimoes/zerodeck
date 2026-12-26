# Steam UI bridge

The bridge is the only part of the frontend that reads Steam's UI runtime. It has four
responsibilities:

1. Detect Webpack, Vite, ESM or an unknown runtime with bounded evidence.
2. Expose a read-only module registry and locate a QAM renderer candidate.
3. Install a transactional patch that appends one ZeroDeck tab.
4. Restore only ZeroDeck-owned references and report structural failures.

## Invariants

- **No execution during discovery:** reading an export descriptor or a `displayName` is allowed;
  calling a component or a factory is not.
- **Bounded work:** module, fiber and candidate walks have hard limits and never run per render.
- **Closed candidates:** a candidate is patchable only when the property descriptor allows it and
  the expected shape validates. Ambiguity returns no candidate.
- **Ownership:** the `__zerodeckOwner` marker records the ZeroDeck instance, context and attempt; a
  stale marker is replaceable and a foreign loader is never overwritten. A disposed wrapper is inert
  and cannot re-enable insertion.
- **Error transparency:** the original renderer's errors propagate. Only ZeroDeck injection errors
  are caught and reported.
- **Fiber is read-only:** Fiber helps locate an already mounted tree and validate the renderer;
  it is not a mutation mechanism.
- **No global takeover:** `SP_REACT`, `SP_REACTDOM`, `SP_JSX`, `DFL`, `DeckyBackend` and
  `DeckyPluginLoader` are published only when no foreign loader owns them.
- **No second application:** the native and overlay surfaces render the same panel.

## Failure classes

| Class | Behavior |
|---|---|
| `renderer_missing` | Keep overlay; report diagnostic |
| `renderer_invalid` | Do not call a non-function; keep overlay |
| `patch_not_writable` | Do not mutate; keep overlay |
| `shape_unknown` | Return the original renderer output; keep overlay |
| `injection_failed` | Dispose the wrapper; keep overlay |
| `surface_lost` | Dispose native surface; mount overlay in the visible document |
| `guard_open` | Stop retrying this incompatible build; keep overlay |
| `conflict` | Do not overwrite; report which globals/patches are foreign |

The root-owned mode from `ZERODECK_QAM_NATIVE` or `<root>/state/qam-mode.json` is injected as
`window.__zerodeckQamMode`. `off` skips the native attempt; `auto` tries it and falls back; `on`
forces the attempt for QA without weakening any structural check.

## Readiness mapping

| Observation | Phase | Registered | Mounted | Visible |
|---|---|---|---|---|
| No renderer yet | prepared | false | false | false |
| Patch installed, QAM not rendered | prepared | false | false | false |
| Patch installed, waiting for Steam | prepared (pending integration) | false | false | false |
| Tab observed in the tab list | ready | true | false | false |
| Panel content committed | ready | true | true | false |
| QAM opened on the ZeroDeck tab | ready | true | true | true |
| Overlay mounted after failure | degraded | false | true | depends on surface |
| No visible surface | failed | false | false | false |

The Blood CEF supervisor remains the authority for instance, context, attempt and stale confirmation.
Heartbeat proves integration health, not that the user has the QAM open.
