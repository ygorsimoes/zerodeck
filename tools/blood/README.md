# ZeroDeck Blood Development Image

This directory defines the pinned Blood `0.0.24` image (`zerodeck-blood-dev:0.0.24`) used to
typecheck, test (native and VM lanes), and build ZeroDeck's Blood workspace. `blood lint` is advisory
only on Blood 0.0.24 and is not part of the gate.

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
- **Default user:** unprivileged `dev` (UID/GID built from `DEV_UID`/`DEV_GID`, default `1000:1000`),
  working directory `/workspace`.

## Native Blood 0.0.24 (Linux x86_64)

The pinned image downloads and verifies the same upstream release:

- URL: `https://github.com/anomalyco/blood/releases/download/v0.0.24/blood-0.0.24-linux-x86_64.tar.gz`
- SHA-256: `e17a873659d8efbc8b772a50fdfda5d4caa34918f03d69b7bbc519028aceda94`

Native builds require Clang `>= 16`, `lld`, `libsodium-dev`, `libssl-dev`, `git`, `curl`, `tar`,
`binutils` (`readelf` for the symbol-floor gate), and Python `>= 3.10` for the worker host. Install
into a user-writable prefix (so SteamOS does not need `steamos-readonly disable`):

```sh
prefix="$HOME/.local/blood"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
tarball="blood-0.0.24-linux-x86_64.tar.gz"
curl -fsSL -o "$tmp/$tarball" \
  "https://github.com/anomalyco/blood/releases/download/v0.0.24/$tarball"
printf '%s  %s\n' \
  "e17a873659d8efbc8b772a50fdfda5d4caa34918f03d69b7bbc519028aceda94" "$tmp/$tarball" \
  | sha256sum -c -
mkdir -p "$tmp/extract" "$prefix/bin"
tar -xzf "$tmp/$tarball" -C "$tmp/extract"
blood_bin="$(find "$tmp/extract" -maxdepth 3 -type f -name blood | head -n 1)"
src_root="$(dirname "$blood_bin")"
if [ "$(basename "$src_root")" = "bin" ]; then src_root="$(dirname "$src_root")"; fi
install -m 0755 "$blood_bin" "$prefix/bin/blood"
cp -a "$src_root/std-store" "$prefix/std-store"
if [ -d "$src_root/share/migrations" ]; then
  mkdir -p "$prefix/share/blood"
  cp -a "$src_root/share/migrations" "$prefix/share/blood/migrations"
fi
export PATH="$prefix/bin:$PATH"
export BLOOD_STD_STORE="$prefix/std-store"
blood --version
```

Add `export PATH="$HOME/.local/blood/bin:$PATH"` and
`export BLOOD_STD_STORE="$HOME/.local/blood/std-store"` to your shell profile so every shell sees
the same toolchain and standard store. Native builds link against the host glibc/OpenSSL; use the
container image below for release builds and the `GLIBC`/`OPENSSL` symbol floor. The pinned image
selects the bookworm sysroot through `BLOOD_CC=/opt/glibc-sysroot/bin/clang` and
`BLOOD_DIRECT_LD=0`; native runs can leave those unset for workspace checks and tests.

## Build

```sh
docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
  -t zerodeck-blood-dev:0.0.24 -f tools/blood/Dockerfile tools/blood
```

`just setup` builds the same image with your host `DEV_UID`/`DEV_GID` (exported by the `justfile`).
Build it with your own UID/GID so the container's `dev` user and cache ownership match the host.

## Usage

`just` recipes mount the host Blood cache automatically. For a manual `docker run`, create the host
cache directory first and mount it at the container user's home, matching ownership:

```sh
export BLOOD_CACHE="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
mkdir -p "${BLOOD_CACHE}"
docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood check'
```

Build a release binary and run native tests with the same cache mount:

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood --version && blood check && blood build --release daemon.main -o /tmp/zd-daemon'

docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood test --engine native packages/runtime/ws_session'
```

If you built the image with different `DEV_UID`/`DEV_GID`, use `--user "${DEV_UID}:${DEV_GID}"` so
the container UID owns the mounted cache. If the host user has a different UID/GID than the image's
`dev`, rebuild with matching `--build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)"`; if you
cannot rebuild, pass `--user "$(id -u):$(id -g)"` and keep `HOME=/home/dev` and
`BLOOD_CACHE_DIR=/home/dev/.cache/blood` with a cache directory owned by that host UID.

### Privileged tests / root-owned checkouts

The image runs as `dev` by default. Pass `--user 0:0` for privileged tests (or when running inside a
root-owned worktree where `dev` cannot write checkout scratch paths such as `just`'s `.blood/bin/`,
`.blood/dto-gen-out/` or `frontend/dist`), and give root its own cache volume rather than reusing
the dev cache:

```sh
docker run --rm --user 0:0 -e HOME=/root -e BLOOD_CACHE_DIR=/root/.cache/blood \
  -v zerodeck-priv-blood-cache:/root/.cache/blood \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 \
  sh -lc 'blood test --engine native'
```

`just test-privileged` does the same with a dedicated compose volume
(`privileged-root-blood-cache:/root/.cache/blood`, `HOME=/root`,
`BLOOD_CACHE_DIR=/root/.cache/blood`), builds `daemon.main` as `.blood/bin/zerodeckd`, and runs the
root-only cwd probe. Never share the root cache with `dev`; Blood rejects a cache owned by another
user.

## Build Cache (`$HOME/.cache/blood`)

Blood `0.0.24` stores its workspace cache under `$BLOOD_CACHE_DIR` (default `$HOME/.cache/blood`),
in `v1/ws/<key>/f37/`, and fetched packages with their provenance receipts in `v1/pkgs/` (the old
in-checkout `.blood/` cache was removed in `0.0.23`; `just` still uses `.blood/bin/` and
`.blood/dto-gen-out/` for built scratch binaries and DTO output). Keep the cache outside the
checkout, create the host directory before binding it (otherwise Docker creates it as `root:root`
and Blood rejects it under `--user`), and never share the dev cache with root. The `just` Blood
wrapper creates `${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}` automatically and mounts it at
`/home/dev/.cache/blood`; use `ZERODECK_BLOOD_CACHE` to point it elsewhere, and `DEV_UID`/`DEV_GID`
to control the image's `dev` user. For repeated manual runs, reuse the same mounted cache:

```sh
export BLOOD_CACHE="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
mkdir -p "${BLOOD_CACHE}"
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/home/dev \
  -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24 sh -lc 'blood check'
```

This lets repeated checks, tests, builds and offline `blood check`/`blood map` reuse cached
artifacts. Do not run concurrent containers against the same cache directory: Blood `0.0.24` can
fail with `error: source was superseded by a newer owner` or a missing `k2/journal` entry. Use a
separate `ZERODECK_BLOOD_CACHE` per parallel job, or serialize shared runs (`scripts/dev.sh` takes a
`flock` lock before its build).

Run `blood pkg fetch` once inside the container (online) to populate `v1/pkgs/` for the locked
packages; afterwards `BLOOD_OFFLINE=1 blood pkg fetch`, `blood check` and the native suite work from
the mounted cache.

## Policy checks

The package graph, license/source and version policy now live in Blood tools:

- `zerodeck-policy graph` (`apps/policy`) checks package graph, capability ceilings, FFI/crypto
  source rules and workspace grants.
- `zerodeck-policy license` (`apps/policy`) checks `package.lock` and `package-licenses.json` SPDX
  and pinned source/hash metadata.
- `zerodeck-release versions check` (`apps/release`) checks the declared version markers;
  `just sync-release-locks` runs `zerodeck-release versions sync` after a manual `VERSION` change.
- `python3 tools/test-check-symbol-floor.py` runs the ELF symbol-floor fixtures.

Run them through `just check-policy` (also included in `just check` and `just check-blood`, with
the required `blood` CI job running `just check-blood`). The tools build to `.blood/bin/zerodeck-policy`
and `.blood/bin/zerodeck-release`; `tools/check-symbol-floor.sh` and
`tools/check-sysroot-sync.sh` remain shell CI gates.

## Pre-1.0 Upgrade Discipline & Empirical Notes

