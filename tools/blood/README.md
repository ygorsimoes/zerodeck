# ZeroDeck Blood Development Image

This directory defines the pinned Blood image (`zerodeck-blood-dev:<version>`, derived from
`toolchain.env`) used to typecheck, test (native and VM lanes), and build
ZeroDeck's Blood workspace. `blood lint` is advisory only on the pinned release and is not part of
the gate.

## Base & Toolchain

- **Base image:** `ubuntu:26.04` (digest-pinned in `Dockerfile`, kept in sync with the root
  `Dockerfile`'s `blood` stage by `just lint-infra`)
  - **Clang 21.1.8** (`>= 16` required by Blood for native codegen) and **lld 21.1.8**
  - **glibc 2.43** and **OpenSSL 3.5.5** at build time; emitted release binaries are gated by
    `zerodeck-policy symbol-floor` (ELF64 `pkg/binfmt` reader) against the `debian:bookworm-slim` runtime floor
    (`GLIBC <= 2.36` with `DT_RELR`, `OPENSSL <= 3.0.9`, no `GLIBCXX`)
  - **Python 3.14** (`>= 3.10` for Python host integration tests)
  - **`git`** (required by `blood pkg fetch`, `update`, and `lock` to verify `package.lock` entries)
- **Blood compiler:** the version, x86_64/aarch64 SHA-256 digests and commit from
  `toolchain.env` (copied into the build context and sourced by the install
  `RUN`; SHA-256 verified fail-closed before extraction)
  - Installed at `/opt/blood/bin/blood`
  - Standard store at `/opt/blood/std-store`
  - Exported both via `ENV` and `/etc/profile.d/blood.sh` so login shells (`sh -lc`, `bash -l`)
    keep `/opt/blood/bin` in `PATH` and `BLOOD_STD_STORE` set.
- **Default user:** unprivileged `dev` (UID/GID built from `DEV_UID`/`DEV_GID`, default `1000:1000`),
  working directory `/workspace`. Building as root never creates `dev` as UID/GID 0: `DEV_UID=0` or
  `DEV_GID=0` falls back to `1000:1000` with a warning; use `--user 0:0` for root runs.
- **Stages:** the default `dev` stage is the slim contributor image (no `gh`); the `release` stage
  adds the pinned `gh` CLI for provenance verification and channel signing jobs
  (`.github/actions/blood-image` `target: release`).
- **Architecture:** native Blood/glibc-sysroot images are built for `linux/amd64` only. The aarch64
  pin in `toolchain.env` is used for user-space downloads; ARM64 native images are not supported yet
  and the Dockerfile fails closed with that message.

## Native Blood (Linux x86_64)

The pinned image downloads and verifies the same upstream release (the concrete URLs and SHA-256
below are kept in sync with `toolchain.env` by `just blood-upgrade`; run
`just blood-pin` for the live values):

- URL: `https://github.com/anomalyco/blood/releases/download/v0.0.30/blood-0.0.30-linux-x86_64.tar.gz`
- SHA-256: `634709a5df3dcea0b6922ad6d48c426cfe92987f1457c4a13e678ab4915cf1ab`

Native builds require Clang `>= 16`, `lld`, `libsodium-dev`, `libssl-dev`, `git`, `curl`, `tar`,
`binutils` (`readelf` for the symbol-floor gate), and Python `>= 3.10` for the worker host. Install
into a user-writable prefix (so SteamOS does not need `steamos-readonly disable`):

```sh
prefix="$HOME/.local/blood"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
tarball="blood-0.0.30-linux-x86_64.tar.gz"
curl -fsSL -o "$tmp/$tarball" \
  "https://github.com/anomalyco/blood/releases/download/v0.0.30/$tarball"
printf '%s  %s\n' \
  "634709a5df3dcea0b6922ad6d48c426cfe92987f1457c4a13e678ab4915cf1ab" "$tmp/$tarball" \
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
if [ -d "$src_root/share/guide" ]; then
  mkdir -p "$prefix/share/blood"
  cp -a "$src_root/share/guide" "$prefix/share/blood/guide"
fi
export PATH="$prefix/bin:$PATH"
export BLOOD_STD_STORE="$prefix/std-store"
blood --version
```

Both `share/migrations` (for `blood rewrite --to`) and `share/guide` (for `blood guide`) are copied
into `$prefix/share/blood` so the user-space install matches the release archive.

Add `export PATH="$HOME/.local/blood/bin:$PATH"` and
`export BLOOD_STD_STORE="$HOME/.local/blood/std-store"` to your shell profile so every shell sees
the same toolchain and standard store. Native builds link against the host glibc/OpenSSL; use the
container image below for release builds and the `GLIBC`/`OPENSSL` symbol floor. The pinned image
selects the bookworm sysroot through `BLOOD_CC=/opt/glibc-sysroot/bin/clang` and
`BLOOD_DIRECT_LD=0`; native runs can leave those unset for workspace checks and tests.

## Build

```sh
docker build --build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)" \
  -t "zerodeck-blood-dev:$(just blood-pin version)" \
  -f tools/blood/Dockerfile tools/blood
```

`just setup` builds the same image with your host `DEV_UID`/`DEV_GID` (exported by the `justfile`;
a root host uses `1000:1000`). Build it with your own UID/GID so the container's `dev` user and cache
ownership match the host.

CI jobs that call `gh attestation verify` (release pipeline, qualification, channel signing) build
the `release` stage:

```sh
docker build --target release -t "zerodeck-blood-dev:$(just blood-pin version)" \
  -f tools/blood/Dockerfile tools/blood
```

## Usage

`just` recipes mount the host Blood cache automatically. For a manual `docker run`, create the host
cache directory first and mount it at the container user's home, matching ownership:

```sh
export BLOOD_CACHE="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
mkdir -p "${BLOOD_CACHE}"
docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.30 \
  sh -lc 'blood check'
```

Build a release binary and run native tests with the same cache mount:

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.30 \
  sh -lc 'blood --version && blood check && blood build --release daemon.main -o /tmp/zd-daemon'

docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.30 \
  sh -lc 'blood test --engine native packages/runtime/ws_session'
```

If you built the image with different `DEV_UID`/`DEV_GID`, use `--user "${DEV_UID}:${DEV_GID}"` so
the container UID owns the mounted cache. If the host user has a different UID/GID than the image's
`dev`, rebuild with matching `--build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)"`; if you
cannot rebuild, pass `--user "$(id -u):$(id -g)"` and keep `HOME=/home/dev` and
`BLOOD_CACHE_DIR=/home/dev/.cache/blood` with a cache directory owned by that host UID.

