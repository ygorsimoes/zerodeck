# Contributor quickstart

**Clone. Run one command. Verify it works.**

> **Pre-release:** historical `v0.1.x` releases existed prior to the Blood rewrite, and no
> Blood-based ZeroDeck release archive has been published yet. Build and run from `main` using
> `./scripts/dev.sh` below.

This guide gets you from a fresh clone to a running local `zerodeckd` daemon with its built React
panel, CLI, controller, demo plugin, and logs. For full contributor workflows see
[Development guide](development.md); when something fails see [Troubleshooting](troubleshooting.md).

## Steam Deck (SteamOS)

> **Warning:** Do **not** disable SteamOS's immutable root (`steamos-readonly disable`) just to
> install packages with `pacman`. System packages are wiped by SteamOS updates.

### Prerequisites

- **Toolchain** (one of):
  - **Native Blood `0.0.24`** on `PATH` (with `BLOOD_STD_STORE`, Clang >= 16, `lld`,
    `libsodium-dev`, `libssl-dev`, and `git`), **or**
  - **Docker** Engine with Compose v2.20+ (`scripts/dev.sh` invokes `docker` directly and has no
    Podman fallback).
  - If you prefer not to install either on the Deck, build on a desktop Linux machine and see
    [Troubleshooting: SteamOS immutable root](troubleshooting.md#steamos-immutable-root-or-missing-toolchain).
- **`python3` >= 3.10** (runs the pure-stdlib Python worker host).
- **Frontend toolchain:** `pnpm@12.29.0` with Node >= 26, **or** Docker (when host `pnpm` is absent,
  `scripts/dev.sh` builds/uses `zerodeck-dev:local` automatically).
- **`libsodium.so.23` at runtime** (required by `zerodeckctl`, `zerodeck-install`,
  `zerodeck-release`, and `zerodeck-signer`; `zerodeckd` and `zerodeck` do not link it).
- **`curl` or `wget`** (for health and readiness checks) and **`git`**.
- **Optional:** `flock` (serializes concurrent Blood cache access).

### Stop Decky Loader or pick another port

Decky Loader and ZeroDeck both listen on `127.0.0.1:1337`. In Desktop Mode (Konsole), either stop
Decky Loader first or pass `--port 1338` to `./scripts/dev.sh`.

### Clone and run

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev.sh
```

Pass `--port 1338` if Decky Loader is still running:

```bash
./scripts/dev.sh --port 1338
```

No root privileges are needed. The legacy `./scripts/dev-run.sh` script is a thin compatibility shim
that forwards to `./scripts/dev.sh run`.

### What `./scripts/dev.sh` does

1. Detects host Blood `0.0.24` (or falls back to the pinned `zerodeck-blood-dev:0.0.24` Docker
   image).
2. Creates `./.dev-home/` (gitignored) with `bin/`, `plugins/`, `homebrew/`, `data/`, `settings/`,
   `logs/`, and `update-root/`.
3. Builds `zerodeckd`, `zerodeck`, and `zerodeckctl` into `./.dev-home/bin/`.
4. Builds `frontend/dist` (via host `pnpm@12.29.0` or `zerodeck-dev:local`; skip with
   `--no-frontend`).
5. Installs the `ci-echo` demo plugin into `./.dev-home/plugins/ci-echo/` (skip with
   `--no-demo-plugin`).
6. Writes `./.dev-home/dev.env` and the `./.dev-home/bin/zd` wrapper.
7. Runs `zerodeckctl steam-preflight` (skip with `--no-cef-check`).
8. Launches `zerodeckd` on `127.0.0.1:<port>`, writes logs to `./.dev-home/logs/daemon.log`, and waits
   for `/healthz`, `/readyz` (`python_host_ready` and `frontend_ready`), and `/frontend/index.js`.

## Desktop Linux or macOS (Docker)

Prerequisites: [Docker](https://docs.docker.com/engine/) (Engine or Desktop with Compose v2.20+),
`git`, `curl` or `wget`, and `python3` >= 3.10. Install [`just`](https://just.systems) >= 1.59.0
for the full task runner (optional for `./scripts/dev.sh`).

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup          # optional: prebuilds dev (~3.86 GB) and Blood (~1.54 GB) images + deps
./scripts/dev.sh    # or: just dev (forwards args, e.g. just dev --port 1400)
```

Use `./scripts/dev.sh --docker` to force Docker when host Blood `0.0.24` is also installed, or
`./scripts/dev.sh --native` to never start Docker. Note that the Blood container images are
`linux/amd64` only.

## Verify it is running

Open a second terminal in the repository root (replace `1337` if you passed `--port`):

```bash
# 1. Liveness
curl -fsS http://127.0.0.1:1337/healthz

# 2. Readiness (requires the ephemeral X-Decky-Auth token)
TOKEN="$(curl -fsS http://127.0.0.1:1337/auth/token)"
curl -fsS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/readyz
# Expect "python_host_ready":true and "frontend_ready":true

# 3. Frontend bundle
curl -fsS -o /dev/null -w '%{http_code}\n' http://127.0.0.1:1337/frontend/index.js
# Expect 200

# 4. CLI wrapper (sources ./.dev-home/dev.env automatically)
./.dev-home/bin/zd status
./.dev-home/bin/zd doctor

# 5. Daemon logs
./scripts/dev.sh logs -f
```

`./.dev-home/bin/zd doctor` may exit `1` on a fresh dev home because no managed generation or
systemd unit is installed; the output still shows the full diagnostics report.

### Steam CEF and QAM note

HTTP and WebSocket endpoints work without Steam running. For the in-Steam QAM/overlay panel, Steam
must be running with remote debugging enabled via `~/.steam/steam/.cef-enable-remote-debugging`:

```bash
./.dev-home/bin/zerodeckctl steam-preflight
# To opt in (creates only a marker tracked by steam-preflight), then restart Steam:
./.dev-home/bin/zerodeckctl steam-preflight --enable-marker
curl -fsS -H "X-Decky-Auth: ${TOKEN}" http://127.0.0.1:1337/cef/status
```

## Stop and clean up

- **Stop:** press `Ctrl-C` in the terminal running `./scripts/dev.sh`. It sends `SIGTERM` to
  `zerodeckd` and waits for graceful exit.
- **Remove local dev state:** run `./scripts/dev.sh clean` (pass `--yes` to skip the prompt). This
  stops any running `zerodeckd` recorded in `.dev-home/daemon.pid` and removes `./.dev-home/`.
- **Git status:** `.dev-home/` is gitignored and will not show up as untracked.

A source run is not installed system-wide, so there is nothing managed to uninstall.
[`deploy/update/uninstall.sh`](../../deploy/update/uninstall.sh) applies only to packaged
installations.

## Next steps

- [Development guide](development.md) — runtime matrix, `scripts/dev.sh` reference, `just` checks,
  policy tools, DTO regeneration, QAM probe, and local plugin testing.
- [Troubleshooting](troubleshooting.md) — symptom-to-fix table for port conflicts, missing
  `frontend/dist`, CEF states, Blood cache contention, SteamOS immutable root, and more.
- [Steam Deck guide](steamdeck.md) — managed installation, Gaming Mode, updates, and rollback.
