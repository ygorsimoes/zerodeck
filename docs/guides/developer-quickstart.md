# Developer quickstart

**Clone. Run one command. See it on your Deck.**

## Prerequisites

- Linux on Steam Deck (SteamOS), Arch/Debian, or the pinned dev container.
- Either Docker (the script builds `tools/blood/Dockerfile` if needed) or Blood `0.0.22` on `PATH`
  for `--native`.
- `curl` or `wget` (for `/healthz`), `python3`, and `git` (Blood fetches pinned packages once).

## Run it

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev-run.sh
```

The script detects the environment (SteamOS, another distro, or a container), uses host Blood or
the pinned Docker image, builds `daemon.main` and `zerodeck_cli.main`, and runs `zerodeckd` in the
foreground on `http://127.0.0.1:1337` (`/healthz` is polled before the ready line):

- Dev home: `./.dev-home` (plugins, settings, data, logs, `bin/zerodeckd`, `bin/zerodeck`).
- Flags: `--home DIR`, `--root DIR`, `--port N`, `--build-only`, `--check`, `--docker`, `--native`.
- No root is needed; press `Ctrl-C` to stop the daemon.
- Port busy? `./scripts/dev-run.sh --home /tmp/zd-dev --port 1338`.

## Tests and checks

```bash
./scripts/dev-run.sh --check   # blood check + blood test --engine native
just check-blood               # full CI Blood gate (check, graph, license, version, tests, DTO parity, 7 builds)
```

`--check` uses the same toolchain selection and exits without starting the daemon.

## Install on a Steam Deck

> [!WARNING]
> Online `install.sh` channel flags (`--channel`/`--version`/`--pr`/`--beta`/`--full`) are
> explicitly rejected in this Blood build. Automated release publishing, channels, previews and
> qualification are active. Use local verified archives or `./scripts/dev-run.sh` today.

From Konsole in Desktop Mode, with Decky Loader stopped, pass a verified local archive pair:

```bash
./deploy/update/install.sh \
  --package ./zerodeck-manual.tar.gz --sha256 <manual-sha256> \
  --generation ./zerodeck-managed.tar.gz --generation-sha256 <managed-sha256>
zerodeck doctor
```

Preview the local install plan without changing the host by adding `--check`:

```bash
./deploy/update/install.sh --check \
  --package ./zerodeck-manual.tar.gz --sha256 <manual-sha256> \
  --generation ./zerodeck-managed.tar.gz --generation-sha256 <managed-sha256>
```

`./deploy/update/install.sh --help` shows the options from a checkout; release packaging fills in
the tag, helper digest and signing keys. Uninstall with `uninstall.sh` or
`zerodeck uninstall` (plugins, settings and data are preserved).

## Troubleshooting

- **No Docker and no Blood:** install Blood `0.0.22` or Docker, or pass `--docker` / `--native`.
  The first Docker run builds `zerodeck-blood-dev:0.0.22`.
- **No internet:** the first run fetches lockfile packages from GitHub; reuse `~/.cache/blood` or
  `.dev-home/blood-cache` from an online run.
- **Port 1337 already in use:** stop Decky Loader or another `zerodeckd`, or pass `--port 1338`.
- **CEF not found:** `dev-run.sh` only starts the daemon; QAM/CEF features need Steam running with
  remote debugging enabled. HTTP/WebSocket endpoints work without it.
- **More details:** see [`docs/migration/final-report.md`](../migration/final-report.md) and
  [`tools/blood/README.md`](../../tools/blood/README.md).