Non-gating performance recipes live beside the benchmark suite: `just bench-save` /
`just bench-compare` wrap `blood bench --save` / `--compare` over the pure `bench_*` functions in
`bench/benchmarks.blood`, and `just bench-profile` wraps `blood profile --release --alloc` over a
Blood entry; see [`docs/guides/development.md`](../../docs/guides/development.md#focused-checks-and-just-recipes).

### Privileged tests / root-owned checkouts

The image runs as `dev` by default. Pass `--user 0:0` for privileged tests (or when running inside a
root-owned worktree where `dev` cannot write checkout scratch paths such as `just`'s `.blood/bin/`,
`.blood/dto-gen-out/` or `frontend/dist`), and give root its own cache volume rather than reusing
the dev cache:

```sh
docker run --rm --user 0:0 -e HOME=/root -e BLOOD_CACHE_DIR=/root/.cache/blood \
  -v zerodeck-priv-blood-cache:/root/.cache/blood \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.30 \
  sh -lc 'blood test --engine native'
```

`just test-privileged` does the same with a dedicated compose volume
(`privileged-root-blood-cache:/root/.cache/blood`, `HOME=/root`,
`BLOOD_CACHE_DIR=/root/.cache/blood`), builds `daemon.main` as `.blood/bin/zerodeckd`, and runs the
root-only cwd probe. Never share the root cache with `dev`; Blood rejects a cache owned by another
user.

## Build Cache (`$HOME/.cache/blood`)

Blood `0.0.30` stores its workspace cache under `$BLOOD_CACHE_DIR` (default `$HOME/.cache/blood`),
in `v1/ws/<key>/f<CACHE_FORMAT>/` (`f52/` for `0.0.30`), and fetched packages with their provenance
receipts in `v1/pkgs/` (the old in-checkout `.blood/` cache was removed in `0.0.23`; `just` still
uses `.blood/bin/` and `.blood/dto-gen-out/` for built scratch binaries and DTO output). Keep the
cache outside the checkout, create the host directory before binding it (otherwise Docker creates
it as `root:root` and Blood rejects it under `--user`), and never share the dev cache with root.
The `just` Blood wrapper creates `${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}` automatically and
mounts it at
`/home/dev/.cache/blood`; use `ZERODECK_BLOOD_CACHE` to point it elsewhere, and `DEV_UID`/`DEV_GID`
to control the image's `dev` user. For repeated manual runs, reuse the same mounted cache:

```sh
export BLOOD_CACHE="${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}"
mkdir -p "${BLOOD_CACHE}"
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/home/dev \
  -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "${BLOOD_CACHE}:/home/dev/.cache/blood" \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.30 sh -lc 'blood check'
```

This lets repeated checks, tests, builds and offline `blood check`/`blood map` reuse cached
artifacts. Do not run concurrent containers against the same cache directory: Blood `0.0.30` can
fail with `error: source was superseded by a newer owner` or a missing `k2/journal` entry. Use a
separate `ZERODECK_BLOOD_CACHE` per parallel job, or serialize shared runs (`scripts/dev.sh` takes a
`flock` lock before its build).

Run `blood pkg fetch` once inside the container (online) to populate `v1/pkgs/` for the locked
packages; afterwards `BLOOD_OFFLINE=1 blood pkg fetch`, `blood check` and the native suite work from
the mounted cache.

### Cold rebuild after the `0.0.26` -> `0.0.27`/`0.0.28`/`0.0.29` cache-format bump

Blood `0.0.27` bumped `CACHE_FORMAT` from 43 to 47, `0.0.28` kept `f47`, `0.0.29` bumped
`CACHE_FORMAT` to 52 (`f52`), and `0.0.30` keeps `f52`. Old `f43`/`f47` workspace entries are not
reused, so the first `blood check`, `blood test`, or release build after moving caches is a full
cold rebuild. Measured
in `zerodeck-blood-dev:0.0.28` (cache format `f47`) on a 2-vCPU Linux x86_64 host, fresh cache (only
`v1/pkgs`/`git`/`toolchain` populated) at commit `f324d22`: `blood build --release --opt z
daemon.main` took **44.7 s** cold and **1.2 s** warm (rebuilt bytes identical; cache 307 MiB); the
same daemon cold build under `zerodeck-blood-dev:0.0.26` took 45.8 s. That 0.0.28 measurement
reused `f47` objects; with `0.0.30` the cache format is `f52`, so after the first build `f52`
objects are reused. Delete old `f43/` and `f47/` directories to reclaim disk once the new toolchain
is validated. The 0.0.27 2-/4-shard `Release` tiers and compiler/store speedups plus the 0.0.28 and
0.0.29 store/test-selection changes (#12426, #12427) improve build/test turnaround, not runtime
output.

## Policy checks

The package graph, license/source and version policy now live in Blood tools:

- `zerodeck-policy graph` (`apps/policy`) checks package graph, capability ceilings, FFI/crypto
  source rules and workspace grants.
- `zerodeck-policy license` (`apps/policy`) checks `package.lock` and `package-licenses.json` SPDX
  and pinned source/hash metadata.
- `zerodeck-release versions check` (`apps/release`) checks the declared version markers;
  `just sync-release-locks` runs `zerodeck-release versions sync` after a manual `VERSION` change.
- `zerodeck-policy symbol-floor` (`apps/policy`) enforces the ELF64 `GLIBC`/`OPENSSL`/`GLIBCXX`
  symbol-version ABI floor; its fixtures run with `blood test --engine native apps/policy`.
- `zerodeck-policy sysroot-sync` (`apps/policy`) verifies the duplicated `glibc-sysroot` stage
  and sysroot block stay in sync (run by `just lint-infra`).
- `zerodeck-release pin check` verifies every Blood toolchain pin consumer matches
  `tools/blood/toolchain.env`; its unit tests live in `apps/release` and run with
  `blood test --engine native apps/release` (`just check-blood`). `just blood-pin-check` runs the
  check locally and `just lint-infra` includes it.

Run them through `just check-policy` (also included in `just check` and `just check-blood`, with
the required `blood` CI job running `just check-blood`). The tools build to `.blood/bin/zerodeck-policy`
and `.blood/bin/zerodeck-release`.

## Pre-1.0 Upgrade Discipline & Empirical Notes

Blood is pre-1.0. Keep compiler upgrades isolated from functional pull requests, and never loosen
`toolchain` in `workspace.blood`, `toolchain.env`, digest-pinned base images,
`just lint-infra`, or `zerodeck-release versions check`.

Empirical Blood `0.0.30` behavior observed in this repository:

- **`--fuzz` and `--seeds` are not combinable:** `blood test` rejects combining
  `--seeds START:COUNT` and `--fuzz <sec>s` in one invocation. Seed-only `(seed: u64)` tests run
  with `--seeds` (and are skipped with `no matching tests` / exit `2` under `--fuzz`). Tests with
  `(seed: u64, word: u64)` or `(seed: u64, mut t: std.Tape)` run in the VM `--fuzz` lane.
  `just fuzz-all` runs the lanes independently through `zerodeck-policy fuzz-gate`, failing closed on
  `executed=0`, `failed>0`, or `refused>0`.
- **`blood lint` is advisory only:** it exits non-zero on Blood `0.0.30` style advisories and is
  not part of CI gates.
- **`BLOOD_OFFLINE=1` requires a warm cache:** run `blood pkg fetch` online once before offline
  `blood pkg fetch`, `blood check`, or `blood test`.
- **Recursive test discovery:** `blood test` discovers `test` blocks in any subdirectory of the
  target package. Plain `blood test` has no runtime skip state, so use `zerodeck-policy test-gate` to
  surface and classify `BLOOD_TEST_SKIP_V1` runtime skips.

### Workaround Register

| Workaround | Reason (Blood `0.0.30`) | Removal criterion |
|---|---|---|
| `zerodeck-policy test-gate` + `BLOOD_TEST_SKIP_V1` marker | Only compile-time `@skip` exists; no runtime skip annotation | Blood gains first-class runtime skip reporting |
| Split `--seeds` / `--fuzz` lanes + `zerodeck-policy fuzz-gate` | `--seeds` and `--fuzz` cannot be combined; `no matching tests` exits `2` | Blood combines seed + fuzz lanes or reports structured zero-test failure |
| `blood lint` excluded from CI gates | Exits non-zero on Blood `0.0.30` style advisories | Compiler lint exits cleanly on repo code or supports advisory mode |
| `BLOOD_TEST_VM=1` in `zerodeck-policy test-gate` | Workspace `--engine vm` refuses host-effect tests and tests above the 64 MiB VM byte cap; `--engine vm` also refuses `--show-output`. `test-gate` selects pure packages (`caps: []`, `test_caps: []`, no FFI), excludes `packages/runtime/replay` and `packages/runtime/ws_session` for the byte cap, and invokes `blood test --engine vm` without output capture (native lane still covers every package) | VM engine handles host-effect skipping, output capture and larger buffers natively |
| Minimal ANSI canvas in `packages/terminal` | `pkg/tui` is not available offline in the pinned package cache | `pkg/tui` is pinned, license-reviewed, and available offline |
| Bookworm glibc sysroot (`BLOOD_CC`, `BLOOD_DIRECT_LD=0`) | Host Ubuntu 26.04 glibc/OpenSSL exceeds the `debian:bookworm-slim` runtime ABI floor | Runtime base image meets or exceeds builder ABI floor, or Blood ships portable target linking |
| Separate cache directories / `flock` serialization | Concurrent `blood` runs sharing one cache hit `source was superseded by a newer owner` or missing `k2/journal` | Blood adds safe concurrent cache locking |

## Re-pinning the Toolchain

`toolchain.env` is the single source of truth for the pinned Blood compiler.
Every consumer (`tools/blood/Dockerfile`, `Dockerfile` `blood` stage, `justfile`, `scripts/dev.sh`,
`.github/actions/blood-image`, `zerodeck-release pin`) reads it; `workspace.blood` must keep
`toolchain: "<BLOOD_VERSION>"` in sync and `just lint-infra` verifies every consumer with
`just blood-pin-check` (`zerodeck-release pin check`).

Bump the pin with the tested upgrade tool instead of editing copied literals by hand:

```bash
just blood-pin                    # show version, digests, commit and image tag
just blood-upgrade 0.0.30         # rewrite pin, workspace.blood and the prose allowlist
just blood-upgrade 0.0.30 --dry-run  # extra args are forwarded to `zerodeck-release pin upgrade`
# offline: just release pin upgrade 0.0.30 --sums-file SHA256SUMS.txt
just blood-pin-check              # verify consumers (also runs in `just lint-infra`)
```

`zerodeck-release pin upgrade <version>`:

- validates the new version is strict SemVer greater than the current pin;
- resolves both tarball digests from the release `SHA256SUMS.txt` (or `--sums-file PATH` offline;
  explicit `--sha256-amd64`/`--sha256-arm64` are also accepted) and resolves the release tag commit
  via GitHub when online (`--commit` overrides; offline or unknown keeps the recorded value and
  prints a note);
- rewrites only the values in `tools/blood/toolchain.env` and `toolchain` in `workspace.blood`;
- replaces the old version and `BLOOD_SHA256_AMD64`/`BLOOD_SHA256_ARM64` digests in the live prose
  allowlist (`README.md`, `AGENTS.md`, `CONTRIBUTING.md`, `bench/README.md`, `docs/**/*.md`,
  `tools/blood/README.md`, `frontend/src/protocol/README.md`,
  `.github/**` templates/actions/workflows and `Dockerfile` comments), prints per-file replacement
  counts, and lists leftovers to review; fixture tests (`apps/policy/*_tests.blood`,
  `bench/report_tests.blood`, `packages/runtime/replay/dedup_key.blood`, `tools/test-*.py`)
  and `notes/` are never touched, and measured-version prose in
  `docs/architecture/performance-budget.md` is never rewritten (it is reported for manual review);
- supports `--dry-run` to print the plan without writing.

After the upgrade, follow the printed next steps in this verified order:

1. Rebuild both images (`just setup`, or the two `docker build` commands) and verify
   `blood --version` matches `just blood-pin`.
2. Update `workspace.blood`: every root `Grant` requires a 0.0.27+ `source: .Blood` (or
   `.Git { url, path? }`) field. Add `source` only after the pin names the new toolchain, because
   0.0.26 rejects `Grant.source` while 0.0.27+ reject a `Grant` without it.
3. In the new image run `blood pkg update`, then `blood pkg fetch` (online once, then verify
   `BLOOD_OFFLINE=1 blood pkg fetch`), and review the `package.lock` diff (including any promoted
   direct `Dep` that gains a `ref` pin).
4. Run the migration dry-run, then apply with `--allow-dirty` because the pin/lock changes are
   already on disk: `blood rewrite --to <version> --from <old> --apply --allow-dirty`. Rewrite
   notes are advisory — in the 0.0.29 rehearsal 195/200 were false positives — so validate against
   `blood check` errors instead of applying every note site.
5. Review every changed `package.lock` entry, then mirror the commit and hashes into
   `package-licenses.json` with
   `just release pin sync-licenses --force-hashes` (without `--force-hashes` the tool
   fails closed on each changed `blake3:` hash). Inspect the updated `license_source` sentence too.
6. Apply release-mandated capability and policy changes. For 0.0.27+ `http.Duplex`/`StreamApp`
   callers such as `gateway_http`, the `tls.Tls` capability is now explicit:
   add `Dep { name: "tls", source: .Blood, caps: [.Fs] }`, thread `needs { tls.Tls }` through the
   affected functions, provide `tls.Disabled` at roots and tests, remove the old transitive
   `Grant { via: ["http", "tls"] }`, and update `apps/policy` to allow the narrow `tls` capability
   dependency for `gateway_http`/`daemon` while keeping unaudited TLS/crypto dependencies and tokens
   banned. The policy parser also validates `Grant.source` and `Dep.source` against the 0.0.27+
   grammar (`.Blood`, `.Git { url, path? }`, and `.Path { path }` for workspace-relative deps).
7. Re-run the gates: `just check-blood`, `just check-policy` (including the workspace-grant
   allowlist), and `just lint-infra` (which includes `just blood-pin-check`); run
   `just docs-links` if docs changed, and re-measure `ldd` plus the `GLIBC_`/`OPENSSL_` symbol floor
   and any versioned size/timing numbers in docs. Re-run DTO parity if package APIs changed
   (currently 43 DTO files plus `index.ts`, 44 generated TS files).
8. Update CI/smoke fixtures that hard-code the old Blood version, then regenerate the badge with
   `zerodeck-release website badge`.
