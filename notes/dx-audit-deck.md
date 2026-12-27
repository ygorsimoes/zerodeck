# DX Audit B — Steam Deck Local Execution (`8d5ca8e`)

## Verdict

**No — the documented flow does not get a contributor to a complete, locally running ZeroDeck on a Steam Deck today.**

Running the documented quickstart (`./scripts/dev-run.sh` in `README.md`, `docs/guides/developer-quickstart.md`, and `docs/guides/steamdeck.md`) gets you only a **headless `zerodeckd` daemon with its Python worker host** (`ci-echo` RPC verified end-to-end over WebSocket in an unprivileged, read-only, offline container). It does **not** build or serve the frontend/QAM bundle, does **not** build `zerodeckctl` (so every documented `zerodeck` subcommand fails), does **not** initialize a dev update root or Steam CEF debugging marker, and leaves `./.dev-home/` untracked in git.

| Metric | Value |
|---|---|
| Commit audited | `8d5ca8e` (`main`) |
| Documented flow steps evaluated | 15 (see table below) |
| Results | **6 ok · 6 fail · 3 blocked** |
| Bugs/gaps logged | **23** (`DXB-01`–`DXB-23`): **5 P0 · 9 P1 · 9 P2** |
| Isolated `blood pkg fetch` (offline) | `0s` (`rc=0`, 6 verified deps) |
| Isolated `blood check` (`:ro` mount) | `325s` (`rc=0`) — *under 2 vCPU VPS multi-container contention (load ~16)* |
| All 7 Blood app builds (offline, `:ro`) | `349s` total (`rc=0`, `11M` total) — *same VPS contention* |
| Python host unit tests (offline, `:ro`) | `0.84s` (`rc=0`, 30/30 OK) |
| Frontend tests (isolated copy, missing `docs/`) | `45s` (`rc=1` due to audit scratch omitting `docs/architecture/qam-qa.md`) |

> **Environment honesty note:** Builds ran on a busy 2 vCPU VPS (load avg ~16 from sibling audit containers). Wall-clock compile times are upper bounds, not Steam Deck measurements. All runtime checks ran inside `zerodeck:runtime` (`debian:bookworm-slim`, glibc 2.36, OpenSSL 3.0, libsodium 1.0.18, Python 3.11) as `uid=1000` with `--read-only`, `--network none`, `--tmpfs /tmp`, minimal `PATH=/usr/bin:/bin`, and no systemd/DBus/sudo/Steam.

---

## What "the Complete ZeroDeck" Means Today

### Runtime & Tooling Components

| Component | Entry / Source | Binary / Output | Size | Dynamic libs (`ldd` on bookworm-slim) | Needed for local Deck run? | Built by `dev-run.sh`? |
|---|---|---|---|---|---|---|
| Daemon | `apps/daemon` (`daemon.main`) | `zerodeckd` | `2.9M` | `libssl.so.3`, `libcrypto.so.3`, `libc.so.6` | **Yes** | Yes |
| Public CLI | `apps/cli` (`zerodeck_cli.main`) | `zerodeck` | `878K` | `libc.so.6` | **Yes** | Yes |
| Controller | `apps/controller` (`controller.main`) | `zerodeckctl` | `2.5M` | `libssl.so.3`, `libcrypto.so.3`, **`libsodium.so.23`**, `libc.so.6` | **Yes** (`zerodeck` delegates to it; `steam-preflight`, `doctor`, `qam`, `admin`) | **No** |
| Installer | `apps/installer` (`installer.main`) | `zerodeck-install` | `1.6M` | `libssl.so.3`, `libcrypto.so.3`, **`libsodium.so.23`**, `libc.so.6` | Optional (local/online install path) | **No** |
| Recovery | `apps/recover` (`recover.main`) | `zerodeck-recover` | `421K` | `libc.so.6` | Optional (recovery path) | **No** |
| Release tool | `apps/release` (`release.main`) | `zerodeck-release` | `2.3M` | `libssl.so.3`, `libcrypto.so.3`, **`libsodium.so.23`**, `libc.so.6` | Maintainer/CI only | **No** |
| Offline signer | `apps/signer` (`signer.main`) | `zerodeck-signer` | `324K` | **`libsodium.so.23`**, `libc.so.6` | Maintainer/trust-test only | **No** |
| Python worker host | `hosts/python/zerodeck_py_host` | pure Python (`dependencies = []`) | — | Python >= 3.10 stdlib | **Yes** | N/A (mounted via env) |
| Frontend / QAM bundle | `frontend/` (`@zerodeck/frontend`) | `frontend/dist/{index,bootstrap,fallback}.js` | — | Node >= 26, `pnpm@12.29.0`, Vite 8; externalizes `SP_REACT`, `SP_JSX`, `SP_REACTDOM` | **Yes** | **No** |
| Systemd / Polkit units | `deploy/systemd/*`, `deploy/polkit/*` | 6 units + 1 polkit policy + `zerodeck-authorize` | — | `systemd`, `journalctl`, `sudo`, `pkexec`, DBus session bus | Managed install only | **No** |

