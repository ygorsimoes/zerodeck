# DX bootstrap audit — Area C: command surface and UX of the CLI

Read-only audit of the user-facing commands (`zerodeck`, `zerodeckctl`, `zerodeck-release`,
`zerodeck-policy`, plus the shipped `zerodeck-install`, `zerodeck-recover`, `zerodeck-signer` and
`zerodeckd` entry points), the generated `dev-home/bin/zd` wrapper, and the generated `dev.env`.
Shell-script internals (Area A) and documentation (Area D) are only referenced where the command
surface overlaps them.

Date: 2026-12-28. Worktree: `dx-bootstrap-audit-cli` (commit base `8ec5d22`). No production code,
tests, docs or scripts were modified; the only commit is this note.

## Reproduction environment (all commands below were run inside Docker)

Host Docker images used:

- `zerodeck-blood-dev:0.0.25` for building the Blood binaries and running them;
- `zerodeck-dev:local` for the clean-host / no-Blood / no-Docker simulation.

Binaries were built from this worktree into `/var/tmp/cli-audit/bin`:

```bash
mkdir -p /var/tmp/cli-audit/bin "$HOME/.cache/blood"
docker run --rm --user "$(id -u):$(id -g)" \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v "$PWD:/workspace" -v "$HOME/.cache/blood:/home/dev/.cache/blood" \
  -v /var/tmp/cli-audit/bin:/out -w /workspace zerodeck-blood-dev:0.0.25 bash -lc '
    set -e
    blood pkg fetch
    for pair in "daemon.main:zerodeckd" "zerodeck_cli.main:zerodeck" "controller.main:zerodeckctl" \
      "policy.main:zerodeck-policy" "release.main:zerodeck-release" "recover.main:zerodeck-recover" \
      "installer.main:zerodeck-install" "signer.main:zerodeck-signer"; do
      entry=${pair%%:*}; name=${pair##*:}
      blood build "$entry" -o "/out/$name"
    done
  '
```

Result: all 8 binaries built, exit `0`.

Non-root simulation used `--user 1000:1000`, `HOME=/tmp/zdhome`, and
`PATH=/bin-audit:/usr/bin:/bin` (no `~/.local/bin`, no `sudo`, no `journalctl`, no `systemctl` in
the Blood image). The dev home was prepared with the generated wrapper:

```bash
docker run --rm -v "$PWD:/workspace" -v /var/tmp/cli-audit/devhome:/devhome -w /workspace \
  zerodeck-blood-dev:0.0.25 bash -lc \
  './scripts/dev.sh setup --native --home /devhome --no-frontend --no-demo-plugin --no-cef-check'
# exit 0
```

Clean-machine / no-toolchain simulation:

```bash
docker run --rm --user 1000:1000 -v "$PWD:/workspace:ro" --entrypoint bash zerodeck-dev:local -c '
  set +e; export PATH=/usr/bin:/bin HOME=/tmp/zdhome; mkdir -p "$HOME"; cd /workspace
  ./scripts/dev.sh --home /tmp/zdhome/devhome > /tmp/o 2>/tmp/e
  echo "exit=$?"; cat /tmp/o; cat /tmp/e
'
```

Output (exit `1`; the `--home` argument only avoids the read-only bind mount of this worktree —
the default `.dev-home` is created inside a normal writable checkout):

```text
exit=1
--stdout--
--stderr--
dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

### Docker artifacts versus real target risks

- The pinned images have `/usr/bin/sudo`, `journalctl` and `systemctl` absent (and `zerodeck-dev`
  has no `docker` CLI inside the container). “cannot run sudo” reproductions are therefore not a
  literal stock-Steam-Deck error, but they expose real unconditional `sudo` invocations that also
  prompt for a password on the Deck when using a user-owned dev root.
- UID 1000 in `zerodeck-blood-dev:0.0.25` is named `ubuntu`, not `deck`. The documented default
  `/home/deck/homebrew` therefore looks wrong in the container; it is also wrong for any non-`deck`
  user and for a future XDG user-space install.
- The clean-host simulation mounted the worktree read-only, so `--home` points to a writable scratch
  directory; `scripts/dev.sh --help` reported no `bootstrap` subcommand, which is independent of the
  mount.
- `libsodium.so.23` exists in both pinned images. The missing-library reproduction moved it aside
  inside an ephemeral container to model a minimal host.

---

## Q1. Command surface, help, subcommands, exit codes and error text

Full root `--help` output for every command is copied verbatim in Appendix A. Summary of the
surfaces:

### 1.1 `zerodeck` (public wrapper)

- Root help: `Usage: zerodeck [OPTIONS] <COMMAND>`, 17 visible commands (`qam`, `status`, `restart`,
  `reset-cef`, `update`, `upgrade`, `switch`, `rollback`, `repair`, `doctor`, `dashboard` / alias
  `tui`, `logs`, `backup`, `restore`, `uninstall`, `completions`, `help`), global flags `--json`,
  `--quiet`, `--no-color`, `--check`, `--yes`, `--offline`, `--root`, `--controller`, `-h/--help`,
  `-V/--version`.
- Exit-code block printed in root help: `0` success, `1` operational failure, `2` usage/unsupported
  flag/missing argument or confirmation, `75` start required.
- Subcommand help is static and command-specific (Appendix A.3 lists the per-command options read
  from `apps/cli/render.blood`; selected examples were captured verbatim).
- `zerodeck status --help` / `zerodeck dashboard --help` / `zerodeck logs --help` /
  `zerodeck upgrade --help` were captured verbatim and match the source. All exit `0`.

Representative bad-usage / failure reproductions (all inside `zerodeck-blood-dev:0.0.25`, non-root
uid 1000, `PATH=/bin-audit:/usr/bin:/bin`, `HOME=/tmp/zdhome`):

| Command | Exit | Exact output (stdout empty unless noted; stderr shown) |
|---|---:|---|
| `zerodeck` | 2 | `zerodeck: a subcommand is required but one was not provided` |
| `zerodeck frobnicate` | 2 | `zerodeck: unrecognized subcommand 'frobnicate'` |
| `zerodeck --bogus` | 2 | `zerodeck: unexpected argument '--bogus' found` |
| `zerodeck qam` | 2 | `zerodeck: the following required arguments were not provided: <ACTION>` |
| `zerodeck qam sideways` | 2 | `zerodeck: invalid value 'sideways' for '<ACTION>' [possible values: status, off, auto, on]` |
| `zerodeck repair` | 2 | `zerodeck: repair reinstalls the currently installed build; rerun with --yes after reviewing \`zerodeck repair --check\`` |
| `zerodeck backup` | 2 | `zerodeck: the following required arguments were not provided: --output <OUTPUT>` |
| `zerodeck dashboard` (non-TTY) | 1 | `zerodeck: dashboard requires an interactive terminal; use \`zerodeck status --json\`` |
| `zerodeck logs --install` (no report) | 1 | `zerodeck: no installation report` |

Missing controller / root / privilege and unreachable daemon:

| Command | Exit | Exact output |
|---|---:|---|
| `zerodeck status` (no controller at default path) | 1 | `zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: No such file or directory` + `  hint: pass \`--controller <PATH>\` or set ZERODECK_CONTROLLER (dev env: ZERODECK_CONTROLLER, ZERODECK_UPDATE_ROOT, UNPRIVILEGED_PATH, PRIVILEGED_PATH)` |
| `zerodeck update` (no `sudo` on PATH) | 1 | `zerodeck: cannot run sudo: No such file or directory` + `  hint: for a user-writable dev root, run \`/home/.zerodeck/bin/zerodeckctl ... --root /home/.zerodeck\` directly (dev env: ZERODECK_CONTROLLER, ZERODECK_UPDATE_ROOT, UNPRIVILEGED_PATH, PRIVILEGED_PATH)` |
| `zerodeck status --root /tmp/nonexistent-root` (with `ZERODECK_CONTROLLER=/bin-audit/zerodeckctl`) | 1 | `zerodeckctl: update root not found: /tmp/nonexistent-root` |
| `zerodeck doctor --root /tmp/nonexistent-root` (with controller) | 1 | doctor report on stdout: `fail update root: /tmp/nonexistent-root is not a directory` … `doctor: 5 ok, 4 warn, 2 fail`; stderr: `zerodeckctl: doctor found 2 failure(s)` |
| `zerodeck reset-cef --root /tmp/emptyroot` (no daemon) | 1 | `zerodeckctl: reset-cef request failed: network request failed: connect to pinned address failed` |
| `zerodeck logs --root /tmp/emptyroot` (no `journalctl`) | 1 | `zerodeckctl: cannot run journalctl: No such file or directory; for local dev runs check <home>/logs/daemon.log` |
| `zerodeck status` with `ZERODECK_CONTROLLER=/bin-audit/zerodeckctl` and missing `libsodium.so.23` | 127 | `/bin-audit/zerodeckctl: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory` |

`zerodeck --help`, `zerodeck --version`, `zerodeck help` and all subcommand `--help` exit `0`
without root.

### 1.2 `zerodeckctl` (controller)

- Root help: 21 commands (`status`, `doctor`, `update`, `upgrade`, `switch`, `preview`, `rollback`,
  `repair`, `backup`, `restore`, `uninstall`, `qam`, `dashboard` / `tui`, `reset-cef`, `logs`,
  `recover`, `admin`, `steam-preflight`, `bootstrap`, `unquarantine`, `adopt-plugin`).
- Global flags include `--root`, `--json`, `--yes`, `--check`, `--offline`, `--quiet`, `--no-color`,
  `--verbose`, `--metadata-url`, `--targets-url`, `--pr`, `--controller`, `-h`, `-V`.
- Help does **not** print the shared exit-code contract even though `zerodeckctl` uses exit `2` for
  usage errors and `75` for start-required (`apps/controller/operations.blood:26-45`).
- Representative behavior:

