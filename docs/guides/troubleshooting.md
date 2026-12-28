# Troubleshooting

Symptom → cause → exact fix for common local-development, Steam Deck, Docker, Blood, and CLI issues.
If you have not completed setup yet, start with the [Contributor quickstart](quickstart.md).

## Port `1337` already in use

- **Symptom:** `dev: error: port 1337 on 127.0.0.1 is already in use (Decky Loader or another
  zerodeckd may be running)` or `zerodeckd port 127.0.0.1:1337 is already in use (stop Decky Loader or
  another zerodeckd, or pass --port <N>)`.
- **Cause:** Decky Loader or another `zerodeckd` process is bound to `127.0.0.1:1337`.
- **Fix:** stop Decky Loader / the stale `zerodeckd` process, or run on another port:

  ```bash
  ./scripts/dev.sh --port 1338
  ```

  `SERVER_PORT=1338` also sets the default port for `scripts/dev.sh` and `zerodeckd`.

## No panel or `/frontend/*.js` returns `404`

- **Symptom:** requests to `/frontend/index.js`, `/frontend/bootstrap.js`, or
  `/frontend/fallback.js` return HTTP `404`, or `zerodeckd` logs:
  - `zerodeckd warning: no frontend directory configured (set ZERODECK_FRONTEND_DIR or build frontend/dist); /frontend/* will return 404`
  - `zerodeckd warning: frontend directory <dir> has no index.js; /frontend/* will return 404`
- **Cause:** `frontend/dist` was not built, `--no-frontend` was passed, or `ZERODECK_FRONTEND_DIR`
  points to a missing directory. In `apps/daemon/config.blood`, setting `ZERODECK_FRONTEND_DIR` to
  an invalid path returns `None` instead of falling back to `frontend/dist`.
- **Fix:**
  - Run `./scripts/dev.sh` without `--no-frontend` (use `--force-rebuild` if `frontend/dist` is
    stale or incomplete).
  - Or build manually with `pnpm --dir frontend build` (inside `just shell` or with host
    `pnpm@12.29.0`).
  - Confirm `ZERODECK_FRONTEND_DIR` in `./.dev-home/dev.env` points at a directory containing
    `index.js`.

## `/readyz` shows `frontend_ready: false`

- **Symptom:** `GET /readyz` (with `X-Decky-Auth`) returns `"frontend_ready":false`.
- **Cause:** `<frontend_dir>/index.js` was not found at startup (same check as above).
- **Fix:** rebuild the frontend (`./scripts/dev.sh --force-rebuild` or `pnpm --dir frontend build`)
  and restart `zerodeckd`.

## `/readyz` shows `python_host_ready: false`

- **Symptom:** `GET /readyz` returns `"python_host_ready":false`, or `zerodeckd` logs
  `zerodeckd python host unavailable at <dir>`.
- **Cause:** `python3` is missing or older than `3.10`, or `ZERODECK_PYTHON_HOST` / `PYTHONPATH`
  does not point to `hosts/python`.
- **Fix:**
  - Check `python3 --version` (must be `>= 3.10`) and run `./scripts/dev.sh doctor`.
  - When launching `zerodeckd` directly, source `./.dev-home/dev.env` first or pass
    `--python-host "$PWD/hosts/python"` and `--python-bin /usr/bin/python3`.

## Missing `zerodeckctl` or `zerodeck` commands fail

- **Symptom:** `zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: No such file or directory`,
  `zerodeck: cannot run sudo`, or missing `libsodium.so.23` when running `zerodeckctl`.