### External Runtime Requirements

- **On a stock Steam Deck (SteamOS):** `python3` (>= 3.10), `curl`/`wget`, `git`, OpenSSL 3 (`libssl.so.3`, `libcrypto.so.3`), `libsodium.so.23` (undocumented — required by 4 of 7 binaries), loopback port `127.0.0.1:1337` (must stop Decky Loader or override `--port`), writable home dir, and for QAM/UI: Steam client running with `~/.steam/steam/.cef-enable-remote-debugging` (loopback CDP on `127.0.0.1:8080`).
- **For building from `main` (pre-release):** either Blood `0.0.24` + Clang >= 16 + `lld` on `PATH` **or** Docker Engine (with `zerodeck-blood-dev:0.0.24`), **plus** Node >= 26 and `pnpm@12.29.0` for `frontend/dist` (not included in `zerodeck-blood-dev:0.0.24`).
- **For managed/admin flows:** root privileges (`sudo`), `systemd`/`systemctl`, `journalctl`, `/home/.zerodeck` (root-owned state/trust/generations), `/etc/zerodeck/trusted-root.json`, and (optional, gated behind `ZERODECK_POLKIT_CONFIRMED=1`) `pkexec` + DBus session bus + Polkit policy.

---

## Step-by-Step Execution of the Documented Flow

| # | Step | Documented command / source | Result | Notes |
|---|---|---|---|---|
| 1 | Verify repo toolchain/policies | `./tools/check-graph.sh && ./tools/check-license.sh && ./tools/check-version.sh` | **ok** | `check-graph: ok (43 packages)`, `check-license: ok (6 locked)`, `check-version: ok (0.1.7)`. |
| 2 | Fetch locked Blood deps (shared cache) | `BLOOD_OFFLINE=1 blood pkg fetch` | **ok** | `pkg: 6 verified dependencies` in `0s–1s`. |
| 3 | Typecheck workspace (shared cache, concurrent containers) | `blood check` (`CONTRIBUTING.md:62`) | **fail** | `ENOENT` on `v1/ws/<key>/f37/k2/journal` (`rc=2`, `75s`) — see `DXB-06`. |
| 4 | Typecheck + build all 7 binaries (isolated cache, `:ro` mount) | `blood check` + `blood build <entry>` | **ok** | `blood check` `325s` (`rc=0`); all 7 built offline in `349s` (`11M` total). |
| 5 | Python worker host unit tests | `python3 -m unittest discover -s hosts/python/tests -v` | **ok** | 30/30 passed in `0.84s`, offline, `:ro` mount. |
| 6 | Frontend build (`dev-run.sh` path) | `./scripts/dev-run.sh` (`README.md:54`) | **fail** | Never runs `pnpm`/Vite and never sets `ZERODECK_FRONTEND_DIR`; `/frontend/*.js` return `404` (`DXB-01`). |
| 7 | Run `dev-run.sh` on stock Deck (no Blood, no Docker) | `./scripts/dev-run.sh` | **blocked** | Fails: `no Blood toolchain or Docker found`; points to `tools/blood/README.md` which doesn't explain installing either (`DXB-03`). |
| 8 | Run `dev-run.sh` against `:ro` checkout with writable `--home` | `bash scripts/dev-run.sh --home /home/deck/dev-ro` | **fail** | Refuses because `ROOT` is not writable (`scripts/dev-run.sh:74`), even though Blood `0.0.24` builds `:ro` (`DXB-08`). |
| 9 | Run `zerodeckd` + Python worker RPC (non-root, offline, no systemd) | `zerodeckd --host 127.0.0.1 --port 1337` | **ok** | Discovered `CI Echo`, started worker, answered `utilities/ping`, `loader/get_plugins`, and `loader/call_plugin_method` over WS. `/readyz` & `--healthcheck` OK. |
| 10 | Serve frontend / QAM bundle from `dev-run.sh` env | `GET /frontend/{index,bootstrap,fallback}.js` | **fail** | All 3 return `HTTP 404 Not Found`; `GET /` returns `403 Forbidden`; daemon logs no warning (`DXB-01`, `DXB-22`). |
| 11 | Run documented `zerodeck` CLI commands after `dev-run.sh` | `zerodeck status\|doctor\|logs\|qam status\|update --check\|upgrade\|rollback` (`README.md:77-83`) | **fail** | Every command exits `1`: `cannot run /home/.zerodeck/bin/zerodeckctl` or `cannot run sudo` (`DXB-02`, `DXB-04`). |
| 12 | Run `zerodeckctl` directly against user dev root (no systemd) | `zerodeckctl status\|doctor\|steam-preflight\|qam status\|admin capabilities --json\|update --check\|logs` | **ok** (partial) | `status`, `steam-preflight`, `qam status`, `admin capabilities --json` exit `0`. `doctor` exits `1` (no active gen/systemd). `update --check` needs URLs (`DXB-21`). `logs` fails on missing `journalctl` (`DXB-17`). |
| 13 | CEF / QAM attach | `GET /cef/status` (`docs/guides/steamdeck.md:174`) | **blocked** | Honest `waiting_for_steam` / `debugger_unavailable` (`os error 111`). Cannot test real Steam QAM in container; `dev-run.sh` never checks marker (`DXB-05`). |
| 14 | Local install / uninstall entrypoints | `scripts/install.sh --check`, `deploy/update/uninstall.sh --yes`, `zerodeck-install install --no-sudo` | **blocked** | No release published; `scripts/install.sh` hits unrendered template (`DXB-13`); `uninstall.sh` reports not installed (`rc=1`); `zerodeck-install --no-sudo` refuses without root with misleading `next:` (`DXB-19`). |
| 15 | Offline recovery & signer tools | `zerodeck-recover --check`, `zerodeck-signer keygen/public-key/sign/verify` | **ok** | `recover` reports `no interrupted transaction` (`rc=0`); `signer` full keygen→sign→verify round-trip passed (`rc=0`). |

