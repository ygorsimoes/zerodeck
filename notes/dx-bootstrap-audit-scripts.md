# DX Bootstrap Audit — Area A: Scripts shell, justfile and tooling surface

Audited revision: `8ec5d22` (`chore(blood): single-source toolchain pin and one-command upgrade (#147)`).
Worktree: `/root/orca/workspaces/zerodeck/dx-bootstrap-audit-scripts`.
Scope: `scripts/dev.sh`, `scripts/dev-run.sh`, `scripts/*.sh`, `scripts/tests/*.sh`, `justfile`,
`tools/**`, `Dockerfile`, `tools/blood/**`, `compose.yaml`, `.github/workflows/**` and
`workspace.blood`. All runtime checks were reproduced read-only against the checkout, mostly inside
`debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c` as UID 1000 with
`HOME` in scratch space and `PATH=/usr/bin:/bin`, and in the pinned
`zerodeck-blood-dev:0.0.25` / `zerodeck-dev:local` images.

**Important discrepancy with the task brief:** at this revision there is **no `scripts/dev`
directory**. `scripts/` contains `dev-run.sh`, `dev.sh`, `qam-auth-probe.sh` and `tests/`. Running
`./scripts/dev` returns `No such file or directory` (exit 127), not a directory error. The user-visible
problem is still real: the only working entrypoint is `./scripts/dev.sh` (or the legacy shim
`./scripts/dev-run.sh`).

## Executive summary

On a stock, clean Steam Deck (no Blood, no Docker daemon, no Node/pnpm), `./scripts/dev.sh` cannot
succeed: it only *detects* an existing Blood or a reachable Docker daemon, it never installs either.
Even if the pinned Blood tarball is unpacked manually into user space, building ZeroDeck needs system
Clang >= 16, lld, `libsodium-dev` and `libssl-dev`; the tarball alone is not enough. The Docker path
is technically one command once a working daemon exists, but pulls/builds ~5.6 GB of images and the
frontend path implicitly depends on Docker even under `--native`. Because `dev.sh` is 883 lines of
workflow logic (build, doctor, logs, clean, check, frontend staging, daemon supervision), it should be
split into a tiny shell bootstrap (runtime acquisition only) and a Blood CLI subcommand for everything
else.

---

## Findings

### DX-SCRIPTS-01 — P0 — No one-command bootstrap: `dev.sh` never installs Blood or starts a runtime

**Evidence:** `scripts/dev.sh:178-230` (`choose_runtime` only checks `command -v blood` and
`docker info`) and `scripts/dev.sh:488-492` (`prepare_all` dies with the detection error). There is
no downloader, no `$XDG_DATA_HOME`/`~/.local` install, no SHA-256 verification, no `ensure_runtime`.

**Reproduction (stock-Deck simulation: non-root, no Blood, no Docker):**

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/scratch-home -e PATH=/usr/bin:/bin \
  -v "$PWD:/workspace:ro" -w /workspace \
  debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c \
  bash -c 'mkdir -p "$HOME"; /workspace/scripts/dev.sh \
    --home /tmp/scratch/devhome setup --no-frontend --no-demo-plugin'
```

Observed output (stdout+stderr), exit code **1**:

```text
dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

`--native` and `--docker` fail the same way with their respective messages (exit **1**):

```text
dev: error: --native requires Blood 0.0.25 on PATH
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

```text
dev: error: --docker requires Docker
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

This is the error the maintainer hit on the freshly formatted Deck. The "next" line also suggests
`pass --native/--docker` even when the user already passed that flag, which is confusing.

**Concrete fix:** add an `ensure_runtime` phase before `prepare_home`/builds: if matching Blood is not
present and Docker is unusable in auto mode, either (a) download, SHA-256-verify and install the pinned
Blood into `$XDG_DATA_HOME/zerodeck/blood/0.0.25` (fallback `~/.local/share/zerodeck/blood/0.0.25`),
export `PATH`/`BLOOD_STD_STORE` for the process, and then run the build, or (b) fail with concrete
per-runtime diagnostics (`apt`/`pacman` prohibited on SteamOS; tell the user what can be installed in
user space, or point to a Docker/Distrobox/remote-build path). Never print a generic "install Blood
or Docker" error on the first command.

---

### DX-SCRIPTS-02 — P0 — User-space Blood tarball is not enough to compile on stock SteamOS

**Evidence:** `scripts/dev.sh:183-194` only verifies `blood --version`; `doctor` (`scripts/dev.sh:708-734`)
checks `python3` and runtime `libsodium.so.23` but never checks Clang, lld, OpenSSL headers/libraries or
libsodium development files. The build image installs those system packages explicitly:
`tools/blood/Dockerfile:57-68` (`binutils`, `clang`, `git`, `libc6-dev`, `libsodium-dev`, `libssl-dev`,
`lld`, `python3`) and the sysroot stage `tools/blood/Dockerfile:36-43` (`libc6-dev`, `libgcc-12-dev`,
`libsodium-dev`, `libssl-dev`, `linux-libc-dev`). The workspace actually links against them:
`packages/platform/tls_native/package.blood:33-37` (`libs: ["ssl", "crypto"]`,
`tls_native.c:32-37` includes OpenSSL headers) and
`packages/lifecycle/trust_crypto/package.blood:19-21` (`libs: ["sodium"]`,
`sodium_ed25519.c:22` includes `<sodium.h>`). The native README itself lists the system prerequisites
at `tools/blood/README.md:37-39`.

**Reproduction A — tarball alone works for `blood --version`:**

```sh
curl -fsSL -o /tmp/opencode/blood-0.0.25-linux-x86_64.tar.gz \
  https://github.com/anomalyco/blood/releases/download/v0.0.25/blood-0.0.25-linux-x86_64.tar.gz
sha256sum /tmp/opencode/blood-0.0.25-linux-x86_64.tar.gz
mkdir -p /tmp/opencode/blood-tarball
tar -xzf /tmp/opencode/blood-0.0.25-linux-x86_64.tar.gz -C /tmp/opencode/blood-tarball

docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/tmp/blood:/usr/bin:/bin \
  -e BLOOD_STD_STORE=/tmp/blood/std-store \
  -v /tmp/opencode/blood-tarball:/tmp/blood:ro \
  debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c \
  bash -c 'mkdir -p "$HOME"; /tmp/blood/blood --version; echo rc=$?;
    command -v clang || echo no-clang; command -v git || echo no-git; command -v python3 || echo no-python'
```

Observed:

```text
blood 0.0.25 (store vintage #e480e909)
rc=0
no-clang
no-git
no-python
```

The checked-in `BLOOD_SHA256_AMD64` (`tools/blood/toolchain.env:7`) matches the downloaded file:
`0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84`.

**Reproduction B — compile requires a Clang toolchain; Error text recommends root package installs:**
With the package provenance cache seeded from a fetched cache and `BLOOD_STD_STORE` set, in the same
minimal Debian container (without Clang) `blood build daemon.main` fails immediately (exit **1**). A
direct reproduction with `BLOOD_CC=/nonexistent/clang` shows the exact failure:

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/tmp/blood:/usr/bin:/bin \
  -e BLOOD_STD_STORE=/tmp/blood/std-store \
  -e BLOOD_CACHE_DIR=/tmp/cache -e BLOOD_OFFLINE=1 \
  -e BLOOD_CC=/nonexistent/clang \
  -v /tmp/opencode/blood-tarball:/tmp/blood:ro \
  -v /tmp/opencode/min-cache/v1/pkgs:/tmp/pkgs:ro \
  -v /usr/bin/git:/usr/bin/git:ro \
  -v "$PWD:/workspace:ro" -w /workspace \
  debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c \
  bash -c 'mkdir -p "$HOME" /tmp/out /tmp/cache/v1;
    cp -a /tmp/pkgs /tmp/cache/v1/pkgs; cp -a /workspace /tmp/ws; cd /tmp/ws;
    blood pkg fetch; blood build daemon.main -o /tmp/out/zerodeckd'