| Command | Exit | Exact output (stdout unless noted; stderr shown) |
|---|---:|---|
| `zerodeckctl` | 2 | `zerodeckctl: a subcommand is required; use \`zerodeckctl --help\`` |
| `zerodeckctl frobnicate` | 2 | `zerodeckctl: unrecognized subcommand 'frobnicate'` |
| `zerodeckctl --bogus` | 2 | `zerodeckctl: unexpected argument '--bogus' found` |
| `zerodeckctl status --bogus` | 2 | `zerodeckctl: unexpected argument '--bogus' found` |
| `zerodeckctl status extra --root /tmp/emptyroot` | **0** | `status: unavailable (no readable public snapshot; it is refreshed on the next install, update or check)` — extra positional silently ignored |
| `zerodeckctl doctor extra --root /tmp/emptyroot` | 1 | full doctor report; extra positional silently ignored |
| `zerodeckctl qam sideways --root /tmp/emptyroot` | 2 | `zerodeckctl: invalid value 'sideways' for '<ACTION>': possible values: status, off, auto, on` |
| `zerodeckctl qam status on --root /tmp/emptyroot` | 2 | `zerodeckctl: a qam action is required: status, off, auto or on` (misleading: an action was supplied) |
| `zerodeckctl --json switch stable --root /tmp/emptyroot` | 1 | `zerodeckctl: --json is not supported by this command` |
| `zerodeckctl switch --json stable --root /tmp/emptyroot` | 1 | `zerodeckctl: no verified release authorization for channel \`stable\`; run \`zerodeckctl update --channel stable\`` |
| `zerodeckctl completions` | 1 | `zerodeckctl: completions are handled by the public zerodeck wrapper` |
| `zerodeckctl bootstrap --root /tmp/emptyroot` | 2 | `zerodeckctl: the following required arguments were not provided: --generation <GENERATION>` |
| `zerodeckctl admin --root /tmp/emptyroot` | 2 | `zerodeckctl: an admin action is required: check, plan, apply, apply-env, verify, operation, cancel, capabilities, authorize or status` |
| `zerodeckctl status --quiet --root /tmp/emptyroot` | 0 | `status: unavailable (no readable public snapshot; it is refreshed on the next install, update or check)` (machine-consumed stream intentionally preserved) |
| `zerodeckctl status --json --root /tmp/emptyroot` | 0 | `{"available":false,"detail":"no readable public snapshot; it is refreshed on the next install, update or check","schema":1}` |
| `zerodeckctl recover --root /tmp/emptyroot` | 0 | `zerodeckctl: no pending activation` |

Unreachable-daemon / state paths: `reset-cef` with a valid daemon absent returns
`zerodeckctl: reset-cef request failed: network request failed: connect to pinned address failed`
(exit `1`); with an invalid `ZERODECK_READY_URL=not-a-url` it returns
`zerodeckctl: invalid ZERODECK_READY_URL: not-a-url` (exit `1`).
`zerodeckctl status --root /root` as non-root exits `0` with the public `unavailable` snapshot and no
warning; `zerodeckctl doctor --root /root` exits `1` and does say
`warn update state: private state is not readable ... run with sudo for full detail`.

### 1.3 `zerodeck-release`

- Root help lists 28 command entries (versions/archive/assets/body/package/manifest/plan/cut/
  candidate/tag/publish/attest/verify/verify-descriptor/verify-channel/sign-channel/
  update-channels/provenance/qualify/verify-predicate/preview-prepare/preview-publish/
  preview-revoke/sign-preview-index/verify-preview-index/promote-image-aliases/docs-links/doctor
  plus nested `archive`, `versions`, `provenance`, `docs-links` subcommands).
- `-h/--help` and `-V/--version` exit `0`. Nested `--help` works for known commands
  (`zerodeck-release versions --help` exit `0`).
- Help has no exit-code section; no-arguments prints a one-line usage to **stdout** and exits `2`.

| Command | Exit | Exact output |
|---|---:|---|
| `zerodeck-release` | 2 | stdout: `usage: zerodeck-release <versions\|archive\|assets\|body\|package\|manifest\|plan\|cut\|candidate\|tag\|publish\|attest\|verify\|verify-descriptor\|verify-channel\|sign-channel\|update-channels\|provenance\|qualify\|verify-predicate\|preview-prepare\|preview-publish\|preview-revoke\|sign-preview-index\|verify-preview-index\|promote-image-aliases\|docs-links\|doctor> ...` |
| `zerodeck-release frobnicate` | 2 | `zerodeck-release: unknown command: frobnicate` |
| `zerodeck-release frobnicate --help` | 2 | `zerodeck-release: unknown command: frobnicate` |
| `zerodeck-release versions frobnicate` | 2 | `zerodeck-release: unknown versions subcommand: frobnicate` |
| `zerodeck-release assets --dist /tmp` | 2 | `zerodeck-release: missing required argument --tag` |
| `zerodeck-release doctor` | 2 | `zerodeck-release: doctor requires --dist <DIR> --tag <TAG> or signature check arguments` |
| `zerodeck-release doctor --bogus` | 2 | `zerodeck-release: doctor requires --dist <DIR> --tag <TAG> or signature check arguments` (unknown flag masked) |
| `zerodeck-release tag --tag v0.0.0 --repo bad` | 1 | `zerodeck-release: --repo must be owner/repo` |
| `zerodeck-release --api-base https://api.github.com tag --tag v0.0.0` (no token) | 1 | `zerodeck-release: GH_TOKEN is required for release creation` |
| `zerodeck-release versions check /workspace` | 0 | `check-version: ok (0.1.0)` |
| `zerodeck-release versions check /root` (non-root) | 1 | `check-version: cannot stat /root/VERSION: Permission denied` then `check-version: version mismatch(es)` (misleading summary) |
| `zerodeck-release` on a host without `libsodium.so.23` | 127 | `zerodeck-release: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory` |

### 1.4 `zerodeck-policy`

- Root help: `graph` and `license` subcommands, `-h/--help`, `-V/--version`, explicit exit-code block
  (`0` satisfied, `1` violation/I/O, `2` usage).
- Nested help includes `--root`, `--json` (and `--lock`/`--licenses` for `license`) and JSON schema
  description. All `--help` exit `0`.
- As non-root: `zerodeck-policy graph --root /workspace` exit `0`
  (`check-graph: ok (45 packages)`); `zerodeck-policy license --root /workspace` exit `0`
  (`check-license: ok (6 locked dependencies, licenses and origins verified)`).
- Usage/error quality is the best of the four: errors include `Run 'zerodeck-policy --help' for
  usage.`

| Command | Exit | Exact output |
|---|---:|---|
| `zerodeck-policy` | 2 | `zerodeck-policy: missing subcommand (expected 'graph' or 'license')` + blank line + `Run 'zerodeck-policy --help' for usage.` |
| `zerodeck-policy frobnicate` | 2 | `zerodeck-policy: unknown subcommand 'frobnicate' (expected 'graph' or 'license')` + usage line |
| `zerodeck-policy graph --root` | 2 | `zerodeck-policy: a non-empty value is required for '--root'` + usage line |
| `zerodeck-policy graph extra` | 2 | `zerodeck-policy: unexpected argument 'extra' for subcommand 'graph'` + usage line |
| `zerodeck-policy graph --root /tmp/zdempty` | 1 | `check-graph: no package.blood found` |
| `zerodeck-policy graph --root /tmp --json` | 1 | stdout: `{"ok":false,"packages":0,"errors":["no package.blood found"]}` |
| `zerodeck-policy license --root /tmp/zdempty` | 1 | `check-license: package.lock is missing` + `check-license: 1 problem(s)` |

### 1.5 Other shipped command entry points (secondary, for completeness)

- `zerodeck-recover --help` / `--version` exit `0`; `zerodeck-recover --bogus` exits `2` with
  `zerodeck-recover: unexpected argument '--bogus' found`; `zerodeck-recover --check --root
  /tmp/zdempty` exits `0` with `zerodeck-recover: no interrupted transaction`. Help has minimal
  options and no explicit exit-code block. It links only libc, not libsodium.
- `zerodeck-install --help` exits `0`; no args exits `2` with
  `zerodeck-install: error: a subcommand is required: verify, plan, install or host` followed by
  `Usage: zerodeck-install <verify|plan|install|host> [OPTIONS]`; `zerodeck-install plan` reports
  only the next missing required argument (`--free-bytes <FREE_BYTES>`) instead of all required
  arguments. Requires `libsodium.so.23` even for `--help`.
- `zerodeck-signer --help` exits `0`; no args exits `2` with
  `zerodeck-signer: a command is required ('sign', 'verify', 'public-key', or 'keygen')` plus
  `Run 'zerodeck-signer --help' for usage.`; `zerodeck-signer sign` exits `2` with
  `zerodeck-signer: sign requires --key <PATH>`; `--bogus` exits `2`. Requires `libsodium.so.23`
  even for `--help`.
- `zerodeckd --help` exits `0`; `--version` prints `zerodeckd 0.1.0`; `--bogus` exits `2` with
  `zerodeckd: unknown argument: --bogus`; `--port 99999` exits `2` with
  `zerodeckd: invalid --port: 99999`; `--host nonsense --check-config` exits `2` with the
  non-loopback refusal and opt-in hint; `--check-config` exits `0` but prints startup diagnostics to
  stderr and only warns when no frontend is configured; `--healthcheck` with no daemon exits `1` with
  `healthcheck failed: connect 127.0.0.1:1337` (or the configured host:port).
- `zerodeckd --check-config` with a bad `ZERODECK_PYTHON_HOST=/tmp/no-such-host` exits `1`:
  `zerodeckd python host unavailable at /tmp/no-such-host: zerodeck_py_host package (__init__.py) not found`
  and `check-config failed: python host unusable at /tmp/no-such-host: zerodeck_py_host package (__init__.py) not found`;
  missing interpreter with `--python-bin /tmp/no-python` similarly says
  `python interpreter binary not found`, with no `next:` hint.

### 1.6 Availability without root

All help/version output, the generated wrapper, `zerodeck-policy graph|license`,
`zerodeck-release versions check`, `zerodeck-recover --check`, and read-only `zerodeck status` /
`qam status` (against a readable dev root) worked as UID 1000. Commands needing root state either
run `sudo` or operate on a root-owned `--root`; direct `zerodeckctl --root <dir>` works on
user-writable roots without root privileges.

### 1.7 Are errors one-line, actionable, and do they suggest the next command?

- **Concise and one to three lines:** mostly yes (`zerodeck`, `zerodeck-policy`, `zerodeck-install`
  mapped errors).
- **Actionable:** only partially. The missing-controller and missing-`sudo` hints name environment
  variables but not the one command a fresh clone should run (`./scripts/dev.sh` or a future
  `bootstrap`). Loader errors (`libsodium`), `reset-cef` connection errors, `logs --install`, and
  `zerodeckd --check-config`/`--healthcheck` lack next commands. `zerodeck-policy` is the positive
  exception.
- **Suggestions / typo tolerance:** no “did you mean” suggestions in any hand-written parser;
  `zerodeck statu` and `zerodeck updat` simply say unrecognized subcommand. `zerodeckctl` and
  `zerodeck` even return root help `exit 0` for `unknown --help`.

---

## Q2. Duplication between `just`, `scripts/dev.sh` and the CLI

The repository currently exposes three overlapping layers, with colliding names for different
operations (`justfile:64-92`, `scripts/dev.sh:45-78`, `apps/cli/render.blood:54-57`,
`apps/controller/main.blood:586-613`):