---

## Bug & Gap Log (`DXB-01`–`DXB-23`)

### P0 — Blocks a Complete Local ZeroDeck Run

#### DXB-01 (P0) — `dev-run.sh` omits frontend build and `ZERODECK_FRONTEND_DIR`; daemon silently serves 404s
- **Reproducible:** Yes (100%).
- **Where:** `scripts/dev-run.sh:157-207`, `apps/daemon/config.blood:135-149`, `apps/daemon/assets.blood:452-460`.
- **Command:** Start `zerodeckd` with exact `dev-run.sh` environment (no `ZERODECK_FRONTEND_DIR`, no `frontend/dist` in fresh clone), then request `/frontend/index.js`, `/frontend/bootstrap.js`, `/frontend/fallback.js`, `/`, `/readyz`.
- **Expected:** Either `dev-run.sh` builds/mounts `frontend/dist` and sets `ZERODECK_FRONTEND_DIR`, or `zerodeckd` logs a clear warning and reports `frontend_ready: false` in `/readyz`.
- **Actual (`rc=0` daemon, `404`/`403` HTTP):**
  ```text
  zerodeckd starting version=0.1.7 plugins_dir=/home/deck/homebrew/plugins discovered=1 python_host_ready=true
  zerodeckd worker ready plugin=CI Echo pid=67
  zerodeckd listening on http://127.0.0.1:1337
  /healthz 200 15
  / HTTP 403 'Forbidden'
  /frontend/index.js HTTP 404 'Not Found'
  /frontend/bootstrap.js HTTP 404 'Not Found'
  /frontend/fallback.js HTTP 404 'Not Found'
  /readyz 200 {"version":"0.1.7","build_id":"blood-vertical-slice","python_host_ready":true,"safe_mode":false,"invocation_id":""}
  ```
- **Note:** Running inside `zerodeck:runtime` without `env -i` **masks** this bug because that image bakes `ZERODECK_FRONTEND_DIR=/opt/zerodeck/frontend`.

#### DXB-02 (P0) — `dev-run.sh` does not build `zerodeckctl`, breaking every documented `zerodeck` command
- **Reproducible:** Yes (100%).
- **Where:** `scripts/dev-run.sh:157-160`, `README.md:73-83`, `apps/cli/commands.blood:7-8`.
- **Command:** Run `./.dev-home/bin/zerodeck status` (or `doctor`, `logs`, `qam status`, `update --check`, `upgrade`, `rollback`) as instructed by `README.md`.
- **Expected:** Commands work against the local dev instance built by `dev-run.sh`.
- **Actual (`rc=1` for every subcommand):**
  ```text
  --- zerodeck status ---
  zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory
  rc=1
  --- zerodeck doctor ---
  zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory
  rc=1
  --- zerodeck qam status ---
  zerodeck: cannot run sudo: sudo: No such file or directory
  rc=1
  --- zerodeck update --check ---
  zerodeck: cannot run sudo: sudo: No such file or directory
  rc=1
  --- zerodeck upgrade ---
  zerodeck: cannot run sudo: sudo: No such file or directory
  rc=1
  --- zerodeck rollback ---
  zerodeck: cannot run sudo: sudo: No such file or directory
  rc=1
  --- zerodeck logs ---
  zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory
  rc=1
  ```

