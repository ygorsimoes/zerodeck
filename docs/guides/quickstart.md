# Contributor quickstart

> **Pre-release:** historical `v0.1.x` releases existed prior to the Blood rewrite, and no
> Blood-based ZeroDeck release archive has been published yet. Build or run from `main` using
> `./scripts/dev` below.

This guide gets you from a fresh clone on a Steam Deck (or desktop Linux) to a running local
`zerodeckd` daemon with its React panel, CLI, controller, demo plugin, and logs. For the full
contributor reference see [Development guide](development.md); for error fixes see
[Troubleshooting](troubleshooting.md).

## Steam Deck (Desktop Mode, Konsole)

> **Warning:** Do **not** disable SteamOS's immutable root (`steamos-readonly disable`) and do
> **not** install packages with `pacman -S`. System packages are wiped by SteamOS updates.

### What one command can and cannot do on stock SteamOS

Be realistic about what `./scripts/dev` can do on a freshly formatted Deck with no root access:

- **Works without root:** managing local dev state in `./.dev-home` (or XDG state if the checkout
  is not writable), detecting existing Blood/Docker runtimes, running diagnostics (`./scripts/dev
  doctor`), running HTTP/WS endpoints without Steam, and stopping cleanly with `Ctrl-C`.
- **Requires a compiler or Docker for source builds:** stock SteamOS ships neither Blood `0.0.30`
  nor Docker Engine, and compiling Blood from source requires Clang >= 16, `lld`, `libsodium-dev`,
  `libssl-dev`, and `git`. Installing only the Blood tarball in user space is not enough to link
  ZeroDeck.
- **Prebuilt bundle path:** if your Deck has neither a native compiler toolchain nor Docker, build
  on another Linux `x86_64` host (with Docker or native Blood `0.0.30`) and copy the runtime payload
  (`zerodeckd`, `zerodeckctl`, `zerodeck`, plus `hosts/python`, `frontend/dist`, and a plugin
  fixture) to `~/.local/share/zerodeck/`; see
  [Performance budgets](../architecture/performance-budget.md) for measured binary sizes.
  `./scripts/dev bootstrap` installs the pinned,
  SHA-256-verified Blood tarball under `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck` only after
  confirming the host compiler prerequisites (Clang >= 16, `lld`, `libssl-dev`, `libsodium-dev`).
  No prebuilt ZeroDeck release archive is published yet.
- **Not a managed install:** a local `./scripts/dev` run does not create systemd units, Polkit
  authorization wrappers, root-owned `state/trust.json`, or signed update channels.
- **QAM requires Steam CEF:** HTTP and WebSocket endpoints work without Steam running, but the
  in-Steam Quick Access Menu (QAM) panel requires Steam to be restarted with
  `~/.steam/steam/.cef-enable-remote-debugging` enabled.
- **`libsodium.so.23` caveat:** `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, and
  `zerodeck-signer` dynamically link `libsodium.so.23` (the pinned Debian bookworm ABI target).
  `zerodeckd` and `zerodeck` do not link it. Stock SteamOS may not ship `libsodium.so.23`; provide it
  via `LD_LIBRARY_PATH` or a user-space copy, or run inside the container image / a Distrobox.

### Stop Decky Loader or pick another port

Decky Loader and ZeroDeck both listen on `127.0.0.1:1337`. ZeroDeck never stops or edits Decky
Loader automatically. Either stop Decky Loader first or pass `--port 1338`.

### Clone and run

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev
```

Common flags and subcommands:

```bash
./scripts/dev --port 1338     # coexist with Decky Loader on port 1337
./scripts/dev bootstrap       # verify prerequisites and install pinned user-space Blood (and Node/pnpm with --native)
./scripts/dev doctor          # check runtime, libs, ports, CEF, cache, and git status
./scripts/dev --docker        # force pinned Docker containers (zero host compilers needed)
./scripts/dev --native        # use host/user-space toolchain only; never start Docker
./scripts/dev --no-frontend   # skip building frontend/dist (backend-only run)
./scripts/dev --build-only    # prepare binaries/frontend without launching or probing the port
./scripts/dev logs -f         # follow ./.dev-home/logs/daemon.log
./scripts/dev clean --yes     # stop the dev daemon and remove ./.dev-home
```

No root privileges are needed.

