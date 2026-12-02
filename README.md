<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-light.svg" />
  <img alt="ZeroDeck — Native. Fast. Built in Rust. The next-generation plugin loader for Steam Deck." src="docs/assets/banner-dark.svg" width="100%" />
</picture>

<br />
<br />

**ZeroDeck is a native, Rust-powered plugin loader for the Steam Deck,<br />built to run the Decky plugins you already use, on a lighter and safer core.**

[![CI](https://img.shields.io/github/actions/workflow/status/ygorsimoes/zerodeck/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/ygorsimoes/zerodeck/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/rust-1.100-FF5A1F?style=flat-square&logo=rust&logoColor=white)](rust-toolchain.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-111111?style=flat-square)](LICENSE)
[![Status: pre-alpha](https://img.shields.io/badge/status-pre--alpha-8A867E?style=flat-square)](#roadmap)

[Why](#why-zerodeck) · [Performance](#performance) · [Quick start](#quick-start) · [Steam Deck](#on-steam-deck) · [How it works](#how-it-works) · [Roadmap](#roadmap) · [Contributing](#contributing) · [FAQ](#faq)

</div>

> [!IMPORTANT]
> **ZeroDeck is pre-alpha.** The daemon runs on Linux and macOS, injects its frontend into Steam's
> CEF and loads Decky plugin backends and bundles. The Quick Access Menu is an in-page panel; the
> native Steam tab adapter is still ahead. Until the integration has broader field use, keep Decky
> Loader on your Deck.

## Why ZeroDeck

[Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) built the Steam Deck plugin
ecosystem, and every plugin author and user owes it a lot. ZeroDeck is the next step: the same
plugin contracts, rebuilt from scratch as a native daemon.

- **Native.** A single Rust binary on `tokio` and `axum`. No bundled interpreter in the core.
- **Fast.** Ready to serve in milliseconds, idling at a few megabytes of RAM. [See the numbers](#performance).
- **Compatible.** Targets the contracts plugins already use (`plugin.json`, `package.json`,
  `@decky/api`, `@decky/ui`, `main.py` and the `decky` module), so existing plugins run unmodified.
- **Hardened by default.** Path jails, atomic writes, verified downloads and per-plugin isolation
  are part of the design, not add-ons.
- **MIT, clean-room.** Written only from public protocols and plugin contracts. No Decky Loader code
  is copied, and [`cargo-deny`](deny.toml) blocks copyleft dependencies in CI.

| Capability | Status |
|---|:---:|
| HTTP + WebSocket server using Decky's message format, with an ephemeral auth token | ✅ |
| CORS locked to Steam's UI origin (`https://steamloopback.host`) | ✅ |
| Plugin discovery from `plugin.json` / `package.json` (legacy and ES module plugins) | ✅ |
| `SafePath` jail: served files opened by descriptor (`openat` + `O_NOFOLLOW`), symlinks rejected | ✅ |
| Atomic settings writes (temp file + `fsync` + rename): no corrupted JSON on power loss | ✅ |
| Zip-Slip-safe extraction and fail-closed SHA-256 verification for downloads | ✅ |
| Durable plugin install journal: unconfirmed updates roll back; ambiguous stores stop startup | ✅ |
| Python worker with `decky` / `decky_plugin`, `settings`, and `helpers` compatibility | ✅ |
| Compiled native backends (`plugin.json` `backend`) over a private `DECKY_PLUGIN_SOCKET` | ✅ |
| Supervised plugin processes with restart, backoff, and crash-loop guard | ✅ |
| Private plugin IPC over inherited `socketpair()` FDs (no `/tmp` sockets) | ✅ |
| Plugins drop to the `deck` user unless they declare `"root"` | ✅ |
| Plugin static, asset and data routes served by descriptor from behind the path jail | ✅ |
| SSRF-guarded `/fetch` CORS proxy, `FilePicker`, and staged ZIP/`remote_binary` installer | ✅ |
| WebSocket `FULL_SYNC` at-most-once replay negotiation and `"debug"` plugin hot-reload | ✅ |
| Bounded RPC calls: end-to-end deadlines plus per-connection, global and per-plugin budgets | ✅ |
| Plugin frontend bundle runtime (ESM/legacy) with a clean-room `@decky/ui` subset and page QAM host | ✅ |
| Steam client detection: Webpack bootstraps; native ESM is reported unsupported | ✅ |
| Panel with separate Plugins and ZeroDeck areas, plugin management and diagnostics | ✅ |
| Read-only update visibility: last signed check, channel and validity (`zerodeck/update_status`) | ✅ |
| Per-plugin worker RSS and CPU samples in the panel (Linux) | ✅ |
| CEF supervisor: Steam globals bootstrap, bounded recovery, safe mode and heartbeats | ✅ |
| Injection as a native tab inside Steam's internal Quick Access Menu tree | 🚧 |

✅ shipped and tested · 🚧 in progress (see [Roadmap](#roadmap))

Steam's native ES module client is detected and reported as unsupported: the loader only bootstraps
through Steam's Webpack chunks or preinstalled React globals, and does not yet ship an ES module
bridge.

## Performance

| Metric | `zerodeckd` |
|---|---|
| Release binary | **9.5 MiB** |
| Time from launch to first `/healthz` reply | **62 ms p95** |
| Memory at idle (RSS) | **9.4 MiB** |

Measured with `ZERODECK_NATIVE=1 just perf` on macOS arm64 (release build, empty plugin directory;
the script reports p95 over 20 runs). `just perf-workload` measures a controlled fixture with a
Python worker and CEF activity. Numbers from a physical Steam Deck are optional and may be recorded
in a pull request or release note. The engineering budgets and method are in
[`docs/architecture/performance-budget.md`](docs/architecture/performance-budget.md).

Reproduce it yourself with a native release build (outside Docker, so no VM or container overhead
is measured):

```bash
ZERODECK_NATIVE=1 just perf
```

## 🧭 The panel

The Quick Access Menu overlay has two areas:

- 🧩 **Plugins** lists every plugin with its state. Selecting one opens its panel; enable/disable,
  reload and ordering live under **Gerenciar**, so opening a plugin and managing it are separate
  actions.
- 🩺 **ZeroDeck** works even with no plugins installed. **Atualizações** shows the running version
  and the result of the last signed check (`zerodeckctl update --check-only`); **Diagnóstico** shows
  the daemon identity, Steam integration, safe mode, Python-host readiness and plugin failures.

The panel is read-only with respect to updates. It never fetches a channel, downloads, installs,
restarts or changes the channel; installing and rolling back stay explicit `zerodeckctl` commands.
A missing, unreadable or expired check is shown as such, never as "up to date".

## Quick start

ZeroDeck runs on any Linux or macOS machine today. Pick whichever path suits you.

### With Docker

The fastest way to try it. Runs the hardened container (read-only filesystem, all capabilities
dropped, unprivileged user).

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
docker compose up -d --build            # or: just up
curl http://127.0.0.1:1337/healthz      # {"status":"ok"}
```

- **Network exposure:** the container binds `0.0.0.0` internally (`ZERODECK_ALLOW_NON_LOOPBACK=1`), so always publish the port on loopback only (`-p 127.0.0.1:1337:1337`, as `compose.yaml` does); publishing it on all interfaces would expose the auth token to your network.
- **Update:** `git pull && docker compose up -d --build`
- **Stop:** `docker compose down` (or `just down`)
- **Logs:** `docker compose logs -f zerodeckd` (or `just logs`)

Plugins go in `.dev-homebrew/plugins/` next to the repository. To use another host port, set
`ZERODECK_PORT` (for example `ZERODECK_PORT=1338 just up`).

### From source

With Docker and [`just`](https://just.systems) installed, `just dev` builds and runs `zerodeckd`
from your checkout inside the pinned dev container, the same toolchain CI uses. Nothing else
needs to be installed.

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
just dev                                # listens on 127.0.0.1:1337, home in ./.dev-homebrew
```

Prefer your own toolchain? You need Rust (the toolchain in
[`rust-toolchain.toml`](rust-toolchain.toml) installs itself through `rustup`):

```bash
cargo run --release --bin zerodeckd     # listens on 127.0.0.1:1337
```

- **Update:** `git pull`, then `just dev` again (or `cargo build --release`)

### See it discover a plugin

`just dev`, `just up` and `docker compose up` all use `.dev-homebrew/` in the repository as the
daemon's home, so drop a plugin there and start the daemon:

```bash
mkdir -p .dev-homebrew/plugins/hello
echo '{"name": "Hello", "author": "you"}' > .dev-homebrew/plugins/hello/plugin.json
just dev
```

On your own toolchain, point `UNPRIVILEGED_PATH` at it instead:
`UNPRIVILEGED_PATH=.dev-homebrew cargo run --release --bin zerodeckd`.

In another terminal:

```bash
TOKEN=$(curl -s http://127.0.0.1:1337/auth/token)
curl -s -X POST -H "X-Decky-Auth: $TOKEN" http://127.0.0.1:1337/methods/get_plugins
# {"result":["Hello"],"success":true}
```

### From a release

Starting with the first release, every
[GitHub release](https://github.com/ygorsimoes/zerodeck/releases) ships a manual `linux-x86_64`
tarball (daemon and controller binaries, Python worker, frontend bundle, systemd units and
documentation) and a root-level `.managed.tar.gz` generation archive for signed-channel updates,
both with `SHA256SUMS.txt`, plus a container image at `ghcr.io/ygorsimoes/zerodeck`. Both archives
carry signed build-provenance attestations, and the image also ships an SBOM. Verify them with the
GitHub CLI:

```bash
gh attestation verify zerodeck-v*-linux-x86_64.tar.gz --repo ygorsimoes/zerodeck
gh attestation verify zerodeck-v*-linux-x86_64.managed.tar.gz --repo ygorsimoes/zerodeck
```

A managed first install or conversion is deliberately explicit: `bootstrap.sh` requires the archive
SHA-256 digests from the release, refuses a running Decky or an unreviewed existing ZeroDeck install,
and starts nothing without `--start`. After that, updates follow the signed `stable` channel on
their own. See [`deploy/update/RELEASE.md`](deploy/update/RELEASE.md) for the exact commands,
conflict behavior, conversion backup and recovery, and how channels are signed.

<details>
<summary><strong>Configuration</strong></summary>
<br />

| Flag | Environment variable | Default | Description |
|---|---|---|---|
| `--host` | `SERVER_HOST` | `127.0.0.1` | Address to bind the HTTP/WebSocket server to |
| `--allow-non-loopback` | `ZERODECK_ALLOW_NON_LOOPBACK` | off | Allow binding to a non-loopback address (exposes the auth token to that network) |
| `--allow-unsafe-root-plugins` | `ZERODECK_ALLOW_UNSAFE_ROOT_PLUGINS` | off | Start `"root"` plugins whose files a non-root user can modify (development only; set it in a systemd drop-in, which only root can) |
| `--safe-mode` | `ZERODECK_SAFE_MODE` | off | Recovery mode: discover plugins but do not execute their backends or load their frontends |
| `--port` | `SERVER_PORT` | `1337` | Port to listen on |
| `--check-config` | | | Validate paths, settings and plugin manifests, then exit |
| `--healthcheck` | | | Probe `/healthz` on a running daemon and exit `0` or `1` |
| | `UNPRIVILEGED_PATH` (or `DECKY_HOME`) | `<user home>/homebrew` | Root for `settings/`, `data/` and `logs/` |
| | `DECKY_USER_HOME` | `$HOME` | User home used for the default paths |
| | `PRIVILEGED_PATH` | `UNPRIVILEGED_PATH` | Root for `plugins/` and `services/` |
| | `ZERODECK_FRONTEND_DIR` | auto-detected | Directory containing the `@zerodeck/frontend` bundle |
| | `PYTHONPATH` | auto-detected | Override search path containing `zerodeck_py_host` |
| | `ZERODECK_DISABLE_CEF` | off | Keep the Steam CEF supervisor disabled (`1` disables it) |
| | `ZERODECK_UPDATE_ROOT` | `/home/.zerodeck` | Update root the daemon reads the last signed check from (read-only) |
| | `RUST_LOG` | `info` | Log filter, e.g. `zerodeck_server=debug` |
| | `ZERODECK_RPC_TIMEOUT_SECS` | `60` | Maximum time a plugin call may take before the daemon answers `CallTimeoutError`; the worker keeps running |

Without `ZERODECK_FRONTEND_DIR` / `PYTHONPATH`, the frontend and `zerodeck_py_host` are searched
in `/opt/zerodeck/{frontend,python}` and next to the binary (`<exe>/../{frontend,python}`). Debug builds also try the working directory
and the source tree; release builds never do, because those can be writable by a non-root user. If
`zerodeck_py_host` cannot be imported, the daemon still starts and serves the UI, logs one error,
and every backend plugin shows as `Failed` with the reason in `failure_reason`.
If you override `PYTHONPATH`, use the worker host from the same ZeroDeck release as the daemon.

Plugins flagged `"root"` keep root privileges. The authenticated UI can enable, disable and reload
them, but it cannot install, replace or remove privileged code: `loader/install_plugin` and
`loader/uninstall_plugin` answer `PluginAdministrationRequiredError` when either the stored or the
incoming plugin declares `"root"`. An administrator adopts such a plugin offline with a verified
local archive:

```bash
sudo zerodeckctl adopt-plugin \
  --plugin-root /var/lib/zerodeck/plugins-root \
  --archive /tmp/plugin.zip --sha256 <digest> \
  --directory plugin-dir --expected-name "Plugin Name"
```

The command requires root, quiesces the managed service, takes the maintenance lock, rejects
symlinks/path escapes/oversized archives, verifies the digest and manifest name, and publishes the
tree atomically to `<plugin-root>/plugins/<directory>`. It then runs the same archive pipeline as a
normal install, so a single wrapper folder is unwrapped and `plugin.json`/`package.json` are
validated; an archive that declares `remote_binary` assets is refused rather than half-installed.
`--plugin-root` is the `PRIVILEGED_PATH` store (the directory that contains `plugins/`); create it
root-owned first. An interrupted replacement is reconciled on the next run (a retained backup is
restored and staging leftovers are discarded). `PRIVILEGED_PATH` is also where the daemon discovers
every unprivileged plugin, so move the existing plugin directories there too (stage each one from
its verified package, and keep your own copy of the previous package for rollback):

```ini
[Service]
Environment=PRIVILEGED_PATH=/var/lib/zerodeck/plugins-root
```

On every launch, including automatic restarts, a root daemon requires the plugin tree and its
ancestors to be root-owned, without symlinks or group- or world-write permissions. On a stock Steam
Deck, the default `~/homebrew/plugins` location does not meet this policy, so configure
`PRIVILEGED_PATH` in a root-controlled location and keep `UNPRIVILEGED_PATH` pointed at the existing
settings, data and logs. A refused plugin shows as `Failed` with the offending path in
`failure_reason`. For local development you can skip the check with `--allow-unsafe-root-plugins` /
`ZERODECK_ALLOW_UNSAFE_ROOT_PLUGINS=1`, set in the daemon's own command line or a systemd drop-in.
It is deliberately not a `loader.json` setting: `settings/` belongs to the unprivileged user, who
must not be able to grant themselves root.

</details>

## On Steam Deck

> [!NOTE]
> **Implemented and covered by automated release gates.** The managed installer and updater are
> covered by unit, fault-injection, packaging and updater tests, including a KVM VM in CI. Stable
> follows a VM qualification attestation for the exact managed digest; nothing waits on a physical
> device. Validating on a real Deck is optional, and any observations belong in the pull request or
> release notes.

- 📦 **Install:** a verified `bootstrap.sh` installs `zerodeckd` as a managed systemd service that uses
  your existing `~/homebrew/plugins`.
- 🔄 **Update:** merging the Release Please PR publishes an immutable release. CI signs Stable only
  after a VM qualification pass for the exact managed archive. On the Deck, `zerodeckctl update`
  verifies the signed channel and stages the
  release; `zerodeckctl upgrade` activates it explicitly, with offline rollback to the retained
  generation. Nothing is signed or promoted by hand.
- 🛟 **Recovery:** an interrupted activation restores the previous generation or leaves a recoverable
  stopped state; `zerodeckctl recover` reconciles a request left by an interrupted helper.
  `zerodeckctl doctor` prints a read-only diagnosis, and starting `zerodeckd` with `--safe-mode`
  brings the loader up without executing third-party plugins.

Want it sooner? [Help build it](#contributing).

## How it works

```mermaid
flowchart LR
    Steam["Steam UI (CEF)"] <-->|"HTTP + WebSocket"| Daemon["zerodeckd (Rust)"]
    Daemon <-->|"JSON lines over socketpair"| Host["Python worker"]
    Host --> Plugin["Decky plugin (main.py)"]
    Daemon --> FS[("~/homebrew")]
```

`zerodeckd` talks to Steam's UI over the same HTTP and WebSocket protocol Decky plugins expect,
and runs each plugin's Python backend in its own worker process. The full protocol (WebSocket
frames, IPC messages, manifests and environment variables) is documented in
[`docs/architecture/wire-protocol.md`](docs/architecture/wire-protocol.md).

<details>
<summary><strong>Repository layout</strong></summary>
<br />

| Path | What it does |
|---|---|
| [`crates/zerodeckd`](crates/zerodeckd) | The daemon binary: CLI, logging, debug watcher, graceful shutdown |
| [`crates/zerodeck-server`](crates/zerodeck-server) | HTTP/WebSocket server, auth token, CORS, `/fetch` proxy, static/plugin routes, `FULL_SYNC` cache |
| [`crates/zerodeck-core`](crates/zerodeck-core) | Settings, plugin lifecycle, installer, `FilePicker`, outbound HTTP policy, debug hot-reload |
| [`crates/zerodeck-plugin-host`](crates/zerodeck-plugin-host) | Plugin runtime trait and Python worker launcher |
| [`crates/zerodeck-cef`](crates/zerodeck-cef) | Chrome DevTools Protocol client for Steam's UI |
| [`crates/zerodeck-platform`](crates/zerodeck-platform) | Paths, `SafePath` jail, atomic writes, process identity |
| [`crates/zerodeck-protocol`](crates/zerodeck-protocol) | Wire and IPC message types, manifest schemas |
| [`hosts/python`](hosts/python) | `zerodeck-py-host`, the stdlib-only Python plugin worker |
| [`frontend`](frontend) | `@zerodeck/frontend`, the TypeScript bundle injected into Steam |
| [`deploy/systemd`](deploy/systemd) | `zerodeck.service` unit template |
| [`fuzz`](fuzz) | cargo-fuzz targets for the untrusted-input parsers (separate workspace) |
| [`Dockerfile`](Dockerfile) · [`compose.yaml`](compose.yaml) | Pinned dev/CI toolchain image, fuzz image, and the hardened runtime image |
| [`justfile`](justfile) | Every development, CI and release task (`just --list`) |
| [`.devcontainer`](.devcontainer) | Dev Containers / Codespaces setup on top of the `dev` image |
| [`docs`](docs) | Wire protocol, threat model, compatibility matrix, ADRs, and design records |

</details>

## Roadmap

- [x] **Phase 1 · Foundation:** workspace, wire protocol types, path jail, atomic settings,
  safe archive extraction, plugin discovery, HTTP/WebSocket server, CI and releases
- [x] **Phase 2 · Plugin host:** privilege drop, `socketpair()` IPC, process supervisor,
  `zerodeck-py-host` parity (`settings`, `helpers`, v0/v1), and async `/ws` RPC wiring
- [x] **Phase 3 · Full server:** `FULL_SYNC`, `/fetch` proxy, plugin static and data routes, file
  picker, staged ZIP/`remote_binary` installer, and debug hot-reload
- [x] **Phase 4 · Steam integration:** CEF injection, crash recovery, in-page Quick Access Menu
  panel, and managed install/update; the native Steam QAM tab adapter is the remaining milestone
- [x] **Phase 5 · Panel and operations:** separate Plugins and ZeroDeck areas, plugin management,
  diagnostics, per-plugin resource samples and read-only update visibility
- [ ] **Next:** the native Steam QAM tab adapter and the plugin store

## Contributing

ZeroDeck is early, which means the architecture is still open to good ideas and most of the
interesting work is still ahead. Rust, Python and TypeScript are all welcome.

1. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) for setup, commit conventions and the clean-room rules.
2. Pick something from
   [`good first issue`](https://github.com/ygorsimoes/zerodeck/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22)
   or a 🚧 row in the table above.
3. Make sure everything passes before opening a pull request. With Docker and `just` installed,
   this runs the checks inside the same pinned container CI uses:

```bash
just setup   # once: builds the dev image and installs frontend dependencies
just check   # formatting, lints, rustdoc, tests and licenses
just ci      # optional: everything CI runs (adds the Python matrix, infra lint, smoke test,
             # root-only `just test-privileged`)
just coverage  # optional: Rust coverage report in ./coverage/html
```

Found a vulnerability? Report it privately as described in [`SECURITY.md`](SECURITY.md). Everyone
taking part is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md). AI coding agents
should also read [`AGENTS.md`](AGENTS.md).

## FAQ

<details>
<summary><strong>Will my Decky plugins work?</strong></summary>
<br />

ZeroDeck already discovers plugins, runs their Python backends, loads their frontend bundles and
serves them inside Steam through the injected panel.

</details>

<details>
<summary><strong>Can I update ZeroDeck from the panel?</strong></summary>
<br />

The panel shows the running version and the result of the last signed check. Installing, changing
channels and rolling back stay in `zerodeckctl`, because the token plugins use for RPC does not
authorize privileged operations. `bootstrap.sh` prepares the daily check timer but does not enable
it, so the panel never promises an automatic check that is off.

</details>

<details>
<summary><strong>Can I run ZeroDeck alongside Decky Loader?</strong></summary>
<br />

Not on the same port: both listen on `127.0.0.1:1337`. For testing, run ZeroDeck on a desktop or
pass `--port` to pick another one.

</details>

<details>
<summary><strong>Why rewrite it instead of contributing to Decky Loader?</strong></summary>
<br />

Moving the core to a native language, changing the process model and relicensing under MIT are
foundational changes, not patches. ZeroDeck keeps the plugin contracts so the ecosystem Decky
built carries over.

</details>

<details>
<summary><strong>Is ZeroDeck affiliated with Valve or Decky Loader?</strong></summary>
<br />

No. ZeroDeck is an independent project.

</details>

## License

ZeroDeck is released under the [MIT License](LICENSE).

Thanks to the [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) team and every
plugin author: you built the ecosystem ZeroDeck is here to carry forward.