```

Observed (exit code **1**; `fetch_rc=0` before the build):

```text
pkg: 6 verified dependencies
error: [lower] rejected emit: could not start /nonexistent/clang; hint: check that the compiler exists and is executable. Blood requires Clang 16+: install via `sudo apt install clang lld` (Debian/Ubuntu; if your distro ships Clang older than 16, install a newer release from https://apt.llvm.org), `sudo dnf install clang lld` (Fedora), or `sudo pacman -S clang lld` (Arch), put `clang` on PATH, or set `BLOOD_CC=/path/to/clang`. To run tests without Clang, try `blood test --engine vm`. (compiler identity)
```

`blood pkg fetch` itself works in that minimal container only when `git` is present and network/cache
is available; without git it reports `pkg: git executable not found (set BLOOD_GIT to an absolute path)`
(exit **1**). With fresh cache in the pinned image it reports `pkg: 6 verified dependencies` (exit **0**)
and fills **35 MB** of cache (`v1/pkgs/`).

**Concrete fix:** do not promise an install-only `ensure_runtime` as a complete native solution. Either
ship a pinned user-space compiler bundle (Clang >= 16/21 + lld + headers/libraries/sysroot extracted
into XDG, using a `BLOOD_CC` wrapper and `BLOOD_DIRECT_LD=0` similar to `tools/blood/Dockerfile`) or
make the first-run path container-based/Distrobox-based and state clearly that native compilation is
not supported on stock SteamOS without system packages. Preflight-check `clang --version`, `lld`,
OpenSSL and libsodium headers/libraries and fail before building with non-root remediation text.

---

### DX-SCRIPTS-03 — P1 — `./scripts/dev` is missing, leaving three competing entrypoint names

**Evidence:** `ls scripts` shows only `dev-run.sh`, `dev.sh`, `qam-auth-probe.sh`, `tests/`; there is no
`scripts/dev` path in `git ls-tree -r HEAD -- scripts` either. Documentation consistently says
`./scripts/dev.sh` (`README.md:53`, `docs/guides/quickstart.md:45`,
`docs/guides/steamdeck.md:49`), and `dev-run.sh` is a 7-line shim (`scripts/dev-run.sh:1-7`).
`dev.sh --help` hardcodes `./scripts/dev.sh` in its examples (`scripts/dev.sh:41-49`).

**Reproduction:**

```sh
./scripts/dev; echo rc=$?
./scripts/dev-run.sh --help >/dev/null; echo rc=$?
./scripts/dev.sh --help >/dev/null; echo rc=$?
```

Observed:

```text
/bin/bash: line 1: ./scripts/dev: No such file or directory
rc=127
rc=0
rc=0
```

`./scripts/dev-run.sh --help` prints the new `dev.sh` usage, not the legacy interface.

**Concrete fix:** provide a canonical short executable `scripts/dev` (wrapper/symlink to `dev.sh`) or
rename the installer/bootstrap to `scripts/dev` and document exactly one command; keep
`scripts/dev-run.sh` as a compatibility shim for one deprecation window, and add a test that asserts
the documented entrypoint exists and exits 0 for `--help` without a runtime.

---

### DX-SCRIPTS-04 — P1 — Frontend build needs Node >= 26 + exact pnpm 12.29.0 or a 4 GB Docker image; no user-space path

**Evidence:** `scripts/dev.sh:340-350` (`host_pnpm_ok`: `node` major >= 26 and `pnpm --version` exactly
`12.29.0`), `scripts/dev.sh:374-437` (`prepare_frontend`), `scripts/dev.sh:17` hard-codes
`PNPM_VERSION="12.29.0"`. The only fallbacks are: host pnpm path, or Docker `zerodeck-dev:local`
(`scripts/dev.sh:412-427`, built from `Dockerfile:180-204`). `frontend/package.json` declares
`"node": ">=26"`; `package.json:4` declares `pnpm@12.29.0`. There is no code to download Node or pnpm
into user space, and `frontend/dist` is gitignored (`.gitignore`), so a fresh clone has no prebuilt
bundle.

**Reproduction (minimal Debian container with Blood present, no Node/pnpm/Docker, binaries artificially
newer to isolate the frontend stage):**

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/tmp/blood:/usr/bin:/bin \
  -e BLOOD_STD_STORE=/tmp/blood/std-store \
  -v /tmp/opencode/blood-tarball:/tmp/blood:ro \
  -v "$PWD:/workspace:ro" -w /workspace \
  debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c \
  bash -c 'mkdir -p "$HOME" /tmp/devhome/bin;
    for b in zerodeckd zerodeck zerodeckctl; do touch -d "+1 hour" "/tmp/devhome/bin/$b"; done;
    /workspace/scripts/dev.sh --home /tmp/devhome --root /workspace --no-demo-plugin --no-cef-check --native setup'
```

Observed (exit code **1**):

```text
dev: binaries up to date in /tmp/devhome/bin
dev: building frontend (frontend/dist)...
dev: error: frontend build needs pnpm 12.29.0 (with Node >= 26) or Docker
  next: install pnpm@12.29.0, or build the dev image: docker build --target dev -t zerodeck-dev:local .
```

A fake host toolchain with `node v20.0.0` and `pnpm 12.15.0` produces the same failure (exit **1**).
Passing `--no-frontend` succeeds but the daemon serves no UI (`/frontend/*` returns 404 and
`/readyz` skips frontend readiness); `scripts/dev.sh:374-379`. `prepare_frontend` never offers to
download Node/pnpm, and if `frontend/dist/index.js` exists with a newer timestamp it does skip the
toolchain (`scripts/dev.sh:352-390`) — but nothing in the repo creates or downloads such a bundle.

**Concrete fix:** implement a user-space frontend toolchain bootstrap in `ensure_runtime`:
download pinned Node 26 (`node-v26.x-linux-x64.tar.xz`, verified with the official
`SHASUMS256.txt`/release digest) and pinned pnpm 12.29.0 (verified tarball/npm integrity) into
`$XDG_DATA_HOME/zerodeck/node`/`pnpm`, or fetch a checksum-verified prebuilt `frontend/dist` artifact
when available; only build when source is stale. Do not require Docker just to build the frontend.
Also update `doctor` to distinguish "frontend build possible via host toolchain", "via user-space
bundle", "needs download", and "will be skipped".

---

### DX-SCRIPTS-05 — P1 — `--native` still starts Docker for the frontend, contradicting its contract

**Evidence:** `scripts/dev.sh:64` documents `--native` as "Use host Blood matching ... and **never
start Docker**", and `docs/guides/quickstart.md:86-87` repeats that promise. But `prepare_frontend`
(`scripts/dev.sh:412-427`) only checks `command -v docker` and calls `docker image inspect`,
`docker build` and `docker run` without consulting `RUNTIME`/`MODE`. Native mode therefore starts
Docker (or attempts to) whenever host pnpm is absent or the checkout is read-only.

**Reproduction (Docker CLI mounted, daemon unreachable, `--native`):**

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/usr/bin:/bin \
  -e BLOOD_STD_STORE=/tmp/blood/std-store \
  -v /tmp/opencode/blood-tarball:/tmp/blood:ro \
  -v /usr/bin/docker:/usr/bin/docker:ro \
  -v "$PWD:/workspace:ro" -w /workspace \
  debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c \
  bash -c 'mkdir -p "$HOME" /tmp/devhome/bin /tmp/blood;
    for b in zerodeckd zerodeck zerodeckctl; do touch -d "+1 hour" "/tmp/devhome/bin/$b"; done;
    PATH=/tmp/blood:/usr/bin:/bin /workspace/scripts/dev.sh \
      --home /tmp/devhome --root /workspace --no-demo-plugin --no-cef-check --native setup'
```

Observed (exit code **1**):

```text
dev: binaries up to date in /tmp/devhome/bin
dev: building frontend (frontend/dist)...
dev: building dev image zerodeck-dev:local (Node/pnpm toolchain)...
DEPRECATED: The legacy builder is deprecated and will be removed in a future release.
            Install the buildx component to build images with BuildKit:
            https://docs.docker.com/go/buildx/

failed to connect to the docker API at unix:///var/run/docker.sock; check if the path is correct and if the daemon is running: dial unix /var/run/docker.sock: connect: no such file or directory
dev: error: failed to build zerodeck-dev:local
  next: install pnpm@12.29.0 or build the image manually
```

(For this test `/tmp/blood` and the dummy binaries were created inside the container; the real
`--no-frontend` native build in `zerodeck-dev:local` succeeds — see Q4.) The error does not say the
Docker daemon is unreachable; it says "failed to build zerodeck-dev:local" and suggests installing
pnpm.

**Concrete fix:** under `MODE=native` (or `RUNTIME=native`) never invoke Docker. Fail early in
`prepare_frontend` with a clear message (`frontend build requires host pnpm 12.29.0 + Node >= 26;
use --no-frontend, install pnpm, or use --docker`). Better, implement the user-space Node/pnpm path
from DX-SCRIPTS-04. Capture and surface actual `docker info` / `docker build` stderr when Docker is
chosen.

---

### DX-SCRIPTS-06 — P1 — Runtime detection collapses Docker "missing", "daemon down" and "permission denied", and gives unactionable errors

**Evidence:** `scripts/dev.sh:196-223`: `auto` uses `command -v docker >/dev/null 2>&1 && docker info
>/dev/null 2>&1` with no stderr capture, then emits the single generic reason
`no Blood 0.0.25 on PATH and no reachable Docker daemon`. Explicit `--docker` only says
`cannot reach the Docker daemon` (`scripts/dev.sh:201-203`). `doctor` reuses `choose_runtime` and prints
the same generic `[FAIL]` (`scripts/dev.sh:687-707`). The "next" suggestions always say
`install Blood ... or Docker (...), or pass --native/--docker`, even when the user already selected a
mode.

**Reproduction A — Docker CLI present, no daemon socket:**

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/usr/bin:/bin \
  -v /usr/bin/docker:/usr/bin/docker:ro \
  -v "$PWD:/workspace:ro" -w /workspace \
  zerodeck-dev:local \
  bash -c 'mkdir -p "$HOME"; /workspace/scripts/dev.sh --home /tmp/home setup --no-frontend --no-demo-plugin'
```

Observed (exit **1**):

```text
dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

With explicit `--docker` it reports only (exit **1**):

```text
dev: error: cannot reach the Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

**Reproduction B — Docker socket present but not accessible by the user (group permission denied):**

```sh
docker run --rm --user 1000:1000 \
  -e HOME=/tmp/h -e PATH=/usr/bin:/bin \
  -v /usr/bin/docker:/usr/bin/docker:ro \
  -v /var/run/docker.sock:/var/run/docker.sock \
  -v "$PWD:/workspace:ro" -w /workspace \
  zerodeck-dev:local \
  bash -c 'mkdir -p "$HOME"; docker info >/tmp/di 2>&1; echo docker_info_rc=$?;
    grep -m1 -i "permission\|denied" /tmp/di;
    /workspace/scripts/dev.sh --home /tmp/home setup --no-frontend --no-demo-plugin; echo rc=$?'
```

Observed (exit **1**):

```text
docker_info_rc=1
permission denied while trying to connect to the docker API at unix:///var/run/docker.sock
dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
rc=1
```

The `docker info` first line is `Client: Docker Engine ...` then the permission error; `choose_runtime`
discards all of it. `doctor` showed `[FAIL] no Blood 0.0.25 on PATH and no reachable Docker daemon`
and the same generic next hint, never naming the daemon/permission distinction.

**Concrete fix:** split detection into:
1. `command -v blood` + exact parsed `blood --version` match;
2. `command -v docker`;
3. `docker info` with captured stderr/exit; classify "daemon not running", "permission denied
   (`/var/run/docker.sock` group)", "CLI present but no daemon", "CLI absent";
4. print mode-appropriate remediation (e.g. `docker info`, `systemctl --user`/rootless/group note,
   `docker` install via user-space or Distrobox; do not suggest root package installs on SteamOS).
Never print `pass --native` to someone who already passed `--native`.

---

### DX-SCRIPTS-07 — P2 — First-run disk/network footprint is larger than the docs' ~5.6 GB and is not surfaced by the script

**Evidence:** docs quote ~5.6 GB in `docs/guides/troubleshooting.md:188-194` (4.03 GB
`zerodeck-dev:local` + 1.54 GB `zerodeck-blood-dev:0.0.25`). Those numbers match the sum of Docker's
displayed per-image sizes, but omit build cache, named volumes and pnpm/npm caches. The dev image
(`Dockerfile:180-204`) carries Playwright/Chromium (722 MB in `/ms-playwright`), Node modules
(141 MB in `/usr/local/lib/node_modules`), Blood (251 MB in `/opt/blood`), glibc sysroot (118 MB),
and tool binaries (249 MB in `/usr/local/bin`). `scripts/dev.sh` never prints an estimated size, disk
check, or confirmation before building these images.

**Reproduction:**

```sh
docker images | grep -E 'zerodeck-(blood-dev:0.0.25|dev:local)'
docker image inspect zerodeck-blood-dev:0.0.25 zerodeck-dev:local \
  --format '{{.RepoTags}} {{.Size}} bytes'
docker run --rm --entrypoint du zerodeck-dev:local -sh \
  /ms-playwright /usr/local/lib/node_modules /opt/blood /opt/glibc-sysroot /usr/local/bin
docker system df
```

Observed (host has shared audit/build activity; absolute total is not all from one clean run):

```text
zerodeck-blood-dev:0.0.25  273abe2fc353   1.54GB     414MB
zerodeck-dev:local         d4619b8bf33d   4.03GB     1.13GB
```

Inspect sizes: `413617288 bytes` (Blood dev image) + `1134326706 bytes` (dev image). `du` inside
the dev image: `722M /ms-playwright`, `141M /usr/local/lib/node_modules`, `251M /opt/blood`,
`118M /opt/glibc-sysroot`, `249M /usr/local/bin`. `docker system df` at audit time showed
`Images 24 total 25.74GB` (includes many other local images), `Build Cache 121 total 11.49GB`,
`Local Volumes 11 total 3.892GB` — evidence that a clean first Docker build can easily exceed the
5.6 GB image-only number.

Native path measured: Blood tarball **140,098,080 bytes (~133.6 MiB)**, extracted tree
**269,433,495 bytes (~257 MiB)** (`std-store` alone 209,642,949 bytes); fresh `blood pkg fetch` cache
**35 MB**. A future user-space Node/pnpm bootstrap would add Node 26 + pnpm + npm downloads; the
current Docker fallback additionally downloads npm packages into a temporary staged frontend on
every frontend rebuild because the container's pnpm store is not persisted (`scripts/dev.sh:421-427`).

**Concrete fix:** before building missing images, print estimated image sizes and check free space on
the Docker data root; prefer `--no-frontend`/prebuilt frontend and/or a rootless/user-space path when
disk is tight; reuse a persistent pnpm store volume in the Docker frontend build; document total
first-run disk including build cache/volumes, not just final image sizes.

---

### DX-SCRIPTS-08 — P2 — CI never exercises the clean-host bootstrap or Docker failure modes

**Evidence:** `.github/workflows/ci.yml:137-141` runs `just check-python` then
`just dev-smoke` in the `python` job, which uses `./.github/actions/dev-image` (the full
`zerodeck-dev:local` image with native Blood, Node and pnpm already installed). `justfile:84-86`
defines `dev-smoke: {{ dev }} just _dev-smoke`; `justfile:752-754` runs
`bash scripts/tests/dev-smoke.sh`, and `scripts/tests/dev-smoke.sh:9-14` is explicitly documented as
"Inside the dev image (native Blood + Node/pnpm...)" or "Host with Docker and
`zerodeck-blood-dev:<pin>-verify` + `zerodeck-dev:local` images". `scripts/tests/dev-options.sh`
only checks argument parsing and `clean` safety; its `doctor` check accepts exit 0 or 1 and passes
`--native` (`scripts/tests/dev-options.sh:44-54`). No test runs `dev.sh` on a host without Blood,
without Docker, or with an unreachable/denied Docker socket.

**Reproduction evidence:** running the checked-in option test passes, but it cannot catch the
failures in DX-SCRIPTS-01/03/05/06:

```sh
bash scripts/tests/dev-options.sh; echo rc=$?
```

Observed: `dev-options: PASS`, exit **0**.

**Concrete fix:** add CI matrix tests that (a) run `dev.sh --help`/`dev` alias/`doctor` in a bare
`debian:bookworm-slim`-like container with no Blood/Docker, (b) run `dev.sh` with a fake Docker CLI
and no socket, (c) run with a socket present but inaccessible, (d) verify `--native` never invokes
Docker (e.g. poison Docker in `PATH` or use a wrapper that logs invocations), and (e) verify the
user-space Blood install path with checksum tampering rejected. Keep the full native smoke test in
the dev image as the happy-path test.

---

### DX-SCRIPTS-09 — P2 — `doctor` and `prepare_all` do not preflight several hard prerequisites

**Evidence:** `scripts/dev.sh:709-734` checks `python3 >= 3.10` and `libsodium.so.23` (as a
non-blocking `[warn]`). It does not check `clang >= 16`, `lld`, OpenSSL headers/libs, sodium headers,
`git` (only reports git working tree status at `scripts/dev.sh:771-782`), `curl`/`wget` (only
discovered in `launch_daemon` via `pick_http_tool` at `scripts/dev.sh:527-533`), or `flock` (only a
warning at `scripts/dev.sh:246-250`). `prepare_all` (`scripts/dev.sh:488-499`) calls `choose_runtime`,
`init_cache`, `prepare_binaries`, `prepare_frontend`, etc. without a unified preflight; a missing
`python3` or `curl` is discovered only after binaries/frontend may have been built. `doctor` treats
missing runtime libsodium as `[warn]` even though docs say `zerodeckctl` dynamically links it
(`docs/guides/quickstart.md:30-32`), and its exit status can be 0 with that warning.

**Reproduction:** in the minimal container, `doctor` (exit **1**) showed:

```text
Runtime
  [FAIL] no Blood 0.0.25 on PATH and no reachable Docker daemon

Prerequisites
  [FAIL] python3 not found (need >= 3.10 for the Python worker host)
  [warn] frontend toolchain: pnpm 12.29.0 not found and zerodeck-dev:local image absent
  [warn] libsodium.so.23 not found (zerodeckctl needs libsodium)
  [ok]   port 1337 is free on 127.0.0.1
  ...
doctor: blocking prerequisite missing (see [FAIL] above)
```

(Full command was the same non-root minimal Debian invocation with `doctor` instead of `setup`.)
No line told the user that Clang/OpenSSL/libsodium-dev/git are missing for a native build.

**Concrete fix:** centralize a `preflight` used by `setup`/`run`/`doctor`; for native mode validate
`clang` version, `lld`, OpenSSL/sodium headers+libs, `git`, `python3`, `curl`/`wget`, `flock`, and
`libsodium.so.23`; separate blocking vs optional checks with mode-aware remediation. Run preflight
before expensive `blood pkg fetch`/builds.

---

### DX-SCRIPTS-10 — P2 — `PNPM_VERSION` is duplicated in `dev.sh` and not checked by `lint-infra`

**Evidence:** `scripts/dev.sh:17` hard-codes `PNPM_VERSION="12.29.0"`. `justfile:985-1005`
(`_toolchain-sync`) checks `Dockerfile`/workflows against `package.json`'s `packageManager`, but not
`scripts/dev.sh`. `tools/blood-pin.py:316-324` only checks that `scripts/dev.sh` references
`BLOOD_VERSION`/`tools/blood/toolchain.env`; it does not check pnpm. A future `packageManager` bump
would leave `dev.sh` rejecting the correct host pnpm and printing a stale version.

**Reproduction:**

```sh
grep -n 'PNPM_VERSION' scripts/dev.sh | head
grep -n 'PNPM_VERSION' justfile tools/blood-pin.py
```

Observed: `scripts/dev.sh:17:PNPM_VERSION="12.29.0"`; the justfile/tool only look at `package.json`,
`Dockerfile`, `.github` and `BLOOD_VERSION` (no `dev.sh` pnpm assertion).

**Concrete fix:** read the pnpm version from `package.json` (`packageManager`) or a single source
file in `dev.sh`/Blood tooling and extend `tools/blood-pin.py check`/`_toolchain-sync` to assert every
consumer, including `scripts/dev.sh`, matches it.

---

## 1. Inventory (scripts, tools, and infrastructure)

Line counts from `wc -l` at `8ec5d22`. "Bootstrap?" = runs before Blood exists / is needed to obtain
or build it. "CLI?" = should become a Blood CLI subcommand.

### Entrypoints and tests

| Path | Lines | Purpose / caller | External deps | Role |
|---|---:|---|---|---|
| `scripts/dev.sh` | 883 | Unified local entrypoint: `run`/`setup`/`doctor`/`logs`/`clean`/`check`; called directly, `just dev`, `dev-run.sh`, `dev-smoke.sh` | bash 4+ (`/dev/tcp`, `exec {fd}>`), coreutils (`mkdir`, `cp`, `rm`, `chmod`, `tail`, `sleep`, `kill`, `id`, `tr`), `find`, `sed`, `awk`, `realpath` or `readlink`, `ps`; optional `flock`; runtime requires `python3` >= 3.10, `curl` or `wget`, `blood`/`docker`, `node`/`pnpm` for frontend, `git` via Blood pkg fetch | Bootstrap + CLI |
| `scripts/dev-run.sh` | 7 | Compatibility shim: `exec dev.sh run "$@"`; called by legacy users/docs | bash | Bootstrap shim |
| `scripts/qam-auth-probe.sh` | 38 | Manual QA probe for QAM Polkit state; reads PKexec/DBUS/files; called by developer manually | bash, `id`, optional `pkexec`, `/home/.zerodeck/bin/zerodeck-authorize`, `/etc/polkit-1/actions/com.zerodeck.admin.policy`; no network | CI/QA only |
| `scripts/tests/dev-options.sh` | 128 | Fast parser/safety tests for `dev.sh` (`--help`, flag validation, unsafe `clean` paths, fake daemon kill); called by `dev-smoke.sh` and manually | bash, `mktemp`, `mkdir`, `rm`, `sleep`, `kill`, optional C compiler (`cc`/`clang`/`gcc`) or `install` fallback; no Blood/Docker | CI test |
| `scripts/tests/dev-smoke.sh` | 167 | End-to-end smoke of `dev.sh --build-only` and daemon (`/healthz`, `/readyz`, `/frontend/index.js`, `zd status/doctor`, SIGTERM); called by `just dev-smoke` and manual | bash, `mktemp`, `curl` or `wget`, `awk`, `sleep`, `tail`, `grep`, `dev.sh`; if Docker mode requires Docker + `zerodeck-blood-dev`/`zerodeck-dev:local`; otherwise runs inside dev image | CI test |

### Tools (shell, Python, Blood apps)

| Path | Lines | Purpose / caller | External deps | Role |
|---|---:|---|---|---|
| `tools/check-symbol-floor.sh` | 222 | Enforces ELF `GLIBC <= 2.36`, `OPENSSL <= 3.0.9`, no `GLIBCXX` against runtime ABI floor; called by `just lint-infra`? (Dockerfile `blood-builder` and `just _check-symbol-floor`/`_check-runtime`) | bash, `awk`, `readelf` (binutils); reads binaries or `--stdin`; no network | CI/release only |
| `tools/check-sysroot-sync.sh` | 86 | Fails if `Dockerfile` and `tools/blood/Dockerfile` glibc-sysroot stages/blocks diverge; called by `just lint-infra` | bash, `awk`, `sed`, `diff`, `mktemp`, `rm` | CI only |
| `tools/blood/glibc-sysroot-clang` | 13 | `/bin/sh` wrapper used as `BLOOD_CC` in images; forces `/usr/bin/clang --sysroot=/opt/glibc-sysroot --gcc-toolchain=...` | `/bin/sh`, `/usr/bin/clang`; no network | Bootstrap/build image only |
| `tools/blood-pin.py` | 896 | Single source of truth for pin: `show`, `check` drift, `upgrade`, `sync-licenses`; called by `just blood-pin*`, `just _toolchain-sync`, tests | `python3` >= 3.10 stdlib; network (`urllib` to GitHub) only for `upgrade` unless `--sums-file`/`--commit` supplied | CI/bootstrap tooling |
| `tools/fuzz-check.py` | 161 | Runs a Blood fuzz/seed command, parses summary, fails on 0 executed/failed/refused; called by `just _fuzz`/`_fuzz-all`/CI | Python 3 stdlib, `subprocess` + `blood test`; no network | CI/test harness |
| `tools/test-harness.py` | 356 | Wraps `blood test`, exposes `BLOOD_TEST_SKIP_V1` markers, classifies/allowlists runtime skips; called by `just _blood-test`/CI | Python 3 stdlib, `subprocess` + `blood test`; no network | CI/test harness |
| `tools/test-check-symbol-floor.py` | 138 | Unit tests for `check-symbol-floor.sh` using `--stdin` fixtures; called by `just _policy-check` | Python 3 stdlib, `subprocess`, local shell script; no network | CI test |
| `tools/test-fuzz-check.py` | 214 | Unit/integration tests for `fuzz-check.py`; called by `just _tools-tests` | Python 3 stdlib, `subprocess`; invokes local script/Blood fixture; no network | CI test |
| `tools/test-test-harness.py` | 357 | Unit tests for `test-harness.py`; called by `just _tools-tests` | Python 3 stdlib, `subprocess`; no network | CI test |
| `tools/test-blood-pin.py` | 744 | Unit tests for `blood-pin.py`; called by `just _tools-tests` | Python 3 stdlib, `subprocess`, temp dirs; no network | CI test |
| `tools/dto-gen/*.blood` | 1,484 total | Blood DTO generator (`dto_gen` + parser/order/render/property tests); built by `just _dto-check/_dto-update` | Blood compiler; reads `contracts/dto/*.json`; writes TS | Blood app |
| `tools/blood/Dockerfile` | 168 | Builds pinned `zerodeck-blood-dev:<version>` from Ubuntu 26.04 + bookworm sysroot + Blood + gh; used by `dev.sh ensure_blood_image`, `just setup`, CI action | Docker BuildKit, network apt/curl, SHA-256 for Blood/gh, digest base images | Bootstrap/CI infra |
| `tools/blood/toolchain.env` | 9 | Pin data: version, amd64/arm64 SHA-256, commit | none (sourced by shell/Docker) | Data |
| `tools/blood/README.md` | 276 | Documentation for image/native install; not executable | none | Docs |

### Task/CI/infrastructure surface

| Path | Lines | Purpose / caller | External deps | Role |
|---|---:|---|---|---|
| `justfile` | 1,113 | 63 recipes; default Docker wrapper (`docker compose run --rm ... dev`) or local when `ZERODECK_NATIVE=1` or `ZERODECK_IN_CONTAINER`; `just dev` forwards to `dev.sh run` | `just` 1.59.0, bash, Docker + Compose v2 (default), `python3`, `node`/`pnpm`, `curl`, `tar`, `awk`, `sed`, `find`, `stat`, `chown`, `readelf`; Docker images for actionlint/zizmor/hadolint and python matrix; invokes many `deploy/**` scripts | Bootstrap/CI infra |
| `Dockerfile` | 317 | Multi-stage images (`blood`, `toolchain`, `dev`, `fuzz`, `frontend-*`, `blood-builder`, `runtime`) | Docker BuildKit, apt, curl, npm, uv, Playwright, pinned base digests, SHA-256 for tool tarballs, Blood tarball | Bootstrap/CI infra |
| `compose.yaml` | 165 | Services `zerodeckd` (runtime), `dev`, `daemon`, `fuzz`, `privileged-test`; volumes/caches | Docker Compose v2, profiles, images built from Dockerfile | Bootstrap/CI infra |
| `workspace.blood` | 13 | Blood workspace members/grants and toolchain `"0.0.25"` | Blood compiler | Data |
| `.github/actions/blood-image/action.yml` | 72 | CI cache + build pinned Blood image | GitHub Actions (pinned SHAs), Docker Buildx, `tools/blood/toolchain.env` | CI only |
| `.github/actions/dev-image/action.yml` | 112 | CI build `dev`/`fuzz` image, installs `just@1.59.0`, cache dirs outside checkout | GitHub Actions, Docker Buildx, `pnpm-store` cache key | CI only |
| `.github/actions/web-deps/action.yml` | 77 | Website/frontend deps in CI with pinned pnpm 12.29.0 | GitHub Actions, Node/pnpm | CI only |
| `.github/workflows/ci.yml` | 296 | Required jobs `blood`, `infra`, `python`, `frontend`, `website`, `docker`, plus `lifecycle`, `privileged`; calls `just` recipes | GitHub Actions, `just`, Docker, QEMU? no; see file | CI only |
| `.github/workflows/{channels,preview,qualify-release,release,release-pipeline,fuzz-nightly,pages,pr-lint}.yml` | 1,783 total | Release/signing/preview/qualification/fuzz/pages/PR lint; mostly `just release`, `just`, `gh`, `jq` on runner | GitHub Actions, secrets, Docker, `just`, `gh`, `jq` | CI only |

Notes on dependencies: none of the owned scripts use `jq`; `jq` appears only in preview/release
workflows on GitHub runners. `scripts/dev.sh` does not invoke `git` directly for build (Blood's
`pkg fetch` does); `doctor` uses `git` only for status. All shell scripts are `bash` except
`tools/blood/glibc-sysroot-clang` (`/bin/sh`).

---

## 2. Dev entrypoint UX

### Current CLI surface (`./scripts/dev.sh --help`, verbatim, exit 0)

```text
Usage:
  ./scripts/dev.sh [GLOBAL OPTIONS] [run|setup|doctor|logs|clean|check] [OPTIONS]
  ./scripts/dev.sh [run] [options]   build, prepare and run ZeroDeck locally
  ./scripts/dev.sh setup [options]   prepare toolchain, cache, binaries, frontend and dev home
  ./scripts/dev.sh doctor [options]  show an environment diagnostics report
  ./scripts/dev.sh logs [-f]         show (or follow) the dev daemon log
  ./scripts/dev.sh clean [--yes]     stop the dev daemon and remove the dev home
  ./scripts/dev.sh check             run blood check and available policy gates
  ./scripts/dev.sh --help            show this help

Global options (accepted before or after the subcommand, by every subcommand):
  --root DIR          Repository root containing workspace.blood (default: script parent)
  --home DIR          Dev home directory (default: <repo>/.dev-home)
  -h, --help          Show this help

Run/setup options:
  --port N            Loopback port for zerodeckd (default: 1337 or $SERVER_PORT; run, setup, doctor)
  --no-frontend       Skip building frontend/dist (run, setup)
  --no-demo-plugin    Do not install the ci-echo fixture into <home>/plugins (run, setup)
  --no-cef-check      Skip the Steam/CEF preflight line before launch (run, setup)
  --force-rebuild     Rebuild binaries and frontend even when up to date (run, setup)
  --rebuild           Alias for --force-rebuild (run, setup)
  --docker            Use the pinned Blood Docker image even if host Blood exists (run, setup, check, doctor)
  --native            Use host Blood matching tools/blood/toolchain.env and never start Docker (run, setup, check, doctor)

Run options:
  --build-only        Prepare everything and exit without launching zerodeckd
  --check             Legacy dev-run.sh option: run `check` instead of launching

Logs options:
  -f, --follow        Follow the daemon log

Clean options:
  -y, --yes           Do not prompt before removing the dev home

Options are validated against the selected subcommand; incompatible flags exit 2.
```

**Subcommands:** `run` (default), `setup`, `doctor`, `logs`, `clean`, `check`.

**Exit codes observed/implemented:**

| Situation | Exit code | Source |
|---|---:|---|
| `-h`/`--help`, valid successful run/setup/doctor/logs/clean/check | 0 | `scripts/dev.sh:130`, 851-883; daemon exit status propagated at 680-684 |
| Runtime missing/unreachable, build/fetch/install failure, unsafe `clean` path, missing `logs` file | 1 | `die()` at `scripts/dev.sh:80-86` |
| Unknown option/subcommand, missing option value, invalid port, flag invalid for chosen subcommand | 2 | `die_usage()` at `scripts/dev.sh:88-92` |
| `./scripts/dev` (no such file at this revision) | 127 | shell error observed |
| `doctor` with any `[FAIL]` (runtime or Python missing/old) | 1 | `scripts/dev.sh:784-786` |

**Other options/behaviors:** `--version` is not supported (`unknown option: --version`, exit 2);
global options are accepted before or after the subcommand; `--docker/--native` only for
`run|setup|check|doctor`; `--build-only`/`--check` only for `run`; `-f/--follow` only for `logs`;
`-y/--yes` only for `clean`.

**What a contributor sees after clone:** `scripts/` has no `dev` entry and no directory `scripts/dev/`;
`./scripts/dev` fails with exit 127; `./scripts/dev.sh --help` and `./scripts/dev-run.sh --help` both
exit 0; `./scripts/dev.sh` with no runtime exits 1 with the message in DX-SCRIPTS-01; `./scripts/dev.sh
doctor` exits 1 in a bare environment and lists only runtime/Python as FAIL, frontend/sodium as WARN.
`just` is optional for `dev.sh` itself, but most `just` recipes require Docker (or
`ZERODECK_NATIVE=1` plus host toolchain) and are not needed for `dev.sh`.

---

## 3. Runtime detection and an `ensure_runtime` design

### Exact `choose_runtime` behavior (`scripts/dev.sh:178-230`)

| Situation | Mode | Result |
|---|---|---|
| No `blood` on `PATH` | `auto` | If `docker` absent or `docker info` fails: `RUNTIME_REASON="no Blood 0.0.25 on PATH and no reachable Docker daemon"`, exit 1 via `prepare_all`/`run_check` |
| No `blood` | `native` | `--native requires Blood 0.0.25 on PATH`, exit 1 |
| `blood` version mismatch (e.g. `blood 0.0.24`) | `auto` | Warning `host blood is "blood 0.0.24" (expected 0.0.25); preferring Docker`; then falls through to Docker probe; if no usable Docker, generic error |
| `blood` version mismatch | `native` | `host blood is 'blood 0.0.24', need 0.0.25`, exit 1 |
| Any mode | `--docker` with no `docker` binary | `--docker requires Docker`, exit 1 |
| Any mode | `--docker` with `docker` binary but `docker info` fails | `cannot reach the Docker daemon`, exit 1 (no stderr, no distinction absent daemon vs permission denied) |
| `auto`, Docker CLI present, daemon down | `auto` | Same generic "no Blood ... and no reachable Docker daemon", exit 1 |
| `auto`, Docker CLI present, socket permission denied | `auto` | Same generic error, exit 1; `docker info` stderr discarded |
| Inside a container (`ZERODECK_IN_CONTAINER=1` or `/.dockerenv`) | any | No special branch in `dev.sh`; `ZERODECK_IN_CONTAINER` is ignored. Inside `zerodeck-dev:local`/`zerodeck-blood-dev:0.0.25` the image's `/opt/blood/bin/blood` is found and native mode is selected; inside a bare container without Blood/Docker the generic error remains |
| Host `blood` matching version | `auto`/`native` | Native selected (version check is a substring match: `[[ "$bv" == *"${BLOOD_VERSION}"* ]]`, so `blood 0.0.250` or any string containing `0.0.25` would pass) |

**Error actionability:** for a user with Docker installed but not usable, the auto message does not
distinguish "Docker binary missing", "daemon not running", or "permission denied (not in `docker`
group)". `--docker` improves the wording to "cannot reach the Docker daemon" but still hides the
underlying `docker info` error and gives no group/daemon fix. `doctor` repeats the generic reason.
Also `--native`/`--docker` failures append "or pass --native/--docker" even though the mode is already
selected. `choose_runtime` does not check Podman/rootless alternatives.