| Intent | `just` | `scripts/dev.sh` | CLI |
|---|---|---|---|
| First run / build + launch | `just dev` → `./scripts/dev.sh run` | `dev.sh run` (builds, writes `.dev-home`, launches daemon) | `zerodeck` (requires an already-built binary/controller; no `bootstrap`) |
| Prepare toolchain/dev home | `just setup` (builds Docker dev/Blood images + `pnpm` deps) | `dev.sh setup` (builds via Blood/Docker, writes binaries, `dev.env`, `zd`) | none |
| Diagnostics | `just check-*`, `dev-smoke` | `dev.sh doctor` (dev prerequisites, port, CEF, git) | `zerodeck doctor` → `zerodeckctl doctor` (managed-install report; exits `1` on a fresh dev home) |
| Check gates | `just check` (full CI in dev image), `just check-blood`, `just check-policy` | `dev.sh check` (blood check + policy graph/license + versions) | none |
| Logs | `just logs` (compose runtime container) | `dev.sh logs` (`<home>/logs/daemon.log`) | `zerodeck logs` (journalctl units; fails in dev home) |
| Clean | `just clean` (calls `dev.sh clean --yes` + compose down + rm `.blood`) | `dev.sh clean` (safety-checked removal of dev home) | `zerodeck uninstall` (managed installation only) |
| Run runtime image | `just up/down/smoke/build` | none | `zerodeck restart` (managed systemd service) |
| Release tooling | `just release`, `preview-*`, `update-channels`, `dist` | none | `zerodeck-release ...` (some wrappers add Docker/key mounts) |

Observations:

1. **`setup` means two different things.** `just setup` builds both container images and installs
   workspace dependencies (`justfile:64-70`); `./scripts/dev.sh setup` prepares a dev home after
   using host Blood or Docker (`scripts/dev.sh:455-553`). A newcomer cannot tell which one to run.
2. **`check` means two different scopes.** `just check` runs the full CI suite inside the dev
   container; `dev.sh check` runs only `blood check`, policy graph/license and version check. Neither
   mentions the other in its help.
3. **Three different `logs`.** `just logs` = compose runtime container; `dev.sh logs` = dev daemon
   file; `zerodeck logs` = managed systemd journal. The dev wrapper advertises `zd logs`
   (`scripts/dev.sh:676`) but that command fails because it still invokes `journalctl`
   (`apps/controller/operations_logs.blood:195-201`).
4. **Two different `doctor` exit contracts.** `dev.sh doctor` exits `0` unless a blocking runtime
   prerequisite is missing; `zerodeck doctor` exits `1` on a fresh dev home (active generation
   absent, managed service unavailable), as documented in quickstart but easily mistaken for a
   broken dev setup. They inspect different roots (`ROOT` checkout vs update root).
5. **`just clean` duplicates and supersedes `dev.sh clean`** by also removing `.blood` and compose
   volumes; `dev.sh clean` protects against unsafe paths (`scripts/dev.sh:735-785`), while the
   `just` recipe appends its own `rm -rf .blood .dev-homebrew`.
6. **`just release`/`preview-*`/`update-channels` wrap the same `zerodeck-release` commands** to
   provide pinned container execution and read-only key mounts. That duplication is intentional
   environment wrapping, not duplicate semantics, but the help/error surface is split (e.g.
   `just release --help` requires building the release binary first).

Which `dev.sh` subcommands should live inside the CLI once Blood exists:

- **Move/absorb (steady-state, useful after first build):**
  - `doctor` → `zerodeck dev doctor` (or `zerodeck doctor --dev`), keeping `zerodeck doctor` for
    managed installs; `dev.sh doctor` becomes a thin fallback that execs the built binary when
    present.
  - `logs` → make `zerodeck logs` detect a dev home (`ZERODECK_DEV_HOME` or a readable non-default
    root) and tail `<home>/logs/daemon.log`; `dev.sh logs` delegates. This removes the three-way
    `logs` ambiguity and fixes finding DX-C-07.
  - `clean` → `zerodeck dev clean` with the existing safety checks; `dev.sh clean` delegates;
    keep `zerodeck uninstall` strictly for the managed install.
  - `check` → `zerodeck dev check` could orchestrate `blood check`, `zerodeck-policy graph|license`
    and `zerodeck-release versions check` with one summary; keep `just check` as the full CI matrix
    and make `dev.sh check` delegate to `zerodeck dev check` when binaries exist.
  - `run` → optional `zerodeck dev run` convenience that execs the bootstrap/launcher; keep
    `scripts/dev.sh run` as the underlying source build.
- **Keep in shell (must work before a binary exists):** `bootstrap` (new), `run`/`setup` source
  build and toolchain bootstrap, and the `just` recipes that wrap Docker/pinned images. A fresh
  clone cannot rely on a compiled `zerodeck` CLI to bootstrap the compiler that builds it.
- **Rename collisions:** make `just bootstrap` the primary first-run recipe (calling
  `./scripts/dev.sh bootstrap`), rename `just setup` to `just images`/`just dev-images`, and keep
  `just logs` explicitly as `runtime-logs` (or document that it follows the compose service).

---

## Q3. What a contributor must know on a clean machine, expressed as CLI errors/gaps

| Topic | What the CLI currently says / does | Gap |
|---|---|---|
| Install path | Default `--root` is `/home/.zerodeck` (root-owned); default `--homebrew` is `/home/deck/homebrew`; `zerodeck --help` prints those static defaults (`apps/cli/commands.blood:9-13`, `render.blood:18`). Dev home is `./.dev-home` with `ZERODECK_UPDATE_ROOT=<home>/update-root`. | Not `~/.zerodeck`; no XDG/user-space defaults (`~/.local/share/zerodeck`). On a clean machine `zerodeck status` says `cannot run /home/.zerodeck/bin/zerodeckctl: No such file or directory` and hints at env vars, not `./scripts/dev.sh` or `bootstrap`. Even with controller present, missing root gives plain `zerodeckctl: update root not found: ...` with no next command. |
| `sudo` | `zerodeck` requests privileged commands via `sudo` when euid != 0 (`apps/cli/cli.blood:98-119`). Help never says which commands invoke `sudo`, and there is no `--no-sudo` on the public CLI. | On a clean machine with no `sudo`, error is `cannot run sudo: No such file or directory` + hint to run controller directly. On a stock Deck `sudo` exists, so the first symptom is a password prompt without prior warning. In a user-owned dev home, `zd update`, `zd upgrade --check`, `zd rollback`, `zd switch back`, `zd qam off` still request `sudo`; only `qam status` strips it (`exec.blood:312-331`). |
| `libsodium` | `zerodeck`, `zerodeckd`, `zerodeck-recover` do not link it; `zerodeckctl`, `zerodeck-install`, `zerodeck-release`, `zerodeck-signer` do (`ldd` evidence). | Missing `libsodium.so.23` gives raw dynamic-loader text and exit `127` for both direct tools and delegated `zerodeck status/doctor`; no hint to install the runtime package, use Docker, or set a library path. Even `zerodeckctl --help` and `zerodeck-release --help` fail with exit `127`. |
| Port | Default `1337` (`apps/daemon/config.blood:9`, `apps/cli/commands.blood:15`). `dev.sh` accepts `--port` and reports it, but writes `ZERODECK_DEV_PORT` to `dev.env` which no binary reads; it does not write `ZERODECK_READY_URL`. | `zd reset-cef` with dev daemon on `--port 1400` connects to `1337` and prints the generic `connect to pinned address failed`; `zerodeckd --healthcheck` prints only `healthcheck failed: connect 127.0.0.1:1337`; no hint about Decky Loader conflict or `SERVER_PORT`/`--port`/`ZERODECK_READY_URL`. |
| Auth token (`X-Decky-Auth`) | `reset-cef` fetches `/auth/token` internally and sends `X-Decky-Auth` (`apps/controller/operations_qam.blood:318-356`). CLI help/tests never mention auth, token, URL or port. | Contributor must discover `/auth/token`, `X-Decky-Auth` and the port from docs/curl examples. No `zerodeck url`, `zerodeck token`, `zerodeck open` or `zd token` command; connection errors never mention auth/token endpoint. |
| Python host | Daemon requires `python3 >= 3.10` and `hosts/python` (`zerodeckd --check-config`). | Bad `ZERODECK_PYTHON_HOST` or `--python-bin` prints `python host unavailable ...` / `check-config failed: ...` with exit `1`, but no `next:` suggesting `set ZERODECK_PYTHON_HOST` or running setup from the checkout. `--check-config` also prints success-looking startup lines to stderr even on warnings. |
| Dev logs | `zd logs` calls `journalctl`; error says check literal `<home>/logs/daemon.log`. `dev.sh` knows the real dev log at `<home>/logs/daemon.log`. | No automatic dev-log routing; error doesn't print the actual path; `zd logs` fails in dev home even though readiness summary advertises `zd ... logs`. |
| Installation report | `zerodeck logs --install` reads the newest `install-*.log` under `$XDG_STATE_HOME/zerodeck/logs` or `$HOME/.local/state/zerodeck/logs`. | Failure `zerodeck: no installation report` gives neither the searched directory nor the fact that only the desktop installer writes reports; empty / unreadable directories are indistinguishable. |
| Repair | `zerodeck repair` requires the sibling `zerodeck-install` built next to the controller (`exec.blood:98-105`). | `scripts/dev.sh` builds only `zerodeckd`, `zerodeck`, `zerodeckctl`, so `zd repair --check`/`--yes` always fail in the dev home: `repair requires the pinned installer at /devhome/bin/zerodeck-install (run install.sh --force-reinstall)`; no indication that repair is managed-install-only and dev installs should use `./scripts/dev.sh`. |

---

## Findings

All findings were reproduced inside Docker as described above. Severity: `P0` blocks the
one-command first run; `P1` forces manual steps or a confusing failure; `P2` is polish.

### DX-C-01 — P0 — No `bootstrap` command or first-run entry point exists

**Evidence:** `scripts/dev.sh:45-78` lists only `run|setup|doctor|logs|clean|check`; no
`bootstrap` case exists in `scripts/dev.sh` or `apps/cli/parser.blood:389-487` (`parse_subcommand`
has no bootstrap). In a clean-host simulation with no Blood and no Docker reachable (the maintainer's
Steam Deck state), the first command fails before any useful bootstrap progress:

```bash
docker run --rm --user 1000:1000 -v "$PWD:/workspace:ro" --entrypoint bash zerodeck-dev:local -c '
  set +e; export PATH=/usr/bin:/bin HOME=/tmp/zdhome; mkdir -p "$HOME"; cd /workspace
  ./scripts/dev.sh --home /tmp/zdhome/devhome > /tmp/o 2>/tmp/e
  echo "exit=$?"; cat /tmp/o; cat /tmp/e'
```

```text
exit=1
--stdout--
--stderr--
dev: error: no Blood 0.0.25 on PATH and no reachable Docker daemon
  next: install Blood 0.0.25 or Docker (see docs/guides/troubleshooting.md), or pass --native/--docker
```

`./scripts/dev.sh --help` (exit `0`) confirms no bootstrap option:

```text
Usage:
  ./scripts/dev.sh [GLOBAL OPTIONS] [run|setup|doctor|logs|clean|check] [OPTIONS]
```