#### DXB-03 (P0) — Stock Steam Deck toolchain deadlock and dead-end doc pointer
- **Reproducible:** Yes (simulated Deck with no Blood and no Docker).
- **Where:** `scripts/dev-run.sh:104`, `docs/guides/developer-quickstart.md:57-58`, `tools/blood/README.md`.
- **Command:** `bash /repo/scripts/dev-run.sh --root /tmp/zd-ro-test --home /home/deck/dev-wt`
- **Expected:** Actionable instructions to obtain Blood `0.0.24` or install/enable Docker/Podman on SteamOS (or download a prebuilt artifact).
- **Actual (`rc=1`):**
  ```text
  dev-run: error: no Blood toolchain or Docker found
    next: install Blood 0.0.24 or Docker (see tools/blood/README.md), then rerun
  ```
  `tools/blood/README.md` only documents running `docker build` (assuming Docker is already installed) and has no instructions for installing Blood `0.0.24` natively or Docker on SteamOS.

#### DXB-04 (P0) — `zerodeck` unconditionally requires `sudo` even when targeting a user-owned dev `--root`
- **Reproducible:** Yes (100%).
- **Where:** `apps/cli/cli.blood:41-49`, `apps/cli/exec.blood:141`.
- **Command:** `/home/deck/bin/zerodeck --controller /home/deck/bin/zerodeckctl --root /home/deck/zd-root qam status`
- **Expected:** Read-only `qam status` (and any command against a user-writable `--root`) either works without `sudo` when the root is owned by `euid`, or clearly explains that `zerodeckctl` can be called directly.
- **Actual (`rc=1`):**
  ```text
  zerodeck: cannot run sudo: sudo: No such file or directory
  ```
  Calling `zerodeckctl qam status --root /home/deck/zd-root` directly succeeds (`rc=0`).

#### DXB-05 (P0) — Local flow never checks or prepares Steam CEF remote debugging
- **Reproducible:** Yes (by code inspection + live `/cef/status`).
- **Where:** `scripts/dev-run.sh`, `docs/guides/developer-quickstart.md:63-64`, `docs/guides/steamdeck.md:153-161`.
- **Expected:** Quickstart/script runs `zerodeckctl steam-preflight` and tells the contributor whether `~/.steam/steam/.cef-enable-remote-debugging` is present, Steam is running, and port `8080` responds.
- **Actual:** `dev-run.sh` ignores CEF entirely; `zerodeckctl` is not built by `dev-run.sh`; contributors must read deep into `docs/guides/steamdeck.md` to discover `steam-preflight --enable-marker`. Live `/cef/status` output without Steam:
  ```json
  {"state":"waiting_for_steam","reason":"Steam CEF debugger unavailable: CDP connect failed: os error 111","reason_code":"debugger_unavailable",...}
  ```

---

### P1 — Major Traps, Silent Failures, Misleading Errors

#### DXB-06 (P1) — Shared `$HOME/.cache/blood` fails under concurrent `blood check` invocations
- **Reproducible:** Observed once under concurrent multi-container contention (likely Blood `0.0.24` `k2` init race; isolated cache passed 100%).
- **Command:** `blood check` with `/root/.cache/blood` mounted into multiple concurrent containers.
- **Actual (`rc=2`, `75s`):**
  ```text
  error: I/O fault: /root/.cache/blood/v1/ws/e8a6942f7aa9acdbb5e48089aab3ee5d/f37/k2/journal: No such file or directory (ENOENT, errno 2)
  ```
- **Honest note:** Triggered by sibling audit containers sharing `/root/.cache/blood` on this VPS — still a real risk whenever two terminals/CI jobs share `$HOME/.cache/blood`.

