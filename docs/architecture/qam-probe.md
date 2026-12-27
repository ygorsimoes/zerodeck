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

From the repository root, the default `just` recipe runs in the `dev` container and accepts the
probe flags directly (do not add a literal `--`):

```bash
just qam-probe --mode passive
just qam-probe --mode active --out /workspace/qam-report.json
```

The container has its own loopback namespace, so it cannot reach Steam's CEF debugger running on the
host. To probe host Steam on a Steam Deck or desktop, run outside the container (host `pnpm` and
Node >= 26):

```bash
pnpm install --frozen-lockfile
pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive
```

You can also run the recipe natively with `ZERODECK_NATIVE=1 just qam-probe --mode passive`. The
Steam Deck uses port `8081` in some client builds; pass `--port 8081` when needed. The probe prints
the sanitized report to stdout, or writes it with mode `0600` when `--out <PATH>` is given. A path
written inside the container must live under `/workspace/...` to survive the ephemeral container
(`/tmp` is discarded); native runs can write anywhere writable.

## What the report contains

The report uses `schema: 1` and includes:

1. Target descriptors (`title`, query-stripped `url`, `kind`) for `SharedJSContext`, Steam Big
   Picture, `QuickAccess_uidN` and `MainMenu_uidN` targets.
2. Allowlisted global booleans, script metadata, React roots and the QAM structure the page exposes
   (`#QuickAccess-Menu` ids/classes, tab keys, document path/title and viewport size).
3. In `active` mode, the Webpack module cache's module count and candidate export descriptors.
   `modules.registry` is `webpack` or `unknown`; the probe does not distinguish native ES modules
   and does not read `window.__zerodeckQamMode`.
4. `redactions` and `truncated` markers when the allowlist or output limits were applied.

Related facts are collected outside the CDP probe: `zerodeck qam status` reports the effective native
QAM mode and authorization capability. On a source checkout, `scripts/qam-auth-probe.sh` prints one
of `polkit`, `cli-only` or `unavailable`: `unavailable` means `pkexec` is missing or not runnable;
`cli-only` means `pkexec` exists but there is no D-Bus session bus or the installed
`/home/.zerodeck/bin/zerodeck-authorize` wrapper / Polkit policy is missing; `polkit` means those
prerequisites are present, not that the prompt was exercised or that
`ZERODECK_POLKIT_CONFIRMED=1` is set. The daemon default remains `cli-only`.

The production bridge consumes the same observations through `detectRuntime`, the Webpack/ESM
registry and `discoverNativeQamRenderer`; it never calls a component during discovery. The probe
remains development-only and is not part of the archive.

Store only sanitized fixtures under `frontend/tests/fixtures/qam/`. Never commit a raw CDP dump.