### What a real `ensure_runtime` (pinned Blood in `~/.local` / XDG) needs

1. **Version/identity check**: parse `blood --version` first line exactly (e.g. token `0.0.25`), not
   substring; verify `BLOOD_STD_STORE` exists and matches the installed prefix; avoid accepting
   unrelated `blood` builds.
2. **Install prefix**: `$XDG_DATA_HOME/zerodeck/blood/0.0.25` (fallback
   `~/.local/share/zerodeck/blood/0.0.25`), with `bin/blood`, `std-store/`, optional
   `share/blood/migrations`, `LICENSE`, `THIRD-PARTY-NOTICES.md`. Keep versions side-by-side and
   update an atomically-replaced symlink/current marker only after verification.
3. **Download + integrity**: need `curl` or `wget` (or Python `urllib`); select archive by
   `uname -m` (`x86_64`/`aarch64`), URL
   `https://github.com/anomalyco/blood/releases/download/v${BLOOD_VERSION}/blood-${BLOOD_VERSION}-linux-${arch}.tar.gz`;
   download to `mktemp -d` under `$XDG_CACHE_HOME`/tmp; verify `BLOOD_SHA256_AMD64`/`BLOOD_SHA256_ARM64`
   from `tools/blood/toolchain.env` with `sha256sum -c` before extraction; fail closed on mismatch;
   support `ZERODECK_BLOOD_TARBALL`/cache for offline installs; never `curl | sh`, never write to
   system paths.