#### DXB-07 (P1) — `zerodeckd` spawns all plugin workers before binding the port, and omits errno on bind failure
- **Reproducible:** Yes (100%).
- **Where:** `apps/daemon/main.blood:810-895`.
- **Command:** Start a second `zerodeckd --host 127.0.0.1 --port 1340` while another instance holds port `1340`.
- **Expected:** Bind/probe the listener before running plugin `_main()`, and report `EADDRINUSE` / "port already in use (stop Decky Loader or pass --port)".
- **Actual (`rc=1`):**
  ```text
  zerodeckd starting version=0.1.7 plugins_dir=/home/deck/homebrew/plugins discovered=1 python_host_ready=true
  zerodeckd worker ready plugin=CI Echo pid=17
  zerodeckd failed to bind 127.0.0.1:1340
  ```

#### DXB-08 (P1) — `dev-run.sh` refuses a read-only checkout even when `--home` is writable
- **Reproducible:** Yes (100%).
- **Where:** `scripts/dev-run.sh:74`.
- **Command:** `bash scripts/dev-run.sh --home /home/deck/dev-ro` (with `/repo` mounted `:ro`).
- **Expected:** Blood `0.0.24` keeps its cache outside the checkout (`$BLOOD_CACHE_DIR`), and `blood check` + all 7 `blood build` calls succeeded against `/workspace:ro`.
- **Actual (`rc=1`):**
  ```text
  dev-run: error: checkout /repo is not writable
    next: run as its owner or pass --root DIR pointing at a writable checkout
  ```

#### DXB-09 (P1) — `dev-run.sh` omits `DEV_UID`/`DEV_GID` build args when building `zerodeck-blood-dev:0.0.24`
- **Reproducible:** Code inspection (compare `scripts/dev-run.sh:117` vs `CONTRIBUTING.md:57` and `justfile:44`).
- **Expected:** Pass `--build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)"` so non-1000 hosts match container ownership.
- **Actual:** `docker build -t "${BLOOD_IMAGE}" -f "${ROOT}/tools/blood/Dockerfile" "${ROOT}/tools/blood"` omits both args.

#### DXB-10 (P1) — `just dev` assumes `frontend/dist` already exists and diverges from `dev-run.sh` dev home
- **Reproducible:** Code inspection.
- **Where:** `justfile:98`, `compose.yaml:98-108` vs `scripts/dev-run.sh:75`.
- **Actual:** `just dev` sets `UNPRIVILEGED_PATH=.dev-homebrew` and `ZERODECK_FRONTEND_DIR=/workspace/frontend/dist` without building `frontend/dist` first, while `dev-run.sh` uses `.dev-home` and does not set `ZERODECK_FRONTEND_DIR`.

#### DXB-11 (P1) — `zerodeckctl doctor` reads `PRIVILEGED_PATH` instead of `UNPRIVILEGED_PATH`
- **Reproducible:** Yes (100%).
- **Where:** `apps/controller/main.blood:755` vs `apps/controller/main.blood:111` and `apps/daemon/config.blood:164`.
- **Command:** `UNPRIVILEGED_PATH=/home/deck/homebrew /home/deck/bin/zerodeckctl doctor --json --root /home/deck/zd-root` (in `zerodeck:runtime`, which exports `PRIVILEGED_PATH=/homebrew`).
- **Expected:** Fall back consistently to `UNPRIVILEGED_PATH` (or document `--plugin-root`).
- **Actual (`rc=1`):**
  ```text
  plugin store check: [{'detail': '/homebrew/plugins does not exist', 'name': 'plugin store', 'status': 'warn'}]
  ```
  With `env -i HOME=/home/deck PATH=/usr/bin:/bin`, it checks `/home/deck/homebrew/plugins` (`ok`).

#### DXB-12 (P1) — Undocumented `libsodium.so.23` runtime dependency on 4 binaries
- **Reproducible:** Yes (`ldd` on `debian:bookworm-slim`).
- **Actual:** `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, and `zerodeck-signer` dynamically link `libsodium.so.23` (`zerodeckd`, `zerodeck`, `zerodeck-recover` do not). Not listed in `docs/guides/developer-quickstart.md` or `docs/guides/steamdeck.md`.

#### DXB-13 (P1) — `scripts/install.sh` in a checkout runs the unrendered release template and always fails
- **Reproducible:** Yes (100%).
- **Where:** `scripts/install.sh:11`, `deploy/update/install.sh:12-14,187-192`.
- **Command:** `bash scripts/install.sh --check`
- **Actual (`rc=1`):**
  ```text
  install.sh: error: installer tag is not embedded
    next: download install.sh from a GitHub release; this file is the source template
  ```

#### DXB-14 (P1) — Cache directory drift and slow cold builds
- **Reproducible:** Yes.
- **Where:** `scripts/dev-run.sh:121-133` vs `CONTRIBUTING.md:72-76`, `justfile:33`, `tools/blood/README.md:72-80`.
- **Actual:** When `~/.cache/blood` does not exist, `dev-run.sh` creates `~/.cache/zerodeck-blood` instead of `~/.cache/blood`, so switching between `dev-run.sh` and `just` loses cached packages and build artifacts. Cold `blood check` + 7 builds took `674s` (`11m14s`) on this contended 2 vCPU VPS.

---

### P2 — DX Polish, Diagnostics & Minor Mismatches

#### DXB-15 (P2) — `./.dev-home/` is not in `.gitignore`
- **Command:** `git check-ignore -v .dev-home .dev-homebrew .blood` → `check-ignore rc=1` (`.gitignore` ignores `.dev-homebrew/` and `.blood/`, but not `.dev-home/`).

#### DXB-16 (P2) — Double-nested `systemctl` failure text in `zerodeckctl doctor`
- **Where:** `packages/lifecycle/host_fs/errors.blood:80`.
- **Actual:** `unavailable: systemctl \`is-active\` for \`zerodeck.service\` failed: systemctl \`systemctl\` for \`\` failed: not found`

