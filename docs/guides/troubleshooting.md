# Troubleshooting

Symptom → cause → exact fix for common local-development, Steam Deck, Docker, Blood, and CLI issues.
If you have not completed setup yet, start with the [Contributor quickstart](quickstart.md).

## Port `1337` already in use (Decky Loader)

- **Symptom:** `dev: error: port 1337 on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)` (from `./scripts/dev`) or `port 127.0.0.1:1337 is already in use (stop Decky Loader or another zerodeckd, or pass --port <N>)` (from `zerodeckd`).
- **Cause:** Decky Loader or another `zerodeckd` process is bound to `127.0.0.1:1337`. ZeroDeck
  never stops or modifies Decky Loader automatically.
- **Fix:** stop Decky Loader / the stale `zerodeckd` process, or run on another port:

  ```bash
  ./scripts/dev --port 1338
  ```

  `SERVER_PORT=1338` also sets the default port for `./scripts/dev` and `zerodeckd`.

## No panel or `/frontend/*.js` returns `404`

- **Symptom:** requests to `/frontend/index.js`, `/frontend/bootstrap.js`, or
  `/frontend/fallback.js` return HTTP `404`, or `zerodeckd` logs:
  - `zerodeckd warning: no frontend directory configured (set ZERODECK_FRONTEND_DIR or build frontend/dist); /frontend/* will return 404`
  - `zerodeckd warning: frontend directory <dir> has no index.js; /frontend/* will return 404`
- **Cause:** `frontend/dist` was not built, `--no-frontend` was passed, or `ZERODECK_FRONTEND_DIR`
  points to a missing directory. In `apps/daemon/config.blood`, setting `ZERODECK_FRONTEND_DIR` to
  an invalid path returns `None` instead of falling back to `frontend/dist`.
- **Fix:**
  - Run `./scripts/dev` without `--no-frontend` (use `--force-rebuild` if `frontend/dist` is
    stale or incomplete).
  - Or build manually with `pnpm --dir frontend build` (inside `just shell` or with host
    `pnpm@12.29.0`).
  - Confirm `ZERODECK_FRONTEND_DIR` in `./.dev-home/dev.env` points at a directory containing
    `index.js`.

## `/readyz` shows `frontend_ready: false`

- **Symptom:** `GET /readyz` (with `X-Decky-Auth`) returns `"frontend_ready":false`.
- **Cause:** `<frontend_dir>/index.js` was not found at startup (same check as above).
- **Fix:** rebuild the frontend (`./scripts/dev --force-rebuild` or `pnpm --dir frontend build`)
  and restart `zerodeckd`.

## `/readyz` shows `python_host_ready: false`

- **Symptom:** `GET /readyz` returns `"python_host_ready":false`, or `zerodeckd` logs
  `zerodeckd python host unavailable at <dir>`.
- **Cause:** `python3` is missing or older than `3.10`, or `ZERODECK_PYTHON_HOST` / `PYTHONPATH`
  does not point to `hosts/python`.
- **Fix:**
  - Check `python3 --version` (must be `>= 3.10`) and run `./scripts/dev doctor`.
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
    `libsodium.so.23` (the pinned Debian bookworm ABI target). `zerodeckd`, `zerodeck`, and
    `zerodeck-recover` do not link `libsodium.so.23`.
- **Fix:**
  - Always use the generated wrapper `./.dev-home/bin/zd <command>` (it sources `dev.env`), or run
    `source ./.dev-home/dev.env` in your shell first.
  - Against a user-owned dev `--root`, call `./.dev-home/bin/zerodeckctl --root ./.dev-home/update-root <command>`
    directly to avoid `sudo`.
  - If `libsodium.so.23` is missing (exit `127`: `error while loading shared libraries:
    libsodium.so.23: cannot open shared object file: No such file or directory`), run
    `./scripts/dev doctor` to confirm. Provide `libsodium.so.23` (Debian bookworm ABI) via
    `LD_LIBRARY_PATH` or a user-space copy, or run inside the container image / a Distrobox
    (stock SteamOS may not ship it); do **not** disable `steamos-readonly` on SteamOS to install
    system packages.