**Fix:** Add a `bootstrap` subcommand (available immediately after clone, before any binary exists)
that detects the host and either uses a pinned user-space toolchain/release binary bundle or
reports the honest container fallback; it must not require root or system packages. After it
succeeds it should hand off to the CLI for steady-state commands. See Q4 for the exact output
contract.

### DX-C-02 — P1 — Default paths are root-owned, deck-specific and the error does not name the next command

**Evidence:** `apps/cli/commands.blood:9-13` hardcodes `DEFAULT_ROOT = "/home/.zerodeck"` and
`DEFAULT_HOMEBREW = "/home/deck/homebrew"`; `apps/cli/render.blood:18` prints `[default:
/home/.zerodeck]`; `apps/controller/main.blood:155-187` uses the same defaults. There is no
`~/.zerodeck`, `~/.local/share/zerodeck`, or XDG resolution for the CLI/controller defaults.

Reproduced (uid 1000, minimal PATH, no installed controller):

```text
$ zerodeck status
exit=1
zerodeck: cannot run /home/.zerodeck/bin/zerodeckctl: No such file or directory
  hint: pass `--controller <PATH>` or set ZERODECK_CONTROLLER (dev env: ZERODECK_CONTROLLER, ZERODECK_UPDATE_ROOT, UNPRIVILEGED_PATH, PRIVILEGED_PATH)
```

With `ZERODECK_CONTROLLER=/bin-audit/zerodeckctl`:

```text
$ zerodeck status --root /tmp/nonexistent-root
exit=1
zerodeckctl: update root not found: /tmp/nonexistent-root
```

`zerodeckctl doctor` as a non-deck user also reports `warn plugin store:
/home/deck/homebrew/plugins does not exist`, showing the hardcoded home. (Container artifact:
the image user is `ubuntu`, but the same mismatch exists for any non-`deck` Linux user and for
the XDG layout proposed for a user-space bootstrap.)

**Fix:** Resolve defaults in this order: explicit `--root`/env, `ZERODECK_DEV_HOME`/dev env,
`$XDG_DATA_HOME/zerodeck` (fallback `~/.local/share/zerodeck`) for user-space installs, then the
managed `/home/.zerodeck` only for root-owned managed installs. Make the missing-controller error
say `run ./scripts/dev.sh bootstrap (or ./scripts/dev.sh) from the checkout` before the env-var
hint, and make “root not found” mention how to install or pass `--root`.

### DX-C-03 — P1 — Missing `libsodium.so.23` is a raw dynamic-linker crash (exit 127) with no hint

**Evidence:** `ldd` shows `zerodeckctl`, `zerodeck-install`, `zerodeck-release` and
`zerodeck-signer` link `libsodium.so.23`; `apps/cli/exec.blood:251-260` only formats spawn errors
from `Process.run_status`, not loader failures where the process is spawned but the dynamic loader
exits `127`. Reproduced by moving the library aside inside an ephemeral container:

```bash
docker run --rm -v /var/tmp/cli-audit/bin:/bin-audit:ro --entrypoint bash zerodeck-blood-dev:0.0.25 -lc '
  set +e; mv /usr/lib/x86_64-linux-gnu/libsodium.so.23 /usr/lib/x86_64-linux-gnu/libsodium.so.23.hidden
  export PATH=/bin-audit:/usr/bin:/bin HOME=/tmp/zdhome ZERODECK_CONTROLLER=/bin-audit/zerodeckctl
  mkdir -p "$HOME" /tmp/emptyroot
  for c in "zerodeck --help" "zerodeckctl --help" "zerodeck-install --help" "zerodeck-release --help" "zerodeck-signer --help" "zerodeck status --root /tmp/emptyroot" "zerodeck doctor --root /tmp/emptyroot"; do
    echo "== $c"; bash -c "$c" >/tmp/o 2>/tmp/e; echo "exit=$?"; cat /tmp/o; cat /tmp/e; done'
```

Key results:

```text
== zerodeck --help
exit=0
(help printed: zerodeck itself does not link libsodium)
== zerodeckctl --help
exit=127
zerodeckctl: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory
== zerodeck-install --help
exit=127
zerodeck-install: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory
== zerodeck-release --help
exit=127
zerodeck-release: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory
== zerodeck-signer --help
exit=127
zerodeck-signer: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory
== zerodeck status --root /tmp/emptyroot
exit=127
/bin-audit/zerodeckctl: error while loading shared libraries: libsodium.so.23: cannot open shared object file: No such file or directory
```

**Fix:** Bundle or load libsodium from the user-space installation (or link statically where
feasible), and when a delegated child exits `127` with `error while loading shared libraries` in
stderr, replace/augment the stderr with `next: libsodium.so.23 is missing; run ./scripts/dev.sh
doctor or use Docker (see docs/guides/quickstart.md#prerequisites)`. At minimum ensure `--help` on
the maintenance tools works without runtime libraries, or make the bootstrap check fail early with
a hint before spawning.

### DX-C-04 — P1 — User-owned dev home still invokes `sudo` for most commands

**Evidence:** `apps/cli/cli.blood:98-119` marks `update`, `upgrade`, `switch`, `rollback`,
`restore`, `uninstall`, `qam` as privileged. `apps/cli/exec.blood:312-331` only removes `sudo`
for `.Qam { action: .Status }` and only when `is_readable_dev_root` succeeds. `scripts/dev.sh:459`
exports `ZERODECK_DEV_HOME`, but no shipped code reads it.

Reproduced with the generated dev home (`/devhome`, owned by UID 1000, `dev.env` sourced by `zd`):

```text
$ /devhome/bin/zd qam status
exit=0
qam mode: auto (default)
...
$ /devhome/bin/zd qam off
exit=1
zerodeck: cannot run sudo: No such file or directory
  hint: for a user-writable dev root, run `/devhome/bin/zerodeckctl ... --root /devhome/update-root` directly (dev env: ZERODECK_CONTROLLER, ZERODECK_UPDATE_ROOT, UNPRIVILEGED_PATH, PRIVILEGED_PATH)
$ /devhome/bin/zd update --channel stable
exit=1
zerodeck: cannot run sudo: No such file or directory
  hint: for a user-writable dev root, run `/devhome/bin/zerodeckctl ... --root /devhome/update-root` directly ...
$ /devhome/bin/zd upgrade --check
exit=1
zerodeck: cannot run sudo: No such file or directory ...
$ /devhome/bin/zd rollback
exit=1
zerodeck: cannot run sudo: No such file or directory ...
$ /devhome/bin/zd switch back
exit=1
zerodeck: cannot run sudo: No such file or directory ...
```

On the stock Deck `sudo` exists, so these become repeated password prompts for operations that
only touch the user's `./.dev-home/update-root`. No-sudo was an artifact of the container; the
unconditional elevation is the real bug.

**Fix:** Expand dev-root detection to every command when `ZERODECK_DEV_HOME` is set (or pass a
`ZERODECK_DEV=1` marker in `dev.env`), or add `--no-sudo` to the public CLI and have `dev.env`
export a flag that suppresses elevation. Keep `sudo` only for the managed `/home/.zerodeck` root.

### DX-C-05 — P1 — `--port` is not wired to the CLI: `ZERODECK_DEV_PORT` is dead and `reset-cef` still uses 1337

**Evidence:** `scripts/dev.sh:455-472` writes `ZERODECK_DEV_PORT` but not `ZERODECK_READY_URL`.
Repository-wide grep for `ZERODECK_DEV_PORT` finds only `scripts/dev.sh:467` and the docs; no
binary reads it. `apps/controller/operations_qam.blood:326` resolves the daemon endpoint from
`ZERODECK_READY_URL` with default `http://127.0.0.1:1337`.

Reproduced with an actual daemon listening on `1400` and a dev-style environment:

```bash
docker run --rm --user 1000:1000 -v /var/tmp/cli-audit/bin:/bin-audit:ro \
  -v "$PWD/hosts/python:/workspace/hosts/python:ro" --entrypoint bash zerodeck-blood-dev:0.0.25 -c '
  set +e
  export PATH=/bin-audit:/usr/bin:/bin HOME=/tmp/zdhome
  mkdir -p "$HOME" /tmp/emptyroot/state
  export ZERODECK_CONTROLLER=/bin-audit/zerodeckctl ZERODECK_UPDATE_ROOT=/tmp/emptyroot \
    UNPRIVILEGED_PATH=/tmp/emptyroot PRIVILEGED_PATH=/tmp/emptyroot ZERODECK_DEV_HOME=/tmp/emptyroot
  zerodeckd --host 127.0.0.1 --port 1400 --python-host /workspace/hosts/python >/tmp/daemon.log 2>&1 &
  pid=$!
  for i in $(seq 1 50); do curl -fsS http://127.0.0.1:1400/healthz >/dev/null 2>&1 && break; sleep 0.2; done
  echo "healthz=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:1400/healthz)"
  ZERODECK_DEV_PORT=1400 zerodeck reset-cef >/tmp/o 2>/tmp/e; echo "dev_port_exit=$?"; cat /tmp/o /tmp/e
  ZERODECK_READY_URL=http://127.0.0.1:1400 zerodeck reset-cef >/tmp/o 2>/tmp/e; echo "ready_url_exit=$?"; cat /tmp/o /tmp/e
  kill $pid 2>/dev/null; wait $pid 2>/dev/null'
```

```text
healthz=200
dev_port_exit=1
zerodeckctl: reset-cef request failed: network request failed: connect to pinned address failed
ready_url_exit=1
zerodeckctl: CEF safe mode reset was not accepted by the daemon
```

The `ZERODECK_DEV_PORT=1400` invocation still tried port `1337`; setting `ZERODECK_READY_URL`
reached the daemon (the reset was rejected only because the minimal daemon had no CEF supervisor).

**Fix:** Export `ZERODECK_READY_URL="http://127.0.0.1:${PORT}"` (or teach the CLI/controller to
read `ZERODECK_DEV_PORT`), and include the resolved URL in `reset-cef` error text. Also update
`dev.env` help/docs to state which variable controls the CLI endpoint.

### DX-C-06 — P1 — Unreachable-daemon errors have no URL, port or next step

**Evidence:** `apps/controller/operations_qam.blood:326-356` formats all connection failures as
`reset-cef request failed: network request failed: connect to pinned address failed` without
including `base`/URL. `apps/daemon/config.blood`/`main` `--healthcheck` prints only
`healthcheck failed: connect <host>:<port>`.

Reproduced (uid 1000, controller override, empty root, no daemon):

```text
$ zerodeck reset-cef --root /tmp/emptyroot
exit=1
zerodeckctl: reset-cef request failed: network request failed: connect to pinned address failed
$ zerodeckd --healthcheck
exit=1
healthcheck failed: connect 127.0.0.1:1337
$ SERVER_HOST=127.0.0.1 SERVER_PORT=19999 zerodeckd --healthcheck
exit=1
healthcheck failed: connect 127.0.0.1:19999
```