4. **Safe extraction**: `tar -xzf` into temp, reject/ignore absolute or `..` entries (prefer extracting
   only expected `blood`/`blood-dev`/`std-store`/`share/migrations`/licenses), find the `blood` binary
   (`blood` layout: top-level `blood`, `std-store/`, `share/`, `blood-dev`), install binary `0755`,
   copy `std-store` recursively (`cp -a`), remove temp on exit; verify installed
   `BLOOD_STD_STORE=<prefix>/std-store <prefix>/bin/blood --version` before use.
5. **Compile prerequisites — the blocker**: the Blood binary alone is not enough for `blood build`.
   Stock SteamOS lacks (and SteamOS updates wipe) the system development packages that
   `tools/blood/Dockerfile:57-68` installs:
   - Clang >= 16 (the pinned image uses Clang 21.1.8; Blood emits an error recommending
     `sudo apt/dnf/pacman install clang lld` if absent);
   - `lld`/`ld.lld` linker;
   - `libc6-dev`/glibc headers and kernel headers (`linux-libc-dev`);
   - `libsodium-dev` headers and linker library (`sodium.h`, `libsodium.so`; `trust_crypto` links
     `libsodium`);
   - `libssl-dev` headers and linker libraries (`openssl/*.h`, `libssl.so`, `libcrypto.so`;
     `tls_native` links `ssl`/`crypto`);
   - `binutils` (`readelf`) for the symbol-floor gate; `git` for `blood pkg fetch`; `tar`,
     `sha256sum`; bash/coreutils/findutils/sed/awk.
   A user-space-only install must therefore either bundle a compatible Clang/lld + headers/libs/sysroot
   in XDG (essentially rebuild the `tools/blood/Dockerfile` environment in user space, with a
   `BLOOD_CC` wrapper and `BLOOD_DIRECT_LD=0` to avoid leaking host glibc/OpenSSL) or refuse native
   compile and direct the user to Docker/Distrobox/remote build. Merely extracting the tarball into
   `~/.local` cannot compile ZeroDeck on stock SteamOS without root.
