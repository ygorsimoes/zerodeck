# DX Bootstrap Audit — Area B: End-to-End Local Execution on Target (Steam Deck)

- **Area:** B (runtime path, `Dockerfile`, `compose.yaml`, `scripts/dev.sh` subcommands, produced artifacts, readiness checks, `dev.env`/`bin/zd`, port conflicts, `steam-preflight`, HTTP-only operation without Steam)
- **Commit audited:** `8ec5d22` (`chore(blood): single-source toolchain pin and one-command upgrade (#147)`)
- **Host / images note:** The host already had `zerodeck-blood-dev:0.0.25` (`1.54 GB`), `zerodeck-dev:local` (`4.03 GB`), and `zerodeck:runtime` (`195 MB`, built from an earlier `0.1.7` snapshot — repo `VERSION` is `0.1.0`). Because `zerodeck-blood-dev:0.0.25` was previously built on this host with `DEV_UID=0`, its internal `dev` user is `dev:x:0:0::/home/dev:/bin/bash`. We ran unprivileged simulations with `--user 1000:1000` and `PATH=/usr/bin:/bin` in `debian:bookworm-slim` (glibc 2.36, matching SteamOS) and `zerodeck-dev:local`.
- **Summary:** **16 findings** — **P0: 4**, **P1: 8**, **P2: 4**.

---

## Executive Answers (Questions 1–6)

### 1. What does the quickstart recipe (`./scripts/dev.sh setup` / `run`) produce, and is it complete?

Running `./scripts/dev.sh setup --home "$SCRATCH/exp2/dev-home"` with a cold `HOME`/`XDG_CACHE_HOME`/`XDG_DATA_HOME` (`PATH=/usr/bin:/bin`, Docker fallback) exited `0` in **582.68 s (9m44s)** and produced:

| Path | Size | Contents / Role |
|---|---|---|
| `<home>/bin/zerodeckd` | `3.0 MB` (`3,116,968 B`) | Daemon binary (passes `check-symbol-floor.sh`: `GLIBC_2.34 (+DT_RELR>=2.36) OPENSSL_3.0.0`) |
| `<home>/bin/zerodeckctl` | `2.5 MB` (`2,597,056 B`) | Controller binary (passes `check-symbol-floor.sh`: `GLIBC_2.34 (+DT_RELR>=2.36) OPENSSL_3.0.0`, links `libsodium.so.23`) |
| `<home>/bin/zerodeck` | `896 KB` (`917,144 B`) | Public CLI binary (links **only** `libc.so.6`) |
| `<home>/bin/zd` | `185 B` | Wrapper that sources `../dev.env` and `exec`s `zerodeck` |
| `<home>/dev.env` | `1.1 KB` | Exports `ZERODECK_DEV_HOME`, `UNPRIVILEGED_PATH`, `PRIVILEGED_PATH`, `DECKY_USER_HOME`, `ZERODECK_PYTHON_HOST`, `PYTHONPATH`, `ZERODECK_CONTROLLER`, `ZERODECK_UPDATE_ROOT`, `ZERODECK_DEV_PORT`, `PYTHONDONTWRITEBYTECODE`, `ZERODECK_FRONTEND_DIR` |
| `<home>/plugins/ci-echo/` | `261 B` | Fixture backend (`main.py`, `plugin.json` — **no** plugin frontend/dist) |
| `<home>/{data,settings,logs,update-root,homebrew}/` | empty dirs | Created upfront (`homebrew/` is unused — `dev.env` points `UNPRIVILEGED_PATH`/`PRIVILEGED_PATH`/`DECKY_USER_HOME` at `<home>`, not `<home>/homebrew`) |
| `<repo>/frontend/dist/` | `788 KB` | Built React/QAM bundle (`143,987 B` JS + `630,700 B` `.js.map`), written inside repo root even when `--home` is elsewhere |
| `${XDG_CACHE_HOME}/blood/` | `238 MB` | `v1/` (`209 MB`), `objs/` (`22 MB`), `toolchain/` (`8.2 MB`), `plan.key` (`4 KB`) |

**Is it complete for a real local run?**
- **Sufficient for HTTP-only daemon + panel + Python worker + `steam-preflight`:** Yes, as verified in non-root `EXP 3G` (`zerodeckd` started, loaded `CI Echo`, served `/healthz`, `/auth/token`, `/readyz` with `python_host_ready:true` and `frontend_ready:true`, `/frontend/index.js`, and `/cef/status`).
- **Missing for the full product / managed lifecycle:**
  - `zerodeck-install`, `zerodeck-recover`, `zerodeck-policy`, `zerodeck-release`, `zerodeck-signer` are **not built** by `setup`/`run` (`check` builds `policy` and `release`).
  - `update-root/` is completely empty: no `trusted-root.json`, `state/trust.json`, `current` generation symlink, `generations/`, or `recovery-journal.json`.
  - No `settings/loader.json`, no systemd units (`zerodeck.service`, `zerodeck-apply.service`, `zerodeck-admin.service`, `zerodeck-recovery.service`, `zerodeck-check.{service,timer}`), no Polkit policy / `zerodeck-authorize` wrapper.
  - `ci-echo` has only a Python backend (`main.py`), no plugin UI bundle (`dist/index.js`), so the QAM panel has no demo plugin UI to render.
  - No Steam CEF marker (`~/.steam/steam/.cef-enable-remote-debugging`) and no live Steam connection (`qam_ready: false`).