#### DXB-17 (P2) — `zerodeckctl logs` omits error reason when `journalctl` is missing
- **Where:** `apps/controller/operations_logs.blood:198`.
- **Command:** `/home/deck/bin/zerodeckctl logs --root /home/deck/zd-root`
- **Actual (`rc=1`):** `zerodeckctl: cannot run journalctl: journalctl` (omits `err.kind` / "No such file or directory" and does not mention `./.dev-home/logs`).

#### DXB-18 (P2) — Duplicated path in `zerodeck` exec error messages
- **Where:** `apps/cli/exec.blood:269`.
- **Actual:** `zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: /home/.zerodeck/bin/zerodeckctl: No such file or directory`

#### DXB-19 (P2) — Misleading `next:` hint and `-> unknown` target in `zerodeck-install --no-sudo`
- **Command:** `zerodeck-install install --keys /tmp/keys.json --package /tmp/manual.tar.gz --sha256 ... --generation /tmp/managed.tar.gz --generation-sha256 ... --root /home/deck/inst-root --no-sudo --yes`
- **Actual (`rc=1`):**
  ```text
  plan: local verified archives 87428fc5... / 02638299... -> unknown
  zerodeck-install: Elevated installation did not complete. (authorization, AUTHORIZATION_FAILED)
    detail: host installation requires root privileges
    next: Approve the sudo prompt; if it was approved, read the error above and rerun.
  ```

#### DXB-20 (P2) — `zerodeck-signer --help` prints `Usage: zerodeck-sign`
- **Actual:** Binary built by `justfile` and `Dockerfile` is `zerodeck-signer`, but `--help` prints `zerodeck-sign`. `keygen` takes `-o <PATH>` (rejecting `--out-dir`).

#### DXB-21 (P2) — `zerodeckctl update --check` does not mention `--offline` or pre-release status
- **Command:** `/home/deck/bin/zerodeckctl update --check --root /home/deck/zd-root`
- **Actual (`rc=1`):** `zerodeckctl: network catalog check requires ZERODECK_UPDATE_METADATA_URL and ZERODECK_UPDATE_TARGETS_URL`

#### DXB-22 (P2) — `zerodeckd` startup log omits `frontend_dir`, `python_host_dir`, and `update_root`, and `GET /` returns bare `403`
- **Actual:** Only logs `version`, `plugins_dir`, `discovered`, `python_host_ready`, and listening URL. `GET /` returns `HTTP 403 'Forbidden'`.

#### DXB-23 (P2) — Unreachable HTTP `/update/status` probe (no doc bug, minor discoverability note)
- `GET /update/status` with `X-Decky-Auth` returns `404 Not Found` (update status is WS-only `zerodeck/update_status`), while `/readyz` and `/cef/status` are HTTP. (Minor: note in developer quickstart which endpoints are HTTP vs WS.)

---

## Docker Artifact vs True Steam Deck Risk