### Prerequisites (source builds)

- **Toolchain** (one of):
  - **Docker** Engine with Compose v2.20+ (ZeroDeck invokes `docker` directly; no Podman fallback;
    images are `linux/amd64` only), **or**
  - **Native Blood `0.0.30`** on `PATH` with `BLOOD_STD_STORE`, Clang >= 16, `lld`,
    `libsodium-dev`, `libssl-dev`, and `git` (see the copy-paste user-space Blood installer in
    [`tools/blood/README.md`](../../tools/blood/README.md#native-blood-linux-x86_64)).
- **`python3` >= 3.10** (runs the pure-stdlib Python worker host).
- **Frontend toolchain:** `pnpm@12.29.0` with Node >= 26. If absent:
  - In **native** mode (`--native` / `bootstrap --native --yes`), `./scripts/dev` downloads the
    SHA-256-verified Node.js tarball pinned in `tools/node-toolchain.env` (`26.15.1`) and installs
    `pnpm@12.29.0` under `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`.
  - In **Docker** mode, `./scripts/dev` uses the lightweight `zerodeck-frontend-build:local` image
    with a persistent pnpm store under `${XDG_CACHE_HOME:-$HOME/.cache}/pnpm`.
- **Native browser tests:** install Chromium once with
  `pnpm --dir frontend exec playwright install chromium` (the dev Docker image already includes it).
- **`curl` or `wget`** (for HTTP health/readiness checks) and **`git`**.
- **Optional:** `flock` (serializes concurrent Blood cache access) and `just` >= 1.59.0 (only
  needed for the full task runner, not for `./scripts/dev`).

### Disk and download footprint

| Path / Artifact | Location / verification | Notes |
|---|---|---|
| Blood toolchain tarball | `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck` | Version and digests come from `tools/blood/toolchain.env` (`just blood-pin`); SHA-256 verified |
| Node.js tarball (native frontend) | User space | Pinned in `tools/node-toolchain.env`; installed with `pnpm@12.29.0` |
| Blood package cache | `${XDG_CACHE_HOME:-$HOME/.cache}/blood` | Stored outside the checkout; grows after `blood pkg fetch` and `blood check` |
| pnpm store (Docker frontend) | `${XDG_CACHE_HOME:-$HOME/.cache}/pnpm` | Persistent cache shared across frontend builds |
| `zerodeck-frontend-build:local` | Docker image | Lightweight Node/pnpm image used by `./scripts/dev` for Docker frontend builds |
| `zerodeck-blood-dev:0.0.30` | Docker image | Blood-only `linux/amd64` image used by `./scripts/dev --docker` and `just check-blood` |
| `zerodeck-dev:local` | Docker image | Full dev image for `just setup` / `just check` |
| Prebuilt runtime binaries | `zerodeckd`, `zerodeckctl`, `zerodeck` | See [Performance budgets](../architecture/performance-budget.md) for measured sizes; also add `hosts/python` and built `frontend/dist` |

For measured binary sizes see [Performance budgets](../architecture/performance-budget.md); for
actual image and volume usage on your host use `docker image ls` and `docker system df`.

### What `./scripts/dev` does

1. Detects host Blood `0.0.30` or a reachable Docker daemon (and surfaces distinct diagnostics for
   missing CLI, stopped daemon, or socket permission denied).
2. Creates `./.dev-home/` (gitignored, or
   `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/workspaces/<id>/dev-home` when the checkout is
   read-only, where `<id>` is a short stable hash of the canonical checkout path) with `bin/`,
   `plugins/`, `data/`, `settings/`, `logs/`, and `update-root/`.
3. Builds `zerodeckd`, `zerodeck`, and `zerodeckctl` into `<home>/bin/`.
4. Builds `frontend/dist` (or `<home>/frontend-dist` when `--home` is set or the checkout is
   read-only) via host `pnpm@12.29.0`, user-space Node/pnpm (`--native`), or
   `zerodeck-frontend-build:local` (Docker); skip with `--no-frontend`.
5. Installs the `ci-echo` demo plugin into `<home>/plugins/ci-echo/` (skip with
   `--no-demo-plugin`).
6. Writes `<home>/dev.env` (exporting `ZERODECK_READY_URL`, `ZERODECK_PYTHON_BIN`, and paths) and
   the `<home>/bin/zd` wrapper.
7. Runs `zerodeckctl steam-preflight` (skip with `--no-cef-check`).
8. Launches `zerodeckd` on `127.0.0.1:<port>`, writes logs to `<home>/logs/daemon.log`, and waits
   for `/healthz`, `/readyz` (`python_host_ready` and `frontend_ready`), and `/frontend/index.js`.

On an interactive terminal, `./scripts/dev` also reports long stage timings, whether each binary
and the frontend were reused from cache or rebuilt, and a compact summary before
`ZeroDeck is ready`. These extra progress lines are TTY-only (off for pipes, CI, `NO_COLOR`,
`TERM=dumb`, and `--no-color`), so script and CI output keeps the plain byte-stable format:

```text
  zerodeckd cached
  zerodeck built
  zerodeckctl cached
==> Build: 12.4s
  frontend cached
==> Frontend: 0.0s
summary: 2 cached, 1 built · build 12.4s · frontend cached
dev: ZeroDeck is ready.
```

Bootstrap downloads and Docker image builds are timed too (`==> Download Blood 0.0.30: 4.2s`,
`==> Blood image build: 48.1s`), and silent downloads show a minimal spinner only when stdout is a
color-capable interactive TTY (disabled for non-TTY, CI, `NO_COLOR`, and `TERM=dumb`).

## Check your environment with `./scripts/dev doctor`

`./scripts/dev doctor` prints a grouped diagnostics report covering Runtime, Build tools, Runtime
libraries, Frontend, Ports, Steam/QAM, Dev home, and Network. Each check prints `[ok]`, `[warn]`,
`[fail]`, or `[info]`; non-passing checks include a `fix:` line with the exact command or action
to resolve it, and the command exits `1` whenever any `[fail]` check is reported. Each report ends
with a `Next step` block naming one concrete command (or an honest host requirement when the
needed tool is absent).

On a color terminal, headings and labels are highlighted and a failure report repeats the first
blocker and fix in a `Start here` block at the end. Run `./scripts/dev doctor --no-color` or set
`NO_COLOR=1` for plain output; pipes, non-TTY output, `CI`, and `TERM=dumb` disable color
automatically. The `[ok]`/`[warn]`/`[fail]`/`[info]` tokens, `fix:` lines, and `doctor:` summary
line stay plain and machine-parseable in every mode.

Sample output captured in a bare Debian container (uid `1000`, read-only checkout, no Blood or
Docker on `PATH`), with colors off:

```text
ZeroDeck developer diagnostics
Repository: /workspace
Dev home:   /tmp/zd-home/.local/state/zerodeck/workspaces/9f2c1a7b4e60/dev-home

Runtime
[warn] blood: Blood 0.0.30 not found on PATH
       fix: run ./scripts/dev bootstrap
[warn] docker: CLI not found on PATH
       fix: install Docker and start its daemon, or use a native toolchain
[fail] runtime: no Blood 0.0.30 on PATH; no Docker CLI on PATH
       fix: install Docker and start its daemon, or in a Distrobox install Clang >= 16, lld, libssl-dev, libsodium-dev and git and run ./scripts/dev bootstrap --native

Build tools
[fail] python3: not found on PATH (need >= 3.10 for the Python worker host)
       fix: put Python >= 3.10 first on PATH
...
[ok]   flock: present (/usr/bin/flock)

Runtime libraries
[fail] libssl.so.3: not found (zerodeckd and zerodeckctl link against it)
       fix: provide the OpenSSL 3 runtime in the loader path (SteamOS ships libssl3) or use a container that has it
...
[fail] libsodium.so.23: not found (zerodeckctl links against it)
       fix: provide libsodium.so.23 (Debian bookworm ABI) via LD_LIBRARY_PATH or a user-space copy, or run inside the container image / a Distrobox (stock SteamOS may not ship it)

Frontend
[warn] host toolchain: node and pnpm not found (need Node >= 26 and pnpm 12.29.0)
       fix: run ./scripts/dev bootstrap --native --yes to install pinned Node.js 26.15.1 and pnpm@12.29.0 in user space, pass --no-frontend, or use a Docker or Distrobox container

Ports
[ok]   port: 1337 is free on 127.0.0.1

Steam/QAM
[info] steam cef marker: absent (/tmp/zd-home/.steam/steam/.cef-enable-remote-debugging); optional, needed for QAM
[info] steam cef debugger: 127.0.0.1:8080 not reachable (QAM needs Steam running with remote debugging)

Dev home
[warn] workspace: /workspace is owned by uid 0 (you are uid 1000)
       fix: use a checkout owned by your user or pass --home DIR (frontend/dist is built under the dev home when --home is set)
...
[ok]   blood cache: /tmp/zd-home/.cache/blood writable (lock /tmp/zd-home/.cache/zerodeck-dev.lock)
[ok]   disk space: 15.9 GiB free at /tmp/zd-home/.local/state/zerodeck/workspaces/9f2c1a7b4e60/dev-home

Network
[fail] http client: curl, wget and python3 fallback unavailable
       fix: install curl or wget, or put python3 >= 3.10 on PATH

doctor: 4 ok · 10 warn · 6 fail

Next step
  this host needs Docker or a Distrobox container with Clang >= 16, lld, libssl-dev and libsodium-dev; install Docker or run inside Distrobox (see docs/guides/quickstart.md#prerequisites).
```

## Desktop Linux or macOS (Docker)

Prerequisites: [Docker](https://docs.docker.com/engine/) (Engine or Desktop with Compose v2.20+),
`git`, `curl` or `wget`, `python3` >= 3.10, and [`just`](https://just.systems) >= 1.59.0 for the
one-time image build (`./scripts/dev` itself only needs `docker` once the images exist).

On a Docker-only host, build the pinned `zerodeck-dev:local` and `zerodeck-blood-dev:0.0.30`
images once before the first run: `./scripts/dev` and `./scripts/dev bootstrap --docker` do not
build them and exit if `zerodeck-blood-dev:0.0.30` is missing.

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup          # required once on Docker-only hosts: builds the dev and Blood images and installs deps
./scripts/dev       # or: just dev (forwards args, e.g. just dev --port 1400)
```

Without `just`, run the two `docker build` commands from the `setup` recipe in the
[`justfile`](../../justfile) directly (`docker compose build dev` and
`docker build -t zerodeck-blood-dev:0.0.30 -f tools/blood/Dockerfile tools/blood`), then
`./scripts/dev`.

Use `./scripts/dev --docker` to force Docker when host Blood `0.0.30` is also installed, or
`./scripts/dev --native` to never start Docker. The Blood container images are `linux/amd64` only.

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

# 4. Daemon logs and environment diagnostics
./scripts/dev logs -f
./scripts/dev doctor

# 5. CLI wrapper (sources ./.dev-home/dev.env automatically)
./.dev-home/bin/zd status
./.dev-home/bin/zd url      # print loopback URL and health/ready/token endpoints
./.dev-home/bin/zd token    # fetch the live daemon's ephemeral X-Decky-Auth token
```

`./.dev-home/bin/zd doctor` is for managed installs and may exit `1` on a fresh dev home because no
managed generation or systemd unit is installed; use `./scripts/dev doctor` for local dev checks.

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

- **Stop:** press `Ctrl-C` in the terminal running `./scripts/dev`. It sends `SIGTERM` to
  `zerodeckd` and waits for graceful exit.
- **Remove local dev state:** run `./scripts/dev clean --yes` (omit `--yes` to be prompted). This
  stops any running `zerodeckd` recorded in `.dev-home/daemon.pid` and removes `./.dev-home/`.
- **Remove user-space toolchain/cache (if installed):**

  ```bash
  rm -rf ~/.local/share/zerodeck ~/.cache/zerodeck
  ```

- **Git status:** `.dev-home/` is gitignored and will not show up as untracked.

A source run is not installed system-wide, so there is nothing managed to uninstall.
[`deploy/update/uninstall.sh`](../../deploy/update/uninstall.sh) applies only to packaged
installations.

## Next steps

- [Development guide](development.md) — runtime matrix, `./scripts/dev` reference, `just` checks,
  policy tools, DTO regeneration, QAM probe, and local plugin testing.
- [Troubleshooting](troubleshooting.md) — symptom-to-fix table for missing runtimes, Docker
  permissions, port conflicts, missing `libsodium.so.23`, cache ownership, CEF states, and more.
- [Steam Deck guide](steamdeck.md) — managed installation, Gaming Mode, updates, and rollback.