**Fix:** Include the endpoint (e.g. `http://127.0.0.1:1337`) and a next line:
`is zerodeckd running? On 1337? Decky Loader also uses 1337; try --port 1338 or set
ZERODECK_READY_URL`. For `--healthcheck`, add `is zerodeckd running?` and point at the configured
host/port/environment variables.

### DX-C-07 — P1 — `zd logs` / `zerodeck logs` in a dev home ignores the dev log and prints a literal `<home>`

**Evidence:** Readiness summary advertises `zd ... logs` (`scripts/dev.sh:676`), and `dev.sh` writes
`<home>/logs/daemon.log` (`scripts/dev.sh:640-645`). `apps/controller/operations_logs.blood:191-209`
always runs `journalctl` and on failure says
`cannot run journalctl: ${err.kind}; for local dev runs check <home>/logs/daemon.log`, where
`<home>` is a literal placeholder. `zerodeck logs --install` is a separate local report reader.

Reproduced from the generated dev home (uid 1000, no `journalctl`):

```text
$ /devhome/bin/zd logs
exit=1
zerodeckctl: cannot run journalctl: No such file or directory; for local dev runs check <home>/logs/daemon.log
$ zerodeck logs --json --root /tmp/emptyroot
exit=1
zerodeckctl: cannot run journalctl: No such file or directory; for local dev runs check <home>/logs/daemon.log
```

(`journalctl` absence is a container artifact, but on a Deck `zd logs` would show the systemd
journal of the installed service rather than the dev daemon log, and the error never prints the
actual `<home>`, so the dev-home path is still wrong.)

**Fix:** When `ZERODECK_DEV_HOME` or a readable dev root is detected, `zerodeck logs` should tail
`${home}/logs/daemon.log` (honoring `--lines`/`--follow`) instead of packaging journalctl; if
falling back to journalctl, print the literal absolute path and `next: use ./scripts/dev.sh logs
or set ZERODECK_DEV_HOME`.

### DX-C-08 — P2 — Hand-written parsers lack suggestions and accept/misreport bad arguments

**Evidence / reproductions:**

```text
$ zerodeck statu
exit=2
zerodeck: unrecognized subcommand 'statu'
$ zerodeck updat
exit=2
zerodeck: unrecognized subcommand 'updat'
$ zerodeck --json
exit=2
zerodeck: a subcommand is required but one was not provided
$ zerodeck frobnicate --help
exit=0
(prints root help; unknown subcommand silently accepted)
$ zerodeckctl frobnicate --help
exit=0
(prints root help)
$ zerodeckctl status extra --root /tmp/emptyroot
exit=0
status: unavailable (no readable public snapshot; it is refreshed on the next install, update or check)
$ zerodeckctl doctor extra --root /tmp/emptyroot
exit=1
(full doctor report; extra positional ignored)
$ zerodeckctl qam status on --root /tmp/emptyroot
exit=2
zerodeckctl: a qam action is required: status, off, auto or on
```

**Fix:** Validate positionals per subcommand (reject extras with exit `2`), report the actual
problem for `qam` extra tokens (`expected at most one action`), reject unknown subcommand even
with `--help`, and add clap-style “tip: a similar subcommand exists” suggestions for `zerodeck`
and `zerodeckctl`. Include a `Run ... --help for usage.` line on missing/unknown subcommands in
`zerodeck` as `zerodeck-policy`/`zerodeck-signer` already do.

### DX-C-09 — P2 — Help and flag-availability inconsistencies across the four commands

**Evidence:**

- `zerodeckctl --help` and `zerodeck-release --help` have no `Exit codes:` section; `zerodeck
  --help` and `zerodeck-policy --help` do (`apps/controller/main.blood:586-587`,
  `apps/release/help.blood:16-...`, `apps/cli/render.blood:57`, `apps/policy/cli.blood:51`).
- `zerodeckctl` global help lists `--json` as a global option, but `zerodeckctl --json switch ...`
  is rejected with `--json is not supported by this command` (`apps/controller/main.blood:685-690`);
  the switch subcommand help says to place `--json` after `switch`, which is easy to miss.
- `zerodeck --help` says `--json ... (all controller commands except repair)`, while
  `restart`/`completions` reject `--json`, and `zerodeck completions --help` does not list the
  accepted `--root`/`--controller` flags; `zerodeck restart --help` lists only `-h`.
- `zerodeck-release` with no arguments prints a single long usage line to stdout and exits `2`
  (`apps/release/main.blood:347-350`), unlike `zerodeck --help`-style output.
- `zerodeck-release doctor --bogus` reports `doctor requires ...` instead of rejecting `--bogus`
  (`apps/release/main.blood` manual doctor parser).

Reproduced checks:

```text
$ zerodeck --help | grep -c "Exit codes"
1
$ zerodeckctl --help | grep -c "Exit codes"
0
$ zerodeck-release --help | grep -c "Exit codes"
0
$ zerodeckctl --json switch stable --root /tmp/emptyroot
exit=1
zerodeckctl: --json is not supported by this command
$ zerodeck-release doctor --bogus
exit=2
zerodeck-release: doctor requires --dist <DIR> --tag <TAG> or signature check arguments
```

**Fix:** Generate/centralize help and flag metadata (or at least add the exit-code block to
`zerodeckctl`/`zerodeck-release`), make `--json` placement consistent or drop the global claim for
`switch`, list all accepted flags on `restart`/`completions`, make `zerodeck-release` with no args
print real help (or mention `--help`), and reject unknown flags before required-argument checks.

### DX-C-10 — P2 — CLI help never states which commands invoke `sudo` or require root

**Evidence:** `apps/cli/render.blood:54-57` root help has no privilege/sudo note; the documented
table in `docs/guides/steamdeck.md:91-118` is the only place. `apps/cli/cli.blood:98-119` has the
authoritative mapping. Reproduced help/search:

```bash
zerodeck --help | grep -inE 'auth|token|sudo|libsodium|1337|X-Decky'; echo "grep_rc=$?"
# grep_rc=1 (no mention of any of port/auth/sudo/libsodium)
```

**Fix:** Add a short “Privileges: update/upgrade/switch/rollback/restore/uninstall/qam changes and
repair call sudo for root-owned /home/.zerodeck; status/doctor/qam status/logs/backup/dashboard
do not” block to root help, plus `--root` user-dev notes. Keep the table in docs as secondary.

### DX-C-11 — P2 — `zerodeck logs --install` failure does not say where it looked

**Evidence:** `apps/cli/exec.blood:408-438` returns `no installation report` when no matching
`install-<millis>-*.log` exists under `resolve_logs_dir()` (`XDG_STATE_HOME/zerodeck/logs` or
`HOME/.local/state/zerodeck/logs`), and `no desktop home` when neither env/home is set. Reproduced:

```text
$ zerodeck logs --install
exit=1
zerodeck: no installation report
```

**Fix:** Return `no installation report under <absolute logs_dir>` and a hint that desktop
installer runs create it (or show `zerodeck logs` for service logs). Mention `ZERODECK_*`/XDG paths
when `HOME` is missing.

### DX-C-12 — P2 — `zd repair` is unusable in the generated dev home and its error points at an unavailable installer

**Evidence:** `scripts/dev.sh:309-330` builds only `zerodeckd`, `zerodeck`, `zerodeckctl`;
`apps/cli/exec.blood:98-105` derives `repair_installer_path` as `controller.parent()/zerodeck-install`.
Reproduced from `/devhome` (uid 1000, PATH `/usr/bin:/bin`):

```text
$ /devhome/bin/zd repair
exit=2
zerodeck: repair reinstalls the currently installed build; rerun with --yes after reviewing `zerodeck repair --check`
$ /devhome/bin/zd repair --check
exit=1
zerodeck: repair requires the pinned installer at /devhome/bin/zerodeck-install (run install.sh --force-reinstall)
$ /devhome/bin/zd repair --yes
exit=1
zerodeck: repair requires the pinned installer at /devhome/bin/zerodeck-install (run install.sh --force-reinstall)
```

**Fix:** In dev home, either build `zerodeck-install` into `.dev-home/bin` (it is already required
by `just _blood-build`) or make `zerodeck repair` recognize `ZERODECK_DEV_HOME` and say
`repair is for managed installs; in a dev home use ./scripts/dev.sh setup/doctor`. Do not point to
an unqualified `install.sh` in a pre-release repository with no installer script path.

### DX-C-13 — P2 — `zerodeck-release` error surface is inconsistent and hides unknown flags

**Evidence / reproductions:** see the table in §1.3:

- `zerodeck-release` with no args prints usage to stdout and exits `2` without a help pointer.
- `zerodeck-release frobnicate` / `versions frobnicate` say unknown command but do not append
  `Run 'zerodeck-release --help' for usage.`.
- `assets --dist /tmp` reports only `missing required argument --tag`; `doctor --bogus` masks the
  flag as missing args (`apps/release/main.blood:1184`).
- `zerodeck-release --api-base https://api.github.com tag --tag v0.0.0` exits `1` with
  `zerodeck-release: GH_TOKEN is required for release creation` but no pointer to `gh auth` or
  `GH_TOKEN`.
- `versions check /root` prints `cannot stat /root/VERSION: Permission denied` followed by
  `check-version: version mismatch(es)`, misclassifying an I/O/permission error as a mismatch.

**Fix:** Route all usage failures through one helper with error + usage/help line, reject unknown
flags for every manual subcommand, collect all missing required arguments where practical, and
emit a concise `next:` hint for `GH_TOKEN` and permission failures (don't print mismatch summary
when only I/O failures occurred).

### DX-C-14 — P2 — `zerodeck-policy graph` missing-manifest error lacks the checkout/`--root` hint

**Evidence:** `apps/policy/main.blood` prints `check-graph: no package.blood found` (exit `1`) for
a directory with no manifests, with no mention of running from the repository root or passing
`--root`. Reproduced:

```text
$ zerodeck-policy graph --root /tmp/zdempty
exit=1
check-graph: no package.blood found
$ zerodeck-policy graph --root /tmp --json
exit=1
{"ok":false,"packages":0,"errors":["no package.blood found"]}
```

**Fix:** In human mode add `next: run from the ZeroDeck checkout or pass --root <checkout>`; keep
the JSON error string stable if consumers depend on it.

### DX-C-15 — P2 — `zerodeckd` config/health errors give details but no next step; help lacks exit codes

**Evidence:** `apps/daemon/config.blood:130-166` and `:363-366`; reproductions in §1.5:

