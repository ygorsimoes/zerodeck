# ZeroDeck Blood Development Image

This directory defines the pinned Blood `0.0.24` development image (`zerodeck-blood-dev:0.0.24`)
used to typecheck, test (both VM and native engines), lint, and build ZeroDeck's Blood workspace.

## Base & Toolchain

- **Base image:** `ubuntu:26.04` (digest-pinned in `Dockerfile`, kept in sync with the root
  `Dockerfile`'s `blood` stage by `just lint-infra`)
  - **Clang 21.1.8** (`>= 16` required by Blood for native codegen) and **lld 21.1.8**
  - **glibc 2.43** and **OpenSSL 3.5.5** at build time; emitted release binaries are gated by
    `tools/check-symbol-floor.sh` (`readelf -V`) against the `debian:bookworm-slim` runtime floor
    (`GLIBC <= 2.36` with `DT_RELR`, `OPENSSL <= 3.0.9`, no `GLIBCXX`)
  - **Python 3.14** (`>= 3.10` for Python host integration tests)
  - **`git`** (required by `blood pkg fetch`, `update`, and `lock` to verify `package.lock` entries)
- **Blood compiler:** `0.0.24` (`blood-0.0.24-linux-x86_64.tar.gz`, SHA-256 verified fail-closed
  before extraction)
  - Installed at `/opt/blood/bin/blood`
  - Standard store at `/opt/blood/std-store`
  - Exported both via `ENV` and `/etc/profile.d/blood.sh` so login shells (`sh -lc`, `bash -l`)
    keep `/opt/blood/bin` in `PATH` and `BLOOD_STD_STORE` set.
- **Default user:** unprivileged `dev` (UID/GID `1000:1000`), working directory `/workspace`.

## Build

```sh
docker build -t zerodeck-blood-dev:0.0.24 -f tools/blood/Dockerfile tools/blood
```

## Usage

Standard workspace check:

```sh
docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood check'
```

Build a binary and run native tests:

```sh
docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood --version && blood check && blood build daemon.main -o /tmp/zd-daemon'

docker run --rm -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood test --engine native packages/runtime/ws_session'
```

### Privileged tests / root-owned checkouts

The image runs as `dev` (`1000:1000`) by default. Pass `--user 0:0` for privileged tests (or
when running inside a root-owned worktree where `dev` cannot create `.blood/`):

```sh
docker run --rm --user 0:0 -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood test --engine native'
```

If your host user has a different UID/GID than `1000:1000`, pass `--user "$(id -u):$(id -g)"`.

## Build Cache (`$HOME/.cache/blood`)

Blood `0.0.24` stores its workspace cache under `$BLOOD_CACHE_DIR` (default `$HOME/.cache/blood`),
in `v1/ws/<key>/f37/`, and fetched packages with their provenance receipts in `v1/pkgs/` (the old
in-checkout `.blood/` cache was removed in `0.0.23`; `just` still uses `.blood/bin/` for built
scratch binaries). Mount the cache volume — for example
`-v "$HOME/.cache/blood:/root/.cache/blood"` with `--user 0:0`, or
`-v "$HOME/.cache/blood:/home/dev/.cache/blood"` as the default `dev` user — so repeated checks,
tests, builds and offline `blood check`/`blood map` reuse cached artifacts.

Run `blood pkg fetch` once inside the container (online) to populate `v1/pkgs/` for the locked
packages; afterwards `BLOOD_OFFLINE=1 blood pkg fetch`, `blood check` and the native suite work from
the mounted cache.

For parity with older verification workflows, tag the same image as
`zerodeck-blood-dev:0.0.24-verify` (`docker tag zerodeck-blood-dev:0.0.24 zerodeck-blood-dev:0.0.24-verify`);
the image already carries `git` and the bundled `share/migrations` needed by `blood rewrite --to`.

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
