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
- **Requires a compiler or Docker for source builds:** stock SteamOS ships neither Blood `0.0.25`
  nor Docker Engine, and compiling Blood from source requires Clang >= 16, `lld`, `libsodium-dev`,
  `libssl-dev`, and `git`. Installing only the Blood tarball in user space is not enough to link
  ZeroDeck.
- **Prebuilt bundle path:** if your Deck has neither a native compiler toolchain nor Docker, build
  on another Linux `x86_64` host (with Docker or native Blood `0.0.25`) and copy the `~9.7 MB`
  runtime payload (`zerodeckd`, `zerodeck`, `zerodeckctl`, `hosts/python`, `frontend/dist`, and a
  plugin fixture) to `~/.local/share/zerodeck/`. Use `./scripts/dev bootstrap` when downloading
  checksum-verified user-space artifacts once bootstrap bundles are available.
- **Not a managed install:** a local `./scripts/dev` run does not create systemd units, Polkit
  authorization wrappers, root-owned `state/trust.json`, or signed update channels.
- **QAM requires Steam CEF:** HTTP and WebSocket endpoints work without Steam running, but the
  in-Steam Quick Access Menu (QAM) panel requires Steam to be restarted with
  `~/.steam/steam/.cef-enable-remote-debugging` enabled.
- **`libsodium.so.23` caveat:** `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, and
  `zerodeck-signer` dynamically link `libsodium.so.23` (the pinned Debian bookworm ABI target).
  `zerodeckd` and `zerodeck` do not link it. Rolling Arch-based SteamOS may ship a newer SONAME, so
  host execution of `zerodeckctl` outside a container still awaits physical Steam Deck verification.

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
./scripts/dev bootstrap       # inspect/fetch pinned user-space toolchain artifacts (SHA-256 verified)
./scripts/dev doctor          # check runtime, libs, ports, CEF, cache, and git status
./scripts/dev --docker        # force pinned Docker containers (zero host compilers needed)
./scripts/dev --native        # use host toolchain only; never start Docker
./scripts/dev --no-frontend   # skip building frontend/dist (backend-only run)
./scripts/dev logs -f         # follow ./.dev-home/logs/daemon.log
./scripts/dev clean --yes     # stop the dev daemon and remove ./.dev-home
```

No root privileges are needed.

### Prerequisites (source builds)

- **Toolchain** (one of):
  - **Docker** Engine with Compose v2.20+ (ZeroDeck invokes `docker` directly; no Podman fallback;
    images are `linux/amd64` only), **or**
  - **Native Blood `0.0.25`** on `PATH` with `BLOOD_STD_STORE`, Clang >= 16, `lld`,
    `libsodium-dev`, `libssl-dev`, and `git` (see the copy-paste user-space Blood installer in
    [`tools/blood/README.md`](../../tools/blood/README.md#native-blood-linux-x86_64)).
- **`python3` >= 3.10** (runs the pure-stdlib Python worker host).
- **Frontend toolchain:** `pnpm@12.29.0` with Node >= 26 (or Docker, which builds/uses the pinned
  container image when host `pnpm` is absent).
- **`curl` or `wget`** (for HTTP health/readiness checks) and **`git`**.
- **Optional:** `flock` (serializes concurrent Blood cache access) and `just` >= 1.59.0 (only
  needed for the full task runner, not for `./scripts/dev`).

### Disk and download footprint

| Path / Artifact | Approximate size | Notes |
|---|---|---|
| Blood `0.0.25` tarball | `~133.6 MiB` (`~257 MiB` extracted) | SHA-256 verified against `tools/blood/toolchain.env` |
| Blood package cache | `~35 MB` fresh / `~238 MB` built | Stored outside the checkout (`${XDG_CACHE_HOME:-$HOME/.cache}/blood`) |
| `zerodeck-blood-dev:0.0.25` | `~1.54 GB` displayed (`~414 MB` content) | Blood-only `linux/amd64` image |
| `zerodeck-dev:local` | `~4.03 GB` displayed (`~1.13 GB` content) | Full dev image (`~5.6 GB` combined before build cache and named volumes) |
| Prebuilt runtime payload | `~9.7 MB` | `zerodeckd` (`3.0 MiB`), `zerodeckctl` (`2.5 MiB`), `zerodeck` (`896 KiB`), Python host, `frontend/dist` |

### What `./scripts/dev` does

1. Detects host Blood `0.0.25` or a reachable Docker daemon (and surfaces distinct diagnostics for
   missing CLI, stopped daemon, or socket permission denied).
2. Creates `./.dev-home/` (gitignored) with `bin/`, `plugins/`, `data/`, `settings/`, `logs/`, and
   `update-root/`.
3. Builds `zerodeckd`, `zerodeck`, and `zerodeckctl` into `./.dev-home/bin/`.
4. Builds `frontend/dist` (via host `pnpm@12.29.0` or Docker; skip with `--no-frontend`).
5. Installs the `ci-echo` demo plugin into `./.dev-home/plugins/ci-echo/` (skip with
   `--no-demo-plugin`).
6. Writes `./.dev-home/dev.env` and the `./.dev-home/bin/zd` wrapper.
7. Runs `zerodeckctl steam-preflight` (skip with `--no-cef-check`).
8. Launches `zerodeckd` on `127.0.0.1:<port>`, writes logs to `./.dev-home/logs/daemon.log`, and waits
   for `/healthz`, `/readyz` (`python_host_ready` and `frontend_ready`), and `/frontend/index.js`.

## Check your environment with `./scripts/dev doctor`

`./scripts/dev doctor` prints a flutter-doctor-style diagnostics report covering the runtime,
prerequisites, shared libraries, port availability, Steam CEF state, dev home, and git status. Each
check prints a status marker (`[ok]`, `[warn]`, or `[fail]`, with matching icons), non-passing
checks include a `fix:` line with the exact command or action to resolve it, and the command exits
non-zero whenever any `[fail]` check is reported.

Expected format (final output wording may be updated once the bootstrap script lands):

```text
ZeroDeck dev doctor
  ✅ [ok]   runtime: Blood 0.0.25 on PATH
  ✅ [ok]   python3: Python 3.14.4 (>= 3.10)
  ⚠️ [warn] frontend toolchain: pnpm 12.29.0 (Node >= 26) not found
            fix: install pnpm@12.29.0 with Node >= 26, pass --no-frontend, or run with --docker
  ⚠️ [warn] libsodium.so.23: not found on loader path (needed by zerodeckctl)
            fix: run inside Docker (--docker) or install libsodium in your container/host runtime
  ❌ [fail] port 1337: already in use on 127.0.0.1
            fix: stop Decky Loader or another zerodeckd, or rerun with --port 1338
```

## Desktop Linux or macOS (Docker)

Prerequisites: [Docker](https://docs.docker.com/engine/) (Engine or Desktop with Compose v2.20+),
`git`, `curl` or `wget`, and `python3` >= 3.10. Install [`just`](https://just.systems) >= 1.59.0
for the full task runner (optional for `./scripts/dev`).

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just setup          # optional: prebuilds dev (~4.03 GB) and Blood (~1.54 GB) images + deps
./scripts/dev       # or: just dev (forwards args, e.g. just dev --port 1400)
```

Use `./scripts/dev --docker` to force Docker when host Blood `0.0.25` is also installed, or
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