Blood `0.0.24` is pre-1.0. Keep compiler upgrades isolated from functional pull requests, and
never loosen `toolchain` in `workspace.blood`, `BLOOD_VERSION`, `BLOOD_SHA256_AMD64`, digest-pinned
base images, `just lint-infra`, or `zerodeck-release versions check`.

Empirical Blood `0.0.24` behavior observed in this repository:

- **`--fuzz` and `--seeds` are not combinable:** `blood test` rejects combining
  `--seeds START:COUNT` and `--fuzz <sec>s` in one invocation. Seed-only `(seed: u64)` tests run
  with `--seeds` (and are skipped with `no matching tests` / exit `2` under `--fuzz`). Tests with
  `(seed: u64, word: u64)` or `(seed: u64, mut t: std.Tape)` run in the VM `--fuzz` lane.
  `just fuzz-all` runs the lanes independently through `tools/fuzz-check.py`, failing closed on
  `executed=0`, `failed>0`, or `refused>0`.
- **`blood lint` is advisory only:** it exits non-zero on Blood `0.0.24` style advisories and is
  not part of CI gates.
- **`BLOOD_OFFLINE=1` requires a warm cache:** run `blood pkg fetch` online once before offline
  `blood pkg fetch`, `blood check`, or `blood test`.
- **Recursive test discovery:** `blood test` discovers `test` blocks in any subdirectory of the
  target package. Plain `blood test` has no runtime skip state, so use `tools/test-harness.py` to
  surface and classify `BLOOD_TEST_SKIP_V1` runtime skips.

### Workaround Register

| Workaround | Reason (Blood `0.0.24`) | Removal criterion |
|---|---|---|
| `tools/test-harness.py` + `BLOOD_TEST_SKIP_V1` marker | Only compile-time `@skip` exists; no runtime skip annotation | Blood gains first-class runtime skip reporting |
| Split `--seeds` / `--fuzz` lanes + `tools/fuzz-check.py` | `--seeds` and `--fuzz` cannot be combined; `no matching tests` exits `2` | Blood combines seed + fuzz lanes or reports structured zero-test failure |
| `blood lint` excluded from CI gates | Exits non-zero on Blood `0.0.24` style advisories | Compiler lint exits cleanly on repo code or supports advisory mode |
| `BLOOD_TEST_VM=1` filtering in `tools/test-harness.py` | Workspace `--engine vm` refuses host-effect tests and 4 tests above the 64 MiB VM byte cap | VM lane handles host-effect skipping and larger buffers natively |
| Minimal ANSI canvas in `packages/terminal` | `pkg/tui` is not available offline in the pinned package cache | `pkg/tui` is pinned, license-reviewed, and available offline |
| Bookworm glibc sysroot (`BLOOD_CC`, `BLOOD_DIRECT_LD=0`) | Host Ubuntu 26.04 glibc/OpenSSL exceeds the `debian:bookworm-slim` runtime ABI floor | Runtime base image meets or exceeds builder ABI floor, or Blood ships portable target linking |
| Separate cache directories / `flock` serialization | Concurrent `blood` runs sharing one cache hit `source was superseded by a newer owner` or missing `k2/journal` | Blood adds safe concurrent cache locking |

## Re-pinning the Toolchain

When bumping `toolchain` in `workspace.blood`:

1. Update `BLOOD_VERSION` and `BLOOD_SHA256_AMD64` in `Dockerfile` and
   `tools/blood/Dockerfile`, plus the tag examples in this README.
2. Rebuild `zerodeck-blood-dev:<version>` and verify `blood --version`.
3. Run `blood pkg update` (updating `blood pkg lock` once packages are declared), update the
   reviewed license/source metadata in `package-licenses.json`, and review the diff across the
   43 DTO files plus `index.ts` (44 generated TS files in `frontend/src/protocol/generated/`) and
   any changed `pkg/*` APIs (`pkg/http`, `pkg/tui`, `pkg/verify`).
4. Re-verify `blood check`, `blood test --engine native`, `blood build --release`, `ldd`, and the
   `GLIBC_` symbol floor (`just check-policy` also runs `tools/test-check-symbol-floor.py`).