6. **Runtime prerequisites for native**: `python3 >= 3.10` (worker host), runtime `libsodium.so.23`
   (needed by `zerodeckctl`, per docs/troubleshooting; `doctor` only warns), `libssl3`, `curl` or
   `wget`, `flock` (optional but lock is used for cache serialization; stock util-linux usually has
   it but script only warns), `ps`/`procps`.
7. **Cache placement/locking**: Blood rejects a cache inside the checkout and a cache owned by
   another UID. Use `$XDG_CACHE_HOME/zerodeck/blood` (fallback `$HOME/.cache/zerodeck/blood` or keep
   `$HOME/.cache/blood` compatible), resolve with `realpath` and assert it is not under `$ROOT`;
   create owned by the invoking user; serialize with `flock` on a lock file beside the cache (e.g.
   `<cache-parent>/zerodeck-dev.lock`, timeout, clear error) and release on error; never share with
   root/another UID. Do not create cache dirs via a root Docker bind mount.
8. **Shell environment/rc files**: for the current process, export `PATH="$prefix/bin:$PATH"` and
   `BLOOD_STD_STORE="$prefix/std-store"` only. To persist, either generate a small sourced env file
   (e.g. `~/.config/zerodeck/env`) and document `source` it, or ask before editing shell rc files:
   `~/.profile` (POSIX login), `~/.bash_profile`/`~/.bashrc` (Konsole/bash on Steam Deck),
   `~/.zshrc`/`$ZDOTDIR/.zshrc`, `~/.config/fish/conf.d/zerodeck.fish`; use idempotent marker blocks,
   back up existing files, create parent dirs with user ownership, never overwrite unrelated lines,
   and do not fail if a file is unwritable. Also mention `BLOOD_CACHE_DIR` only if non-default.
9. **Frontend/runtime bootstrap**: separately handle Node >= 26 + pnpm 12.29.0 in user space with
   checksummed downloads or a prebuilt `frontend/dist`; otherwise `ensure_runtime` still leaves the
   default `dev.sh run` failing at `prepare_frontend` (DX-SCRIPTS-04/05). Docker fallback remains the
   only supported way to get all toolchains without system packages today.

---

## 4. Is a fully user-space run feasible on stock SteamOS without root?

**Short answer: partially for the compiler binary, no for building ZeroDeck from source.**

- Extraction + `blood --version` works as non-root in a minimal Debian container with only the
  tarball and `BLOOD_STD_STORE` (`blood 0.0.25 (store vintage #e480e909)`, exit **0**). The tarball is
  140,098,080 bytes; extracted tree is 269,433,495 bytes (258 MiB `du -sh`), `std-store` 200 MiB.
  `blood --version` even succeeds without `BLOOD_STD_STORE`, so version checks alone do not prove a
  usable install.
- `blood pkg fetch` requires `git` + network (or a warm cache). In minimal Debian without git:
  `pkg: git executable not found (set BLOOD_GIT to an absolute path)`, exit **1**. In the pinned image
  with fresh cache it succeeds (`pkg: 6 verified dependencies`, exit **0**) and writes ~35 MB.
- `blood build daemon.main` requires Clang >= 16 and the C development surface above. In the minimal
  container with templates explicitly setting `BLOOD_CC=/nonexistent/clang` the build fails with exit
  **1** and the hint recommending `sudo apt install clang lld` / `sudo dnf` / `sudo pacman`; with
  `zerodeck-blood-dev:0.0.25` (which has Clang 21.1.8, lld 21.1.8, libsodium-dev, libssl-dev, glibc
  sysroot), a non-root native `dev.sh --home /tmp/home --no-frontend --no-demo-plugin --no-cef-check
  setup` inside the dev image builds all three binaries and exits **0**:

  ```text
  PATH=/opt/blood/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
  blood 0.0.25 (store vintage #e480e909)
  dev: building zerodeckd, zerodeck and zerodeckctl (native)...
  pkg: 6 verified dependencies
  ok: built daemon.main -> /tmp/home/bin/zerodeckd
  ok: built zerodeck_cli.main -> /tmp/home/bin/zerodeck
  ok: built controller.main -> /tmp/home/bin/zerodeckctl
  dev: built binaries in /tmp/home/bin
  dev: frontend build skipped (--no-frontend)
  dev: demo plugin skipped (--no-demo-plugin)
  dev: setup complete. Run ./scripts/dev.sh to launch, or source /tmp/home/dev.env
  rc=0
  ```

- The pinned image proves the compiler works when the system packages are present; it does not make
  them available on the host. Those packages are installed only through Docker (`Dockerfile:25-47,
  133-139`; `tools/blood/Dockerfile:37-43,57-68`) or system package managers (disallowed on SteamOS
  immutable root). The native path also links against host glibc/OpenSSL rather than the pinned
  bookworm sysroot; docs (`tools/blood/README.md:69-72`) accordingly say to use the container for
  release/ABI-floor builds.