| Observation | Classification |
|---|---|
| `zerodeck:runtime` sets `ZERODECK_FRONTEND_DIR=/opt/zerodeck/frontend` and `PRIVILEGED_PATH=/homebrew` | **Docker artifact** (masks `DXB-01` and triggers `DXB-11` unless tested with `env -i`). |
| `zerodeck-dev:local` image in host cache lacked `BLOOD_CC`/`BLOOD_DIRECT_LD` (built before latest Dockerfile) | **Local image cache artifact** (not a repo bug; rebuild with `just setup`). |
| `DXB-06` `k2/journal` `ENOENT` while sibling containers shared `/root/.cache/blood` | **Concurrency artifact** (still a real shared-cache hazard for multi-terminal/CI runs). |
| Missing `sudo`, `systemctl`, `journalctl`, `pkexec`, DBus session bus | **Docker artifact** (SteamOS has them); **but** `DXB-04`, `DXB-16`, `DXB-17` remain real error-handling/UX gaps on non-managed/dev runs. |
| `DXB-01`, `DXB-02`, `DXB-03`, `DXB-05`, `DXB-07`, `DXB-08`, `DXB-09`, `DXB-10`, `DXB-12`, `DXB-13`, `DXB-14`, `DXB-15`, `DXB-18`–`DXB-22` | **True Steam Deck / contributor risks** (reproducible outside Docker). |

---

## Functional Coverage Checklist (What Is Missing for a Complete On-Deck Test)

- [x] `blood check` + all 7 Blood binaries build offline for glibc 2.36 / OpenSSL 3.0 floor.
- [x] `zerodeckd` starts as non-root `uid=1000`, discovers plugin, spawns Python worker, answers WS RPC (`utilities/ping`, `loader/get_plugins`, `loader/call_plugin_method`).
- [x] `zerodeckd --check-config`, `--healthcheck`, `/healthz`, `/readyz`, `/auth/token`, `/cef/status`, graceful `SIGTERM`.
- [x] `hosts/python` unit tests (30/30).
- [x] `zerodeck-recover --check` (empty root) and `zerodeck-signer` keygen/public-key/sign/verify.
- [ ] **Frontend bundle built & served** from `dev-run.sh` (`/frontend/{index,bootstrap,fallback}.js` = `200`).
- [ ] **Sample plugin installed automatically** in dev mode (today `./.dev-home/plugins/` is empty).
- [ ] **`zerodeckctl` built and wired** via `ZERODECK_CONTROLLER` & `ZERODECK_UPDATE_ROOT` in `dev-run.sh`.
- [ ] **Physical Steam client + CEF CDP (`127.0.0.1:8080`)** + `~/.steam/steam/.cef-enable-remote-debugging`.
- [ ] **Real QAM native tab & overlay fallback** (Gaming Mode, D-pad/A/B, sleep/resume, reopen).
- [ ] **Real `sudo` / `systemd` / `journalctl` / `pkexec` / Polkit** activation & trust lifecycle on SteamOS (including `zerodeck-admin.service` and `zerodeck-recovery.service`).
- [ ] **Signed channel / release install & rollback** (blocked until first immutable release is published).
- [ ] **Stock SteamOS `libsodium.so.23` presence** verified on physical Deck.
- [ ] **`root`-flagged plugin drop & isolation** on Deck (requires `euid=0` daemon).

---

## Prioritized Fixes (Spec-Ready)

