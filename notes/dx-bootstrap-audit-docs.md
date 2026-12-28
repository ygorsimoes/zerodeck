# ZeroDeck DX Bootstrap Audit — Area D (Contributor Documentation)

**Scope:** Read-only audit of contributor and user documentation against commit `8ec5d22` (`README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `docs/**`, `website/src/**`, `website/scripts/**`, `website/tests/**`, `scripts/tests/**`, `deploy/update/README.md`, `deploy/update/RELEASE.md`, `.github/pull_request_template.md`, `.github/ISSUE_TEMPLATE/**`). Production code, scripts, tests, and docs were not modified.

**Summary:** **10 findings (P0: 2, P1: 5, P2: 3)**.

- **Docker/harness artifacts vs real target risks:**
  - Inside `zerodeck-blood-dev:0.0.25` with `PATH=/usr/bin:/bin`, Blood `0.0.25` is physically present at `/opt/blood/bin/blood` and only hidden by the minimal `PATH` (**container artifact**). On a stock Steam Deck, Blood is genuinely absent from disk (**real target risk**).
  - Running `./scripts/dev.sh` as `nobody` against a root-owned temp copy of `scripts/` failed with `cannot create dev home .../repo/.dev-home` (**test-harness permission artifact**), fixed by `chown -R nobody:nogroup "$SCRATCH"`. On a Deck, the user owns their clone directory.
  - Inside this container/sandbox, `/root` is mode `0700`, so `su nobody` could not `cd` into the worktree (**sandbox artifact**).

---

## Findings

### DX-DOCS-01 (P0) — Quickstart, Steam Deck guide, Troubleshooting, and Website promise "one command" while contradicting immutable SteamOS

- **Evidence:**
  - `docs/guides/quickstart.md:3`: `**Clone. Run one command. Verify it works.**`
  - `docs/guides/quickstart.md:17-27`: warns against `steamos-readonly disable` / `pacman`, then requires either native Blood `0.0.25` (with `BLOOD_STD_STORE`, Clang `>= 16`, `lld`, `libsodium-dev`, `libssl-dev`, `git`) **or** Docker Engine with Compose `v2.20+` (no Podman fallback). Neither ships on stock SteamOS.
  - `README.md:50-54,65-70`, `docs/guides/steamdeck.md:45-56`, `website/src/pages/index.astro:192-215`, `website/src/pages/download.astro:25-37`, and `website/src/components/InstallSelector.astro:17-42` all headline `git clone ... && cd zerodeck && ./scripts/dev.sh` while disclaiming that stock SteamOS has neither Docker nor Blood `0.0.25`.
  - `docs/guides/troubleshooting.md:91-110` repeats the contradiction: Option A tells the user to download the Blood tarball manually and still says "Native builds also need Clang `>= 16`, `lld`, `libsodium-dev`, `libssl-dev`, and `git`" with **no** user-space instructions for those build dependencies; Option B tells them to build on *another* Linux `x86_64` host.
  - `docs/guides/troubleshooting.md:104` links to `tools/blood/Dockerfile` instead of the copy-paste user-space Blood recipe in `tools/blood/README.md:37-68`.
- **Reproduced:**
  - Non-root (`nobody`), `PATH=/usr/bin:/bin`, isolated `HOME`/`XDG_*`, repo scripts copied with `tools/blood/toolchain.env` and `workspace.blood`:
    ```text
    $ ./scripts/dev.sh
    dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
      next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
    RC=1
    ```
  - Inside `zerodeck-blood-dev:0.0.25` (`--user 1000:1000`, `PATH=/usr/bin:/bin`, `/workspace` mounted `:ro`):
    ```text
    $ ./scripts/dev.sh --home /tmp/sim/dev-home doctor
    ...
    Runtime
      [FAIL] no Blood 0.0.25 on PATH and no reachable Docker daemon
    Prerequisites
      [ok]   python3: Python 3.14.4
      [warn] frontend toolchain: pnpm 12.29.0 not found and zerodeck-dev:local image absent
      [ok]   libsodium.so.23 present (needed by zerodeckctl)
      [ok]   port 1337 is free on 127.0.0.1
    ...
    doctor: blocking prerequisite missing (see [FAIL] above)
    DOCTOR_RC=1
    ---
    $ ./scripts/dev.sh --home /tmp/sim/dev-home
    dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
      next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
    RUN_RC=1
    ```
- **Fix:** Until user-space bootstrap lands (auto-fetching pinned Blood + toolchain or a prebuilt user-space artifact into XDG dirs), stop claiming "one command" on stock SteamOS without qualification, state clearly at the top of `README.md`, `quickstart.md`, `steamdeck.md`, and `website/` what actually works on a clean Deck, and link `troubleshooting.md:104` to `tools/blood/README.md#native-blood-linux-x86_64` (never to a raw Dockerfile as the user guide). Do **not** recommend `steamos-readonly disable` or `pacman -S`.

### DX-DOCS-02 (P0) — Ambiguous `scripts/dev` prefix and legacy `scripts/dev-run.sh` still documented in 4 guides

- **Evidence:**
  - In `HEAD` (`8ec5d22`), `./scripts/dev` does **not** exist as a file or directory:
    ```text
    $ ls -la ./scripts/dev
    ls: cannot access './scripts/dev': No such file or directory
    RC=2
    $ ./scripts/dev
    bash: line 3: ./scripts/dev: No such file or directory
    RC=127
    ```
    Actual `scripts/` contents: `scripts/dev-run.sh`, `scripts/dev.sh`, `scripts/qam-auth-probe.sh`, `scripts/tests/{dev-options.sh,dev-smoke.sh}`. The maintainer's `./scripts/dev -> "dev-run.sh dev.sh"` came from shell completion on the shared `scripts/dev` prefix (not a directory in `8ec5d22`).
  - `scripts/dev-run.sh:7` is a 7-line compatibility shim that runs `exec "${SCRIPT_DIR}/dev.sh" run "$@"`.
  - Four user-facing docs still mention `scripts/dev-run.sh` (and the legacy `--check` alias): `README.md:61-62`, `docs/guides/quickstart.md:54-55`, `docs/guides/steamdeck.md:62-63`, `docs/guides/development.md:50-51,80`.
- **Reproduced:**
  ```text
  $ ./scripts/dev-run.sh
  dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
    next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
  RC=1
  ```
- **Fix:** Deprecate/remove `scripts/dev-run.sh` references from `README.md`, `quickstart.md`, `steamdeck.md`, and `development.md` once the shim can be retired (or move legacy compatibility mentions into a single footnote in `development.md`), so tab-completing `./scripts/dev` resolves unambiguously to `./scripts/dev.sh`.

### DX-DOCS-03 (P1) — `docs/guides/troubleshooting.md:153` gives a broken `ZERODECK_BUILD_ID` command

- **Evidence:**
  - `docs/guides/troubleshooting.md:152-155`:
    ```bash
    ZERODECK_BUILD_ID=local-dev just build
    ZERODECK_EXPECTED_BUILD_ID=local-dev just check-runtime v0.1.0
    ```
  - `justfile:373-374`:
    ```makefile
    build:
        docker compose build zerodeckd
    ```
  - `compose.yaml:67-71`: `services.zerodeckd.build` sets only `context: .` and `target: runtime`; it has **no** `args:` forwarding `ZERODECK_BUILD_ID` or `ZERODECK_REQUIRE_BUILD_ID`, even though `Dockerfile:264-265` declares `ARG ZERODECK_BUILD_ID=dev`.
  - Contrast with `CONTRIBUTING.md:148-152`, which correctly invokes `docker build --target runtime -t zerodeck:runtime --build-arg ZERODECK_BUILD_ID=... --build-arg ZERODECK_REQUIRE_BUILD_ID=1 .`.
- **Fix:** Update `docs/guides/troubleshooting.md:152-155` to match `CONTRIBUTING.md:148-152` (or wire `build.args` in `compose.yaml`).

### DX-DOCS-04 (P1) — Website landing page contradicts `README.md` and `performance-budget.md` on `zerodeckd` binary size

- **Evidence:**
  - `website/src/pages/index.astro:64`: `The current Blood ${readBloodToolchain()} Linux x86_64 release binary is 2.9 MiB.`
  - `README.md:81`: `Current release binary (Blood 0.0.25, Linux x86_64): **3.0 MiB** zerodeckd`
  - `docs/architecture/performance-budget.md:27`: `| zerodeckd | **3.0 MiB** |`
- **Fix:** Re-measure or update `website/src/pages/index.astro:64` to `3.0 MiB` so all three match `performance-budget.md` (canonical source).

### DX-DOCS-05 (P1) — `CONTRIBUTING.md`, `deploy/update/README.md`, and `docs/guides/development.md` misdescribe `just test-lifecycle`

- **Evidence:**
  - `CONTRIBUTING.md:132`: `just test-lifecycle  # packaged fixture with the real daemon and controller`
  - `deploy/update/README.md:37`: `just test-lifecycle  # packaged fixture with the real daemon and controller`
  - `CONTRIBUTING.md:204,225`: states the `lifecycle` job runs `just test-lifecycle`, `just test-recovery`, and `just test-qualification` "on the `ci-package` artifact".
  - `docs/guides/development.md:173`: `Native Blood suites for apps/installer, apps/recover, and packages/lifecycle/*`.
  - Actual recipe in `justfile:813-823`: runs `blood test --engine native` on `apps/installer`, `apps/recover`, and **13 of 14** `packages/lifecycle/*` packages — it **omits** `packages/lifecycle/state` and does **not** consume `ci-package` or run a packaged fixture (`_test-qualification` at `justfile:826-868` consumes `ci-package`).
- **Fix:** Update the descriptions in `CONTRIBUTING.md:132,204,225`, `deploy/update/README.md:37`, and `docs/guides/development.md:173` to match `justfile:813-823` (or add `packages/lifecycle/state` to `_test-lifecycle` in a separate code PR).

### DX-DOCS-06 (P1) — Stale comment in `scripts/tests/dev-smoke.sh:10` references nonexistent `-verify` image tag

- **Evidence:**
  - `scripts/tests/dev-smoke.sh:10`: `#   # Host with Docker and zerodeck-blood-dev:<pin>-verify + zerodeck-dev:local images:`
  - `justfile:33` defines `zerodeck-blood-dev:0.0.25` (no `-verify` suffix), and `docker images` shows only `zerodeck-blood-dev:0.0.25` (plus historical `0.0.22-verify` / `0.0.24-verify` leftovers).
- **Fix:** Remove `-verify` from the comment in `scripts/tests/dev-smoke.sh:10`.

### DX-DOCS-07 (P1) — Clean Steam Deck reading order creates a 5-hop redirect chain and buries prerequisites

- **Evidence:**
  - A fresh Deck user hits: `README.md:50-54` (bare `./scripts/dev.sh`, prerequisites omitted) → `README.md:68-69` (`docs/guides/quickstart.md`) → `docs/guides/quickstart.md:27` (`docs/guides/troubleshooting.md#steamos-immutable-root-or-missing-toolchain`) → `docs/guides/troubleshooting.md:104` (`tools/blood/Dockerfile` raw Dockerfile instead of `tools/blood/README.md:37-68`).
  - `README.md:83-98` shows `zerodeck status/doctor/dashboard/update/upgrade/rollback` right after Quick Start even though none of those work on a stock Deck before a build (and `update`/`upgrade`/`rollback` apply only to unpublished managed releases).
  - `docs/guides/steamdeck.md:64` loops back to `quickstart.md` and `troubleshooting.md`.
  - `docs/guides/development.md:42-44` lists `just >= 1.59.0` among native prerequisites without clarifying it is optional for `./scripts/dev.sh` (only `quickstart.md:74` says so).
- **Fix:** Consolidate the "First run on a stock Steam Deck" path directly into `docs/guides/quickstart.md` (single page, copy-pasteable, no hop through `troubleshooting.md` or a Dockerfile) and clearly separate **source dev (`./.dev-home/bin/zd`)** from **future managed install (`zerodeck`)** in `README.md`.

### DX-DOCS-08 (P2) — `CONTRIBUTING.md:296-297` cites `tools/blood/Dockerfile` instead of `tools/blood/toolchain.env` for `BLOOD_SHA256_AMD64`

- **Evidence:**
  - `CONTRIBUTING.md:296-297`: ``verified against `BLOOD_SHA256_AMD64` in `tools/blood/Dockerfile` ``.
  - `tools/blood/Dockerfile:94` only *reads* `${BLOOD_SHA256_AMD64}` from `/tmp/blood-toolchain.env`; the actual single source of truth is `tools/blood/toolchain.env:7`.
- **Fix:** Point `CONTRIBUTING.md:296-297` to `tools/blood/toolchain.env`.

### DX-DOCS-09 (P2) — `llms.txt.ts` and `llms-full.txt.ts` duplicate the clone-and-run command outside `website/src/lib/install.ts`

- **Evidence:**
  - `website/src/lib/install.ts:4-8` is the single exported `BUILD_FROM_MAIN_COMMAND`.
  - `website/src/pages/llms.txt.ts:15-16` and `website/src/pages/llms-full.txt.ts:20-21` hardcode `git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck && ./scripts/dev.sh` as literal strings.
- **Fix:** Derive the `llms*.txt` command string from `BUILD_FROM_MAIN_COMMAND` so bootstrap changes update in one place.

### DX-DOCS-10 (P2) — `libsodium.so.23` SONAME assumption is untested against rolling SteamOS

- **Evidence:**
  - `docs/guides/quickstart.md:30-31` and `docs/guides/troubleshooting.md:64-65` state `libsodium.so.23` is required at runtime (matching `scripts/dev.sh:729-730` and Debian bookworm's `libsodium23` in `Dockerfile:281`).
  - SteamOS (Arch-based rolling) may ship a newer SONAME rather than `.so.23` — worth flagging explicitly as a Deck compatibility caveat unless statically linked or verified on target SteamOS.
- **Fix:** Note the Debian bookworm ABI target (`libsodium.so.23`) and add physical SteamOS verification before promising host execution of `zerodeckctl` outside a container.

---

## Q1 — Command & Path Verification Matrix

| Doc reference (`file:line`) | Command / path cited | Exists? | Repo reference / evidence |
|---|---|---|---|
| Maintainer report (`dx-bootstrap-common.md:12`) | `./scripts/dev` | **No** (exit 2) | `ls -la ./scripts/dev` → `No such file or directory`; prefix collision between `scripts/dev.sh` and `scripts/dev-run.sh` |
| `README.md:61`, `quickstart.md:54`, `steamdeck.md:62`, `development.md:50` | `./scripts/dev-run.sh` | Yes (legacy shim) | `scripts/dev-run.sh:1-7` forwards to `dev.sh run "$@"` |
| `README.md:53`, `quickstart.md:43`, `steamdeck.md:49` | `./scripts/dev.sh` | Yes | `scripts/dev.sh` (executable, 34K); `--help` exits 0 |
| `development.md:58-80` | `run`, `setup`, `doctor`, `logs -f`, `clean --yes`, `check`, `--port`, `--home`, `--root`, `--no-frontend`, `--no-demo-plugin`, `--no-cef-check`, `--build-only`, `--force-rebuild`, `--rebuild`, `--docker`, `--native`, `--check` | Yes | Verified against `./scripts/dev.sh --help` (exit 0) and `scripts/dev.sh:53-149` |
| `troubleshooting.md:8,93,206,220-224` | Exact error messages (`port ... already in use`, `no Blood ... on PATH`, `no dev daemon log`, `refusing non-loopback`, `OperationConflictError`, `uninstall_partial_purge`, `settings_persist_failed`) | Yes | Verified in `scripts/dev.sh:222,619,793` and `apps/daemon/{config,dispatch,main}.blood` |
| `troubleshooting.md:153` | `ZERODECK_BUILD_ID=local-dev just build` | **Broken** | `justfile:373-374` calls `docker compose build zerodeckd`; `compose.yaml:68-71` does not forward `ZERODECK_BUILD_ID` (`DX-DOCS-03`) |
| `troubleshooting.md:168`, `qam-probe.md:24` | `just qam-probe --mode passive` | Yes | `justfile:116` (`qam-probe *args`) |
| `CONTRIBUTING.md:132`, `deploy/update/README.md:37`, `development.md:173` | `just test-lifecycle` | Exists, **misdescribed** | `justfile:813-823` runs 13/14 `packages/lifecycle/*` (omits `state`); not a packaged fixture (`DX-DOCS-05`) |
| `CONTRIBUTING.md:130`, `development.md:171` | `just check-policy`, `just check-blood`, `just docs-links` | Yes | `justfile:96,147,166,906` |
| `development.md:153-190` | `just setup`, `just check`, `just ci`, `just dev`, `just dev-smoke`, `just check-protocol`, `just update-protocol`, `just check-python`, `just py-test-on`, `just py-matrix`, `just check-frontend`, `just check-website`, `just website`, `just test-recovery`, `just test-qualification`, `just test-privileged`, `just fuzz`, `just fuzz-all`, `just lint-infra`, `just clean` | Yes | Verified in `justfile:43-876` |
| `development.md:245`, `development.md:271` | `bench/README.md`, `frontend/src/protocol/README.md` | Yes | Both exist (`bench/README.md` 22K, `frontend/src/protocol/README.md` 2.6K) |
| `docs/architecture/overview.md:3` | "45 members: eight apps, 35 packages, `tools/dto-gen` and `bench`" | Yes | `find apps packages tools bench -name package.blood \| wc -l` → `45` (8 + 35 + 1 + 1) |
| `development.md:223`, `frontend/src/protocol/README.md:4`, `justfile:154` | "44 generated TypeScript files (43 DTO modules plus `index.ts`)" | Yes | `ls frontend/src/protocol/generated/*.ts \| wc -l` → `44` |
| `scripts/tests/dev-smoke.sh:10` | `zerodeck-blood-dev:<pin>-verify` | **No** (stale comment) | `justfile:33` uses `zerodeck-blood-dev:0.0.25` (`DX-DOCS-06`) |
| `scripts/tests/dev-options.sh`, `scripts/tests/dev-smoke.sh` | Executable smoke/option tests | Yes | Both exist; `dev-options.sh` matches `dev.sh` flags and safety rules |
| `.github/pull_request_template.md:42` | `blood check`, `blood test --engine native`, `just check`, `just ci`, `pnpm --dir frontend exec ...`, `ruff`, `pyright` | Yes | Matches `AGENTS.md` and `justfile` (note `biome check .` expects `frontend/` cwd via `--dir`) |

---

## Q2 — Fresh Steam Deck Contributor Experience & Ideal Deck `QUICKSTART`

**Actual reading order today (from `git clone` on stock SteamOS):**
1. `README.md:50-54` → tells user to run `./scripts/dev.sh` (fails immediately with exit 1).
2. `README.md:68-69` → redirects to `docs/guides/quickstart.md`.
3. `docs/guides/quickstart.md:17-34` → tells user not to use `steamos-readonly disable`, lists Blood+Clang+lld+libsodium-dev+libssl-dev+git OR Docker (neither present), and redirects to `docs/guides/troubleshooting.md#steamos-immutable-root-or-missing-toolchain`.
4. `docs/guides/troubleshooting.md:91-110` → tells user to manually download Blood + install the missing C/crypto toolchain (no user-space path), or build on a second Linux machine, linking to `tools/blood/Dockerfile`.
5. Dead end for a single clean Steam Deck without Docker or Distrobox. (Even `tools/blood/README.md:37-68`, which has the real user-space Blood installer snippet, is never linked from `quickstart.md` or `troubleshooting.md`.)

**Friction points:**
- `scripts/dev` tab completion hits two entries (`dev-run.sh` and `dev.sh`).
- `README.md` Quick Start omits prerequisites and immediately lists `zerodeck` managed-install commands (`status`, `update`, `upgrade`, `rollback`) that do not exist before building.
- No single doc distinguishes *what works on a stock Deck today* vs *what needs Docker or a second host*.

**What `QUICKSTART` for the Steam Deck should look like once one-command bootstrap lands:**

```markdown
## Steam Deck (Konsole, Desktop Mode — no root, no `steamos-readonly disable`)

1. Stop Decky Loader if it is running (or add `--port 1338`).
2. Run:
   git clone https://github.com/ygorsimoes/zerodeck.git
   cd zerodeck
   ./scripts/dev.sh
   First run downloads the pinned Blood toolchain (and frontend deps, or prebuilt
   bundle) into `~/.local/share/zerodeck` / `~/.cache/zerodeck`, builds into
   `./.dev-home`, and starts `zerodeckd` on http://127.0.0.1:1337.
   Optional flags:
   - `./scripts/dev.sh --docker`   # force Docker instead of user-space bootstrap
   - `./scripts/dev.sh --native`   # use already-installed toolchain, never download/Docker
   - `./scripts/dev.sh --port 1338`
3. Verify in a second Konsole tab:
   ./.dev-home/bin/zd status
   ./scripts/dev.sh logs -f
4. Stop with `Ctrl-C`. Remove local state with `./scripts/dev.sh clean --yes`.
   Remove user-space toolchain cache with `rm -rf ~/.local/share/zerodeck ~/.cache/zerodeck`.
```

---

## Q3 — Relative Link & Anchor Check

Ran a scratch Python checker (`/root/.gemini/antigravity-cli/brain/bdd1abcd-e9d0-406e-9d7b-be00de9e42ad/scratch/check_links.py`, not committed to the repo) across root Markdown files, `docs/**/*.md`, `tools/blood/README.md`, `deploy/update/{README,RELEASE}.md`, `frontend/src/protocol/README.md`, and `bench/README.md`:

```text
Docs scanned: 44
Relative links checked: 173
Cross-file anchors checked: 9
Bare in-page anchors checked: 23
Errors: 0
```

Notes:
- All relative links and fragments resolve cleanly on disk (`README.md:20` emoji-stripped bare anchors like `#-why-zerodeck` match GitHub's heading slug algorithm).
- `zerodeck-release docs-links check` (`apps/release/docs_links.blood`) intentionally skips fenced code, inline code, HTML comments, absolute URLs, and **bare `#anchor` links** (documented accurately in `CONTRIBUTING.md:323-325` and `docs/guides/troubleshooting.md:235-238`).
- `website/src/lib/install.ts:2` and `website/src/pages/download.astro:13,53` use absolute GitHub `blob/main` URLs (outside `docs-links`; `website/tests/install.test.ts:15` asserts `DEV_SCRIPT_URL`).

---

## Q4 — Version, Pin & Footprint Consistency Matrix

| Item | Ground truth (file:line) | Docs say (file:line) | Match? |
|---|---|---|---|
| Blood compiler | `0.0.25` (`tools/blood/toolchain.env:6`, `workspace.blood:3`, `zerodeck-dev:local`: `blood 0.0.25`) | `0.0.25` everywhere (`README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `docs/guides/*`, `website/`, `.github/ISSUE_TEMPLATE/01_bug_report.yml:79-80`) | Yes |
| Blood SHA-256 (amd64) | `0c5e90877eda2a174500dbe02f37b35b0c5e771a7e60919b3eb42cb517fd7e84` (`tools/blood/toolchain.env:7`) | Exact match (`docs/guides/troubleshooting.md:100`, `tools/blood/README.md:34,47`), though `CONTRIBUTING.md:296-297` cites `tools/blood/Dockerfile` instead of `toolchain.env` | Minor (`DX-DOCS-08`) |
| `pnpm` | `12.29.0` (`package.json:4`, `Dockerfile:18`, `zerodeck-dev:local`: `12.29.0`) | `pnpm@12.29.0` (`CONTRIBUTING.md`, `AGENTS.md`, `docs/guides/*`, `website/`) | Yes |
| Node.js | `>=26` (`frontend/package.json:8`), `node:26-bookworm-slim` (`Dockerfile:20`), `zerodeck-dev:local`: `v26.15.1` | `Node 26` / `Node >= 26` (`CONTRIBUTING.md:59,304`, `quickstart.md:28`, `development.md:44`, `qam-probe.md:30`, `download.astro:34`, `InstallSelector.astro:40`) | Yes |
| Python | `>=3.10` (`hosts/python/pyproject.toml:5`), `zerodeck-dev:local`: `Python 3.14.4`, matrix `3.10-3.13` (`justfile:40`) | `>=3.10`, dev image `3.14`, matrix `3.10-3.13` (`CONTRIBUTING.md:59,64,305`, `quickstart.md:27`, `development.md:43`) | Yes |
| `just` | `1.59.0` (`Dockerfile:119`, `zerodeck-dev:local`: `just 1.59.0`) | `>= 1.59.0` (`CONTRIBUTING.md:69,303`, `quickstart.md:74`, `development.md:44`) | Yes |
| Clang / lld | `Ubuntu clang 21.1.8` / `Ubuntu LLD 21.1.8` (`zerodeck-dev:local`) | `Clang/lld 21.1.8`, native `Clang >= 16` (`CONTRIBUTING.md:58,61,300`, `tools/blood/README.md:12`) | Yes |
| Docker image sizes | `zerodeck-dev:local` `4.03GB`, `zerodeck-blood-dev:0.0.25` `1.54GB` (`docker images`) | `~4.03 GB`, `~1.54 GB`, `~5.6 GB` (`quickstart.md:79`, `development.md:14-15`, `troubleshooting.md:174-175`) | Yes |
| `zerodeckd` binary size | **3.0 MiB** (`docs/architecture/performance-budget.md:27`) | `README.md:81`: `3.0 MiB` vs `website/src/pages/index.astro:64`: **`2.9 MiB`** | **Mismatch (`DX-DOCS-04`)** |
| Blood image tag in smoke test comment | `zerodeck-blood-dev:0.0.25` (`justfile:33`) | `scripts/tests/dev-smoke.sh:10`: `zerodeck-blood-dev:<pin>-verify` | **Mismatch (`DX-DOCS-06`)** |

---

## Q5 — Documentation Files to Update When One-Command Bootstrap Lands

1. `README.md` — Update Quick Start copy (exact bootstrap behavior, XDG paths, offline/checksum verification, `--docker` / `--native` flags), remove `scripts/dev-run.sh` mention, clearly separate `./.dev-home/bin/zd` from unpublished managed `zerodeck` commands.
2. `docs/guides/quickstart.md` — Replace the multi-hop prerequisite warning with the self-contained Deck one-command flow, document XDG install/cache dirs, uninstall/reset command, disk footprint, and `--no-download` / `--docker` / `--native` flags; drop `scripts/dev-run.sh` reference.
3. `docs/guides/development.md` — Update `scripts/dev.sh` subcommands/flags/env-var tables, document the bootstrap cache and lock location, clarify `just` is optional for `./scripts/dev.sh`, fix `just test-lifecycle` row (`line 173`), remove/demote `scripts/dev-run.sh` and `--check`.
4. `docs/guides/troubleshooting.md` — Rewrite "SteamOS immutable root or missing toolchain" for bootstrap failure modes (offline, SHA-256 mismatch, disk space, missing host linker/libsodium), link to `tools/blood/README.md` (not `Dockerfile`), fix `ZERODECK_BUILD_ID` (`line 153`), and qualify `libsodium.so.23` for rolling SteamOS.
5. `docs/guides/steamdeck.md` — Align "Build from main" (`lines 45-64`) with the new bootstrap contract and remove `scripts/dev-run.sh` mention.
6. `CONTRIBUTING.md` — Fix `just test-lifecycle` (`lines 132,204,225`), fix `BLOOD_SHA256_AMD64` source pointer (`lines 296-297` → `tools/blood/toolchain.env`), note user-space bootstrap option in "Running natively".
7. `AGENTS.md` — Document the new XDG bootstrap boundary, SHA-256 fail-closed requirement on downloaded toolchain artifacts, and any new `just` / `scripts/dev.sh` recipe invariants.
8. `deploy/update/README.md` — Fix `just test-lifecycle` description (`line 37`).
9. `website/src/lib/install.ts` — Update `BUILD_FROM_MAIN_COMMAND` if the entrypoint/flags change.
10. `website/src/pages/index.astro` — Fix `2.9 MiB` → `3.0 MiB` (`line 64`) and align Quick Start bullets with the bootstrap flow.
11. `website/src/pages/download.astro` & `website/src/components/InstallSelector.astro` — Update prerequisite copy to match the user-space bootstrap (no root, XDG cache, checksum-verified).
12. `website/src/pages/llms.txt.ts` & `website/src/pages/llms-full.txt.ts` — Import `BUILD_FROM_MAIN_COMMAND` from `website/src/lib/install.ts` instead of duplicating the command string.
13. `website/tests/install.test.ts`, `website/tests/site.spec.ts`, `website/tests/ux.spec.ts` — Update assertions if command text changes.
14. `scripts/tests/dev-smoke.sh` — Fix stale `<pin>-verify` comment (`line 10`).
15. `tools/blood/README.md` — Cross-link as the manual fallback to the automated user-space bootstrap.
16. `.github/ISSUE_TEMPLATE/01_bug_report.yml` — Optionally mention bootstrap cache / XDG mode under environment/toolchain fields.

---

## (a) Implementation Spec Bullets

- Define a single authoritative doc table for `scripts/dev.sh` bootstrap paths (`$XDG_DATA_HOME/zerodeck`, `$XDG_CACHE_HOME/zerodeck`), SHA-256 verification, and cleanup (`clean --purge-toolchain` or explicit `rm -rf`).
- Fix `DX-DOCS-03` (`troubleshooting.md:153`), `DX-DOCS-04` (`index.astro:64` `2.9 MiB` → `3.0 MiB`), `DX-DOCS-05` (`test-lifecycle` description across 3 files), `DX-DOCS-06` (`dev-smoke.sh:10` `-verify`), and `DX-DOCS-08` (`CONTRIBUTING.md:296-297` → `toolchain.env`) immediately as a standalone docs PR independent of bootstrap.
- Deduplicate `BUILD_FROM_MAIN_COMMAND` in `website/src/pages/llms*.txt.ts` by importing from `website/src/lib/install.ts`.
- Retire `scripts/dev-run.sh` references in user guides (keeping at most one deprecation note until the shim is removed) so `./scripts/dev` unambiguously completes to `./scripts/dev.sh`.
- Add a CI check or unit test ensuring `website/src/pages/index.astro` matches `docs/architecture/performance-budget.md` (or reads it) and that `troubleshooting.md` command examples do not drift from `justfile`/`compose.yaml`.

## (b) Ideal Contributor Command Line

```bash
git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck && ./scripts/dev.sh
```

With explicit, predictable overrides:
- `./scripts/dev.sh --docker` (force pinned Docker containers; zero host compilers required)
- `./scripts/dev.sh --native` (use host toolchain only; fail fast instead of downloading)
- `./scripts/dev.sh --port 1338` (coexist with Decky Loader)
- `./scripts/dev.sh doctor` (prints exact fix or download plan with sizes and digests)
- `./scripts/dev.sh clean --yes` (removes `.dev-home`; optional `--purge-toolchain` for XDG cache)

## (c) Impossible or Risky Claims to Avoid

- **Do not promise** zero-download offline first run on a stock Steam Deck (Blood, packages, and frontend assets must come from the network or a pre-populated bundle/cache).
- **Do not promise** pure user-space native *compilation* of Blood apps on stock SteamOS without verifying how `clang`, `lld`, glibc/OpenSSL headers, and `libsodium` headers/SONAME (`libsodium.so.23` vs Arch rolling `.so.26`) are provided — either ship a prebuilt/user-space sysroot bundle or prebuilt `zerodeckd`/`zerodeck`/`zerodeckctl`+`frontend/dist` dev artifacts.
- **Do not promise** `steamos-readonly disable` or `pacman -S` as a supported path (wiped by SteamOS updates).
- **Do not promise** automatic Podman fallback or automatic detection/stopping of Decky Loader unless actually implemented and tested.
- **Do not promise** managed `zerodeck update/upgrade/rollback` or native QAM tab support on a pre-release `main` build.

## Delivery status

Status after blocks A-D and INT-1 on `feat/dx-bootstrap`:

- DX-DOCS-01, DX-DOCS-02, DX-DOCS-03, DX-DOCS-04, DX-DOCS-05, DX-DOCS-07, DX-DOCS-08, DX-DOCS-09:
  **fixed** by the documentation commits (`c99ce89`, `59e01ec`, `420b3af`, `1753684`) aligned with
  the `./scripts/dev` bootstrap flow and website/guide corrections.
- DX-DOCS-06: **fixed in INT** - the stale `zerodeck-blood-dev:<pin>-verify` comment in
  `scripts/tests/dev-smoke.sh` was replaced with the pinned image and `frontend-build` guidance.
- DX-DOCS-10: **partially fixed** - CLI/controller now emit an actionable loader hint when a
  delegated controller is missing `libsodium.so.23` (INT-tested via loader shim), but the
  `libsodium.so.23` SONAME assumption against rolling SteamOS is still unverified and libsodium is
  not bundled in user space. A documentation follow-up worker updates the remaining prose.
