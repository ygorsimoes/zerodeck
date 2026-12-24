# Developer quickstart

**Clone. Run one command. See it on your Deck.**

## Prerequisites

- Linux on Steam Deck (SteamOS), Arch/Debian, or the pinned dev container.
- Either Docker (the script builds the pinned `tools/blood/Dockerfile` image) or Blood `0.0.22`
  on `PATH` for `--native`.
- `curl` or `wget` (for the `/healthz` check), `python3`, and `git` (Blood fetches its pinned
  packages from GitHub on the first run).

## Run it

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev-run.sh
```

The script detects the environment (SteamOS, another distro, or a container), uses host Blood
when present or the pinned Docker image otherwise, builds `daemon.main` and `zerodeck_cli.main`,
and starts `zerodeckd` in the foreground:

- URL: `http://127.0.0.1:1337` (`/healthz` is polled before the ready line)
- Dev home: `./.dev-home` (plugins, settings, data, logs, and `bin/zerodeckd`, `bin/zerodeck`)
- Flags: `--home DIR`, `--root DIR`, `--port N`, `--build-only`, `--check`, `--docker`, `--native`
- No root is needed; press `Ctrl-C` to stop the daemon.

If the port is busy or you want a disposable home:

```bash
./scripts/dev-run.sh --home /tmp/zd-dev --port 1338
```

## Tests and checks

```bash
./scripts/dev-run.sh --check   # blood check + blood test --engine native
```

`--check` uses the same toolchain selection as the run command and exits without starting the
daemon.

## Install on a Steam Deck

From Konsole in Desktop Mode, with Decky Loader stopped:

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/install.sh | bash
zerodeck doctor
```

Preview the signed plan without changing the host by adding `--dry-run` after `bash -s --`.
Uninstall with the published entry point (plugins, settings and data are preserved):

```bash
curl -fsSL https://github.com/ygorsimoes/zerodeck/releases/latest/download/uninstall.sh | bash
```

## Troubleshooting

- **No Docker and no Blood:** install Blood `0.0.22` or Docker with the daemon running, or pass
  `--docker` / `--native` explicitly. The first Docker run builds `zerodeck-blood-dev:0.0.22`.
- **No internet:** the first `blood` invocation fetches the lockfile packages from GitHub. Reuse
  the cache in `~/.cache/blood` (or `.dev-home/blood-cache`) from an online run.
- **Port 1337 already in use:** stop Decky Loader or another `zerodeckd`, or pass `--port 1338`.
- **CEF not found:** `dev-run.sh` only starts the daemon. QAM/CEF features need Steam running with
  remote debugging enabled; the daemon and its HTTP/WebSocket endpoints work without it.