```text
$ env ZERODECK_PYTHON_HOST=/tmp/no-such-host zerodeckd --check-config
exit=1
zerodeckd python host unavailable at /tmp/no-such-host: zerodeck_py_host package (__init__.py) not found
zerodeckd warning: no frontend directory configured (set ZERODECK_FRONTEND_DIR or build frontend/dist); /frontend/* will return 404
zerodeckd starting version=0.1.0 plugins_dir=/tmp/zdhome/homebrew/plugins discovered=0 python_host_ready=false frontend_dir=none frontend_ready=false python_host_dir=/tmp/no-such-host update_root=/home/.zerodeck
check-config failed: python host unusable at /tmp/no-such-host: zerodeck_py_host package (__init__.py) not found
$ zerodeckd --port 99999
exit=2
zerodeckd: invalid --port: 99999
$ zerodeckd --healthcheck
exit=1
healthcheck failed: connect 127.0.0.1:1337
```

The `--check-config` “starting ...” line is printed on stderr even when `check-config failed`
follows, making the output look like partial success. `--help` has no exit-code list.

**Fix:** Add `next: set ZERODECK_PYTHON_HOST to <checkout>/hosts/python (or pass --python-host)`
and `--port expects 1..65535`; only print the startup summary on successful check-config or label
it `config:`; add exit codes to `zerodeckd --help`; add `next:` to `--healthcheck` failure.

### DX-C-16 — P2 — Help prints stale static defaults and generated env contains unused variables

**Evidence:** `apps/cli/render.blood:18,22,58-70` embeds literal `/home/.zerodeck` and
`/home/deck/homebrew` strings; `main.blood:39-46` reads environment defaults dynamically, but help
does not reflect them. Reproduced with dev-style env:

```text
$ ZERODECK_UPDATE_ROOT=/devhome/update-root ZERODECK_CONTROLLER=/devhome/bin/zerodeckctl \
  zerodeck status --help | grep -- '--root\|--controller'
      --root <ROOT>              Update root [env: ZERODECK_UPDATE_ROOT=] [default: /home/.zerodeck]
      --controller <CONTROLLER>  Controller executable [env: ZERODECK_CONTROLLER=] [default: /home/.zerodeck/bin/zerodeckctl]
```

Also `scripts/dev.sh:459,467` export `ZERODECK_DEV_HOME` and `ZERODECK_DEV_PORT`, but a repo-wide
grep shows no consumer in `apps/` or `packages/` (only docs); the wrapper sets env that does nothing
except mislead readers of `dev.env`.

**Fix:** Render help defaults from the resolved values (or show env override syntax such as
`[env: ZERODECK_UPDATE_ROOT]` without a stale default), and either consume
`ZERODECK_DEV_HOME`/`ZERODECK_DEV_PORT` in the CLI/controller or stop exporting them.

### DX-C-17 — P2 — Auth token and daemon URL are not part of the CLI surface

**Evidence:** `zerodeck --help` has no mention of `X-Decky-Auth`, `/auth/token`, or port (grep
above exits `1`); only `reset-cef` internally fetches `/auth/token`
(`apps/controller/operations_qam.blood:318-356`). The quickstart/Steam Deck docs require manual
`curl` commands (`docs/guides/quickstart.md:92-106`), and no `zerodeck token`/`url`/`open` command
exists in `apps/cli/parser.blood`/`render.blood`.

Reproduced:

```bash
$ zerodeck --help | grep -inE 'auth|token|sudo|libsodium|1337|X-Decky'; echo "grep_rc=$?"
grep_rc=1
```

**Fix:** Add `zerodeck url [--json]` (prints `http://127.0.0.1:1337` and health/ready URLs) and
`zerodeck token [--json]` (fetches the ephemeral token from the loopback `/auth/token` endpoint
for the current user/port, and fails with a clear hint if the daemon is not running). At minimum,
include the URL/token hint in `reset-cef` and `--healthcheck` help/errors and mention the auth
header in `zerodeck --help`.

---

## Q4. Ideal output for the first command (`bootstrap`)

The first command must be runnable immediately after `git clone` (there is no compiled
`zerodeck` binary yet), so make it a `bootstrap` subcommand of the existing launcher:

```bash
git clone https://github.com/ygorsimoes/zerodeck.git
cd zerodeck
./scripts/dev.sh bootstrap
```

`zerodeck bootstrap` can be an alias once a binary exists (or the bootstrap can install a
user-space launcher and hand off). It must behave honestly on a clean Steam Deck: detect the host,
never invoke `sudo`, never suggest `steamos-readonly disable` or `pacman`, never promise a native
build when no compiler/sysroot exists, and fall back explicitly to Docker/Distrobox when neither a
pinned user-space toolchain/binary bundle nor a host toolchain is available.

### Exact ideal stdout/stderr contract

```text
$ ./scripts/dev.sh bootstrap
ZeroDeck bootstrap 0.1.0 · linux/x86_64 · user deck (uid 1000)
Workspace: /home/deck/zerodeck
Data:      ~/.local/share/zerodeck
Cache:     ~/.cache/zerodeck
Logs:      ~/.local/state/zerodeck/logs

[1/8] Inspecting host ...................................... done (0.4s)
      ✓ python3 3.11 (/usr/bin/python3) ≥ 3.10
      ✓ curl (/usr/bin/curl)
      ✓ git (/usr/bin/git)
      ! Blood 0.0.25 not found on PATH
      ! Docker daemon not reachable
      ! pnpm 12.29.0 / Node ≥ 26 not found
      → no root, no system packages; using user-space bootstrap paths

[2/8] Preparing user-space directories .................... done
      ✓ ~/.local/share/zerodeck/{bin,toolchain,plugins,settings,data,frontend}
      ✓ ~/.cache/zerodeck/{blood,downloads}
      ✓ ~/.local/state/zerodeck/logs (mode 0700 for data, 0755 for bin)

[3/8] Fetching pinned Blood 0.0.25 ........................ done (18.2s)
      ✓ blood-0.0.25-linux-x86_64.tar.gz (sha256 verified)
      ✓ installed at ~/.local/share/zerodeck/toolchain/blood-0.0.25

[4/8] Checking runtime libraries .......................... done
      ✓ libsodium.so.23 (user-space, LD_LIBRARY_PATH)
      ✓ libssl/libcrypto (user-space, LD_LIBRARY_PATH)
      (no /usr/lib or /etc changes)

[5/8] Building zerodeckd, zerodeck, zerodeckctl and frontend  done (2m 14s)
      ✓ ~/.local/share/zerodeck/bin/{zerodeckd,zerodeck,zerodeckctl}
      ✓ ~/.local/share/zerodeck/frontend/index.js

[6/8] Preparing plugins and state ........................... done
      ✓ demo plugin ci-echo installed (skip with --no-demo-plugin)
      ✓ update-root initialized at ~/.local/share/zerodeck/update-root

[7/8] Starting zerodeckd on http://127.0.0.1:1337 ....... done (1.1s)
      ✓ GET /healthz → 200
      ✓ GET /readyz (X-Decky-Auth) → python_host_ready=true, frontend_ready=true
      ✓ GET /frontend/index.js → 200
      ✓ log: ~/.local/state/zerodeck/logs/daemon.log

[8/8] Installing CLI launcher .............................. done
      ✓ ~/.local/share/zerodeck/bin/zd
      → add to PATH (one line): export PATH="$HOME/.local/share/zerodeck/bin:$PATH"

ZeroDeck is running.
  UI/API:   http://127.0.0.1:1337  (health: /healthz)
  Auth:     ephemeral X-Decky-Auth; run `zd token` (or `curl -fsS http://127.0.0.1:1337/auth/token`)
  Status:   zd status
  Doctor:   zd doctor
  Logs:     zd logs -f
  QAM:      zd qam status
  Stop:     zd stop
  Data:     ~/.local/share/zerodeck  (plugins, settings, update-root)
  Docs:     docs/guides/quickstart.md

Next:
  zd status --json
  zd dashboard
```

Notes on this contract:

- Progress lines show `[step/total]`, a stable label, `done (elapsed)`/`failed` and one-line
  sub-results with `✓`, `!` or `→`; every failure ends with `bootstrap: error: <cause>` and
  `  next: <one command>` and exits `1` (usage errors `2`).
- The final summary always prints the absolute data/cache/log paths, the exact loopback URL, how
  to get the auth token, and the next commands (`status`, `doctor`, `logs`, `qam`, `stop`). It
  never prints an env-var-only hint like `ZERODECK_CONTROLLER` as the first step.
- `--docker` selects the container path from step 1 (`Docker runtime selected; building
  zerodeck-blood-dev:0.0.25`); `--native` refuses early with a clear missing-tooling message
  instead of claiming success; `--port 1400` updates the URL lines and exports
  `ZERODECK_READY_URL=http://127.0.0.1:1400` in the generated env.
- If step 3/5 cannot proceed because no pinned bundle is available for the architecture and no
  usable Docker/Distrobox is present, stop before creating partial state and print:

```text
bootstrap: error: cannot bootstrap natively on this host: Blood 0.0.25 requires a compiler/
  sysroot that is not present, and no container engine is reachable.
  next: install Docker or Distrobox, or run `./scripts/dev.sh bootstrap --docker`; see
  docs/guides/troubleshooting.md#steamos-immutable-root-or-missing-toolchain
exit 1
```

- A real implementation must not fabricate the “fetched pinned bundle” step until such a
  user-space bundle exists; today the honest path on a stock, hard-locked Steam Deck without
  Docker/Distrobox would be the explicit failure above, not a false success.

---

## Implementation-ready bullets

- [ ] Add `bootstrap` as the first-run entrypoint in `scripts/dev.sh` (and expose
      `zerodeck bootstrap` once a binary is available); it must run without root, without system
      packages, and without requiring Docker when a user-space bundle is available.
- [ ] Resolve user-space defaults (`${XDG_DATA_HOME:-$HOME/.local/share}/zerodeck`,
      `${XDG_CACHE_HOME:-$HOME/.cache}/zerodeck`, `${XDG_STATE_HOME:-$HOME/.local/state}/zerodeck`)
      for the CLI/controller/daemon instead of hardcoding `/home/.zerodeck` and
      `/home/deck/homebrew` for non-managed installs; keep `/home/.zerodeck` only as the managed
      fallback and print resolved defaults in `--help`.
- [ ] Make every missing-controller / missing-root error name the one command to run
      (`./scripts/dev.sh bootstrap` or `./scripts/dev.sh`) before technical env-var hints.
- [ ] Bundle/load `libsodium.so.23` (and libssl/libcrypto as needed) from the user-space install
      or add a loader-failure wrapper translating exit `127` into an actionable `next:` hint; ensure
      `--help` works for tools that link it.
- [ ] Remove `sudo` from the user-owned dev-root path for all commands (use `ZERODECK_DEV_HOME`
      or a dev marker in `dev.env`; add `--no-sudo` to the public CLI if needed).
- [ ] Export `ZERODECK_READY_URL=http://127.0.0.1:${PORT}` in `dev.env` (or consume
      `ZERODECK_DEV_PORT`); include the endpoint in all connection errors; add a hint for port 1337
      conflicts (Decky Loader) and `--port`/`SERVER_PORT`/`ZERODECK_READY_URL`.
