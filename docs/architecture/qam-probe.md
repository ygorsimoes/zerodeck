# QAM probe

The QAM probe is a development-only tool. It observes Steam's CEF targets over the loopback
debugger and records a sanitized report. It is not part of `frontend/dist`, the release archive or
the daemon.

## Safety contract

- Only loopback hosts (`127.0.0.1`, `localhost`, `::1`) and explicit ports are accepted.
- Only `Runtime.evaluate` is sent. No navigation, no page reload and no DOM mutation.
- `passive` reads titles, sizes, script metadata, globals and React roots.
- `active` additionally inspects the Webpack module cache for candidate exports. It never calls a
  module export or a component.
- The report is rebuilt from an allowlist: no tokens, cookies, storage, URL query, UI text, source
  code or arbitrary object crosses the boundary.
- The output is bounded to 256 KiB; strings to 200 characters; arrays and objects to 200 entries.

## Usage

From the repository root, inside the dev container:

```bash
just qam-probe -- --mode passive
just qam-probe -- --mode active --out /tmp/qam-report.json
```

Natively:

```bash
pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive
```

The Steam Deck uses port `8081` in some client builds; pass `--port 8081` when needed.

## What to capture

1. `SharedJSContext` and `Steam Big Picture Mode` target descriptors.
2. `QuickAccess_uidN` and `MainMenu_uidN` targets and their dimensions.
3. Whether the shared document is 1×1 and which document is visible.
4. The QAM structural ids (`#QuickAccess-Menu`, `#QuickAccess-NA`) and tab keys.
5. React roots and the QAM renderer candidate.
6. Webpack or ESM registry evidence and the effective `window.__zerodeckQamMode`.
7. The effective authorization capability (`polkit`, `cli-only`, `unavailable`) from
   `scripts/qam-auth-probe.sh` and `zerodeck qam status`.

The production bridge consumes the same observations through `detectRuntime`, the Webpack/ESM
registry and `discoverNativeQamRenderer`; it never calls a component during discovery. The probe
remains development-only and is not part of the archive.

Store only sanitized fixtures under `frontend/tests/fixtures/qam/`. Never commit a raw CDP dump.
