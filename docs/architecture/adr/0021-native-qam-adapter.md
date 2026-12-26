# 0021 — The native QAM adapter is a reversible contract over Steam's UI

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

ZeroDeck's current panel is a React tree mounted into the page document. The native Quick Access
Menu is a Steam-owned BrowserView; it is not a DOM container the page can assume. A public
`__zerodeckQamContainer` hook does not exist in shipped Steam clients, and a physical report shows
that the page overlay can be invisible when it is mounted into the shared 1×1 document.

The loader still needs a single product surface. Keeping two independent applications (native and
overlay) would duplicate plugin, update and diagnostics behavior and let them diverge.

## Decision

- Use one React panel for both surfaces. Only the mount mechanism changes.
- Resolve the visible document explicitly. Never mount the panel into a document that is hidden or
  1×1 when a visible Steam window is available.
- Keep `SharedJSContext` as the context for module discovery and React access. Do not move all
  execution to another CDP target by assumption; if a cross-document path is required, the probe
  decides and a later ADR records the CDP allowlist change.
- Discover the QAM renderer through a small, focused Steam UI bridge: runtime detection, a bounded
  module registry, component candidates with property descriptors, and a transactional patch.
- Use Fiber for discovery and validation only. Do not mutate `memoizedProps`, `pendingProps` or
  `alternate` to force a render.
- Track ownership with a namespaced marker. A disposed wrapper is inert; teardown restores only
  references owned by the ending ZeroDeck instance and preserves third-party patches.
- Model readiness as surface + phase + registered + mounted + visible. Steam visibility is
  authoritative for the native surface and stops polling when the tab is hidden; a patch that has
  not produced a tab stays `prepared` with a pending-integration diagnosis. Closing the QAM, never
  opening it, or starting Steam is not a failure.
- Fall back to a visible overlay when the native surface is unavailable, is removed, or becomes
  structurally incompatible. The fallback uses the same panel. A late renderer failure disposes
  the native patch and mounts the overlay.
- Read the effective mode from `ZERODECK_QAM_NATIVE` or `<root>/state/qam-mode.json` and inject it as
  `window.__zerodeckQamMode`; `off` keeps the overlay, `auto` attempts native with fallback, and `on`
  is QA without weakening structural checks.

## Alternatives rejected

- **Overlay-only:** does not deliver the native Steam experience and has the wrong-document defect.
- **Portal-only hook:** depends on a contract Steam does not expose.
- **Patch every `createElement` call:** too broad, fragile and impossible to attribute safely.
- **Fiber mutation:** relies on React internals that are not a stable contract.
- **Two applications:** duplicates state and management paths.

## Consequences

- Steam UI changes can break the native surface; the bridge fails closed and the overlay remains.
- The probe and fixtures are development-only; they never ship in the release archive.
- A physical Steam Deck is required before the native surface is announced as supported.
- `qam_ready` remains a compatibility field derived from `mounted`; new clients use the structured
  `QamStatus` and the `qam-status-v2` capability.

## Status

Accepted for implementation. Native surface support is gated by the physical QA in `qam-qa.md`.