## Missing `libsodium.so.23` (exit `127`)

- **Symptom:** running `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, or `zerodeck-signer`
  fails with exit code `127`:
  `error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory`.
- **Cause:** those binaries dynamically link Debian bookworm's `libsodium.so.23` ABI target
  (`zerodeckd`, `zerodeck`, and `zerodeck-recover` do not link it). Stock SteamOS may not ship
  `libsodium.so.23`.
- **Fix:**
  - Run `./scripts/dev doctor` to inspect loader path visibility.
  - Provide `libsodium.so.23` (Debian bookworm ABI) via `LD_LIBRARY_PATH` or a user-space copy,
    or run inside the container image / a Distrobox (for example `./scripts/dev --docker`) — do
    **not** run `steamos-readonly disable` or `pacman -S` on SteamOS.

## Frontend toolchain absent (`pnpm 12.29.0` / `Node >= 26`)

- **Symptom:** `./scripts/dev doctor` reports
  `[warn] host toolchain: node and pnpm not found (need Node >= 26 and pnpm 12.29.0)`, or in
  `--native` mode `./scripts/dev` fails with one of:
  - `dev: error: frontend build requires Node.js >= 26 and pnpm 12.29.0 on PATH; downloading the pinned toolchain needs --yes (native mode never invokes Docker)`
  - `dev: error: frontend build requires Node.js >= 26 and pnpm 12.29.0; the pinned download was declined (native mode never invokes Docker)`
  - `dev: error: frontend build requires Node.js >= 26 and pnpm 12.29.0; tools/node-toolchain.env is missing the Node pin (native mode never invokes Docker)`
  - `dev: error: frontend build in Docker failed` (when Docker frontend build fails).
- **Cause:** `frontend/dist` is gitignored and missing/stale, and host `pnpm@12.29.0` with
  Node `>= 26` is not installed (and no user-space toolchain was installed yet).
- **Fix:**
  - In native mode, pass `--yes` with `bootstrap` (`./scripts/dev bootstrap --native --yes`) to
    install the SHA-256-verified Node.js tarball from `tools/node-toolchain.env` (`26.15.1`) and
    `pnpm@12.29.0` into `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`.
  - Pass `--no-frontend` for a backend-only run (HTTP/WS endpoints work, `/frontend/*` returns
    `404`).
  - Pass `--docker` if Docker is available to build `frontend/dist` in the lightweight
    `zerodeck-frontend-build:local` image.
  - Or install Node `>= 26` and `pnpm@12.29.0` on `PATH` and rerun `./scripts/dev`.

## Daemon not reachable

- **Symptom:** `dev: error: docker CLI found but the daemon is not reachable (<detail>)`,
  `failed to connect to the docker API at unix:///var/run/docker.sock; ... connect: no such file or directory`,
  or `zerodeck` reports `daemon not reporting` / `connection refused` on `127.0.0.1:1337`.
- **Cause:**
  - For Docker mode: the Docker CLI is installed, but the Docker daemon service is stopped (or
    `DOCKER_HOST` points to a dead socket).
  - For ZeroDeck daemon (`zerodeckd`): `./scripts/dev` is not running, exited during startup, or
    is listening on a different `--port`.
- **Fix:**
  - Docker daemon: start Docker Desktop or the Engine service (`systemctl --user start docker` for
    rootless Docker, or `systemctl status docker` on standard Linux hosts), then verify
    `docker info` succeeds.
  - ZeroDeck daemon: check `./scripts/dev logs -f` (or `./.dev-home/logs/daemon.log`) and verify
    the port matches `--port` / `SERVER_PORT` (`curl -fsS http://127.0.0.1:1337/healthz`).

## Docker permission denied (`docker` group)

- **Symptom:** `dev: error: docker socket permission denied for <user> (<detail>)` or
  `docker info` fails with:
  `permission denied while trying to connect to the docker API at unix:///var/run/docker.sock`.
- **Cause:** your user lacks read/write access to `/var/run/docker.sock` (typically not a member of
  the `docker` group or the group membership has not been activated in the current login session).
- **Fix:**
  - On standard Linux desktops where Docker Engine is installed: add your user to the `docker`
    group (`sudo usermod -aG docker "$USER"`), then **log out and back in** (or run `newgrp docker`
    for the current shell) and confirm `docker info` works without `sudo`.
  - On SteamOS (where you should not mutate the immutable root): avoid system Docker and use a
    rootless/Distrobox environment, native Blood, or a prebuilt runtime bundle from another Linux
    `x86_64` host.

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

- **Symptom:** running `./scripts/dev` without Blood `0.0.30` or Docker exits `1` with:

  ```text
  dev: error: no Blood 0.0.30 on PATH; no Docker CLI on PATH
    next: run ./scripts/dev bootstrap to install a runtime (or install Blood 0.0.30 / Docker)
    hint: run ./scripts/dev doctor for a full diagnostics report
  ```

  When running `./scripts/dev bootstrap` without host compilers (`Clang >= 16`, `lld`,
  `libssl-dev`, `libsodium-dev`), it exits `1` with
  `bootstrap: error: cannot bootstrap natively on this host: missing build prerequisites: ...` and
  `next: in a Distrobox with the listed build tools, run ./scripts/dev bootstrap --native` /
  `or start a working Docker daemon before ./scripts/dev bootstrap --docker`.
  `./scripts/dev doctor` also ends with one concrete `Next step` (or states that Docker/Distrobox
  is required when Docker is absent).
- **Cause:** stock SteamOS ships neither Blood `0.0.30` nor Docker, and its root filesystem is
  read-only and reset across SteamOS updates.
- **Fix:**
  - Do **not** run `steamos-readonly disable` or `pacman -S`.
  - **Option A — user-space bootstrap or native Blood `0.0.30`:** when host Clang >= 16, `lld`,
    `libssl-dev`, `libsodium-dev`, and `git` are present, run `./scripts/dev bootstrap` to verify
    and install `blood-0.0.30-linux-x86_64.tar.gz` (SHA-256
    `634709a5df3dcea0b6922ad6d48c426cfe92987f1457c4a13e678ab4915cf1ab`) under
    `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`. See the copy-paste user-space recipe in
    [`tools/blood/README.md`](../../tools/blood/README.md#native-blood-linux-x86_64).
  - **Option B — Docker on another machine (prebuilt bundle path):** build on a Linux `x86_64`
    host with Docker and copy the payload (`zerodeckd`, `zerodeck`, `zerodeckctl`, `hosts/python`,
    and `frontend/dist`) to `~/.local/share/zerodeck/` on the Deck; see
    [Performance budgets](../architecture/performance-budget.md) for measured binary sizes. Note
    `./scripts/dev` has no Podman fallback, and the Blood Docker images are `linux/amd64` only.

## Dubious git ownership (`fatal: detected dubious ownership`)

- **Symptom:** `git` fails with exit code `128`:
  `fatal: detected dubious ownership in repository at '<path>'` (or `doctor` misreports a valid
  checkout as not being a git repository).
- **Cause:** the repository directory is owned by a different UID than the user running `git`
  (common after cloning or copying files via `sudo` or a root container).
- **Fix:** verify the repository is yours, then either fix ownership or mark it as a safe
  directory:

  ```bash
  git config --global --add safe.directory "$(pwd)"
  ```

  Or, if the checkout should belong to your user:

  ```bash
  sudo chown -R "$(id -u):$(id -g)" "$(pwd)"
  ```

## Blood cache errors (contention, ownership, placement)

### `error: source was superseded by a newer owner` (or `k2/journal` `ENOENT`)

- **Cause:** two concurrent `blood` processes (for example, two terminals or sibling containers)
  shared the same `$HOME/.cache/blood`.
- **Fix:**
  - When using `./scripts/dev`, ensure `flock` is installed (the script locks
    `~/.cache/zerodeck-dev.lock` automatically).
  - For parallel `just` or `docker run` commands, wait for the other run to finish or assign a
    separate cache directory/volume with `ZERODECK_BLOOD_CACHE=/tmp/blood-cache-2`.

### `cache path "/home/dev/.cache/blood" is not usable: owned by another user` (or `errno 13`)

- **Cause:** Docker created a missing bind-mount directory as `root:root`, a previous `sudo` run
  left root-owned files in `$HOME/.cache/blood` (`pkg: cannot inspect ".../.cache/blood" (errno 13)`),
  the lockfile parent is read-only (`zerodeck-dev.lock: Permission denied`), or the Blood image was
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
      -t zerodeck-blood-dev:0.0.30 -f tools/blood/Dockerfile tools/blood
    ```

  - Never share the dev cache with `--user 0:0` (`just test-privileged` uses its own named volume).

### Cache inside the checkout rejected

- **Cause:** Blood `0.0.30` rejects a package cache located inside the repository checkout.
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

- **Observed footprint:** `./scripts/dev` frontend builds in Docker use the lightweight
  `zerodeck-frontend-build:local` image with a persistent pnpm store, not `zerodeck-dev:local`.
  `just setup` builds `zerodeck-dev:local` and `zerodeck-blood-dev:0.0.30`; expect multi-gigabyte
  images and named volumes before build cache. See
  [Performance budgets](../architecture/performance-budget.md) for measured build and runtime
  numbers, and use `docker system df` for sizes on your host.
- **Fix:**
  - On tight storage (such as a 64 GB Steam Deck), prefer native Blood `0.0.30`, a prebuilt runtime
    payload (sizes in [Performance budgets](../architecture/performance-budget.md) plus the Python
    host and frontend), or pass `--no-frontend` to `./scripts/dev` to skip building
    `zerodeck-frontend-build:local`.
  - Clean local state and compose volumes with `just clean` or `./scripts/dev clean --yes`.
  - Remove bootstrapped user-space caches with `rm -rf ~/.local/share/zerodeck ~/.cache/zerodeck`.
  - Inspect Docker usage with `docker system df`.

## Untracked `.dev-home/` in `git status`

- **Cause:** older branches did not list `.dev-home/` in `.gitignore`, or you passed a custom
  `--home` path inside the checkout.
- **Fix:** rebase onto a branch whose `.gitignore` contains `.dev-home/`, or pass a directory
  outside the repo such as `./scripts/dev --home /tmp/zd-dev`.

## `logs` missing or shows the wrong process

- **Symptom:** `dev: error: no dev daemon log at <home>/logs/daemon.log`, `just logs` shows nothing,
  or `zerodeck logs` reports `cannot run journalctl`.
- **Fix:**
  - For `./scripts/dev`, run it at least once so `<home>/logs/daemon.log` exists, then run
    `./scripts/dev logs -f` (pass `--home DIR` if you used a custom dev home).
  - `just logs` follows the compose `zerodeckd` runtime container started by `just up`, **not**
    `./scripts/dev`; use `./scripts/dev logs -f` for local dev logs.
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
  - Keep in mind what `apps/release/docs_links.blood` intentionally skips: fenced code blocks,
    inline code, HTML comments, absolute URLs (`https://...`) and ignored directories (build,
    vendor and cache directories such as `website`, `.blood` and `node_modules`). Bare `#anchor`
    fragments are checked against local headings. Use relative Markdown links instead of hardcoded
    `github.com/.../blob/main/` URLs so both `docs-links` and the website link rewriter validate
    them.