Note: `zerodeckd` **does work HTTP-only without Steam** (`EXP 3G`): `/healthz` → `200`, `/readyz` → `200`, `/frontend/index.js` → `200`, `/cef/status` → `200` with `"state":"waiting_for_steam","reason_code":"debugger_unavailable","qam_ready":false`. `zerodeckctl steam-preflight` exits `0` when Steam is absent (`steam debugging: unknown · no native Steam root was found`), exits `1` on `--enable-marker` without a Steam root, and exits `1` when run as root.

### 2. Simulated clean Steam Deck failures (`artifact of Docker` vs `real target risk`)

| Scenario / Command | Exact Output / Stderr | Exit | Classification |
|---|---|---|---|
| Bare `debian:bookworm-slim`, uid 1000, `PATH=/usr/bin:/bin`, `./scripts/dev.sh` (repo mounted `:ro`) | 7× `mkdir: cannot create directory '/repo/.dev-home': Read-only file system`<br>`dev: error: cannot create dev home /repo/.dev-home` | `1` | **Artifact of Docker** for `:ro`, **real target risk** when checkout is non-writable / root-owned (see next row) |
| Root-owned writable `/repo`, uid 1000, `PATH=/usr/bin:/bin`, `./scripts/dev.sh` | 7× `mkdir: Permission denied`<br>`dev: error: cannot create dev home /repo/.dev-home` | `1` | **Real target risk** (`prepare_home` runs before `choose_runtime` and hits default `<repo>/.dev-home`) |
| uid 1000, `PATH=/usr/bin:/bin`, no Blood / no Docker, `./scripts/dev.sh --home /tmp/dev-home` | `dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon` | `1` | **Real target risk** (stock SteamOS has neither) |
| `./scripts/dev.sh doctor --home /tmp/dev-home` on bare bookworm | `[FAIL] no Blood 0.0.25 on PATH and no reachable Docker daemon`, `[FAIL] python3 not found`, `[info] not a git checkout` (git absent) | `1` | **Real target risk** (no remediation hints; `git` absent misreported) |
| `./scripts/dev.sh logs --home /tmp/dev-home` before first run | `dev: error: no dev daemon log at /tmp/dev-home/logs/daemon.log` | `1` | **Expected** (could point to `run`) |
| `zerodeckd` / `zerodeckctl` / `zerodeck-install` without `libssl.so.3` (`EXP 3A`) | `error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory` | `127` | **Real target risk** on minimal hosts (SteamOS usually has `libssl3`, but `doctor` never checks it) |
| `zerodeckctl` / `zerodeck-install` with `libssl.so.3` present, `libsodium.so.23` missing (`EXP 3C`) | `error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory` | `127` | **Real target risk** (note: `zerodeck` and `zerodeckd` do **not** link `libsodium.so.23`) |
| `git` on root-owned repo as uid 1000 (`EXP 3D`) | `fatal: detected dubious ownership in repository at '/tmp/r'` | `128` | **Real target risk** (masked by `dev.sh doctor` as `[info] not a git checkout`) |
| `dev.sh run` without `curl` or `wget` (`EXP 4B`) | `dev: warning: flock is unavailable; concurrent builds may race on the Blood cache`<br>`dev: error: curl or wget is required for readiness checks` | `1` | **Real target risk** (`doctor` exited `0`!) |
| `blood pkg fetch` with root-owned `~/.cache/blood` as uid 1000 (`EXP 5A`) | `pkg: cannot inspect "/home/dev/.cache/blood" (errno 13)` | `1` | **Real target risk** (opaque errno, common after `sudo`/Docker) |
| `ZERODECK_BLOOD_CACHE=/ro-parent/blood` (`EXP 5B`) | `/repo/scripts/dev.sh: line 247: /ro-parent/zerodeck-dev.lock: Permission denied` | `1` | **Real target risk** (raw bash redirect failure) |
| `zerodeckctl steam-preflight` as root (`EXP 3F`) | `zerodeckctl: run 'steam-preflight' as the desktop user, not root; root cannot create or own the user's CEF marker` | `1` | **Artifact of running as root** (intentional safety check) |
| `zerodeckd` with `ci-echo` running as root without `DECKY_USER` (warm run) | `zerodeckd worker failed plugin=CI Echo error=refusing to run non-root plugin CI Echo as root without resolved host_uid/host_gid` | daemon stayed up! | **Artifact of running as root** (safety invariant; **real DX bug** that `dev.sh` still prints `ZeroDeck is ready`) |
| `./scripts/dev` (maintainer's report) | `bash: line 24: ./scripts/dev: No such file or directory` | `127` | **Real DX risk** (documented in Area A/docs; `scripts/dev` does not exist) |
| `zerodeckctl steam-preflight` without Steam (uid 1000, `EXP 3E`) | `steam debugging: unknown · no native Steam root was found` | `0` | Expected (non-fatal) |
| `zerodeckctl steam-preflight --enable-marker` without Steam (`EXP 3E`) | `zerodeckctl: no native Steam root was found; start Steam once, then retry` | `1` | Expected |
| Second `zerodeckd` on occupied port 1337 (`EXP 3G`) | `zerodeckd port 127.0.0.1:1337 is already in use (stop Decky Loader or another zerodeckd, or pass --port <N>)` | `1` | Real target risk (Decky Loader uses `1337`) |
| `zd status` / `zd doctor` / `zd qam status` / `zd update --offline` / `zd logs` on dev home (`EXP 3G` & warm run) | `doctor` exits `1` (`active generation: current reference is absent`); `qam status` says `daemon not reporting`; `update --offline` asks for `sudo`; `logs` says `-- No entries --` (`EXIT=0`!) or `cannot run journalctl` (`EXIT=1`) | `0`/`1` | **Real target risk** (`scripts/dev.sh:676` recommends these exact commands) |

### 3. `doctor` assessment

- **Exists:** `./scripts/dev.sh doctor` (`scripts/dev.sh:687-789`).
- **What it checks:** Blood/Docker runtime & Blood image presence, `python3` (`>= 3.10`, via `PATH`), host `pnpm@12.29.0` + Node `>= 26` or `zerodeck-dev:local`, `libsodium.so.23` (warn only, via `ldconfig -p` then `find`), TCP port `1337` (or `--port`), Steam CEF marker & port `8080` (info), dev-home dirs/bins/plugins count, and `git status --porcelain`.
- **What it misses:** `curl`/`wget` (fatal at runtime), `flock` (warns at runtime), `libssl.so.3`/`libcrypto.so.3` (fatal for `zerodeckd`/`zerodeckctl`), `HOME_DIR`/`CACHE_HOST`/`ROOT` writability & ownership, free disk space, `/usr/bin/python3` vs `PATH` mismatch, and `git safe.directory`.
- **Does it tell the user what to do?** Mostly **no** — `[FAIL]` lines for missing runtime and missing/old `python3`, and `[warn]` lines for `pnpm` and `libsodium.so.23`, contain **no** actionable `next:` steps.
- **Should it run automatically before failing?** **Yes** — when `run`/`setup`/`check` fails in `choose_runtime()` or `pick_http_tool()`, printing a compact `doctor` summary (or pointing directly to `./scripts/dev.sh doctor` with exact missing items) avoids hiding secondary blockers like missing `python3` or busy port `1337`.
- **Exit code:** Meaningful (`1` on `[FAIL]`, `0` otherwise), **except** missing `curl`/`wget` falsely exits `0` (`EXP 4B`).

### 4. What else still requires manual steps on a clean Deck after adding a user-space Blood bootstrap?

Assuming Blood `0.0.25` is bootstrapped to `~/.local/share/zerodeck/blood` (or Docker is used):

| Dependency / Blocker | Exact Error Produced | Manual Step / Fix Needed |
|---|---|---|
| **`libsodium.so.23`** (`zerodeckctl`, `zerodeck-install`) | `error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory` (exit `127`) | Ship/bootstrap user-space `libsodium.so.23` (with `LD_LIBRARY_PATH` wrapper or `$ORIGIN` RPATH) or link statically; `zerodeckd`/`zerodeck` don't need it |
| **`libssl.so.3` / `libcrypto.so.3`** (`zerodeckd`, `zerodeckctl`, `zerodeck-install`) | `error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory` (exit `127`) | Verify OpenSSL 3 runtime in `doctor`; bundle in user space if absent (note: SteamOS ships `libssl3`) |
| **Native linker/headers** (if building Blood natively without Docker) | Blood needs Clang `>= 16`, `lld`, `libsodium-dev`, `libssl-dev`, `glibc` headers | Ship a user-space bookworm sysroot + clang/lld tarball (or download prebuilt release binaries instead of compiling on the Deck!) |
| **`python3 >= 3.10`** at `/usr/bin/python3` or `/bin/python3` | `doctor`: `[FAIL] python3: Python 3.9.18 (need >= 3.10)`; daemon: `zerodeckd python host unavailable ...: python interpreter binary not found` | Make `resolve_python_bin()` search `PATH` (not just `/usr/bin/python3` & `/bin/python3`), or pass `--python-bin` |
| **`curl` or `wget`** | `dev: error: curl or wget is required for readiness checks` (exit `1`) | Replace with `zerodeckd --healthcheck` + `python3 -c` (`urllib.request`) fallback for `/readyz` |
| **`flock`** | `dev: warning: flock is unavailable; concurrent builds may race on the Blood cache` | Optional; add a simple `mkdir`-based lock fallback or check in `doctor` |
| **`git safe.directory`** (if checkout owned by another user) | `fatal: detected dubious ownership in repository at '/tmp/r'` (exit `128`) | Only relevant to `doctor` git status; handle exit 128 explicitly |
| **Ownership of `.dev-home` / root-owned checkout** | 7× `mkdir: Permission denied` + `cannot create dev home /repo/.dev-home` (exit `1`) | Default `HOME_DIR` to `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home` when `<repo>` is not writable |
| **Ownership of `~/.cache/blood` (and lock parent)** | `pkg: cannot inspect "/home/dev/.cache/blood" (errno 13)` / `line 247: /ro-parent/zerodeck-dev.lock: Permission denied` (exit `1`) | Pre-check writability & ownership before invoking `blood`; place lock in `${XDG_RUNTIME_DIR:-$CACHE_HOST}` or check parent first |
| **Port `1337` (Decky Loader)** | `dev: error: port 1337 on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)` (exit `1`) | Check **before** building, and offer auto-fallback port (e.g. prompt / `--auto-port` or clear upfront fail) |
| **Frontend toolchain (`node >= 26` + `pnpm@12.29.0`)** | `frontend build needs pnpm 12.29.0 (with Node >= 26) or Docker` (exit `1`) | Download prebuilt `frontend/dist` (~144 KB JS) or use a tiny `node:26-bookworm-slim` image (~351 MB) instead of `zerodeck-dev:local` (4.03 GB) |

### 5. Timing & disk footprint

**Measured directly on this host** (images `zerodeck-blood-dev:0.0.25` and `zerodeck-dev:local` were already present on disk, so image-build wall time was not re-measured; cold `setup` ran while sibling containers shared host CPU):

| Phase / Artifact | Wall Time | Disk Size | Notes |
|---|---|---|---|
| `zerodeck-dev:local` Docker image | prebuilt (not re-built) | **`4.03 GB`** (`1.13 GB` compressed) | **`1.22 GB` is Playwright + Chromium**; `215 MB` build-essential/python3; `173 MB` Node; `112 MB` pnpm/pyright; `63 MB` just/cliff/gh; `44 MB` uv; `27 MB` ruff; rest is `blood` stage |
| `zerodeck-blood-dev:0.0.25` Docker image | prebuilt (not re-built) | **`1.54 GB`** (`414 MB` compressed) | `/opt/blood` = **`251 MB`**, `/opt/glibc-sysroot` = **`118 MB`**, clang/lld/apt = **`582 MB`**, `gh` CLI = **`41.7 MB`** |
| `zerodeck:runtime` Docker image | prebuilt (not re-built) | **`195 MB`** (`49.3 MB` compressed) | Complete shipped runtime (`5` binaries + python host + frontend dist + bookworm-slim + libsodium/libssl/python3) |
| Cold `blood pkg fetch` + `zerodeckd` + `zerodeck` + `zerodeckctl` | **`~559 s` (~9m19s)** (of 582.68 s total) | **`238 MB`** cache (`v1` 209 MB, `objs` 22 MB, `toolchain` 8.2 MB) + **`6.4 MB`** bins | Run with sibling containers active on host; `blood check`/`blood test` were not re-run (docs cite ~934 MiB RSS for `blood check`) |
| Frontend `pnpm install` (63 pkgs, incl. `33.94 MB` `@biomejs/cli`) | **`21.9 s`** | deleted immediately! | `scripts/dev.sh` runs `rm -rf "$stage"` so the entire `/app/node_modules/.pnpm-store/v11` is wiped on every rebuild |
| Frontend `vite build && check-bundle.mjs` | **`0.78 s`** (`779 ms`) | **`788 KB`** (`144 KB` JS + `631 KB` `.map`) | `81.4%` of `frontend/dist` is `.js.map` |
| Total Docker contributor disk footprint (`dev` + `blood` + cache) | — | **`~5.8 GB`** (+ Docker build cache) | Compare **`~9.7 MB`** total prebuilt binaries + python host + frontend JS! |

**What can be skipped or cached on first run:**
1. **Skip compiling on the Deck entirely** when a prebuilt release/CI artifact exists (`~9.7 MB` vs `5.8 GB` + 10 min compile).
2. **Never build `zerodeck-dev:local` (4.03 GB) just for `frontend/dist`**: use `node:26-bookworm-slim` (`351 MB`) or a dedicated `frontend-builder` target, and mount a persistent pnpm store volume (`${XDG_CACHE_HOME}/pnpm`) so the 63 packages (34 MB biome, 11 MB ts, 11 MB rolldown) are downloaded once.
3. **Strip dev-only packages or `--no-dev`** for frontend build (biome/playwright/jsdom are not needed for `vite build`), or ship prebuilt `frontend/dist` (skipping `.js.map` saves `631 KB` / `81.4%`).
4. **Drop `gh` (`41.7 MB`)** from `zerodeck-blood-dev:0.0.25` (unused by `scripts/dev.sh`).
5. **Pre-check port `1337`, `python3`, and disk space** before starting any image pull/build.

### 6. Smallest command sequence on a non-root Deck, and changes needed for zero-flag `./scripts/dev.sh`

**Today (without code changes), smallest sequence on a clean non-root Deck:**
```bash
# Option 1 (no Docker on Deck): build on an x86_64 Linux box with Docker, copy ~9.7 MB payload
#   zerodeckd, zerodeck, zerodeckctl, hosts/python, frontend/dist, ci-echo -> ~/.local/share/zerodeck/
# On Deck (assuming libssl3, libsodium23, python3 >= 3.10 are present in SteamOS):
mkdir -p ~/.local/share/zerodeck/{plugins,data,settings,logs,update-root}
cp -R ci-echo ~/.local/share/zerodeck/plugins/
ZERODECK_FRONTEND_DIR=~/.local/share/zerodeck/frontend \
ZERODECK_PYTHON_HOST=~/.local/share/zerodeck/python \
UNPRIVILEGED_PATH=~/.local/share/zerodeck \
PRIVILEGED_PATH=~/.local/share/zerodeck \
DECKY_USER_HOME=~/.local/share/zerodeck \
ZERODECK_UPDATE_ROOT=~/.local/share/zerodeck/update-root \
~/.local/share/zerodeck/bin/zerodeckd --host 127.0.0.1 --port 1338
```
(There is **no** working zero-flag native sequence on a stock Steam Deck today because `scripts/dev.sh` requires either Blood `0.0.25` + native toolchain or a reachable Docker daemon.)

**Changes required for zero-flag `./scripts/dev.sh` (or `./dev`):**
1. Add a **user-space prebuilt-artifact path** (or user-space Blood + sysroot + `libsodium` bootstrap) as the default when neither Blood nor Docker exists — **never** `steamos-readonly disable` or `pacman -S`.
2. Move `choose_runtime()` and port/disk/lib checks **ahead of** `prepare_home()` and `prepare_demo_plugin()`.
3. Fall back `HOME_DIR` to `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home` if `<repo>` is not writable.
4. Replace `zerodeck-dev:local` in `prepare_frontend()` with a lightweight Node-only container + persistent pnpm store (or prebuilt bundle).
5. Use `zerodeckd --healthcheck` + Python `urllib.request` fallback so `curl`/`wget` are optional.
6. Check `plugin` worker status (not just `python_host_ready` + `frontend_ready`) before printing `ZeroDeck is ready`.
7. Fix `zd` / `dev.env` integration so `zd logs` reads `<home>/logs/daemon.log` in dev homes, `ZERODECK_DEV_PORT` is wired (or `SERVER_PORT` exported), and `dev.sh` doesn't advertise `zd` subcommands that unconditionally fail on a dev home.

---

## Findings

### DX-B-01 (`P0`) — No user-space bootstrap or prebuilt fallback when Blood 0.0.25 and Docker are absent
- **Location:** `scripts/dev.sh:178-230,490-492`
- **Classification:** Real target risk
- **Repro (EXP 1A):** `docker run --rm --user 1000:1000 -v "$WT:/repo:ro" -w /repo -e PATH=/usr/bin:/bin debian:bookworm-slim bash -c './scripts/dev.sh --home /tmp/dev-home'`
  ```text
  dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
    next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
  EXIT=1
  ```
- **Fix:** Add an explicit opt-in/default user-space bootstrap under `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck` (downloading SHA-256-verified prebuilt runtime artifacts when available, or pinned Blood `0.0.25` + sysroot for source builds) before failing.

### DX-B-02 (`P0`) — Frontend build pulls/builds 4.03 GB `zerodeck-dev:local` (incl. Playwright/Chromium) and deletes pnpm store every run
- **Location:** `scripts/dev.sh:16,363-370,415-433`, `Dockerfile:190-200`
- **Classification:** Real target risk (5.6 GB+ disk cost + repeated downloads on 64 GB Steam Deck)
- **Repro (EXP 2 & `docker history`):**
  - `zerodeck-dev:local`: `4.03 GB` (`1.22 GB` Playwright/Chromium layer alone)
  - `setup` log:
    ```text
    Content-addressable store is at: /app/node_modules/.pnpm-store/v11
    Downloading @biomejs/cli-linux-x64@2.6.11: 33.94 MB/33.94 MB, done
    Done in 21.9s using pnpm v12.29.0
    ✓ built in 779ms
    ```
    followed by `rm -rf "${stage}"` (`scripts/dev.sh:432`), discarding the entire store.
- **Fix:** Use `node:26-bookworm-slim` (`351 MB`) or a tiny dedicated frontend stage instead of `zerodeck-dev:local`, mount a persistent pnpm store cache (`${XDG_CACHE_HOME:-$HOME/.cache}/pnpm`), or download a prebuilt `frontend/dist` bundle.

### DX-B-03 (`P0`) — `prepare_home()` runs before `choose_runtime()` and pollutes/fails on root-owned or read-only checkouts
- **Location:** `scripts/dev.sh:156,308-312,488-492`
- **Classification:** Real target risk (`Permission denied` on root-owned checkout; `:ro` variant is Docker artifact)
- **Repro (EXP 1A & 3B):**
  ```text
  # root-owned /repo, uid 1000:
  mkdir: Permission denied   (x7)
  dev: error: cannot create dev home /repo/.dev-home
    next: pass --home DIR pointing to a writable directory
  EXIT=1
  ```
  Even on a writable checkout with no Blood/Docker, `prepare_home()` creates 7 empty directories before `choose_runtime()` fails.
- **Fix:** Run `choose_runtime()` and prerequisite checks *before* `prepare_home()`. When `--home` is unset and `<repo>` is not writable, default to `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home`. Check writability once instead of letting `mkdir -p` emit 7 duplicate lines.

### DX-B-04 (`P0`) — Runtime shared library requirements (`libssl.so.3` / `libcrypto.so.3` / `libsodium.so.23`) are incompletely checked and documented
- **Location:** `scripts/dev.sh:729-734`, `docs/guides/quickstart.md:30-31`
- **Classification:** Real target risk
- **Repro (`readelf -d`, EXP 3A, EXP 3C):**
  - `zerodeckd`: `NEEDED` = `libssl.so.3`, `libcrypto.so.3`, `libc.so.6`
  - `zerodeck`: `NEEDED` = `libc.so.6` only (does **not** link `libsodium.so.23`)
  - `zerodeckctl`: `NEEDED` = `libssl.so.3`, `libcrypto.so.3`, `libsodium.so.23`, `libc.so.6`
  - Missing `libssl.so.3` (`EXP 3A`): `/bins/zerodeckd: error while loading shared libraries: libssl.so.3: cannot open shared object file: No such file or directory` (`EXIT=127`)
  - Missing `libsodium.so.23` (`EXP 3C`): `/bins/zerodeckctl: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory` (`EXIT=127`)
- **Fix:** Check `libssl.so.3`, `libcrypto.so.3`, and `libsodium.so.23` in `doctor()` with actionable remediation (and never require root system installs as the primary path — consider bundling `libsodium.so.23` with `$ORIGIN` RPATH for user-space Deck installs).

### DX-B-05 (`P1`) — `run` fails without `curl`/`wget` while `doctor` exits `0`
- **Location:** `scripts/dev.sh:527-535,606-658,687-789`, `apps/daemon/main.blood:645-680`
- **Classification:** Real target risk
- **Repro (EXP 4B):** With `curl`, `wget`, and `flock` removed from `PATH`:
  - `./scripts/dev.sh doctor --home ...` → `doctor: no blocking issues found.` (`EXIT=0`)
  - `./scripts/dev.sh run --home ... --no-frontend --no-demo-plugin --port 19999` →
    ```text
    dev: error: curl or wget is required for readiness checks
      next: install curl or wget and rerun
    EXIT=1
    ```
- **Fix:** Add a `python3` (`urllib.request`) HTTP probe fallback (and/or use `zerodeckd --healthcheck` for liveness), and check HTTP probe availability in `doctor()`.

### DX-B-06 (`P1`) — `doctor()` lacks remediation hints, misses key checks, and misreports `git` failures
- **Location:** `scripts/dev.sh:687-789`
- **Classification:** Real target risk
- **Repro (EXP 1A, 3B, 3D, 4B):**
  - Missing `git` and root-owned `safe.directory` (`fatal: detected dubious ownership in repository at '/tmp/r'`, `EXIT=128`) are both printed as `[info] not a git checkout`.
  - No `next:` hints for `[FAIL]` runtime, `[FAIL]` python3, `[warn]` pnpm, or `[warn]` libsodium.
  - Does not check `curl`/`wget`, `flock`, `libssl.so.3`, free disk space, or writability/ownership of `HOME_DIR`/`CACHE_HOST`/`ROOT`.
  - Not invoked automatically when `run`/`setup`/`check` fails.
- **Fix:** Emit explicit `next:` instructions for every `[FAIL]`/`[warn]`, add checks for `libssl.so.3`, `flock`, HTTP probe tool, disk space (`df`), directory writability/ownership, and distinguish `git` absent vs exit `128` dubious ownership. Print a hint/summary on `die()` during `run`/`setup`.

### DX-B-07 (`P1`) — Port conflict (`1337` / Decky Loader) is checked only after building everything and wiping `plugins/ci-echo`
- **Location:** `scripts/dev.sh:448,488-499,617-619`
- **Classification:** Real target risk
- **Repro (warm run conflict test):**
  ```text
  dev: binaries up to date ...
  dev: frontend up to date ...
  dev: installed demo plugin ci-echo at .../plugins/ci-echo
  dev: error: port 1338 on 127.0.0.1 is already in use (Decky Loader or another zerodeckd may be running)
    next: stop that process or pass --port <N>
  EXIT=1
  ```
- **Fix:** Probe `tcp_open 127.0.0.1 "${PORT}"` in `run` *before* `prepare_binaries()`, `prepare_frontend()`, and `prepare_demo_plugin()` (avoiding a 10-minute build just to discover Decky Loader owns `1337`).

### DX-B-08 (`P1`) — `dev.sh` prints `"ZeroDeck is ready"` even when `ci-echo` plugin worker failed to start
- **Location:** `scripts/dev.sh:606-614,664-678`
- **Classification:** Artifact of running as root for the specific failure, **real DX risk** for readiness reporting
- **Repro (warm run `daemon.log`):**
  ```text
  zerodeckd cannot resolve non-root host user (non-root plugins will be refused): set DECKY_USER or DECKY_USER_HOME to a non-root user
  zerodeckd worker failed plugin=CI Echo error=refusing to run non-root plugin CI Echo as root without resolved host_uid/host_gid
  ```
  Yet `scripts/dev.sh` printed `dev: ZeroDeck is ready. / Demo plugin: installed at .../plugins/ci-echo (CI Echo)`.
- **Fix:** After `/readyz` succeeds, scan `<home>/logs/daemon.log` for `worker failed` and surface a clear warning (with the reason) instead of reporting the demo plugin as healthy.

### DX-B-09 (`P1`) — Recommended `zd` CLI commands fail or mislead against a dev home
- **Location:** `scripts/dev.sh:676`, `apps/cli/exec.blood:315-334`
- **Classification:** Real target risk
- **Repro (`EXP 3G` & warm run):**
  - `zd status` → `status: unavailable (no readable public snapshot...)` (`EXIT=0`)
  - `zd doctor` → `fail active generation: current reference is absent` (`EXIT=1`)
  - `zd qam status` → `active mode: unknown (daemon not reporting)` (`EXIT=0`, even while `zerodeckd` is running!)
  - `zd update --offline` → `zerodeck: cannot run sudo: No such file or directory` (`EXIT=1`)
  - `zd logs` (with `journalctl`) → `-- No entries --` (`EXIT=0` — ignores `<home>/logs/daemon.log`!)
  - `zd logs` (without `journalctl`) → `zerodeckctl: cannot run journalctl: No such file or directory; for local dev runs check <home>/logs/daemon.log` (`EXIT=1`)
- **Fix:** Change the banner in `scripts/dev.sh:676` to recommend commands that actually work in dev mode (`./scripts/dev.sh logs -f`, `./scripts/dev.sh doctor`, `zd status`), or teach `zd` to detect `ZERODECK_DEV_HOME` and read `<home>/logs/daemon.log` directly.

### DX-B-10 (`P1`) — `ZERODECK_DEV_PORT` in `dev.env` is unused by daemon, CLI, and controller
- **Location:** `scripts/dev.sh:467`
- **Classification:** Real target risk
- **Repro:** `grep -rn 'ZERODECK_DEV_PORT' scripts/ apps/ docs/ hosts/ frontend/` returns only `scripts/dev.sh:467` and `docs/guides/development.md:92`. Nothing reads it.
- **Fix:** Either export `SERVER_PORT` / `ZERODECK_READY_URL="http://127.0.0.1:${PORT}"` in `dev.env` (so `zd` and `zerodeckd` honor `--port 1338`), or remove the dead `ZERODECK_DEV_PORT` export.

### DX-B-11 (`P1`) — `doctor()` checks `python3` on `PATH`, while `zerodeckd` ignores `PATH`
- **Location:** `scripts/dev.sh:709-719`, `apps/daemon/config.blood:139-152`
- **Classification:** Real target risk (users with `~/.local/bin/python3`, `pyenv`, `uv`, or `conda`)
- **Repro:** `resolve_python_bin()` only checks `["/usr/bin/python3", "/bin/python3"]` (`apps/daemon/config.blood:145`), whereas `doctor()` checks `command -v python3` (`scripts/dev.sh:709`).
- **Fix:** Have `scripts/dev.sh` resolve `python3` via `command -v python3` and export `ZERODECK_PYTHON_BIN` in `dev.env`, and/or have `resolve_python_bin()` search `PATH`.

### DX-B-12 (`P1`) — Opaque cache-ownership failure and raw bash lockfile crash
- **Location:** `scripts/dev.sh:241-251`
- **Classification:** Real target risk
- **Repro (EXP 5A & 5B):**
  - Root-owned cache run as uid 1000: `pkg: cannot inspect "/home/dev/.cache/blood" (errno 13)` (`EXIT=1`)
  - Unwritable cache parent: `/repo/scripts/dev.sh: line 247: /ro-parent/zerodeck-dev.lock: Permission denied` (`EXIT=1`)
- **Fix:** Check `[[ -w "${CACHE_HOST}" ]]` and `[[ -w "${base}" ]]` before creating the lock or calling `blood`, and emit a clear `die()` message with the exact owner/path and `next:` fix (`chown` or `ZERODECK_BLOOD_CACHE=<dir>`).

### DX-B-13 (`P2`) — `doctor()` invokes `ldconfig -p`, which is not on minimal `PATH=/usr/bin:/bin`
- **Location:** `scripts/dev.sh:729-730`
- **Classification:** Real target risk (minor slowdown / relies on `find` fallback)
- **Repro (EXP 3E):** `ldconfig not on PATH`; binary lives at `/sbin/ldconfig` and `/usr/sbin/ldconfig`.
- **Fix:** Probe `command -v ldconfig || [ -x /sbin/ldconfig ]` explicitly before falling back to `find`.

### DX-B-14 (`P2`) — `--home` still writes `frontend/dist` inside repo root, creates unused `homebrew/`, and `clean` doesn't mention caches
- **Location:** `scripts/dev.sh:310,379-384,459-461,801-848`
- **Classification:** Real target risk (minor clutter / surprise)
- **Repro (warm run):** After `./scripts/dev.sh clean --yes --home "$DH"`, `frontend/dist` (`788 KB`) and `${XDG_CACHE_HOME}/blood` (`238 MB`) remained; `<home>/homebrew/` was always empty.
- **Fix:** Print retained cache path/size in `clean`, consider `--all` to remove `frontend/dist` and Blood cache, and stop creating unused `<home>/homebrew/`.

### DX-B-15 (`P2`) — `frontend/dist` ships `630 KB` of `.js.map` source maps (`81.4%` of bundle)
- **Location:** `frontend/dist`, `zerodeck:runtime:/opt/zerodeck/frontend`
- **Classification:** Polish (network/storage overhead for prebuilt Deck downloads)
- **Repro (EXP 5C):** JS total = `143,987 B` (`141 KiB`); `.js.map` total = `630,700 B` (`616 KiB`).
- **Fix:** Gate source maps behind a dev flag or exclude `*.map` from release runtime archives and `zerodeck:runtime`.

### DX-B-16 (`P2`) — `zerodeck-blood-dev:0.0.25` bundles unused `gh` (`41.7 MB`) and inherits `DEV_UID=0` when built as root
- **Location:** `tools/blood/Dockerfile:127-159`, `scripts/dev.sh:266`
- **Classification:** Polish (artifact of building as root for `dev:x:0:0`)
- **Repro:** `docker history` shows `41.7 MB` layer for `gh`; `/etc/passwd` in host image shows `dev:x:0:0::/home/dev:/bin/bash`.
- **Fix:** Refuse `DEV_UID=0` (or warn and fall back to `1000`) when building the unprivileged dev image, and split `gh` into a release-only stage if keeping the Blood image slim for contributors.

---

## (a) Implementation-Ready Spec Bullets

- **Preflight order & fallback home (`scripts/dev.sh`):** Validate `choose_runtime()`, port availability (for `run`), `python3 >= 3.10`, runtime shared libs (`libssl.so.3`, `libcrypto.so.3`, `libsodium.so.23`), and cache/lock writability *before* calling `prepare_home()`, `prepare_binaries()`, `prepare_frontend()`, or `prepare_demo_plugin()`. Default `HOME_DIR` to `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home` when `<repo>` is not writable.
- **Zero-root Deck bootstrap (`scripts/dev.sh`):** When neither host Blood `0.0.25` nor a reachable Docker daemon exists, offer/execute a SHA-256-verified user-space install under `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck` (preferring prebuilt release archives ~10 MB over compiling on Deck; fallback to user-space Blood `0.0.25` if requested). Never call `steamos-readonly disable` or `pacman -S`.
- **Lightweight frontend build (`scripts/dev.sh`, `Dockerfile`):** Replace `zerodeck-dev:local` (`4.03 GB`) with `node:26-bookworm-slim` (`351 MB`) or a dedicated `frontend-build` target, and mount a persistent pnpm store cache (`${XDG_CACHE_HOME:-$HOME/.cache}/pnpm`). Exclude `*.js.map` from release bundles/runtime image.
- **Dependency-free readiness probe (`scripts/dev.sh`):** Use `zerodeckd --healthcheck` + `python3` stdlib `urllib.request` fallback so `curl`/`wget` are optional; verify no `worker failed` lines in `daemon.log` before printing `"ZeroDeck is ready"`.
- **Actionable `doctor` (`scripts/dev.sh`):** Add checks for `libssl.so.3`, `libcrypto.so.3`, `flock`, HTTP probe tool, disk space, directory writability/ownership, `/sbin/ldconfig`, and `git` exit `128` (dubious ownership). Add `next:` hints for every `[FAIL]`/`[warn]`. Print a compact diagnostic hint whenever `run`/`setup` dies.
- **Python resolution & `dev.env` wiring (`apps/daemon/config.blood`, `scripts/dev.sh`):** Export `ZERODECK_PYTHON_BIN` (resolved from `PATH`) and `ZERODECK_READY_URL="http://127.0.0.1:${PORT}"` in `dev.env`; remove dead `ZERODECK_DEV_PORT` or consume it; update post-launch CLI banner to list only commands that work cleanly on a dev home.
- **Cache/lock hardening (`scripts/dev.sh`):** Check write/owner permissions on `CACHE_HOST` and lock parent before `exec {LOCK_FD}>...` and `blood pkg fetch`, producing clear `die()` guidance instead of raw bash `Permission denied` or `errno 13`.

## (b) Ideal Contributor Command Line

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev.sh
```

No flags, no root, no `steamos-readonly disable`:
- Checks port `1337` upfront (if Decky Loader is running, says so in <1 s and suggests `--port 1338` or auto-picks a free port with an interactive prompt).
- On a clean Steam Deck without Blood or Docker, downloads the verified ~10 MB user-space bundle into `~/.local/share/zerodeck` (or passes `--docker` to force container mode, `--source` to build from source with user-space Blood `0.0.25`).
- Starts `zerodeckd`, verifies `/healthz`, `/readyz`, `/frontend/index.js`, and plugin worker startup, and prints accurate next commands (`./scripts/dev.sh logs -f`, `./scripts/dev.sh doctor`).

## (c) What Is Impossible or Risky to Promise

- **One-command *managed* install (`systemd` units, Polkit `zerodeck-authorize`, root-owned `state/trust.json`, `active generation`) without root:** Impossible by design — the security model requires root ownership of trust state, recovery journal, and privileged plugin isolation. `./scripts/dev.sh` must stay honestly scoped as a **user-space local run**, not a managed install.
- **One-command *in-Steam QAM panel* on a fresh Deck without restarting Steam:** Impossible — Steam must be started with `~/.steam/steam/.cef-enable-remote-debugging` (`127.0.0.1:8080`) for CEF injection. HTTP-only operation works without Steam, and QAM must remain clearly labeled as requiring Steam restart.
- **Building from source on a stock 64 GB Steam Deck with zero prebuilt artifacts:** Risky and slow — native compilation requires Clang `>= 16`, `lld`, `glibc`/`OpenSSL`/`libsodium` dev headers (not present on immutable SteamOS without a large user-space sysroot ~700 MB+), and Docker builds require **~5.8 GB** of images/cache plus **~10 min** of CPU time. Prebuilt verified runtime artifacts (~10 MB) are far safer than promising fast on-Deck source builds.
- **Replacing Decky Loader automatically on port `1337`:** Unsafe and forbidden by project policy — ZeroDeck must never stop or modify Decky Loader automatically.
- **Zero-dependency `zerodeckctl` if `libsodium.so.23` is absent on the host:** Risky unless `libsodium.so.23` is bundled in user space with `$ORIGIN` RPATH or statically linked; `zerodeckctl` cannot run without it.

## Delivery status

Status after blocks A-D and INT-1 on `feat/dx-bootstrap`:

- DX-B-01: **fixed** - `bootstrap` installs checksum-verified user-space Blood; INT adds the
  checksum-verified user-space Node.js/pnpm path for native frontend builds. A prebuilt ZeroDeck
  release archive remains deferred.
- DX-B-02: **fixed** - Block D added the `frontend-build` target; INT wires it into
  `prepare_frontend` with a persistent pnpm store (measured ~456 MB displayed / 115 MB content,
  17 s cold build, 6 s first frontend build with an empty store) and removes the 4.03 GB
  `zerodeck-dev:local` frontend path.
- DX-B-03, DX-B-04, DX-B-05, DX-B-06, DX-B-07, DX-B-08: **fixed** by Block A (preflight order and
  XDG fallback home, grouped doctor with `fix:` lines, runtime shared-library checks,
  Python urllib readiness fallback, port preflight, worker-failure reporting).
- DX-B-09: **fixed** by Block B/INT (XDG defaults, dev-home logs, managed-only repair message,
  endpoint commands, next hints); INT adds `scripts/tests/dev-cli-contracts.sh` assertions.
- DX-B-10: **fixed** - `dev.env` drops the dead `ZERODECK_DEV_PORT` and exports
  `ZERODECK_READY_URL`; `ZERODECK_DEV_PORT` is honored by `zd url` and `zd reset-cef` (tested).
- DX-B-11: **fixed** - `dev.env` exports `ZERODECK_PYTHON_BIN` and the daemon resolves Python from
  `PATH` (Block B).
- DX-B-12, DX-B-13: **fixed** by Block A (cache/lock ownership checks, `/sbin/ldconfig` probing).
- DX-B-14: **fixed** by Block A (`--home` keeps frontend output under the dev home, removes unused
  `homebrew/`, `clean` reports the retained cache); a `--all` purge flag was not added.
- DX-B-15: **fixed** by Block D (`frontend-builder` strips `*.js.map`, CI checks the runtime image).
- DX-B-16: **fixed** by Block D (dev image refuses `DEV_UID/GID=0`; `gh` is release-stage only).

Shell verification recorded in `notes/dx-bootstrap-audit-scripts.md` (Integration status).
