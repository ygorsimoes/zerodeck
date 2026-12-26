# ZeroDeck Blood Development Image

This directory defines the pinned Blood `0.0.22` development image (`zerodeck-blood-dev:0.0.22`)
used to typecheck, test (both VM and native engines), lint, and build ZeroDeck's Blood workspace.

## Base & Toolchain

- **Base image:** `ubuntu:24.04` (digest-pinned in `Dockerfile`)
  - **Clang 18** (`>= 16` required by Blood for native codegen) and **lld 18**
  - **glibc 2.39** (`>= 2.34`, lower than Debian trixie's 2.41 for broader Linux/SteamOS
    compatibility; emitted binaries are inspected with `ldd` and `objdump -T` / `readelf -V`
    to confirm their `GLIBC_` symbol floor)
  - **Python 3.12** (`>= 3.10` for Python host integration tests)
  - **`git`** (required by `blood pkg fetch`, `update`, and `lock` to verify `package.lock` entries)
- **Blood compiler:** `0.0.22` (`blood-0.0.22-linux-x86_64.tar.gz`, SHA-256 verified fail-closed
  before extraction)
  - Installed at `/opt/blood/bin/blood`
  - Standard store at `/opt/blood/std-store`
  - Exported both via `ENV` and `/etc/profile.d/blood.sh` so login shells (`sh -lc`, `bash -l`)
    keep `/opt/blood/bin` in `PATH` and `BLOOD_STD_STORE` set.
- **Default user:** unprivileged `dev` (UID/GID `1000:1000`), working directory `/workspace`.

## Build

```sh
docker build -t zerodeck-blood-dev:0.0.22 -f tools/blood/Dockerfile tools/blood
```

## Usage

Standard workspace check:

```sh
docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.22 sh -lc 'blood check'
```

Build a binary and run native tests:

```sh
docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.22 \
  sh -lc 'blood --version && blood check && blood build daemon.main -o /tmp/zd-daemon'

docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.22 \
  sh -lc 'blood test --engine native packages/runtime/ws_session'
```

### Privileged tests / root-owned checkouts

The image runs as `dev` (`1000:1000`) by default. Pass `--user 0:0` for privileged tests (or
when running inside a root-owned worktree where `dev` cannot create `.blood/`):

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.22 \
  sh -lc 'blood test --engine native'
```

If your host user has a different UID/GID than `1000:1000`, pass `--user "$(id -u):$(id -g)"`.

## Build Cache (`.blood/`)

Blood stores its incremental store and build cache in `.blood/` inside the mounted worktree
(`/workspace/.blood`). This directory is ignored by `.gitignore` and stays on the host between
`docker run --rm` invocations so repeated checks, tests, and builds reuse cached artifacts.

Fetched Blood packages (e.g. `pkg/http` from `package.lock`) live under `$HOME/.cache/blood`.
Run `blood pkg fetch` once inside the container or mount your host cache (e.g.
`-v "$HOME/.cache/blood:/home/dev/.cache/blood"`, or `/root/.cache/blood` with `--user 0:0`) so
`blood check` and `blood map` can verify `package.lock` offline.

## Re-pinning the Toolchain

When bumping `toolchain` in `workspace.blood`:

1. Update `BLOOD_VERSION` and `BLOOD_SHA256_AMD64` in `tools/blood/Dockerfile` and the tag
   examples in this README.
2. Rebuild `zerodeck-blood-dev:<version>` and verify `blood --version`.
3. Run `blood pkg update` (updating `blood pkg lock` once packages are declared), update the
   reviewed license/source metadata in `package-licenses.json`, and review the diff across the
   43/44 TS files and any changed `pkg/*` APIs (`pkg/http`, `pkg/tui`, `pkg/verify`), following the
   checkpoint policy in `docs/migration/zerodeck-blood-analysis.md`.
4. Re-verify `blood check`, `blood test --engine native`, `blood build`, `ldd`, and the
   `GLIBC_` symbol floor.