1. **P0 — `scripts/dev-run.sh` builds & serves frontend (`DXB-01`):** add `--no-frontend` opt-out; default to building `frontend/dist` (via `pnpm` or `zerodeck-dev:local` when host Node/pnpm absent) and export `ZERODECK_FRONTEND_DIR="${ROOT}/frontend/dist"`. In `apps/daemon/main.blood`, log a warning when `frontend_dir` is `None` and include `"frontend_ready": bool` in `/readyz`.
2. **P0 — `scripts/dev-run.sh` builds `zerodeckctl` & wires dev env (`DXB-02`):** build `controller.main` into `${BIN_DIR}/zerodeckctl`, create `${HOME_DIR}/update-root`, and print a copy-paste wrapper / export hint (`ZERODECK_CONTROLLER`, `ZERODECK_UPDATE_ROOT`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`) — or generate `${HOME_DIR}/bin/zerodeck-env.sh`.
3. **P0 — Unblock stock Steam Deck setup (`DXB-03`, `DXB-12`):** document exact Blood `0.0.24` tarball+SHA-256 install and SteamOS Docker/Podman setup (or link to a prerelease dev tarball) in `docs/guides/developer-quickstart.md`; document `libsodium` runtime requirement for `zerodeckctl`/`zerodeck-install`/`zerodeck-release`/`zerodeck-signer`.
4. **P0 — Rootless dev mode for `zerodeck` CLI (`DXB-04`):** avoid invoking `sudo` when `flags.root` is already writable/owned by `euid` for read-only subcommands (`qam status`), or emit a targeted hint pointing to `zerodeckctl --root <dir>`.
5. **P0 — CEF preflight in `dev-run.sh` (`DXB-05`):** when `zerodeckctl` is built and `--no-cef-check` is not passed, run `zerodeckctl steam-preflight` and print a one-line status (Steam running / marker / CDP port `8080`).
6. **P1 — Bind before spawning workers (`DXB-07`):** in `apps/daemon/main.blood`, bind the listener (or reserve the socket) before spawning plugin workers, and include `err.kind` / Decky Loader hint on `EADDRINUSE`.
7. **P1 — Fix `dev-run.sh` checkout/cache/UID bugs (`DXB-08`, `DXB-09`, `DXB-10`, `DXB-14`):** drop `[[ -w "${ROOT}" ]]` when `--home` is writable; pass `--build-arg DEV_UID/DEV_GID`; unify cache path on `~/.cache/blood`; unify `.dev-home` vs `.dev-homebrew` and make `just dev` ensure `frontend/dist`.
8. **P1 — Fix `doctor` env fallback (`DXB-11`):** in `apps/controller/main.blood:755`, check `PRIVILEGED_PATH ?? UNPRIVILEGED_PATH ?? DEFAULT_HOMEBREW` (and `DECKY_USER_HOME ?? HOME ?? DEFAULT_USER_HOME`).
9. **P1 — Clarify `scripts/install.sh` (`DXB-13`):** emit a clear pre-release / dev-checkout message when `deploy/update/install.sh` still has `__ZERODECK_*__` placeholders.
10. **P1 — Guard shared Blood cache (`DXB-06`):** document one-cache-per-process or add a flock wrapper in `scripts/dev-run.sh` / `justfile`.
11. **P2 — Hygiene & diagnostics (`DXB-15`–`DXB-22`):** add `.dev-home/` to `.gitignore`; flatten `systemctl` error formatting; include `err.kind` in `cannot run journalctl`; deduplicate path in `apps/cli/exec.blood:269`; adjust `zerodeck-install --no-sudo` `next:` hint; align `zerodeck-signer` help name; mention `--offline` in `update --check`; log `frontend_dir`/`python_host_dir`/`update_root` at daemon startup.

---

## Proposed Ideal One-Command Contributor Flow

Target command: `./scripts/dev-run.sh --full` (or make `--full` the default with `--daemon-only` opt-out):

1. **Preflight:** check OS/arch (`SteamOS`/`Linux x86_64`), `python3 >= 3.10`, `curl`/`wget`, `git`, `libsodium.so.23` (warn if missing), free port `1337` (detect Decky Loader explicitly), and Steam CEF marker (`~/.steam/steam/.cef-enable-remote-debugging`). Detect toolchain: native Blood `0.0.24` / Docker / Podman (with clear install commands if none exist).
2. **Bootstrap:** create `./.dev-home/{bin,plugins,settings,data,logs,update-root}` (gitignored) and `~/.cache/blood` (locked with `flock` against concurrent runs). Pass `DEV_UID`/`DEV_GID` when building Docker images.
3. **Build (cached):** build `zerodeckd`, `zerodeck`, `zerodeckctl` (into `.dev-home/bin/`) and `frontend/dist` (via `pnpm` or `zerodeck-dev:local` if no host Node/pnpm). Allow `:ro` checkouts when `--home` is writable.
4. **Configure:** seed a tiny optional dev echo plugin (`--with-demo-plugin`), write `.dev-home/dev.env` exporting `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `ZERODECK_FRONTEND_DIR`, `ZERODECK_PYTHON_HOST`, `ZERODECK_UPDATE_ROOT`, `ZERODECK_CONTROLLER`, and generate a `.dev-home/bin/zd` helper that invokes `zerodeck` with those defaults.
5. **Launch:** start `zerodeckd` (binding port *before* spawning workers), teeing logs to `.dev-home/logs/zerodeckd.log`.
6. **Verify health:** poll `/healthz`, `/readyz` (checking `python_host_ready` **and** `frontend_ready`), `/frontend/index.js` (`200`), and `/cef/status`; run one WS `utilities/ping` (and echo call if demo plugin enabled).
7. **Open QAM / CEF & logs:** print exact URLs, auth-token command, CEF marker status (with opt-in `--enable-cef-marker`), `tail -f .dev-home/logs/zerodeckd.log`, and `Ctrl-C` clean shutdown.

**Minimum prerequisites to document vs automate:**
- *Document:* Linux x86_64 / SteamOS, switching to Desktop Mode, stopping Decky Loader (or `--port 1338`), installing Docker or Blood `0.0.24` (if no prebuilt dev tarball), restarting Steam after enabling CEF debugging, and disk space (~2–4 GiB for Docker image).
- *Automate:* everything in steps 1–7 above, including caching, UID mapping, frontend build, `zerodeckctl` wiring, health/RPC verification, and clean log tailing.