- [ ] Make `zerodeck logs` auto-select `<home>/logs/daemon.log` when a dev home is active and
      print the actual path in failures; keep `zerodeck logs --install` reporting the searched
      absolute directory.
- [ ] Add `zerodeck url [--json]` and `zerodeck token [--json]` (or equivalent visible hints) so
      the loopback URL and `X-Decky-Auth` token are discoverable from the CLI; mention auth in
      `reset-cef`/healthcheck errors.
- [ ] Fix `zerodeck`/`zerodeckctl`/`zerodeck-release` parser consistency: reject unknown
      subcommands with `--help`, reject extra positionals, fix `qam` count message, add “did you
      mean” suggestions for near-miss subcommands, and reject unknown flags before required-arg
      errors.
- [ ] Unify help metadata: print exit codes for `zerodeckctl` and `zerodeck-release`; make
      `--json` placement/availability match help; list all accepted flags on `restart`/`completions`;
      print real help (or a `--help` pointer) when `zerodeck-release` is called with no args.
- [ ] Make `zd repair` either find/build `zerodeck-install` or explain that repair is for managed
      installs (dev home should use `dev.sh setup/doctor`); do not point at an unqualified
      `install.sh`.
- [ ] Rename/collapse contributor command collisions: `just bootstrap` → `./scripts/dev.sh
      bootstrap`; rename `just setup` and `just logs` (or document scope in `just --list`);
      move steady-state `dev.sh` operations (`doctor`, `logs`, `clean`, optionally `check`) into
      `zerodeck dev ...` once binaries exist while keeping `dev.sh` as the pre-build shell
      bootstrap.
- [ ] Make `zerodeckd --check-config` failures and `--healthcheck` failures print a `next:` line
      (python host path, `ZERODECK_PYTHON_HOST`, daemon-not-running/port); add exit codes to
      `zerodeckd --help`.

## Ideal command line for a contributor

```bash
git clone https://github.com/ygorsimoes/zerodeck.git && cd zerodeck && ./scripts/dev.sh bootstrap
```

Then, from the same shell after the bootstrap summary tells you how to make the launcher reachable:

```bash
export PATH="$HOME/.local/share/zerodeck/bin:$PATH"   # or use the printed absolute path
zd status && zd doctor && zd logs -f
```

With Docker explicitly: `./scripts/dev.sh bootstrap --docker` (and `--port 1400` for a busy 1337).

## What is impossible or risky to promise

- **A true rootless native build on a stock Steam Deck in one command is not guaranteed.** Blood
  0.0.25 needs a native compiler/linker and a matching sysroot; the current native path relies on
  Clang/lld/dev headers that cannot be installed into the immutable root without root and are
  listed as prerequisites. Downloading a pinned user-space toolchain/sysroot is possible but is
  large and fragile; downloading prebuilt ZeroDeck binaries is simpler but requires publishing a
  Blood-era release, and the repository currently states no such release exists. The bootstrap
  must check for a usable bundle and fail honestly with the Docker/Distrobox next step when none
  exists.
- **`libsodium.so.23` cannot be assumed present without verification.** If the bootstrap does not
  provide/load it from user space, the raw loader failure (exit `127`) remains regardless of CLI
  polish; testing on a clean SteamOS image is required.
- **No `steamos-readonly disable`, `pacman -S`, or system-package installation** should ever be
  proposed by `bootstrap`; the only acceptable rootful path is an explicit container/Distrobox
  or the future signed installer with its own consent flow.
- **A single auth token cannot be baked into `dev.env`** across daemon restarts because the daemon
  generates an ephemeral token (256-bit per process, `apps/daemon/config.blood:357-361`); a `token`
  command must fetch `/auth/token` from the live daemon rather than print a stale env value.
- **Moving all of `dev.sh` into the compiled CLI is impossible for the first run** because the
  binary does not exist until the toolchain has been bootstrapped; keep a small shell bootstrap
  and move only steady-state operations into the CLI.

---

## Appendix A. Verbatim `--help` output

Commands were run inside `zerodeck-blood-dev:0.0.25` (uid 1000, `PATH=/bin-audit:/usr/bin:/bin`,
`HOME=/tmp/zdhome`). All four exit `0`; stdout shown, stderr empty.

### A.1 `zerodeck --help`

```text
ZeroDeck plugin loader

Usage: zerodeck [OPTIONS] <COMMAND>

Commands:
  qam          Inspect or change the native QAM mode
  status       Print the installed, staged and pending state
  restart      Restart the installed daemon via systemd
  reset-cef    Reset CEF safe mode using the local daemon
  update       Check the signed catalog without staging an update (advisory/read-only)
  upgrade      Activate the staged update
  switch       Select stable, beta, back, an exact version or a preview
  rollback     Restore the retained rollback generation
  repair       Check the installation and report repair guidance
  doctor       Print read-only diagnostics
  dashboard    Open the interactive terminal dashboard [alias: tui]
  logs         Show bounded service logs
  backup       Export plugin settings and data to a new verified archive (mode 0600)
  restore      Restore plugin settings and data
  uninstall    Remove the managed installation and keep user data
  completions  Print a shell completion script
  help         Print this message or the help of the given subcommand(s)

Options:
      --json                     Print machine-readable JSON where supported (all controller commands except `repair`)
      --quiet                    Suppress human-oriented status lines; JSON and machine-consumed streams are preserved
      --no-color                 Disable color in delegated output
      --check                    Verify only (`update`, `upgrade`, `repair`)
      --yes                      Assume yes for confirmations (`repair`, `uninstall`)
      --offline                  Stay offline (`update`, `status`, `doctor`, `logs`, `rollback`, `completions`, `switch back`)
      --root <ROOT>              Update root [env: ZERODECK_UPDATE_ROOT=] [default: /home/.zerodeck]
      --controller <CONTROLLER>  Controller executable [env: ZERODECK_CONTROLLER=] [default: /home/.zerodeck/bin/zerodeckctl]
  -h, --help                     Print help
  -V, --version                  Print version

Exit codes:
  0   Success
  1   Operational failure
  2   Usage error (invalid/unsupported flag, missing argument or confirmation)
  75  Start required (staged candidate while the managed service is stopped)

Run `zerodeck <COMMAND> --help` for command-specific options.
```

### A.2 `zerodeckctl --help`

```text
ZeroDeck managed loader controller

Usage: zerodeckctl [OPTIONS] <COMMAND>

Commands:
  status           Print the installed, staged and pending state
  doctor           Read-only diagnostics for the installation
  update           Verify/stage a release or print an offline check report
  upgrade          Activate the staged update (exit 75 when --start is required)
  switch           Select stable, beta, back, an exact version or pr <N>
  preview          Enter a signed preview (--pr <N> [--full]) or leave it offline
  rollback         Restore the retained rollback generation
  repair           Check the installation and reinstall via zerodeck-install
  backup           Export plugin settings and data to a new verified archive (mode 0600)
                   --output must not already exist (existing files, symlinks and directories are refused)
  restore          Restore plugin settings and data from a verified archive
  uninstall        Remove the managed installation and keep user data
  qam              Inspect or change the native QAM mode (status|off|auto|on)
  dashboard        Open the interactive terminal dashboard [alias: tui]
  reset-cef        Reset CEF safe mode using the local daemon
  logs             Show bounded, redacted service logs
  recover          Reconcile an interrupted activation or discard a stale apply request
  admin            Manage typed QAM administrative plans
  steam-preflight  Inspect or configure Steam CEF remote debugging marker
  bootstrap        Install or convert an already extracted verified generation
  unquarantine     Remove a reviewed digest from update state quarantine
  adopt-plugin     Root-only: verify and publish a local plugin archive into the plugin store

Global options:
      --root <ROOT>              Root-owned update root (default /home/.zerodeck)
      --json                     Print machine-readable JSON
      --yes                      Confirm destructive actions
      --check                    Verify only (update, upgrade, repair, bootstrap)
      --offline                  Stay offline where supported
      --quiet                    Suppress human-oriented output
      --no-color                 Disable color in delegated output
      --verbose                  Verbose output
      --metadata-url <URL>       Signed channel metadata base URL
      --targets-url <URL>        Release archive base URL
      --pr <N>                   Pull request number for preview selection
      --controller <PATH>        Controller path used for repair
  -h, --help                     Print help
  -V, --version                  Print version

Run `zerodeckctl <COMMAND> --help` for command-specific options.
```

### A.3 `zerodeck-release --help`