- **Cause:**
  - Calling `./.dev-home/bin/zerodeck` directly without `dev.env` uses the managed-install defaults
    (`/home/.zerodeck` and `/home/.zerodeck/bin/zerodeckctl`).
  - Public `zerodeck` commands that read or mutate root-owned state (`qam`, `update`, `upgrade`,
    `switch`, `rollback`, `restore`, `uninstall`) invoke `sudo` when `euid != 0`.
  - `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, and `zerodeck-signer` dynamically link
    `libsodium.so.23` (the pinned Debian bookworm ABI target; rolling Arch-based SteamOS may ship a
    newer SONAME, so host execution of `zerodeckctl` outside a container still awaits physical
    Steam Deck verification). `zerodeckd`, `zerodeck`, and `zerodeck-recover` do not link
    `libsodium.so.23`.
- **Fix:**
  - Always use the generated wrapper `./.dev-home/bin/zd <command>` (it sources `dev.env`), or run
    `source ./.dev-home/dev.env` in your shell first.
  - Against a user-owned dev `--root`, call `./.dev-home/bin/zerodeckctl --root ./.dev-home/update-root <command>`
    directly to avoid `sudo`.
  - If `libsodium.so.23` is missing, run `./scripts/dev.sh doctor` to confirm and install the
    distro `libsodium` runtime package (or run inside the Docker image).

## Steam CEF and QAM states

Check the live state (replace `1337` if using `--port`):

```bash
TOKEN="$(curl -fsS http://127.0.0.1:1337/auth/token)"
curl -fsS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/cef/status
```

| State / reason | Cause | Fix |
|---|---|---|
| `waiting_for_steam` / `debugger_unavailable` (`os error 111`) | Steam is not running, or remote debugging is not enabled on `127.0.0.1:8080` | Run `./.dev-home/bin/zerodeckctl steam-preflight --enable-marker` as the desktop user (never root), start or restart Steam, and wait for Gaming Mode UI. HTTP/WS endpoints still work without Steam. |
| `attaching`, `bootstrapping`, `backoff` | Connection or bootstrap retry in progress | Wait a few seconds and re-check `/cef/status`. Repeated failures transition to `safe_mode`. |
| `safe_mode` | Supervisor stopped retrying after repeated failures | Fix the underlying cause, then reset with `curl -fsS -X POST -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/cef/reset` or restart `zerodeckd` (safe mode is in-memory per process). |
| `disabled` | `ZERODECK_DISABLE_CEF=1` is set | Unset `ZERODECK_DISABLE_CEF` (or remove it from a systemd drop-in) and restart `zerodeckd`. |
| Native ES modules reported | Steam's ES module runtime could not resolve React from its module scripts | Restart Steam and run `zerodeckctl doctor`; plugins and data are unaffected. |

## SteamOS immutable root or missing toolchain

- **Symptom:** `dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon`.
- **Cause:** stock SteamOS ships neither Blood `0.0.25` nor Docker, and its root filesystem is
  read-only and reset across SteamOS updates.
- **Fix:**
  - Do **not** run `steamos-readonly disable` just to install packages with `pacman`.
  - **Option A — native Blood `0.0.25` in user space:** download
    `blood-0.0.25-linux-x86_64.tar.gz` (SHA-256
    `0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84`) from the Blood `v0.0.25`
    release, verify the digest with `sha256sum -c`, put `blood` on `PATH`, and export
    `BLOOD_STD_STORE=<extracted>/std-store`. Native builds also need Clang >= 16, `lld`,
    `libsodium-dev`, `libssl-dev`, and `git`. See the copy-paste user-space recipe in
    [`tools/blood/README.md`](../../tools/blood/README.md#native-blood-linux-x86_64).
  - **Option B — Docker on another machine (or user-space Docker):** build on a Linux x86_64 host
    with Docker and copy the binaries (`zerodeckd`, `zerodeck`, `zerodeckctl`), `hosts/python`, and
    `frontend/dist` to the Deck. Note `scripts/dev.sh` has no Podman fallback, and the Blood Docker
    images are `linux/amd64` only.

## Blood cache errors (contention, ownership, placement)

### `error: source was superseded by a newer owner` (or `k2/journal` `ENOENT`)

- **Cause:** two concurrent `blood` processes (for example, two terminals or sibling containers)
  shared the same `$HOME/.cache/blood`.
- **Fix:**
  - When using `./scripts/dev.sh`, ensure `flock` is installed (the script locks
    `~/.cache/zerodeck-dev.lock` automatically).
  - For parallel `just` or `docker run` commands, wait for the other run to finish or assign a
    separate cache directory/volume with `ZERODECK_BLOOD_CACHE=/tmp/blood-cache-2`.

### `cache path "/home/dev/.cache/blood" is not usable: owned by another user`

- **Cause:** Docker created a missing bind-mount directory as `root:root`, or the Blood image was
  built with a different UID/GID than the host user running `docker run`.
- **Fix:**
  - Ensure the host cache directory exists and is owned by you:

    ```bash
    mkdir -p "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    sudo chown -R "$(id -u):$(id -g)" "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
    ```

  - Rebuild the image with matching IDs (`just setup` does this automatically):

    ```bash
    docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
      -t zerodeck-blood-dev:0.0.25 -f tools/blood/Dockerfile tools/blood
    ```

  - Never share the dev cache with `--user 0:0` (`just test-privileged` uses its own named volume).

### Cache inside the checkout rejected

- **Cause:** Blood `0.0.25` rejects a package cache located inside the repository checkout.
- **Fix:** keep `BLOOD_CACHE_DIR` / `ZERODECK_BLOOD_CACHE` outside the checkout (default
  `$HOME/.cache/blood`).

### Offline / no internet on first run

- **Cause:** `blood pkg fetch` needs GitHub access once to populate `v1/pkgs/` from `package.lock`.
- **Fix:** run `blood pkg fetch` once online (or copy a populated `$HOME/.cache/blood`). Subsequent
  runs work offline (`BLOOD_OFFLINE=1 blood pkg fetch`).

## `just check-runtime` asks for `ZERODECK_EXPECTED_BUILD_ID`

- **Symptom:** `set ZERODECK_EXPECTED_BUILD_ID to the build id embedded in the image`.
- **Cause:** `just check-runtime <tag>` verifies the running container's `/readyz` `build_id`
  against `ZERODECK_EXPECTED_BUILD_ID` and expects `zerodeck:runtime` to already be built with that
  matching `ZERODECK_BUILD_ID`.
- **Fix:** build the runtime image directly with `--build-arg ZERODECK_BUILD_ID` (because
  `compose.yaml` does not forward `ZERODECK_BUILD_ID` through `just build`), then pass the same
  value to `just check-runtime`:

  ```bash
  ZERODECK_BUILD_ID="local-$(git rev-parse --short HEAD)"
  docker build --target runtime -t zerodeck:runtime \
    --build-arg ZERODECK_BUILD_ID="${ZERODECK_BUILD_ID}" \
    --build-arg ZERODECK_REQUIRE_BUILD_ID=1 .
  ZERODECK_EXPECTED_BUILD_ID="${ZERODECK_BUILD_ID}" just check-runtime v0.1.0
  ```

## `qam-probe` fails with `unknown argument: --` or cannot reach Steam

- **Symptom:** `qam-probe: unknown argument: --`, or connection refused to `127.0.0.1:8080`, or a
  missing `--out` file after Docker exits.
- **Cause:**
  - `frontend/scripts/qam-probe.ts` rejects a literal `--` argument.
  - The compose `dev` container does not use `network_mode: host`, so container loopback cannot
    reach host Steam CEF.
  - Container runs use `--rm`, so `--out /tmp/...` is deleted on exit.
- **Fix:** run directly on the host without `--`:

  ```bash
  pnpm --dir frontend exec node scripts/qam-probe.ts --host 127.0.0.1 --port 8080 --mode passive
  ```

  Try `--port 8081` on Steam Deck builds that use it. If invoking via `just qam-probe` inside
  Docker, omit `--` (`just qam-probe --mode passive`) and pass `--out /workspace/qam-report.json`.

## High disk or RAM usage

- **Observed footprint:** `just setup` builds `zerodeck-dev:local` (~4.03 GB) and
  `zerodeck-blood-dev:0.0.25` (~1.54 GB) — about **5.6 GB** combined before Docker build cache and
  named volumes. `blood check` uses about **934 MiB RSS**.
- **Fix:**
  - On tight storage (such as a 64 GB Steam Deck), prefer native Blood `0.0.25` or pass
    `--no-frontend` to `./scripts/dev.sh` to avoid building `zerodeck-dev:local`.
  - Clean local state and compose volumes with `just clean` or `./scripts/dev.sh clean --yes`.
  - Inspect Docker usage with `docker system df`.

## Untracked `.dev-home/` in `git status`

- **Cause:** older branches did not list `.dev-home/` in `.gitignore`, or you passed a custom
  `--home` path inside the checkout.
- **Fix:** rebase onto a branch whose `.gitignore` contains `.dev-home/`, or pass a directory
  outside the repo such as `./scripts/dev.sh --home /tmp/zd-dev`.

## `logs` missing or shows the wrong process

- **Symptom:** `dev: error: no dev daemon log at <home>/logs/daemon.log`, `just logs` shows nothing,
  or `zerodeck logs` reports `cannot run journalctl`.
- **Fix:**
  - For `./scripts/dev.sh`, run it at least once so `<home>/logs/daemon.log` exists, then run
    `./scripts/dev.sh logs -f` (pass `--home DIR` if you used a custom dev home).
  - `just logs` follows the compose `zerodeckd` runtime container started by `just up`, **not**
    `./scripts/dev.sh`.
  - `zerodeck logs` invokes `journalctl` for a managed systemd installation; for local dev runs,
    check `<home>/logs/daemon.log`.

## Common daemon startup and runtime errors

| Message / symptom | Cause | Fix |
|---|---|---|
| `refusing non-loopback bind host \`<host>\`: ZeroDeck binds loopback by default; set ZERODECK_ALLOW_NON_LOOPBACK=1 to explicitly allow a non-loopback SERVER_HOST/--host` | `SERVER_HOST`/`--host` is not `localhost`, `127.0.0.0/8`, or `::1`/`[::1]` without opt-in | Bind to `127.0.0.1` (default). Only set `ZERODECK_ALLOW_NON_LOOPBACK=1` (or `true`) in controlled setups such as a container behind a loopback port mapping. |
| `zerodeckd event=reactor.fatal component=http\|ws error=<detail>` (exit code `1`) | Fatal I/O error in the HTTP or WebSocket reactor loop (clean `SIGTERM`/`SIGINT` exits `0`) | Inspect the preceding OS/FD error, fix the underlying resource or socket failure, and restart the daemon. The loop fails fast without retrying. |
| `OperationConflictError: plugin \`<name>\` has an operation in progress` | Another async install or admin operation holds the identity/directory reservation for that plugin | Wait for the in-flight install/operation to commit, roll back, or time out, then retry. |
| `BackendError: uninstall_partial_purge: ...` | Deleting the owned install journal, parked backups, plugin tree, or requested `data/` failed with a real I/O error (not `ENOENT`) | Check ownership/permissions/read-only filesystem on the named path and retry uninstall after resolving the I/O error. |
| `settings_persist_failed:` / `settings_persist_indeterminate:` or `event=settings_persist_retry` / `event=settings_persist_abandoned` | Writing `loader.json` failed before rename, or durability sync failed after rename; dirty-tick retries are bounded (`5` attempts with exponential backoff) | Check free space and permissions on `settings/`. For `settings_persist_indeterminate`, verify `loader.json` contents on disk before retrying. |
| `zerodeckd event=worker.degraded code=worker_hung_saturation ...` | Timed-out wire IPC calls remained unanswered in a worker for more than `5 s` | Observability signal only (ADR-0002 keeps the worker running and never replays timed-out calls). Inspect the plugin logs or reload the plugin if it is wedged. |
| HTTP `503` `"WebSocket capacity exceeded"` or WS close `1013` `"capacity exceeded"` | Active + detached WebSocket connections hit `256` or the detach queue hit `256` items / `16 MiB` buffered bytes | Close stale clients or reduce reconnect storms. Check `zerodeckd event=counters.snapshot schema=1 ...` emitted at shutdown for `ws_connection_rejected`, `ws_detach_item_rejected`, `ws_rejected_bytes`, and `ws_frame_rejected`. |

## `docs-links` failures or ignored paths

- **Symptom:** `just docs-links` fails on a missing relative target or fragment, or a broken link
  was not caught.
- **Fix:**
  - Fix every path/heading failure reported by `zerodeck-release docs-links check . --require README.md --require docs/README.md --require docs/guides/steamdeck.md`.
  - Keep in mind what `apps/release/docs_links.blood` intentionally ignores: fenced code blocks,
    inline code, HTML comments, absolute URLs (`https://...`), and **bare `#anchor` links**. Use
    relative Markdown links instead of hardcoded `github.com/.../blob/main/` URLs so both
    `docs-links` and the website link rewriter validate them, and verify in-page `#anchor` links
    manually.