- Conclusion: a "download Blood tarball into `~/.local` and run" design can give you the Blood CLI
  and `blood --version`, but it cannot honestly promise `./scripts/dev.sh` on a stock SteamOS host
  without either (a) a bundled user-space C/C++ toolchain + sysroot + OpenSSL/libsodium dev files, (b)
  an already-running Docker daemon/container path, or (c) a prebuilt binary bundle produced elsewhere
  (the troubleshooting guide's "Option B — build on another machine and copy binaries"). The script
  should state this instead of implying Blood-only is sufficient.

---

## 5. Frontend build and disk budget

**What `prepare_frontend` requires (`scripts/dev.sh:340-437`):**

- Host path (`host_pnpm_ok && -w ROOT`): `node` on PATH with major **>= 26**, `pnpm --version ==
  12.29.0` exactly; if `frontend/node_modules` missing, runs
  `pnpm install --frozen-lockfile --filter @zerodeck/frontend... --config.confirmModulesPurge=false`;
  then `pnpm --dir frontend build`. Downloads npm packages from the registry on first run and uses
  `pnpm-lock.yaml` integrity.
- Host path with read-only checkout (`host_pnpm_ok` but `-w ROOT` false): stages sources into
  `<home>/frontend-src`, installs/builds there, copies `frontend/dist` to `<home>/frontend-dist`,
  then removes stage. This still requires host Node/pnpm.
- Docker fallback (host toolchain absent or checkout read-only without host pnpm): requires `docker`
  binary; if `zerodeck-dev:local` is missing, runs `docker build --target dev ...` (4.03 GB image),
  stages sources and runs `pnpm install ... && pnpm --dir frontend build` inside the container as the
  invoking UID. It does not persist the container's pnpm store between runs (`scripts/dev.sh:421-427`).
- `--no-frontend`: skips everything and sets `FRONTEND_EXPECTED=0`; daemon runs without
  `/frontend/*` assets and readiness does not require frontend.
- `frontend_stale` (`scripts/dev.sh:352-362`): skips rebuild if `<out>/index.js` exists and is newer
  than `frontend/src`, `frontend/scripts`, `frontend/package.json`, `frontend/vite.config.ts`,
  `frontend/tsconfig.json`, `pnpm-lock.yaml`. A prebuilt `frontend/dist` supplied manually would avoid
  Node/pnpm, but the repo/CI does not ship one (`frontend/dist/` is gitignored; no download step).

**Zero-Node/pnpm paths today:** (1) Docker `zerodeck-dev:local` (requires a usable Docker daemon and
4.03 GB image / build); (2) `--no-frontend` (no UI bundle); (3) manually placing a prebuilt
`frontend/dist` whose `index.js` is newer than the listed sources (not automated). There is no
scripted user-space Node/pnpm tarball download and no prebuilt artifact download.

**Size (disk budget):**

- Docs' ~5.6 GB (`docs/guides/troubleshooting.md:188-192`) matches the sum of Docker's displayed
  per-image sizes: `zerodeck-blood-dev:0.0.25` **1.54 GB** + `zerodeck-dev:local` **4.03 GB** =
  **5.57 GB**. Docker's `docker image inspect .Size` (content size) is smaller: **413,617,288 bytes**
  (~0.41 GB) and **1,134,326,706 bytes** (~1.13 GB), total ~1.54 GB; shared base layers and per-image
  accounting explain the display difference. Either way, build cache and named volumes are extra:
  on this audit host `docker system df` showed `Build Cache 121 total 11.49 GB` and `Local Volumes
  11 total 3.892 GB` (shared across unrelated local images/tests, not a clean first run), and the dev
  image unpacks 722 MB Playwright/Chromium + 141 MB node modules + 251 MB Blood + 118 MB sysroot +
  249 MB binaries. Plan for >5.6 GB free on a 64 GB Deck, especially with Docker build cache.
- `--no-frontend` avoids the 4.03 GB dev image during `dev.sh` (only the 1.54 GB Blood image is needed);
  native Blood + prebuilt frontend avoids images entirely but needs the compiler/linker/libs above.
- Native tarball download is ~134 MB (140,098,080 bytes); extraction ~257 MiB; `blood pkg fetch` ~35 MB
  cache; a user-space Node 26/pnpm 12.29.0 bootstrap would add its download/extraction and npm
  `node_modules` (not implemented).

---

## 6. Network, offline behavior and checksum verification

### First-run download sequence

- **Clean stock Deck with no Docker/Blood:** exits immediately; downloads nothing.
- **Docker path, images absent** (`scripts/dev.sh:263-270`, `415-420`): builds
  `zerodeck-blood-dev:0.0.25` from `tools/blood/Dockerfile` (base `ubuntu:26.04` + `debian:bookworm-slim`
  pulls, apt packages, Blood tarball ~134 MB, gh tarball ~40 MB; displayed image size 1.54 GB) and
  `zerodeck-dev:local` from `Dockerfile` target `dev` (base node:26 + uv, debian/ubuntu, apt packages,
  Node 26 ~351 MB image / Node modules, pnpm/pyright/Playwright npm global installs, Playwright
  Chromium, just/git-cliff/gh tarballs; displayed image size 4.03 GB). Then
  `blood pkg fetch` downloads locked Blood packages (fresh cache ~35 MB; `pkg: 6 verified
  dependencies`) and `pnpm install` downloads frontend dependencies from npm using
  `pnpm-lock.yaml` (and again on each frontend rebuild in Docker because no pnpm store is mounted
  into the temporary stage).
- **Native Blood path (if manually installed):** Blood tarball ~134 MB; `blood pkg fetch` ~35 MB once
  online requiring `git`; frontend still requires host pnpm (`pnpm install` downloads npm packages) or
  Docker dev image; `python3`+worker code is in repo/git.

### Is `blood pkg fetch` required once online?

Yes. `scripts/dev.sh:325` calls `run_blood pkg fetch` before every binary build that is needed, and
`run_check` does so at `scripts/dev.sh:510`. With a cold cache `blood build` fails with
`missing or invalid package provenance receipt ... run blood pkg fetch`; the pinned README documents
that `BLOOD_OFFLINE=1` works only after a warm cache (`tools/blood/README.md` cache section). The
script has no offline detection and does not set `BLOOD_OFFLINE=1` automatically; on an offline Deck
with a warm cache the unconditional `blood pkg fetch` may still attempt network unless the user sets
`BLOOD_OFFLINE=1`. Cache location is `$ZERODECK_BLOOD_CACHE`/`$XDG_CACHE_HOME/blood`/
`$HOME/.cache/blood` (`scripts/dev.sh:232-245`), deliberately outside the checkout; `flock` lock is
`<cache-parent>/zerodeck-dev.lock` (`247-249`). `package.lock` pins commits and blake3 hashes for six
Blood packages (`html`, `http`, `schedule`, `tls`, `tls.io`, `verify`).

### Checksum verification coverage

| Artifact / download | Verified? | Evidence |
|---|---|---|
| Base `ubuntu:26.04`, `debian:bookworm-slim`, `node:26-bookworm-slim`, `uv` images | Yes, digest-pinned (`@sha256:...`) | `Dockerfile:20-33,256`; `tools/blood/Dockerfile:36,45`; `just _toolchain-sync` checks `Dockerfile`/`tools/blood/Dockerfile` external FROM digests (`justfile:1000-1007`) |
| Blood tarball | Yes, SHA-256 from `tools/blood/toolchain.env`, fail-closed | `tools/blood/Dockerfile:99-102`; `Dockerfile:79-81`; independent download matched `0c5e...e84` |
| `gh` tarball | Yes, SHA-256 pinned | `tools/blood/Dockerfile:49-51,127-140`; `Dockerfile:125-127,169-172` |
| `just`, `git-cliff` tarballs | Yes, SHA-256 pinned | `Dockerfile:153-173` |
| Blood packages | Yes (commit + blake3 hash in `package.lock`; fetch says `6 verified dependencies`) | `package.lock:1-61`; fresh fetch output |
| npm packages via `pnpm install` | Yes via `pnpm-lock.yaml` integrity + `--frozen-lockfile` | `pnpm-lock.yaml`; `scripts/dev.sh:395,403,424` |
| Global npm installs `pnpm@12.29.0`, `pyright@1.1.414`, `playwright@1.66.1`, `ruff==0.17.6` (uv) | **No repo-pinned digest/checksum**; version pins only, trusting npm/PyPI registry metadata and TLS | `Dockerfile:145,149-150,184-185,211` |
| `apt-get install` packages (clang, lld, libsodium-dev, libssl-dev, python3, build-essential, etc.) | **No version/hash pinning**; relies on Debian/Ubuntu archive signatures | `Dockerfile:25-31,37-47,133-139,278-285`; `tools/blood/Dockerfile:37-43,57-68` |
| Playwright Chromium browser download | **No repo digest**; `playwright install --with-deps chromium` fetches from Microsoft CDN via Playwright metadata | `Dockerfile:184-186` |
| Third-party Docker images in `justfile` (`python:*-slim-bookworm`, `rhysd/actionlint:1.7.12`, `ghcr.io/zizmorcore/zizmor:1.33.1`, `hadolint/hadolint:v2.15.1`) | **Tag-only, not digest-pinned** in recipes; CI pulls mutable tags | `justfile:214-224,344-352` |
| GitHub Actions | Yes, pinned by full commit SHA | `.github/workflows/*.yml`, `.github/actions/*` |
| `tools/blood-pin.py upgrade` checksums | Fetches release `SHA256SUMS.txt` over HTTPS (or `--sums-file`); pin file then records digests | `tools/blood-pin.py`, `tools/blood/README.md` re-pin section |
| Future user-space Node/pnpm/Blood tarball | Not implemented in `dev.sh`; must verify Blood SHA-256, Node official `SHASUMS256.txt` (ideally signature), pnpm tarball/npm integrity | N/A — gap |

**Offline answer:** after a warm `$HOME/.cache/blood` and already-built host binaries/frontend,
native builds can work offline with `BLOOD_OFFLINE=1`; Docker runs with already-built images avoid
network except `blood pkg fetch` and frontend npm install. A clean host cannot run offline at all:
image builds, apt, Blood tarball, Blood packages, Node/pnpm, and npm registry downloads all need
network.

---

## 7. Conversion matrix

Templates: `convert-to-blood`, `merge-into-blood-cli`, `keep-shell-ci-only`,
`keep-shell-bootstrap`, `delete`. "Bootstrap" means work that must happen before Blood exists;
"CI-only" means stays outside the contributor bootstrap path.

| Path | Decision | Rationale / target |
|---|---|---|
| `scripts/dev.sh` | **convert-to-blood** (split off a tiny `keep-shell-bootstrap` shim) | Split into (a) `<100`-line shell bootstrap that ensures a matching Blood/runtime (or instructs Docker/prebuilt-bundle path) and delegates, and (b) a new Blood subcommand/app for `setup`/`run`/`doctor`/`logs`/`clean`/`check`, build orchestration, readiness, and frontend staging. Keep no 883-line shell workflow. |
| `scripts/dev-run.sh` | **delete** | Legacy 7-line shim; after docs/test migration remove it (or keep one deprecation release as alias if required; not part of target UX). |
| `scripts/qam-auth-probe.sh` | **keep-shell-ci-only** | Manual QAM QA probe of host `pkexec`/Polkit files; not part of dev bootstrap. Could later move to `zerodeckctl qam probe`, but no bootstrap need. |
| `scripts/tests/dev-options.sh` | **convert-to-blood** | Test the new dev Blood CLI argument validation/clean safety in native Blood test suites; retain a small shell bootstrap smoke if a shell shim remains. |
| `scripts/tests/dev-smoke.sh` | **keep-shell-ci-only** | CI end-to-end harness (start daemon, HTTP probes, `zd` commands, SIGTERM). Update it to invoke the new CLI but keep CI orchestration shell. |
| `tools/check-symbol-floor.sh` | **keep-shell-ci-only** | Release/ABI gate using `readelf -V`+awk; only runs in build/release CI. |
| `tools/check-sysroot-sync.sh` | **keep-shell-ci-only** | Infra lint guard over Dockerfiles; CI-only. |
| `tools/blood/glibc-sysroot-clang` | **keep-shell-bootstrap** | Required `BLOOD_CC` C-compiler wrapper inside images before/while Blood compiles; cannot be Blood. |
| `tools/blood-pin.py` | **keep-shell-ci-only** (standalone Python CI tool; keep out of contributor bootstrap, or later `merge-into-blood-cli`) | Must run in `infra` CI without Blood/Docker; retains pin drift checks. If unified later, move to `zerodeck-release toolchain` only if infra job accepts Blood image. |
| `tools/fuzz-check.py` | **keep-shell-ci-only** (CI/test harness; remove with Blood workaround) | Wraps `blood test --fuzz/--seeds` until Blood combines lanes/reports zero-test failure; not bootstrap. |
| `tools/test-harness.py` | **keep-shell-ci-only** (CI/test harness; remove when Blood supports runtime skips) | Workaround for Blood 0.0.25 runtime skip reporting; runs only in test/CI lanes. |
| `tools/test-check-symbol-floor.py`, `tools/test-fuzz-check.py`, `tools/test-test-harness.py`, `tools/test-blood-pin.py` | **keep-shell-ci-only** | Unit tests for standalone CI tools; keep alongside their tools (or merge into new CLI tests if a tool is merged). |
| `tools/dto-gen/*.blood` | **merge-into-blood-cli** (already Blood) | Already a Blood app; optionally expose DTO generation as a subcommand of the developer/release CLI instead of a separate build output. |
| `justfile` | **convert-to-blood** (contributor recipes; keep CI/release recipes as `keep-shell-ci-only`) | Keep `just` as optional thin aliases; move contributor workflow logic (`dev`, `setup`, `doctor`, `logs`, `clean`, focused checks) to the dev CLI; retain CI-only recipes (`lint-infra`, `check-runtime`, release/signing/qualification) as shell/just orchestration. |
| `Dockerfile`, `tools/blood/Dockerfile`, `compose.yaml` | **keep-shell-bootstrap** | Container build/runtime environment for reproducible toolchains, CI and runtime image; not convertible to Blood and still needed as bootstrap/fallback. |
| `.github/workflows/**`, `.github/actions/**` | **keep-shell-ci-only** | CI/release publishers; invoke `just`/Blood CLI, never part of local first-run. |
| `tools/blood/toolchain.env`, `workspace.blood` | keep data (no conversion template) | Single source of truth pin/workspace metadata; not executable. |

---

## 8. Ready-to-use implementation specs

1. **S1 (P0) — `ensure_runtime` + explicit runtime modes:** Add a bootstrap layer that, before any
   build, resolves in order: exact matching host `blood` (`blood --version` parsed token equals
   `BLOOD_VERSION`, and `BLOOD_STD_STORE` exists), or a live Docker daemon, or a user-space Blood
   install path. If no runtime, either install user-space Blood from pinned tarball with SHA-256
   verification or print mode-aware diagnostics; never emit the current generic error. Distinguish
   "no Docker CLI", "daemon not running", "permission denied" in auto/doctor/--docker.
2. **S2 (P0) — Honest native-compile prerequisite handling:** Add mode-aware preflight for
   `clang >= 16`, `lld`, `libc6-dev`/kernel headers, `libsodium-dev`, `libssl-dev`, `git`, `python3
   >= 3.10`, `readelf`/`binutils`, `curl`/`wget`, `flock`, runtime `libsodium.so.23`. Either ship a
   checksum-verified user-space compiler/sysroot bundle into XDG (with `BLOOD_CC`/`BLOOD_DIRECT_LD=0`)
   or tell the user native source builds are unsupported on stock SteamOS without containers/remote
   build; do not print `sudo apt/dnf/pacman` as the primary path.
3. **S3 (P1) — One canonical entrypoint:** Add an executable `scripts/dev` wrapper (or document/rename
   to exactly one command), keep `dev.sh`/`dev-run.sh` compatibility behavior tested, and add a
   no-runtime test for the documented first command.
4. **S4 (P1) — User-space frontend toolchain:** Implement checksum-verified Node 26 + pnpm 12.29.0
   installation into `$XDG_DATA_HOME/zerodeck/` (or checksum-verified prebuilt `frontend/dist`
   fetch); use it automatically when host toolchain is absent; persist pnpm store; make `--native`
   never call Docker and fail early with accurate guidance.
5. **S5 (P1) — Split `dev.sh` into shell bootstrap + Blood CLI:** Keep only runtime detection,
   download/install/verify (Blood/Node/pnpm), and delegation in shell; move `setup`, `run`, `doctor`,
   `logs`, `clean`, `check`, staging, readiness and daemon supervision into a Blood app/subcommand
   with native Blood tests. Preserve the current subcommand/flag compatibility aliases.
6. **S6 (P2) — Diagnostics/disk/network UX:** Print estimated Docker image sizes and free-space check
   before building; mention build cache and pnpm/npm downloads; preflight network/offline
   (`BLOOD_OFFLINE=1` when cache warm); unify `doctor` with preflight; promote missing
   `libsodium.so.23` from warning to required runtime finding (or ship/point to user-space library).
7. **S7 (P2) — Integrity and drift:** Add source-hash/checksum pins for pnpm/pyright/playwright/ruff
   downloads where practical; digest-pin third-party CI images in `justfile`; read `PNPM_VERSION` from
   `package.json` or enforce `dev.sh` via `tools/blood-pin.py check`; add tests for the new bootstrap
   paths (bare host, docker CLI no socket, permission denied, corrupted Blood tarball, `--native`
   Docker-poisoning) in CI outside the dev image.

### Ideal contributor command line

```sh
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev            # short alias; one command on stock Steam Deck, no root
# optional: ./scripts/dev --no-frontend / --port 1338 / --docker / --native / doctor / logs -f / clean
```

What it should visibly do on a clean Deck: detect missing toolchains, print what it is going to
download/install (with sizes/checksums) into `~/.local/share/zerodeck`/`~/.cache/zerodeck`, verify
digests, use a bundled user-space compiler/frontend toolchain or clearly offer a one-command Docker/
Distrobox/prebuilt-bundle path (and never suggest root `pacman`), build, start `zerodeckd`, probe
`/healthz`/`/readyz`/frontend, and print the local URL + `zd` wrapper. `--docker` should select a
usable Docker daemon explicitly; `--native` should never start Docker.

### What I believe is impossible or risky

- **Impossible without compromise:** true zero-install, zero-root, zero-system-package native
  compilation on stock SteamOS using only the Blood tarball — Blood needs Clang >= 16, lld and
  OpenSSL/libsodium development files; SteamOS's immutable root and update wipe make system package
  installation unacceptable. A "Blood tarball in `~/.local`" alone solves only compiler invocation,
  not project compilation.
- **Risky:** downloading and executing Node/pnpm/Blood toolchains into user space must pin and verify
  checksums/signatures and handle architecture (Dockerfiles currently reject non-amd64 at
  `tools/blood/Dockerfile:92-96` and `Dockerfile:71-75`, despite ARM64 SHA pins in
  `toolchain.env`); native builds against host glibc/OpenSSL are not ABI-floor verified and can
  produce binaries that do not match packaged runtime assumptions; `just`/Docker recipes need
  network and 3–5+ minutes/GBs on first run; `--no-frontend` produces a backend-only dev run and is
  not equivalent to a normal QAM/React experience.
- **Unverified on physical SteamOS:** whether SteamOS ships `python3 >= 3.10`, `libsodium.so.23`,
  `libssl3`, `flock`, `curl`/`wget` in all images; `doctor` only probes some of these. If out of
  scope, add preflight and document verified assumptions.

---

## Appendix — Key reproduction commands and exit codes

All commands below were run from the audited worktree; the repository mount was `:ro` except where
explicitly creating scratch homes/caches. `DEBIAN` abbreviates
`debian@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c`.

| Command (abbreviated) | Result / exit |
|---|---|
| `./scripts/dev.sh --help` | verbatim usage above, exit 0 |
| `./scripts/dev --help` | `/bin/bash: line 1: ./scripts/dev: No such file or directory`, exit 127 |
| `./scripts/dev-run.sh --help` | new `dev.sh` usage, exit 0 |
| `docker run --rm --user 1000:1000 -e HOME=/tmp/scratch-home -e PATH=/usr/bin:/bin -v "$PWD:/workspace:ro" -w /workspace $DEBIAN bash -c 'mkdir -p "$HOME"; /workspace/scripts/dev.sh --home /tmp/scratch/devhome setup --no-frontend --no-demo-plugin'` | `dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon` + next line, exit 1 |
| same with `doctor` | `[FAIL] no Blood ...`, `[FAIL] python3 not found`, `doctor: blocking prerequisite missing`, exit 1 |
| same with `--native setup ...` | `dev: error: --native requires Blood 0.0.25 on PATH`, exit 1 |
| same with `--docker setup ...` | `dev: error: --docker requires Docker`, exit 1 |
| fake blood `blood 0.0.24` in PATH, auto mode | warning `host blood is "blood 0.0.24" (expected 0.0.25); preferring Docker`, then generic error, exit 1 |
| fake blood `0.0.24`, `--native` | `dev: error: host blood is 'blood 0.0.24', need 0.0.25`, exit 1 |
| `zerodeck-dev:local` + bind-mounted `/usr/bin/docker`, no socket, `--docker setup ...` | `dev: error: cannot reach the Docker daemon`, exit 1 |
| same auto/no socket | generic `no Blood ... no reachable Docker daemon`, exit 1 |
| same with `/var/run/docker.sock` mounted, user 1000 not in group | `docker info` → `permission denied while trying to connect to the docker API...` (rc1); `dev.sh` generic error, exit 1 |
| `debian` minimal + extracted Blood tarball, `blood --version` | `blood 0.0.25 (store vintage #e480e909)`, exit 0; `no-clang`, `no-git`, `no-python` |
| minimal Blood `blood pkg fetch` without git | `pkg: git executable not found (set BLOOD_GIT to an absolute path)`, exit 1 |
| pinned image fresh cache `blood pkg fetch` | `pkg: 6 verified dependencies`, exit 0; cache 35 MB |
| minimal Blood `blood build daemon.main` with `BLOOD_CC=/nonexistent/clang` | Clang hint error recommending `sudo apt/dnf/pacman install clang lld`, exit 1 |
| `zerodeck-dev:local` native `dev.sh --home /tmp/home --no-frontend --no-demo-plugin --no-cef-check setup` (no Docker) | built 3 binaries, `setup complete`, exit 0 |
| minimal Blood + `dev.sh ... --native setup` with fake node v20/pnpm 12.15 and no Docker | `dev: error: frontend build needs pnpm 12.29.0 (with Node >= 26) or Docker`, exit 1 |
| minimal Blood + `--native` with Docker CLI mounted but no daemon | `dev: building dev image...` / `failed to connect ...` / `failed to build zerodeck-dev:local`, exit 1 |
| `bash scripts/tests/dev-options.sh` | `dev-options: PASS`, exit 0 |
| `docker images` for pinned images | Blood 1.54 GB (content 414 MB), dev 4.03 GB (content 1.13 GB), sum 5.57 GB |
| `sha256sum` downloaded Blood tarball | `0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84` matches pin; tarball 140,098,080 bytes |

---

## Block A implementation status

Mapping for the Area A findings (and the dev.sh-related Area B items) after the Block A changes:

- DX-SCRIPTS-01 (P0, no one-command bootstrap): **fixed** - `./scripts/dev bootstrap` resolves
  host Blood (exact version) -> reachable Docker -> user-space Blood tarball from
  `tools/blood/toolchain.env` with fail-closed SHA-256 verification, installed into
  `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck/{bin,std-store}` with `BLOOD_STD_STORE` exported;
  no root or system package manager.
- DX-SCRIPTS-02 (P0, tarball alone cannot compile): **partially fixed** - bootstrap checks
  Clang >= 16, `ld.lld`, `libssl-dev` (`openssl/ssl.h`) and `libsodium-dev` (`sodium.h`) before any
  download/install; missing prerequisites print the missing items plus Docker, Distrobox and the
  prebuilt Blood-era release archive path, never `pacman`/`steamos-readonly`/`apt`. Deferred: a
  bundled user-space Clang/sysroot and a downloadable prebuilt ZeroDeck release archive do not exist
  in the repo yet; fabricating that path would be dishonest.
- DX-SCRIPTS-03 (P1, `./scripts/dev` missing): **fixed** - executable `scripts/dev` is the
  canonical entrypoint, `scripts/dev.sh` is an equivalent alias and `scripts/dev-run.sh` is a
  forwarding compatibility shim; `--help` documents the choice and all three print the same usage.
- DX-SCRIPTS-04 (P1, frontend needs Node/pnpm or 4 GB Docker image): **deferred** - a pinned
  user-space Node/pnpm or prebuilt frontend bootstrap needs release artifacts/digests not present
  here and overlaps the Dockerfile/image budget scope; native mode now fails early with an exact
  message instead of invoking Docker. `PNPM_VERSION` is read from `package.json` so the pin is not
  duplicated.
- DX-SCRIPTS-05 (P1, `--native` starts Docker for frontend): **fixed** - native runtime (explicit
  or auto) never invokes Docker; frontend build fails early with host toolchain guidance. Tests
  poison `docker` in PATH and assert it is never called.
- DX-SCRIPTS-06 (P1, runtime diagnostics collapsed): **fixed** - runtime detection now reports
  distinct one-line reason + `next:` for no Blood on PATH, wrong Blood version, missing Docker CLI,
  unreachable daemon, and Docker socket permission denied; doctor reports the same distinction and
  never suggests a mode the user already selected.
- DX-SCRIPTS-07 (P2, disk/network footprint not surfaced): **partially fixed** - doctor checks
  free space and warns below 6 GiB; Docker Blood/dev image builds print approximate sizes and check
  free space before building. Deferred: lightweight frontend image/persistent pnpm store needs
  Dockerfile/CI changes (Block D) and a user-space frontend path (DX-SCRIPTS-04).
- DX-SCRIPTS-08 (P2, CI never exercises clean-host failures): **fixed** - new
  `scripts/tests/dev-bootstrap.sh`, invoked by `dev-smoke.sh`, covers the five runtime failure
  diagnostics, `--native` Docker poisoning, doctor format/exit codes, pre-flight port failure,
  cache hardening, read-only checkout home fallback, bootstrap missing-compiler and tampered
  checksum failures, verified user-space install, and curl/wget-free readiness with worker-failure
  reporting.
- DX-SCRIPTS-09 (P2, doctor/prepare_all preflight gaps): **fixed** - `prepare_all` validates
  runtime, port (run), `python3 >= 3.10`, runtime shared libraries, cache/lock writability and git
  dubious ownership before any home/build side effect; doctor is a grouped English report with
  `[ok]`/`[warn]`/`[fail]`/`[info]`, per-line `fix:` guidance, summary counts and non-zero exit on
  any `[fail]`.
- DX-SCRIPTS-10 (P2, `PNPM_VERSION` duplicated in `dev.sh`): **fixed in `dev.sh`** - the pnpm
  version is parsed from `package.json` `packageManager`. Deferred: extending
  `tools/blood-pin.py`/`_toolchain-sync` to assert the script consumer is outside Block A's files.

Related Area B items handled here (details in `notes/dx-bootstrap-audit-B.md`):

- DX-B-01: fixed by `bootstrap` + verified user-space Blood install (see DX-SCRIPTS-01).
- DX-B-03: fixed - pre-flight before `prepare_home`; non-writable checkout defaults to
  `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck/dev-home`.
- DX-B-04: fixed - `libssl.so.3`, `libcrypto.so.3`, `libsodium.so.23` checked in preflight/doctor.
- DX-B-05: fixed - python3 `urllib.request` readiness fallback; doctor checks HTTP probe client.
- DX-B-06: fixed - doctor rewrite with `fix:` hints, `flock`, disk, ownership, `/sbin/ldconfig`
  probing, git exit 128 distinction; `die()` prints the doctor hint for run/setup/bootstrap.
- DX-B-07: fixed - port checked in pre-flight before builds and demo-plugin install.
- DX-B-08: fixed - daemon log scanned for `worker failed`; readiness reports worker failure.
- DX-B-10/11: fixed in `dev.env` - exports `ZERODECK_READY_URL` and `ZERODECK_PYTHON_BIN`,
  removes `ZERODECK_DEV_PORT`; CLI/daemon behavior changes remain with Block B.
- DX-B-12: fixed - cache and lock parent ownership/writability checked with actionable `die()`.
- DX-B-13: fixed - `ldconfig` is probed at `/sbin/ldconfig` and `/usr/sbin/ldconfig` first.
- DX-B-14: fixed - `--home` builds `frontend/dist` under `<home>/frontend-dist`; unused
  `homebrew/` removed; `clean` notes the retained Blood cache. Deferred: `*.js.map` trimming and
  `zerodeck:runtime` image changes (Block B/D), `zd` dev-home command behavior (Block B).

## Integration status (INT-1)

Status after merging blocks A-D and the INT-1 wiring on `feat/dx-bootstrap`:

- DX-SCRIPTS-04: **fixed** - `prepare_frontend` uses the host toolchain when present, then an
  existing user-space toolchain, then (native) installs the pinned Node.js tarball from
  `tools/node-toolchain.env` with fail-closed SHA-256 verification and `pnpm@<packageManager>`
  through that Node's npm under `${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`; Docker builds use
  the lightweight `frontend-build` image instead of the 4.03 GB `dev` image.
- DX-SCRIPTS-05: **fixed** - `--native` never invokes Docker, including the user-space toolchain
  install/reuse paths; tests poison `docker` in `PATH` and assert it is never called.
- DX-SCRIPTS-07: **fixed** - the `frontend-build` image is ~456 MB displayed (115 MB content),
  built cold in 17 s on this host, and mounts a persistent pnpm store under
  `${XDG_CACHE_HOME:-$HOME/.cache}/pnpm` (first frontend build with an empty store: 6 s, 108 MB
  store); `dev.sh` prints the ~450 MB estimate and checks free space. The old
  `zerodeck-dev:local` frontend fallback was removed.
- DX-SCRIPTS-08: **extended** - `scripts/tests/dev-cli-contracts.sh` (run by `dev-smoke.sh`)
  covers the Block B CLI contracts; `dev-bootstrap.sh` adds user-space Node checksum failure and
  user-space toolchain reuse tests.
- DX-SCRIPTS-10: **fixed** - Block D extended `tools/blood-pin.py` pnpm drift checks and
  `_toolchain-sync` verifies the Node.js pin in `tools/node-toolchain.env` against the Dockerfile.
- DX-DOCS-06: fixed in INT (removed the stale `-verify` comment in `scripts/tests/dev-smoke.sh`).

Still open: a bundled user-space Clang/sysroot (DX-SCRIPTS-02) and a downloadable prebuilt
ZeroDeck release archive remain deferred; native compilation still requires host Clang/lld/dev
headers.