```text
ZeroDeck release, candidate and signing tooling

Usage: zerodeck-release [GLOBAL OPTIONS] <COMMAND> [OPTIONS]

Commands:
  versions <check|sync|bump> [root] [version]
  archive <validate|identity|mutate|pack> ...
  assets --dist <DIR> --tag <TAG> --output <PATH>
  body --input <PATH> [--assets <PATH>] --output <PATH>
  package --mode <manual|managed|all> --tag <TAG> --image <IMAGE> [--outdir <DIR>]
  manifest --tag <TAG> --version <V> --channel <CH> --release-id <ID> \
           --source-sha <SHA> --release-sha <SHA> --build-id <ID> \
           --image-digest <DIGEST> --profile <pr|full> --dist <DIR> --output <PATH>
  plan --channel <stable|beta> [--sha <SHA>] [--version <V>] [--output <PATH>]
  cut --channel <stable|beta> --operation <release|prepare|publish> [--sha <SHA>] [--version <V>] [--tag <TAG>] [--offline]
  candidate [--verify] ...
  tag --tag <TAG> [--target-commitish <SHA>] [--channel <stable|beta>] [--body <PATH>] [--body-text <TEXT>]
  publish --release-id <ID> --tag <TAG> --dist <DIR> [--publish] [--prerelease] [--from-draft] [--body <PATH>] [--profile <pr|full>] [--source-sha <SHA>]
  attest --dist <DIR> --tag <TAG> --version <V> --build-id <ID> --source-sha <SHA> \
         --sequence <N> --expires <UNIX> --key <PATH> [--output <PATH>]
  verify --channel <CH> --operation <OP> --tag <TAG> --release-id <ID>
  verify-descriptor --descriptor <PATH> --signature <PATH> --keys <PATH> [--tag <TAG>] [--now <UNIX>] [--sequence-floor <N>]
  qualify --dist <DIR> --tag <TAG> --profile <pr|full> --source-sha <SHA> --source-ref <REF> \
          --release-id <ID> --run-id <N> [--run-attempt <N>] --harness-sha <SHA> \
          --expected-manual-sha256 <HEX> --expected-managed-sha256 <HEX> \
          [--scenarios-file <PATH>] [--scenario <NAME>]... --output <PATH>
  verify-predicate --input <PATH>
  provenance verify-build --file <PATH> --tag <TAG> --source-sha <SHA> --source-ref <REF>
  provenance verify-qualification --file <PATH> --tag <TAG> --source-sha <SHA> --source-ref <REF> --profile <pr|full>
  verify-channel --channel <CH> --directory <DIR> [--trusted-root <PATH>] [--expected-tag <TAG>] [--remote]
  sign-channel --archive <PATH> --manual <PATH> --tag <TAG> --channel <stable|beta|testing> \
               --repository <OWNER/REPO> --source-sha <SHA> --sequence <N> --key <PATH> --out <DIR> \
               [--min-updater <V>] [--expires-days <N>]
  update-channels --directory <DIR> --key <PATH> [--allowlist <PATH>] [--trusted-root <PATH>]
  preview-prepare --pr <N> --head-sha <SHA> --tested-sha <SHA> --base-sha <SHA> \
                  --run-id <N> [--run-attempt <N>] --artifact-id <N> --scope <managed|full> \
                  --version <V> --build-id <ID> --managed <PATH> [--manual <PATH>] \
                  [--installer <PATH>] [--recover <PATH>] [--qualification <PATH>] \
                  [--expires-days <N>] --key <PATH> --output <PATH>
  preview-publish --tag <TAG> [--release-id <ID>] --descriptor <PATH> --signature <PATH> \
                  --asset <PATH>... [--index <PATH>] --key <PATH> --output-index <PATH> \
                  --sequence <N> --expires <UNIX>
  preview-revoke --pr <N> --digest <HEX> --index <PATH> --key <PATH> --output-index <PATH> --sequence <N>
  sign-preview-index --input <PATH> --key <PATH> --output <PATH>
  verify-preview-index --input <PATH> --signature <PATH> --keys <PATH> [--sequence-floor <N>]
  promote-image-aliases --tag <TAG> --digest <sha256:...> --image-version <V>
  docs-links check <ROOT> [--require <PATH>]...
  doctor --dist <DIR> --tag <TAG> [--descriptor <PATH> --signature <PATH> --trusted-root <PATH>] [--json]

Global options:
      --repo <OWNER/REPO>   GitHub repository [env: GITHUB_REPOSITORY] [default: ygorsimoes/zerodeck]
      --root <PATH>         Repository root [default: .]
      --api-base <URL>      GitHub API base [env: ZERODECK_API_BASE/GITHUB_API_URL] [default: https://api.github.com]
      --upload-base <URL>   Upload base override for local servers
      --gh <PATH>           gh executable [env: GH_BIN] [default: gh]
  -h, --help                Print help
  -V, --version             Print version
```

### A.4 `zerodeck-policy --help`

```text
ZeroDeck workspace policy verifier

Usage: zerodeck-policy <COMMAND> [OPTIONS]

Commands:
  graph    Verify the Blood package graph, caps, FFI, crypto and workspace policy
  license  Verify package.lock and package-licenses.json against license/origin policy

Options:
  -h, --help     Print help
  -V, --version  Print version

Exit codes:
  0  Policy satisfied
  1  Policy violation or I/O failure
  2  Usage error

Run 'zerodeck-policy <COMMAND> --help' for command-specific options.
```

### A.5 Selected subcommand help (verbatim)

`zerodeck status --help` (exit `0`):

```text
Print the installed, staged and pending state

Usage: zerodeck status [OPTIONS]

Options:
      --json                     Print machine-readable JSON
      --quiet                    Accepted; stdout/JSON is preserved for this command
      --offline                  Stay offline (forwarded to controller)
      --no-color                 Disable color in delegated output
      --root <ROOT>              Update root [env: ZERODECK_UPDATE_ROOT=] [default: /home/.zerodeck]
      --controller <CONTROLLER>  Controller executable [env: ZERODECK_CONTROLLER=] [default: /home/.zerodeck/bin/zerodeckctl]
  -h, --help                     Print help
```

`zerodeck logs --help` (exit `0`):

```text
Show bounded service logs

Usage: zerodeck logs [OPTIONS]

Options:
      --install                  Show the last desktop installation report
      --follow
      --lines <LINES>            Number of lines to show (1..=1000) [default: 100]
      --json                     Print machine-readable JSON
      --quiet                    Accepted; stdout/JSON is preserved for this command
      --offline                  Stay offline (forwarded to controller)
      --no-color                 Disable color in delegated output
      --root <ROOT>              Update root [env: ZERODECK_UPDATE_ROOT=] [default: /home/.zerodeck]
      --controller <CONTROLLER>  Controller executable [env: ZERODECK_CONTROLLER=] [default: /home/.zerodeck/bin/zerodeckctl]
  -h, --help                     Print help
```

`zerodeckctl admin --help` (exit `0`):

```text
Manage typed QAM administrative plans

Usage: zerodeckctl admin <ACTION> [OPTIONS]

Actions:
  check          Check pending admin state
  plan <KIND>    Create a plan (upgrade, switch, rollback, uninstall, check)
  apply          Apply a plan (--plan <ID>)
  apply-env      Apply the plan from ZERODECK_ADMIN_PLAN
  verify         Verify a plan (--plan <ID>)
  operation <ID> Show operation state
  cancel         Cancel a plan (--plan <ID>)
  capabilities   Report controller admin capabilities
  authorize      Authorize a plan (--plan <ID>)
  status         Show current admin plan status

Options:
      --root <ROOT>                    Update root (default /home/.zerodeck)
      --plan <ID>                      Admin plan identifier
      --authorization <MODE>           polkit, cli-only or unavailable
      --yes                            Confirm authorization
      --json                           Print machine-readable JSON
  -h, --help                           Print help
```

`zerodeck-policy graph --help` (exit `0`):

```text
Verify the Blood package graph against the AGENTS.md §2/§4 policy

Usage: zerodeck-policy graph [OPTIONS]

Options:
      --root <DIR>  Workspace root directory [default: .]
      --json        Emit machine-readable JSON result on stdout
  -h, --help        Print help
  -V, --version     Print version

JSON schema:
  {"ok": bool, "packages": number, "errors": [string]}

Exit codes:
  0  Policy satisfied
  1  Policy violation or missing/invalid input
  2  Usage error
```

## Appendix B. Generated dev home evidence

From the `dev.sh setup` run:

```text
dev: building zerodeckd, zerodeck and zerodeckctl (native)...
pkg: 6 verified dependencies
ok: built daemon.main -> /devhome/bin/zerodeckd
ok: built zerodeck_cli.main -> /devhome/bin/zerodeck
ok: built controller.main -> /devhome/bin/zerodeckctl
dev: built binaries in /devhome/bin
dev: frontend build skipped (--no-frontend)
dev: demo plugin skipped (--no-demo-plugin)
dev: setup complete. Run ./scripts/dev.sh to launch, or source /devhome/dev.env
```

`/devhome/dev.env`:

```sh
# Generated by scripts/dev.sh
export ZERODECK_DEV_HOME=/devhome
export UNPRIVILEGED_PATH=/devhome
export PRIVILEGED_PATH=/devhome
export DECKY_USER_HOME=/devhome
export ZERODECK_PYTHON_HOST=/workspace/hosts/python
export PYTHONPATH=/workspace/hosts/python
export ZERODECK_CONTROLLER=/devhome/bin/zerodeckctl
export ZERODECK_UPDATE_ROOT=/devhome/update-root
export ZERODECK_DEV_PORT=1337
export PYTHONDONTWRITEBYTECODE=1
```

`/devhome/bin/zd`:

```bash
#!/usr/bin/env bash
set -euo pipefail
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=/dev/null
. "${SELF_DIR}/../dev.env"
exec "${SELF_DIR}/zerodeck" "$@"
```

`dev.sh run` readiness output (port `1401`, `--no-frontend --no-demo-plugin --no-cef-check`;
`timeout` returned `124` only because it terminated the foreground supervisor after 15 s; the
script's own shutdown line was `dev: stopped.`):

```text
dev: binaries up to date in /devhome/bin
dev: frontend build skipped (--no-frontend)
dev: demo plugin skipped (--no-demo-plugin)

dev: ZeroDeck is ready.
  URL:         http://127.0.0.1:1401 (health: /healthz, ready: /readyz with X-Decky-Auth)
  Dev home:    /devhome
  Log:         /devhome/logs/daemon.log
  Frontend:    skipped (--no-frontend)
  Demo plugin: disabled (--no-demo-plugin)
  CLI:         /devhome/bin/zd status | doctor | logs | qam status | dashboard
  Environment: source /devhome/dev.env
  Stop:        Ctrl-C

dev: stopped.
```

## Delivery status

Status after blocks A-D and INT-1 on `feat/dx-bootstrap`:

- DX-C-01: **fixed** - `./scripts/dev bootstrap` implements user-space Blood and Node/pnpm
  bootstrap; `zerodeck bootstrap` prints the honest shell handoff and clean-host CI exercises
  first-run diagnostics.
- DX-C-02: **fixed** - CLI/controller resolve XDG user paths with managed fallback and print
  `next:` guidance naming the entrypoint/root.
- DX-C-03: **partially fixed** - delegated loader failures (including `libsodium.so.23`) are
  translated to an actionable `next:` hint by the public CLI; direct `zerodeckctl --help` still
  fails in the dynamic loader before `main` (documented in `scripts/tests/dev-cli-contracts.sh`,
  which tests the wrapper with a loader shim). Bundling libsodium statically or in user space
  remains open.
- DX-C-04: **fixed** - dev homes (`ZERODECK_DEV_HOME` or a `dev.env` marker) and `--no-sudo` never
  elevate; INT tests `update`, `qam off` and `rollback` with a poisoned `sudo`.
- DX-C-05: **fixed** - `ZERODECK_READY_URL`/`ZERODECK_DEV_PORT` drive `url`, `reset-cef` and the
  other loopback endpoints; `dev.env` exports `ZERODECK_READY_URL`. INT tests both commands.
- DX-C-06: **fixed** - endpoint errors include the resolved URL/port and `next:` auth/running hints.
- DX-C-07: **fixed** - `logs` detects dev homes by env, explicit root or `dev.env` marker and reads
  `<home>/logs/daemon.log`; INT tests the file and marker paths.
- DX-C-08, DX-C-09, DX-C-10: **fixed** - parser suggestions/validation, help/flag consistency,
  Privileges section and `--no-sudo`.
- DX-C-11, DX-C-12: **fixed** - `logs --install` reports the searched directory; `repair` in a dev
  home explains it is managed-only and points at `./scripts/dev.sh setup|doctor` (INT tested).
- DX-C-13, DX-C-14, DX-C-15: **fixed** - release/policy/daemon error surfaces and exit-code help.
- DX-C-16: **fixed** - dynamic help defaults and `dev.env` cleanup remove stale static defaults and
  dead variables.
- DX-C-17: **fixed** - `url` and `token` commands plus endpoint JSON contracts; INT tests `url`
  and `reset-cef` against `ZERODECK_DEV_PORT`.
