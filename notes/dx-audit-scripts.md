# DX audit A — shell-script surface, justfile and build/dev tooling

Audit of the contributor command/script surface at `8d5ca8e` (`main`, Blood `0.0.24`). Read-only wave:
this note is the only committed artifact; no production code, tests or build files were changed.

## Summary

- **Headline: 24 shell scripts, 3,972 LOC total; 1,908 LOC (48.0%) are convertible to Blood, 577 LOC (14.5%) are dead and deletable, and 1,487 LOC (37.4%) should stay shell** (bootstrap or CI-only).
- The shell inventory includes 22 `*.sh` files plus two extensionless `/bin/sh` helpers (`tools/blood/glibc-sysroot-clang`, `deploy/polkit/zerodeck-authorize`); there are no `.bash`/`.zsh` files. The `justfile` is another 1,015 lines and 108 recipes (58 public, 50 private), including 13 inline bash-shebang recipes; there is no `Makefile`.
- Biggest conversion win: **`tools/check-graph.sh` (1,066 LOC bash+Python) + `tools/check-license.sh` (277 LOC) + `tools/check-version.sh`/`tools/gen-version.sh` (254 LOC) = 1,597 LOC of policy tooling**. Blood 0.0.24 already provides `std.sys.Fs`, `std.sys.Process`, `std.sys.Env`, `std.sys.Stdio`, `std.sys.Net`, `std.sys.Clock`, `std.json` and `std.text`; `apps/release/sync.blood` already implements the version check/sync logic in Blood.
- **P1 first-run blocker:** the `blood` wrapper at `justfile:31` bind-mounts `${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}` without creating it; `just setup` does not create it either (`justfile:45-48`). Docker creates the missing host directory root-owned, and the container runs as the host UID, so the first `just check-blood`/`just release` on a fresh host fails with `pkg: cache path "/home/dev/.cache/blood" is not usable: owned by another user`.
- **P1 Docker-first promise is broken for browser/runtime recipes:** `browser-smoke`, `browser-e2e` (`justfile:217-224`) and `_check-runtime` (`justfile:533-638`) call host `node`/`pnpm` even though the documented prerequisites are only Docker + `just`; they fail with `pnpm: command not found` / `node: command not found` in a minimal host PATH. `lint-infra`, `preview pr`, `verify-managed-image` also assume unnamed host tools.
- **P1 unreferenced regression tests:** `deploy/update/tests/fixtures.sh` (467 LOC), `release-fixture.sh` (46), `security_w4_install_manifest_binding.sh` (190), `security_w4_p0_02_cwd_probe.sh` (68), `security_w4_preview_artifact.sh` (48), plus `tools/test-check-graph.py` (168) and `tools/test-check-symbol-floor.py` (134) are referenced by neither `justfile` nor `.github/workflows/`; `docs/architecture/compatibility-matrix.md:106-116` nevertheless describes them as “Tested”. `release-fixture.sh` even says it is what catches regressions in `just check`/`just ci`.
- **P1 silent release-validation skip:** `deploy/update/tests/release.sh:78` runs `tar -tzf "${archive}" | grep -q '/docs/README\.md$'` under `set -euo pipefail`. With a large manual archive, `grep -q` exits early, `tar` gets SIGPIPE, and the `if` condition is false even when `docs/README.md` is present; current-doc validation and `docs-links` are silently skipped.
- **P2 shell/just drift and duplication:** `check-version.sh`/`gen-version.sh` duplicate `apps/release/sync.blood`; `just check` runs `check-version.sh` twice (`justfile:701-703,854-855`) and `apps/release` tests twice (`_blood-test` plus `_release-scripts`); `just ci` re-runs lifecycle/recovery after `check`; `just --list` truncates multi-line recipe comments to their last line.
- **Steam Deck reality check:** stock SteamOS has neither Docker nor `just`; the documented build-from-main path requires installing one of Docker or host Blood 0.0.24 first. The Blood images are also amd64-only (`Dockerfile:72-75`, `tools/blood/Dockerfile:93-96`) despite `CONTRIBUTING.md:151-152` claiming native-architecture containers. The primary quickstart (`scripts/dev-run.sh`) writes `.dev-home` in the checkout, which is not in `.gitignore` (only `.dev-homebrew/` is, `.gitignore:18`).

## 1. Shell-script inventory

Columns: path, LOC (`wc -l`), purpose, callers, external dependencies (`file:line` entry point/usage), verdict, risk
(risk is migration/change risk). Verdicts are `convert-to-blood`, `merge-into-blood-cli` (into an existing Blood CLI such as
`zerodeck-release`, or a small new Blood dev-tool binary), `keep-shell-ci-only`, `keep-shell-bootstrap`, `delete`.

| Path | LOC | Purpose | Callers | External deps / entry point | Verdict | Risk |
|---|---:|---|---|---|---|---|
| `tools/check-graph.sh` | 1066 | Package graph, caps, FFI/license/crypto source policy, workspace grants, optional `blood map` | `justfile:701,882` (`_blood-lint`, `_check-policy`); CI `just check-blood` (`ci.yml:51`); docs `AGENTS.md:40`, `CONTRIBUTING.md:106` | `bash`, embedded `python3` (`stdlib re/shutil/subprocess/pathlib`), optional `blood`; entry `tools/check-graph.sh:33-37` | `convert-to-blood` | high |
| `tools/check-license.sh` | 277 | `package.lock` + `package-licenses.json` SPDX/origin/commit/hash policy, fail closed | `justfile:702,883`; CI `check-blood`; AGENTS §1 | `bash`, embedded `python3` (`json/re/pathlib`); entry `tools/check-license.sh:13-17` | `convert-to-blood` | medium |
| `tools/check-version.sh` | 75 | VERSION single source checks for Blood, Python, frontend and app source constants | `justfile:703,855,884`; CI `check-blood`; invokes `gen-version.sh` at `:29` | `bash`, `grep -RInE`, `sed -n`, `head`, `gen-version.sh`; entry `:10-12` | `merge-into-blood-cli` | low |
| `tools/gen-version.sh` | 179 | Rewrites/checks `package.blood`, `contracts/version.blood`, `apps/recover/version.blood` from `VERSION` | Only `check-version.sh:29` (`--check`); `just sync-release-locks` bypasses it (`justfile:850-851`) | `bash`, embedded `python3` (`re/pathlib`); entry `:12-36` | `merge-into-blood-cli` | low |
| `tools/check-symbol-floor.sh` | 222 | ELF `GLIBC`/`OPENSSL`/`GLIBCXX` symbol-floor gate for release binaries | `Dockerfile:245`; `justfile:654,662,889-890`; docs `CONTRIBUTING:154` | `bash`, `readelf -V` (binutils), `awk`, `grep`, `LC_ALL=C`; entry `:19-28` | `keep-shell-ci-only` | low |
| `tools/check-sysroot-sync.sh` | 86 | Requires the duplicated `glibc-sysroot` Dockerfile stage/block to match | `justfile:330` (`lint-infra`); CI `infra` job | `bash`, `awk`, `diff --label` (GNU-style), `sed`, `mktemp`; entry `:10-15` | `keep-shell-ci-only` | low |
| `tools/check_licenses.sh` | 5 | Legacy spelling alias for `check-license.sh` | None (no references anywhere) | `bash`; entry `:1-5` | `delete` | low |
| `tools/blood/glibc-sysroot-clang` | 13 | Compiler-driver wrapper injecting bookworm sysroot as `BLOOD_CC` | `Dockerfile:56,113`; `tools/blood/Dockerfile:77,163` | `/bin/sh`, `/usr/bin/clang`, `/opt/glibc-sysroot`; entry `:1-13` | `keep-shell-bootstrap` | low |
| `deploy/polkit/zerodeck-authorize` | 29 | Narrow root-owned pkexec wrapper for `admin authorize --plan <uuid>` | `deploy/polkit/com.zerodeck.admin.policy:15`; shipped by `apps/installer/host_plan.blood:181-183`; invoked by pkexec | `/bin/sh`, `dirname`, `pwd -P`, installed `zerodeckctl`; entry `:8-29` | `keep-shell-bootstrap` | low |
| `deploy/update/install.sh` | 316 | Downloaded release installer template; verifies pinned helper SHA-256 then delegates online/local install | Release assets (`dist/install.sh`), `scripts/install.sh`, `deploy/update/tests/{entrypoints,install-local-e2e,security_w4_install_manifest_binding}.sh` | `bash`, `curl --proto/--proto-redir/--retry`, `sha256sum`/`shasum`, `mktemp`, `sed`, `grep -Eq`, `cut`, `/dev/tty`, hardcoded `linux-x86_64`; entry `:8-48` | `keep-shell-bootstrap` | medium |
| `deploy/update/uninstall.sh` | 75 | Locates installed `zerodeck` and delegates `uninstall` with TTY/sudo handling | Release asset; `deploy/update/tests/entrypoints.sh`; docs §Uninstall | `bash` (`[[ ]]`, arrays), `id`, `sudo`, `/dev/tty`; entry `:6-75` | `keep-shell-bootstrap` | low |
| `scripts/dev-run.sh` | 233 | Primary Steam Deck/host quickstart: detect Blood vs Docker, build daemon+CLI into dev home, start `zerodeckd`, poll `/healthz` | README quickstart; `docs/guides/developer-quickstart.md`, `steamdeck.md`; website install selectors; no `just`/CI caller | `bash` (`[[ ]]`, arrays, `/dev/tcp`), `blood` or `docker`, `curl`/`wget`, `mktemp`, `sleep 0.2`, `source /etc/os-release`; entry `:6-233` | `keep-shell-bootstrap` | medium |
| `scripts/qam-auth-probe.sh` | 38 | Read-only QAM authorization capability probe (`polkit`/`cli-only`/`unavailable`) | Docs `qam-probe.md:44`, `qam-qa.md:9`; no code caller | `bash`, `id`, `pkexec`, `/dev/tty` not used, checks DBUS env + installed paths; entry `:6-38` | `merge-into-blood-cli` | low |
| `deploy/perf/measure.sh` | 136 | Startup p95, idle RSS/CPU, binary size budget smoke | `justfile:519` (`_perf`/`just perf`); docs performance-budget | `bash`, `curl`, `python3` (timing/percentiles), `ps -o rss= -p`, `sleep 0.01`, `env -i`, `mktemp -d`; entry `:5-20` | `convert-to-blood` | medium |
| `deploy/update/tests/entrypoints.sh` | 43 | Contract test for `install.sh`/`uninstall.sh` syntax, executability, TTY refusal and forwarding | `justfile:841`; CI python via `check-release-scripts`; also `release-fixture.sh:44` (dead) | `bash -n`, `mktemp -d`, `printf`, `chmod`, `grep -q`; entry `:3-12` | `keep-shell-ci-only` | low |
| `deploy/update/tests/install-local-e2e.sh` | 122 | Stubs `curl`/installer and asserts online/local argument forwarding of `install.sh` | `justfile:842`; CI python; `apps/installer/installer_tests.blood:933` (Blood test runs it) | `bash`, `mktemp`, `sha256sum`, `sed`, `grep -qx`, `seq`, fake `curl`; entry `:5-8` | `keep-shell-ci-only` | low |
| `deploy/update/tests/git_cliff_baseline.sh` | 90 | Proves local baseline tag strategy against exact `git-cliff 2.14.2` | `justfile:843`; CI python | `bash`, `git` (needs `--initial-branch`), `git-cliff 2.14.2` exact, `awk`, `mktemp`; entry `:7-18` | `keep-shell-ci-only` | low |
| `deploy/update/tests/fixtures.sh` | 467 | Legacy fixture library: fake controller/systemctl/ready server, tar asset fixtures | Only `release-fixture.sh` (which itself is unreferenced) | `bash`, `python3`, `tar -czf`, `gzip`, `{1..32}` brace, `sleep 0.05`, `COPYFILE_DISABLE`; entry `:3-7` | `delete` | low |
| `deploy/update/tests/release-fixture.sh` | 46 | Claims to exercise `release.sh` with synthetic archives in `just check`/`just ci` | None; header claims `just check`/`just ci` but no caller | `bash`, `python3`, `fixtures.sh`, `release.sh`, `sha256`; entry `:5-17` | `delete` | low |
| `deploy/update/tests/release.sh` | 137 | Validates archive identity/checksums/docs and negative mutation cases via `zerodeck-release` | `justfile:529` (`test-release-package`, `_check-runtime`); `release-pipeline.yml:243,245`; `release-fixture.sh` (dead) | `bash`, `python3` (`hashlib/pathlib`), `tar -tzf`, `sed -n '1p'`, `find -mindepth`, `grep -q`, `zerodeck-release`, invokes `just` if binary missing; entry `:9-22` | `merge-into-blood-cli` | medium |
| `deploy/update/tests/security_w4_install_manifest_binding.sh` | 190 | Regression for local `install.sh` binding explicit `--sha256`/`--generation-sha256` to signed manifest | None (unreferenced); needs built `.blood/bin/zerodeck-install` | `bash`, `mktemp`, `openssl` Ed25519 (`genpkey`/`pkeyutl`), `python3` (`tarfile/json/hashlib`), `sha256sum`, `sed`, `grep -qi`; entry `:5-14` | `keep-shell-ci-only` | medium |
| `deploy/update/tests/security_w4_p0_02_cwd_probe.sh` | 68 | Root-only probe for daemon cwd stdlib shadowing (`traceback.py`/`json.py`) | None (unreferenced); needs built `.blood/bin/zerodeckd` and root | `bash`, `mktemp` (`/var/tmp`), `id -u`, `chown -R`, `chmod`; entry `:6-19` | `keep-shell-ci-only` | medium |
| `deploy/update/tests/security_w4_preview_artifact.sh` | 48 | Static workflow check that `preview.yml`'s `ci-package` is uploaded by `ci.yml` | None (unreferenced) | `bash`, `grep -oE`, `sed -E`, `sort`, embedded `python3` (`glob/re`); entry `:5-11` | `delete` | low |
| `scripts/install.sh` | 11 | Forwards to `deploy/update/install.sh` so `--help` works in a checkout | None (not referenced in docs, just, CI or tests) | `bash`; entry `:1-11` | `delete` | low |

### Non-shell command files (context)

| Path | LOC | Purpose / scripts | Callers |
|---|---:|---|---|
| `justfile` | 1015 | Task/container command surface; 108 recipes (58 public, 50 private), 13 bash-shebang recipes | Contributors, CI, docs |
| `package.json` | 12 | `pnpm@12.29.0`; scripts `lint`/`format` = `biome check|format frontend website` | `just _fmt`, contributors |
| `frontend/package.json` | 30 | `build` = `vite build && node scripts/check-bundle.mjs`; `build:e2e`, `typecheck`, `lint`, `test` (`node --test tests/`), `test:e2e` (`playwright test`) | `justfile:953-995` |
| `website/package.json` | 35 | `dev`/`build` = `node scripts/sync-docs.mjs && astro ...`; `check` includes `generate-badge.mjs --check`, `sync-docs`, `astro sync`, `tsc`; `test` = node tests + playwright; `lint` | `justfile:957-979` |
| `frontend/scripts/check-bundle.mjs` | 50 | Post-build React-externalization guard | `frontend` build |
| `frontend/scripts/qam-probe.ts` | 283 | Dev-only CDP probe | `just qam-probe` → `_qam-probe` |
| `website/scripts/{check-dist,generate-badge,sync-docs}.mjs` | 518 | Website build/badge/docs sync/check | website scripts, `_check-policy` |
| `tools/test-harness.py` | 129 | Wraps `blood test --show-output`, rewrites environmental skip markers | `just _blood-test` (`justfile:708,712`) |
| `deploy/perf/workload.py` | 151 | Python worker RPC latency/RSS/FD workload | `just perf-workload` (`justfile:525`) |

## 2. justfile inventory and command-surface audit

### 2.1 Recipe inventory (all 108 recipes)

| Recipe | Line | Kind | Wraps / effect |
|---|---|---:|---|
| `default` | 38 | private | `@just --list --unsorted` |
| `setup` | 45 | public | `docker compose build dev` + `docker build zerodeck-blood-dev:0.0.24` + `{{ dev }} just _deps` (native: only `_deps`) |
| `check` | 52 | public | `{{ dev }} just _check` (all Blood/Python/frontend/website/release lanes) |
| `ci` | 57 | public | prerequisites: `check py-matrix lint-infra test-lifecycle test-recovery smoke test-privileged` |
| `fmt` | 61 | public | `{{ dev }} just _fmt` (biome format) |
| `lint` | 66 | public | `{{ dev }} just _blood-lint _py-lint _deps _fe-lint` |
| `test` | 71 | public | `{{ dev }} just _blood-test _py-test _fe-test` |
| `test-qam` | 76 | public | `{{ dev }} just _test-qam` (not referenced by `check`/`test`/`ci`) |
| `test-lifecycle` | 81 | public | `{{ dev }} just _test-lifecycle` |
| `test-qualification` | 87 | public | `{{ prv }} just _test-qualification` (root container) |
| `test-recovery` | 92 | public | `{{ dev }} just _test-recovery` |
| `dev` | 97 | public | native: `UNPRIVILEGED_PATH=$PWD/.dev-homebrew PYTHONPATH=hosts/python ZERODECK_FRONTEND_DIR=$PWD/frontend/dist blood run daemon.main`; otherwise `docker compose run --rm --service-ports daemon` |
| `qam-probe` | 102 | public | `{{ dev }} just _qam-probe {{args}}` |
| `shell` | 107 | public | `docker compose run --rm dev bash` |
| `clean` | 112 | public | `docker compose --profile dev --profile fuzz --profile privileged down --volumes --remove-orphans` |
| `check-blood` | 119 | public | `just _blood-lint`; `_blood-test`; `_dto-check`; `_blood-build` (each launches direct `blood` docker wrapper) |
| `check-protocol` | 127 | public | `just _dto-check` |
| `update-protocol` | 132 | public | `just _dto-update` |
| `check-policy` | 137 | public | `{{ dev }} just _check-policy` (graph/license/version + badge check) |
| `check-python` | 142 | public | `{{ dev }} just _py-lint _py-test` |
| `check-frontend` | 147 | public | `{{ dev }} just _fe-deps-filtered _fe-lint _fe-build _fe-build-e2e _fe-test` |
| `check-website` | 152 | public | `{{ dev }} just _website-deps _website-lint _website-check _website-build _website-test` |
| `website` | 157 | public | native `pnpm --dir website dev`; otherwise compose `dev` with published port → `_website-dev` |
| `website-build` | 166 | public | `{{ dev }} just _website-deps _website-build` |
| `website-preview` | 171 | public | `{{ dev }} just _website-preview` |
| `test-website` | 180 | public | `{{ dev }} just _website-deps _website-build _website-test` |
| `py-test-on` | 185 | public | `docker run --rm --read-only --tmpfs /tmp ... python:<version>-slim-bookworm python -m unittest ...` |
| `py-matrix` | 194 | public | shell loop over `python_versions` calling `just py-test-on` |
| `docs-links` | 199 | public | `{{ dev }} just _docs-links` (Blood `zerodeck-release docs-links check`) |
| `check-release` | 204 | public | `{{ dev }} just _release-scripts` |
| `check-release-scripts` | 210 | public | `{{ dev }} just _release-script-checks` (3 shell scripts) |
| `browser-smoke` | 217 | public | `just _browser-smoke "{{ base }}"` → host `node` |
| `browser-e2e` | 223 | public | host `pnpm --dir frontend exec playwright test` |
| `check-release-versions` | 228 | public | `{{ dev }} just _check-release-versions` → `check-version.sh` |
| `sync-release-locks` | 233 | public | `just _sync-release-locks` → `zerodeck-release versions sync` |
| `release` | 245 | public | bash shebang: `_blood-build-release`, then exec `{{ blood }} ./.blood/bin/zerodeck-release "$@"` |
| `preview` | 253 | public | bash shebang: `gh workflow run preview.yml -f pr=... -f scope=...` + `gh run list` |
| `preview-prepare` | 265 | public | bash shebang: resolve key path, build release, docker run with read-only key mount |
| `preview-publish` | 286 | public | bash shebang: same for publish with GH env passthrough |
| `qualify-release` | 311 | public | `just _qualify-release "$@"` |
| `lint-infra` | 329 | public | `_toolchain-sync` prerequisite, then host `bash check-sysroot-sync.sh`, compose config, actionlint/zizmor/hadolint docker runs |
| `test-privileged` | 342 | public | `{{ prv }} just _test-privileged` (root container) |
| `fuzz` | 347 | public | `just _fuzz target seconds` |
| `fuzz-all` | 352 | public | `just _fuzz-all seconds` |
| `build` | 359 | public | `docker compose build zerodeckd` |
| `up` | 364 | public | `mkdir -p .dev-homebrew` + `docker compose up -d --build --wait zerodeckd` |
| `down` | 370 | public | `docker compose down` |
| `logs` | 375 | public | `docker compose logs -f zerodeckd` |
| `smoke` | 379 | public | bash shebang: `mkdir .dev-homebrew`, compose up wait, host `curl /healthz`, trap down |
| `dist` | 397 | public | `just _dist all tag image` |
| `perf` | 403 | public | `just _perf` (build daemon + `bash deploy/perf/measure.sh`) |
| `perf-workload` | 409 | public | `just _perf-workload` (build daemon + `python3 deploy/perf/workload.py`) |
| `dist-managed` | 413 | public | `just _dist managed tag image` |
| `check-runtime` | 419 | public | `just _check-runtime tag image` |
| `build-browser-harness` | 425 | public | `just _build-browser-harness "$1"` |
| `test-release-package` | 435 | public | `just _test-release-package archive` → `release.sh` |
| `update-channels` | 441 | public | bash shebang: build release; docker run with key mount; `zerodeck-release update-channels` |
| `promote-image-aliases` | 467 | public | `just _promote-image-aliases "$@"` |
| `verify-managed-image` | 478 | public | bash shebang: tar extract in `/tmp`, host `docker image inspect`, host `python3` JSON parse, docker `--check-config` |
| `_website-dev` | 161 | private | `pnpm --dir website dev` |
| `_website-preview` | 175 | private | `pnpm --dir website preview --port 4321` |
| `_qualify-release` | 316 | private | `{{ blood }} ./.blood/bin/zerodeck-release qualify ... --output dist/release-qualification.json` |
| `_build-browser-harness` | 430 | private | `docker buildx build --target browser-harness --output type=local,dest=$1 .` |
| `_promote-image-aliases` | 472 | private | `./.blood/bin/zerodeck-release promote-image-aliases ...` (host-native) |
| `_dist` | 512 | private | `./.blood/bin/zerodeck-release package --mode ...` (host-native) |
| `_perf` | 516 | private | `mkdir .blood/bin`; `{{ blood }} blood build --release daemon.main`; `bash measure.sh` |
| `_perf-workload` | 522 | private | `mkdir .blood/bin`; `{{ blood }} blood build --release daemon.main`; `python3 workload.py` |
| `_test-release-package` | 528 | private | `bash deploy/update/tests/release.sh "{{ archive }}"` |
| `_check-runtime` | 533 | private | bash shebang: compose runtime smoke, host node/pnpm browser gates, symbol floor, `_dist`/`_test-release-package`/managed-image check |
| `_check` | 691 | private | prerequisites: `_blood-lint _blood-test _dto-check _blood-build _py-lint _py-test _deps _fe-lint _fe-build _fe-build-e2e _fe-test _website-lint _website-check _website-build _website-test _release-scripts _check-release-versions` |
| `_fmt` | 694 | private | `pnpm exec biome format --write frontend website` |
| `_blood-lint` | 698 | private | `{{ blood }} blood pkg fetch/check`, `check-graph.sh`, `check-license.sh`, `check-version.sh` |
| `_blood-test` | 706 | private | `{{ blood }} python3 tools/test-harness.py --engine native`; `BLOOD_TEST_VM=1 python3 tools/test-harness.py` |
| `_blood-build-release` | 715 | private | `blood pkg fetch`, `mkdir .blood/bin`, `blood build release.main` |
| `_blood-build-signer` | 721 | private | `blood pkg fetch`, `mkdir .blood/bin`, `blood build signer.main` |
| `_blood-build` | 727 | private | `blood pkg fetch`, `mkdir .blood/bin`, build 7 app binaries |
| `_dto-check` | 739 | private | `blood build dto_gen.main`; run generator; `bash -lc` diff against 44 committed `.ts` files |
| `_dto-update` | 748 | private | `blood build dto_gen.main`; run generator; copy `.ts` files |
| `_test-qam` | 757 | private | `node --test frontend/tests/qam-*.test.ts frontend/tests/steam-*.test.ts` |
| `_test-lifecycle` | 761 | private | `{{ blood }} blood test --engine native` on lifecycle/installer/recover packages |
| `_test-qualification` | 774 | private | bash shebang: reject non-Linux/x86_64, env checks, `stat -c`, `blood test` qualification filter, result chown |
| `_test-recovery` | 819 | private | `{{ blood }} blood test --engine native apps/recover packages/lifecycle/{recover_reader,journal,journal_fs}` |
| `_test-privileged` | 824 | private | bash shebang: require root; `blood pkg fetch`; `blood test --engine native` |
| `_release-scripts` | 835 | private | `_release-script-checks`; `{{ blood }} blood test --engine native apps/release` |
| `_release-script-checks` | 840 | private | `bash entrypoints.sh`, `install-local-e2e.sh`, `git_cliff_baseline.sh` |
| `_docs-links` | 846 | private | `{{ blood }} ./zerodeck-release docs-links check . --require ...` |
| `_sync-release-locks` | 850 | private | `{{ blood }} ./zerodeck-release versions sync` |
| `_check-release-versions` | 854 | private | `{{ blood }} ./tools/check-version.sh` |
| `_py-test` | 858 | private | `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=hosts/python python3 -m unittest discover -s hosts/python/tests -v` |
| `_py-lint` | 863 | private | bash shebang: `ruff`+`pyright`, fallback `uv tool run`, warning/skip or fail inside container |
| `_check-policy` | 880 | private | graph/license/version scripts + `node website/scripts/generate-badge.mjs --check` |
| `_check-symbol-floor` | 889 | private | `{{ blood }} ./tools/check-symbol-floor.sh "$@"` |
| `_toolchain-sync` | 894 | private | bash shebang: `sed`/`grep` checks of Blood/pnpm/just/Playwright/git-cliff pins + Docker FROM digest checks |
| `_deps` | 949 | private | `pnpm install --frozen-lockfile --config.confirmModulesPurge=false` |
| `_fe-deps-filtered` | 953 | private | filtered pnpm install for frontend + biome |
| `_website-deps` | 957 | private | filtered pnpm install for website unless `ZERODECK_DEPS_READY=1` |
| `_fe-lint` | 961 | private | `pnpm --dir frontend lint`; `typecheck` |
| `_website-lint` | 966 | private | `pnpm --dir website lint` |
| `_website-check` | 970 | private | `pnpm --dir website check` |
| `_website-build` | 974 | private | `pnpm --dir website build` |
| `_website-test` | 978 | private | `pnpm --dir website test` |
| `_fe-build` | 982 | private | `pnpm --dir frontend build` |
| `_fe-build-e2e` | 986 | private | `pnpm --dir frontend build:e2e` |
| `_browser-smoke` | 990 | private | host `node deploy/update/tests/browser-smoke.mjs` |
| `_fe-test` | 994 | private | `node --test frontend/tests/` |
| `_qam-probe` | 998 | private | `pnpm --dir frontend exec node scripts/qam-probe.ts` |
| `_fuzz` | 1002 | private | `blood pkg fetch`; `blood test --fuzz <seconds>s <target>` |
| `_fuzz-all` | 1007 | private | bash shebang: loop two targets with `::group::` markers |

### 2.2 justfile / tooling findings (duplicates, stale, Deck-hostile)

- **Duplicates / repeated gates:** `_check` runs `_blood-lint` (`justfile:698-703`, includes `check-version.sh`) and then
  `_check-release-versions` (`justfile:854-855`, runs `check-version.sh` again). `_check` runs `_blood-test` (whole workspace)
  then `_release-scripts` (`justfile:835-837`) re-runs `apps/release`. `just ci` (`justfile:57`) adds
  `test-lifecycle test-recovery` after `check` already ran the whole native suite. `_check-policy` re-implements the three
  `_blood-lint` path checks (plus badge check) instead of sharing one implementation. `check-policy`/`check-release`/
  `check-release-scripts`/`check-python`/`check-frontend`/`check-website` are essentially lane aliases of `check`.
- **Re-echo recipes:** nearly every public recipe is a one-line forward (`check-protocol` → `_dto-check`,
  `update-protocol` → `_dto-update`, `fuzz`, `fuzz-all`, `dist`, `dist-managed`, `check-runtime`,
  `build-browser-harness`, `test-release-package`, `qualify-release`, `promote-image-aliases`, `website-build`,
  `website-preview`, `test-website`). This is intentional per the header comment (so the same recipe works in container,
  natively, and in CI), but it inflates the public surface to 58 commands and creates the `just --list` help truncation
  below.
- **Unwired recipe:** `just test-qam` (`justfile:76-77`) is absent from `_check` (`justfile:691`), `just test`
  (`justfile:71-72`), and every workflow; `_fe-test` runs `node --test frontend/tests/` (`justfile:994-995`) while
  `_test-qam` runs the explicit `qam-*.test.ts`/`steam-*.test.ts` glob. Either fold it into `_fe-test` or wire it.
- **Stale/dead helpers:** `tools/check_licenses.sh`, `scripts/install.sh`, `deploy/update/tests/fixtures.sh`,
  `release-fixture.sh`, and `security_w4_preview_artifact.sh` have no caller. `tools/gen-version.sh` is never invoked in
  write mode; `apps/release versions sync` is the actual writer (`justfile:850-851`).
- **Docker-on-Deck blockers:** default `dev` wrapper requires `docker compose` (`justfile:21`); `setup` builds two images
  (`justfile:45-48`); `blood` wrapper requires a reachable Docker daemon (`justfile:31`); `py-test-on`/`py-matrix` pull
  `python:*` images (`justfile:185-195`); `lint-infra` pulls three lint images (`justfile:333-337`); `smoke/up/down/logs`
  use compose (`justfile:359-391`). Root requirements exist in `test-privileged` (`justfile:342-343`) and
  `test-qualification` (`justfile:87-88`, `justfile:774-816`); the latter also hardcodes Linux/x86_64 and `/workspace`
  with GNU `stat -c` (`justfile:778-794`). No recipe invokes host `cargo` or `systemd --user` (both good), but host
  `bash`/`awk`/`sed`/`grep`/`curl`/`python3` are still assumed outside containers (`lint-infra`, `smoke`, `py-matrix`,
  `_check-runtime`, `verify-managed-image`, `browser-*`, `preview pr`). The `runtime` compose service’s `/tmp` is a
  64 MiB tmpfs (`compose.yaml:78-82`), and many scripts use `${TMPDIR:-/tmp}` (`justfile:481,540`,
  `deploy/update/install.sh:202`, tests) — tight on a 64 GB Deck if archives/temp files grow.
- **Supply-chain pin gap:** `_toolchain-sync` checks Dockerfile base images by digest (`justfile:937-944`), but
  `lint-infra` and `py-test-on` run mutable tags (`justfile:189,333,335,336`): `rhysd/actionlint:1.7.12`,
  `ghcr.io/zizmorcore/zizmor:1.33.1`, `hadolint/hadolint:v2.15.1`, `python:<ver>-slim-bookworm`.
- **`just --list` help truncation:** multi-line comments before recipes are rendered as only their final line by just
  1.59.0 (e.g. `ci # root-only tests`, `check-release-scripts # blood job already runs...`,
  `verify-managed-image # importable Python worker host`). Put a single-line summary immediately before each recipe or
  use an explicit `doc` attribute.
- **`just dev` / `scripts/dev-run.sh` divergence:** `just dev` uses `.dev-homebrew` (`justfile:95-98`)
  while the documented quickstart uses `.dev-home` (`scripts/dev-run.sh:25,73`; `README.md:56`;
  `docs/guides/developer-quickstart.md:24`). `just dev` does not create `.dev-homebrew` (only `up` and `smoke` do,
  `justfile:365,382`), and `dev-run.sh` does not build `frontend/dist` or set `ZERODECK_FRONTEND_DIR`
  (`scripts/dev-run.sh:156-196`), so a fresh clone serves no frontend even though the daemon looks for `frontend/dist`
  by default (`apps/daemon/config.blood:135-150`; `frontend/dist/` is ignored at `.gitignore:4`).

## 3. `tools/blood/`, `tools/check-*`, `gen-version*` and Blood 0.0.24 port feasibility

### What each gate/tool does

- **`tools/blood/Dockerfile`** (`zerodeck-blood-dev:0.0.24`): two-stage Ubuntu 26.04 + Debian bookworm `glibc-sysroot`;
  installs pinned Blood `0.0.24` (SHA-256 fail-closed, amd64 only), Clang/lld 21, Python 3.14, git, pinned `gh`,
  `BLOOD_CC=/opt/glibc-sysroot/bin/clang`, `BLOOD_DIRECT_LD=0`; runs as unprivileged `dev`; no `just`, no Node.
  `tools/blood/README.md` documents build, cache path (`$HOME/.cache/blood`, never inside checkout, never shared with
  root), privileged-test cache, and the re-pin checklist. There is no `verify` tag in the repo; `zerodeck-blood-dev:0.0.24-verify`
  is the local verification image used for the Docker checks below. `justfile:894-946` (`_toolchain-sync`) verifies the
  version/pin tags (`Blood`, `pnpm`, `just`, `git-cliff`, Playwright, base-image digests) across `workspace.blood`,
  `package.json`, `Dockerfile`, `tools/blood/Dockerfile`, `pnpm-workspace.yaml`, and `.github/`.
- **`tools/blood/glibc-sysroot-clang`**: 13-line `BLOOD_CC` wrapper that adds `--sysroot=/opt/glibc-sysroot
  --gcc-toolchain=/opt/glibc-sysroot/usr` (except probe flags) so Blood’s `cfgetispeed`/`cfgetospeed` references do not
  bind Ubuntu 26.04’s glibc 2.43; `tools/check-symbol-floor.sh` proves the emitted binaries stay at GLIBC <= 2.36 /
  OPENSSL <= 3.0.9 / no GLIBCXX.
- **`tools/check-graph.sh`**: 1,066-line bash wrapper around embedded Python. Enforces the AGENTS §5.2 matrix: caps
  ceilings, dependency allowlists, Dep edge caps, pkg/http gateway-only, crypto/TLS blocks, recover isolation,
  `std.crypto` ban, FFI/C-shim allowlist, extern symbol declarations, workspace grants and acyclicity; runs `blood map`
  when `blood` is on PATH (`tools/check-graph.sh:1051-1061`). It duplicates the Blood manifest parser by hand because
  Blood’s custom policy rules are not expressible in `package.blood` alone.
- **`tools/check-license.sh`**: 277 lines, embedded Python parsing `package.lock` + `package-licenses.json`; enforces
  SPDX allowlist, origin URL, 40-hex commit, blake3 hash, exact v-semver tag and sidecar agreement. Same hand-written
  lock parser style as check-graph.
- **`tools/check-sysroot-sync.sh`**: 86 lines awk/diff comparing the `glibc-sysroot` stage and copy/rewrite block in
  root `Dockerfile` vs `tools/blood/Dockerfile` (only allowed difference: `glibc-sysroot-clang` copy source path).
- **`tools/check-symbol-floor.sh`**: 222 lines, `readelf -V` + awk, verifies each ELF binary’s `.gnu.version_r` against
  the bookworm floor, with `--stdin` fixture mode and env overrides. `tools/test-check-symbol-floor.py` (134 lines,
  orphaned) already has 14 golden cases.
- **`tools/check-version.sh` / `tools/gen-version.sh`**: 75 + 179 lines. `gen-version.sh` generates/checks
  `package.blood`, `contracts/version.blood`, `apps/recover/version.blood` from `VERSION`; `check-version.sh` runs it
  with `--check`, scans app sources for forbidden version constants/literals, and checks `hosts/python/pyproject.toml`
  and `frontend/package.json`. **This is duplicated in Blood**: `apps/release/sync.blood:234-367` implements
  `check_versions` and `:369-442` implements `sync_versions` with durable writes; `apps/release/main.blood:355-379`
  exposes `zerodeck-release versions check|sync|bump`, and `just sync-release-locks` already uses it. Only the app-source
  constant/literal rule from `check-version.sh` needs porting into `apps/release/sync.blood`.
- **`tools/check_licenses.sh`**: 5-line legacy alias, no caller — delete.
- **`tools/test-check-graph.py` / `test-check-symbol-floor.py`**: 302 lines of Python regression tests for the two shell
  gates; no `justfile`/CI caller. `test-check-graph.py` also needs fetched Blood packages because its clean-workspace
  copy invokes `blood map` (fails before `blood pkg fetch`, passes after; verified below).
- **Launcher:** `scripts/dev-run.sh` is the only contributor command that must work before Blood/Docker preparation; it
  auto-selects host `blood` or Docker, builds `daemon.main` + `zerodeck_cli.main`, and polls `/healthz`. It is the right
  place for a single bootstrap surface, but needs the fixes in DXA-05/DXA-08.

### What Blood 0.0.24 can do natively (evidence and consequences)

- `std.sys.Fs` provides `read_text`, `read`, `write`, `write_durable`, `exists`, `list`, `lstat`, `stat`, `make_dir_all`,
  `open`, `close`, `resolve` (used throughout `packages/lifecycle/journal_fs/journal_fs.blood:94-199`,
  `apps/release/docs_links.blood:607-728`, `apps/release/sync.blood:15-60`).
- `std.sys.Process` provides `command`, `arg`, `run_status`, `run`, spawn/kill/exit (used by
  `packages/lifecycle/host_fs/systemd.blood:22-69`, `apps/release/main.blood:258-310`, and
  `apps/installer/installer_tests.blood:936-953`).
- `std.sys.Env`, `std.sys.Stdio`, `std.sys.Net`, `std.sys.Clock` cover env/args, stdout/stderr, HTTP/socket probes and
  timing (`apps/release/main.blood:1209+`, `packages/runtime/gateway_*/`).
- `std.json` (`Value.parse_bytes`, `Cursor`, `Writer`, `encode`/`decode`, `format_pretty`) covers JSON policy files and
  `package-licenses.json` (`packages/contracts/wire.blood:142-295`, `apps/release/version.blood:207-230`).
- `std.text` provides `find`, `split`, `lines`, `trim`, `replace`, `join`, `starts_with`/`ends_with`, `chars`, `show`;
  `std.num` parses integers/floats; `std.path` joins/parents/relativizes; `std.bytes.Bytes` builds buffers. There is no
  regex API in `blood guide std`; existing shell/Python parsers already avoid regex in most places (manifest/lock/JSON
  parsers are hand-written), so a direct Blood port is feasible by porting the same state machines.
- Conclusion: direct Blood ports are feasible **now** for `check-graph.sh`, `check-license.sh`, the version check/sync
  add-on in `apps/release`, `release.sh` orchestration, `measure.sh`, and `qam-auth-probe.sh`. `check-symbol-floor.sh`
  and `check-sysroot-sync.sh` should stay shell CI gates (Dockerfile/infra bootstrap; no Blood toolchain in the `infra`
  job). `install.sh`, `uninstall.sh`, `dev-run.sh`, `glibc-sysroot-clang`, and `zerodeck-authorize` are genuine bootstrap
  or root-entry shells and should stay shell.

## 4. Conversion matrix

| Path | LOC | Verdict | One-sentence justification |
|---|---:|---|---|
| `tools/check-graph.sh` | 1066 | `convert-to-blood` | Contributor/CI policy gate run where Blood exists and only needs Fs/list/text/JSON/Process; porting removes the largest bash+Python duplicate. |
| `tools/check-license.sh` | 277 | `convert-to-blood` | Pure file/JSON policy check fully covered by `std.sys.Fs` + `std.json` + hand parser; small fail-closed surface. |
| `tools/check-version.sh` | 75 | `merge-into-blood-cli` | `apps/release/sync.blood` already implements `check_versions`; add the app-constant check there and call `zerodeck-release versions check`. |
| `tools/gen-version.sh` | 179 | `merge-into-blood-cli` | `apps/release/sync.blood` already implements `sync_versions` with durable writes; only `--check` mode is used and can call `versions check`. |
| `tools/check-symbol-floor.sh` | 222 | `keep-shell-ci-only` | Runs as an ELF/readelf ABI gate during `Dockerfile` build and `check-runtime` where a dev-tool binary does not exist yet; keep shell. |
| `tools/check-sysroot-sync.sh` | 86 | `keep-shell-ci-only` | The fast `infra` job intentionally has no Blood toolchain; keep this small awk/diff gate shell-only. |
| `tools/check_licenses.sh` | 5 | `delete` | Legacy spelling alias with zero callers; delete rather than port. |
| `tools/blood/glibc-sysroot-clang` | 13 | `keep-shell-bootstrap` | Compiler-driver wrapper baked into the images before any Blood binary exists; a 13-line `/bin/sh` shim is the right tool. |
| `deploy/polkit/zerodeck-authorize` | 29 | `keep-shell-bootstrap` | Tiny auditable root-owned pkexec entry point shipped with the controller; keep as a shell root wrapper. |
| `deploy/update/install.sh` | 316 | `keep-shell-bootstrap` | Downloaded and run via `curl | bash` before any ZeroDeck/Blood binary exists; must remain self-contained bootstrap. |
| `deploy/update/uninstall.sh` | 75 | `keep-shell-bootstrap` | Release asset must find and delegate to the installed CLI without assuming a Blood toolchain is present. |
| `scripts/dev-run.sh` | 233 | `keep-shell-bootstrap` | Primary Steam Deck quickstart must work on a fresh checkout before host Blood/Docker setup; keep as the one bootstrap launcher. |
| `scripts/qam-auth-probe.sh` | 38 | `merge-into-blood-cli` | Runs on installed hosts where `zerodeck` exists; fold its capability checks into `zerodeck doctor`/`qam status`. |
| `deploy/perf/measure.sh` | 136 | `convert-to-blood` | Invoked by `just perf` where Blood exists and only needs process spawn + HTTP + `/proc`/`ps` text; port into a Blood dev-tool subcommand. |
| `deploy/update/tests/entrypoints.sh` | 43 | `keep-shell-ci-only` | Tests the shell install/uninstall entry points themselves; keep a shell test to catch shell-level regressions. |
| `deploy/update/tests/install-local-e2e.sh` | 122 | `keep-shell-ci-only` | Contract test for `install.sh` shell argument forwarding; keep shell CI-only while `install.sh` stays shell. |
| `deploy/update/tests/git_cliff_baseline.sh` | 90 | `keep-shell-ci-only` | Contract test against external `git-cliff 2.14.2`; not a product tool, keep in CI-only shell. |
| `deploy/update/tests/fixtures.sh` | 467 | `delete` | 467-line legacy fixture library referenced only by the uncalled `release-fixture.sh`; delete or port needed cases into Blood tests. |
| `deploy/update/tests/release-fixture.sh` | 46 | `delete` | Uncalled wrapper that falsely claims to run in `just check`/`just ci`; delete (or rescope into Blood release tests). |
| `deploy/update/tests/release.sh` | 137 | `merge-into-blood-cli` | Release validation orchestration duplicates `zerodeck-release` responsibilities; merge into an `archive self-test`/`doctor` subcommand. |
| `deploy/update/tests/security_w4_install_manifest_binding.sh` | 190 | `keep-shell-ci-only` | Integration test for `install.sh`/signed-manifest binding; keep shell CI-only and wire into the release-script gate (or replace with a Blood test). |
| `deploy/update/tests/security_w4_p0_02_cwd_probe.sh` | 68 | `keep-shell-ci-only` | Root integration probe for the compiled daemon; keep as a small shell/CI test and wire into the privileged job. |
| `deploy/update/tests/security_w4_preview_artifact.sh` | 48 | `delete` | Unreferenced static workflow grep; replace with a workflow policy test or delete, no shell port value. |
| `scripts/install.sh` | 11 | `delete` | Unreferenced 11-line forwarding wrapper that only helps `--help` on the unrendered template; delete to remove a misleading entry point. |

### Estimated size/risk for top conversions

| Conversion target | Shell LOC removed | Estimated Blood work | Risk | Why / notes |
|---|---:|---|---|---|
| Policy tool: `check-graph.sh` + `check-license.sh` | 1,343 | ~1,100–1,500 LOC in a new Blood dev-tool binary (e.g. `tools/policy` or `zerodeck-release policy`), plus port of `test-check-graph.py` cases | High for graph, medium-low for license | Graph has 10 rule families, 43 packages and an allowlist of workspace members (`tools/check-graph.sh:390-588,965-1040`); must preserve fail-closed diagnostics and update `ALLOWED_WORKSPACE_MEMBERS` when adding the tool. License is a straightforward parser + JSON check. |
| Version tooling: `check-version.sh` + `gen-version.sh` → `apps/release/sync.blood` | 254 | ~60–100 LOC extension + tests | Low | `check_versions`/`sync_versions` already exist and have tests (`apps/release/version_tests.blood:175-264`); port the app-constant rule (`check-version.sh:33-57`). |
| Release validation: `release.sh` → `zerodeck-release` subcommand | 137 | ~150–200 LOC + tests | Medium | All underlying operations already exist in `apps/release` (`archive validate/identity/mutate`, `docs-links`); keep negative mutation cases and fix the SIGPIPE bug first. |
| Perf smoke: `measure.sh` → Blood dev-tool `perf` | 136 | ~180–250 LOC + timing tests | Medium | Needs daemon spawn, HTTP polling and RSS/CPU sampling; not a CI gate, validate tolerance on Linux and Deck. |
| QAM auth probe: `qam-auth-probe.sh` → `zerodeck doctor`/`zerodeck qam status` | 38 | ~40–60 LOC + CLI tests | Low | Only read-only environment checks; docs (`qam-probe.md:44`, `qam-qa.md:9`) must switch to the CLI field. |

**Biggest shell wins by contributor impact:** 1) `tools/check-graph.sh` (1,066 LOC removed, removes the largest
bash+Python maintainability hazard); 2) `tools/check-license.sh` (277 LOC, low risk, removes Python dependency from the
policy path); 3) `check-version.sh` + `gen-version.sh` (254 LOC, mostly already duplicated in Blood, so net code also
shrinks); 4) deleting dead legacy shell (`fixtures.sh` + `release-fixture.sh` + `check_licenses.sh` + `scripts/install.sh`
+ `security_w4_preview_artifact.sh` = 577 LOC) immediately removes five files and one misleading entry point.

## 5. Detailed findings

### DXA-01 — P1 — Fresh-host `just check-blood`/`just release` fails on a root-owned missing Blood cache

- **Where:** `justfile:31` (`-v "${ZERODECK_BLOOD_CACHE:-$HOME/.cache/blood}:/home/dev/.cache/blood"`), `justfile:45-48`
  (`setup` never creates the cache), `justfile:119-124` (`check-blood` uses the wrapper), `justfile:245-249` (`release`).
  CI masks it because `.github/actions/blood-image/action.yml:39` runs `mkdir -p "$HOME/.cache/blood"`, and
  `scripts/dev-run.sh:120-133` deliberately avoids mounting a missing cache path.
- **Evidence:** Docker creates a missing bind source as `root:root`; the container runs as `${DEV_UID}:${DEV_GID}`.
  Reproduced in §6 (R1): `blood pkg fetch` exits 1 with `pkg: cache path "/home/dev/.cache/blood" is not usable: owned by
  another user`, and the host directory is `drwxr-xr-x root root`. This affects documented `just check-blood`
  (`docs/guides/developer-quickstart.md:33`) and `just release` on a clean `$HOME`, while `just check` (compose named
  volume) works — making the failure inconsistent and confusing.
- **Suggested fix:** create the host cache directory before the first `docker run` (e.g. in `setup` and/or a small
  wrapper guard that `mkdir -p`s and checks ownership), or route all Blood commands through the compose `dev` container’s
  named volume when `ZERODECK_NATIVE` is false. Add a fresh-`$HOME` smoke check to CI/local docs.

### DXA-02 — P1 — Docker-first recipes still require host `node`/`pnpm` (and other host tools)

- **Where:** `justfile:217-218` (`browser-smoke` → `_browser-smoke` host `node` at `justfile:990-991`),
  `justfile:223-224` (`browser-e2e` host `pnpm`), `justfile:533-638` (`_check-runtime` host `node` at `:618`, host
  `pnpm` at `:637`, host `awk`/`python3`/`tar` throughout, `_dist` host binary at `:672`), `justfile:478-509`
  (`verify-managed-image` host `python3`/`tar`/`docker`), `justfile:253-259` (`preview pr` host `gh`), and
  `justfile:329-337` (`lint-infra` host bash/awk/diff/docker). `CONTRIBUTING.md:45-50` says the only prerequisites are
  Docker + `just`; `justfile:4-9` promises “Docker is the default” for recipes.
- **Evidence:** reproduced in §6 (R2): with a minimal PATH containing standard system dirs (as on a fresh Deck/host),
  `just browser-e2e` fails `bash: line 1: pnpm: command not found` (exit 127) and `just browser-smoke` fails
  `bash: line 1: node: command not found` (exit 127). `_check-runtime` is a required CI job recipe and also invokes host
  Node/pnpm, so local `just check-runtime` cannot run with only Docker + just.
- **Suggested fix:** wrap `browser-smoke`/`browser-e2e` in `{{ dev }}` (or move the browser harness invocation into a
  container step like `_check-runtime` already does for the runtime smoke), and either document host Node/pnpm as an
  explicit optional dependency for `_check-runtime` or execute its browser/playwright steps in the pinned dev image.
  Keep `preview pr` explicitly maintainer-only in docs.

### DXA-03 — P1 — Orphaned regression tests and false “Tested” documentation

- **Where:** `deploy/update/tests/fixtures.sh` (467 LOC), `release-fixture.sh` (46), `security_w4_install_manifest_binding.sh`
  (190), `security_w4_p0_02_cwd_probe.sh` (68), `security_w4_preview_artifact.sh` (48); `tools/test-check-graph.py`
  (168), `tools/test-check-symbol-floor.py` (134). Callers: `justfile:840-843` runs only `entrypoints.sh`,
  `install-local-e2e.sh`, `git_cliff_baseline.sh`; CI `python` job runs `just check-release-scripts` (`ci.yml:113`);
  `_release-scripts` adds only `blood test --engine native apps/release` (`justfile:835-837`).
- **Evidence:** `grep -rnE 'security_w4_|release-fixture|fixtures\.sh|test-check-graph|test-check-symbol-floor' .github justfile`
  returns nothing (R5). Yet `docs/architecture/compatibility-matrix.md:106-116` cites these scripts as test evidence, and
  `release-fixture.sh:3-5` says it “is what catches archive-derived identity regressions in `just check`/`just ci`”.
  `test-check-symbol-floor.py` passes 14/14 when run manually in the Blood image (§6 verified baselines), so this is
  lost coverage, not merely dead weight; `test-check-graph.py` also has an undocumented `blood pkg fetch` prerequisite
  (its temp copy’s `blood map` fails without package provenance receipts).
- **Suggested fix:** decide each orphan explicitly: wire the two security integration tests into `_release-script-checks`
  / `test-privileged` (or convert their unique assertions into Blood tests); delete `security_w4_preview_artifact.sh` and
  the `fixtures.sh`/`release-fixture.sh` pair; wire `test-check-graph.py`/`test-check-symbol-floor.py` into `just check`
  (with `blood pkg fetch` ordering) or port them to Blood tests. Update `compatibility-matrix.md` to match enforced gates.

### DXA-04 — P1 — `release.sh` silently bypasses current-doc validation on large manual archives

- **Where:** `deploy/update/tests/release.sh:77-90`. The conditional pipeline runs under `set -euo pipefail` (`:9`).
- **Evidence:** reproduced in §6 (R3): with a 30,000-entry tar whose first entry is `wrapper/docs/README.md`, the exact
  pipeline evaluates false (`MISS`, exit 0) because `grep -q` closes the pipe and `tar` receives SIGPIPE/141. The script
  then takes the `else` branch (`validate "${archive}" "${mode}"` without `--current`) and skips the
  `zerodeck-release docs-links check` block (`:85-96`). Large release archives can therefore pass `just test-release-package`
  while missing required docs or containing broken docs links.
- **Suggested fix:** materialize the listing before grepping (e.g. `tar -tzf "${archive}" > "${tmp}/entries"` then
  `grep -q ...`), or avoid `grep -q` early-exit under `pipefail` (e.g. `grep -F ... >/dev/null` without `-q` still may
  early-exit only at EOF; safest is the file capture). Add a large-archive fixture to the gate.

### DXA-05 — P2 — Quickstart writes an unignored `.dev-home` and conflicts with `just dev`’s `.dev-homebrew`

- **Where:** `scripts/dev-run.sh:25,73` and `:156-163`; `README.md:56,73`; `docs/guides/developer-quickstart.md:24`;
  `.gitignore:18` ignores only `.dev-homebrew/`; `justfile:95-98` uses `.dev-homebrew`; `justfile:365,382` create it only
  in `up`/`smoke`.
- **Evidence:** `git check-ignore -v .dev-home; echo $?` prints no ignore rule and exits 1 (R4). Running the documented
  `./scripts/dev-run.sh` creates `./.dev-home/{bin,plugins,settings,logs,data}` inside the checkout, immediately dirtying
  `git status`; the same page family documents `.dev-home` while `CONTRIBUTING.md:11-13` and `just dev` use the compose
  `.dev-homebrew` home. Two dev homes also make “where are my dev plugins/settings?” ambiguous.
- **Suggested fix:** add `.dev-home/` to `.gitignore` (or move the default under a single ignored path, e.g. `.dev-homebrew/`),
  and make `just dev` delegate to `scripts/dev-run.sh` (or vice versa) so there is one implementation and one home.
  `dev-run.sh` already exposes `--home`, `--root`, `--port`, `--build-only`, `--check`, `--docker`, `--native`, enough
  to be that one surface.

### DXA-06 — P2 — justfile duplicate work and large forwarding-only surface

- **Where:** `justfile:691` (`_check` prerequisites), `:698-703` (`_blood-lint`), `:706-712` (`_blood-test`),
  `:835-837` (`_release-scripts`), `:854-855` (`_check-release-versions`), `:57` (`ci` prerequisites), `:880-885`
  (`_check-policy`), `:119-156` (lane aliases), `:76-77` (`test-qam`).
- **Evidence:** static trace shows `just check` invokes `check-version.sh` twice and `apps/release` tests twice; `just ci`
  invokes lifecycle/recovery after `check` already ran the full workspace native tests; `check-policy` duplicates
  graph/license/version checks from `_blood-lint`; `test-qam` has no gate caller. This increases wall time on a slow
  Deck/2 vCPU host and makes “what does check run?” hard to reason about.
- **Suggested fix:** make one implementation per gate (have `_check-policy` call `_blood-lint` or share a single
  `_policy` recipe; derive lane aliases from `_check`), remove `_release-scripts`’ duplicate `apps/release` test when
  `_blood-test` has run, and collapse the public surface per §7. Fold `test-qam` into `_fe-test` or wire it into
  `check`/`test`.

### DXA-07 — P2 — Two version implementations and two dead wrapper scripts

- **Where:** `tools/check-version.sh` + `tools/gen-version.sh` vs `apps/release/sync.blood:234-442` and
  `justfile:850-851`; `tools/check_licenses.sh`; `scripts/install.sh`.
- **Evidence:** `apps/release/sync.blood` already implements `check_versions`/`sync_versions` with durable writes and
  `version_tests.blood` coverage; `gen-version.sh` only runs in `--check` mode through `check-version.sh:29`, while
  `sync-release-locks` uses the Blood implementation. `check_licenses.sh` has zero references; `scripts/install.sh` has
  zero references and only works for `--help` on the unrendered template (running it otherwise fails the placeholder
  checks at `deploy/update/install.sh:186-191`).
- **Suggested fix:** extend `apps/release/sync.blood` with the app-constant/literal rule from `check-version.sh:33-57`,
  switch `check-version`/`check-policy`/`_check` to `zerodeck-release versions check|sync`, delete the two shell files,
  and delete the two remaining wrappers.

### DXA-08 — P2 — `scripts/dev-run.sh` omits frontend build and UID pinning

- **Where:** `scripts/dev-run.sh:156-162` builds only `daemon.main` and `zerodeck_cli.main`; `:116` builds
  `tools/blood/Dockerfile` without `--build-arg DEV_UID/GID` (unlike `justfile:47` and `tools/blood/README.md:28-29`);
  `:98-101` trusts any `blood` on PATH without checking `blood --version == 0.0.24`.
- **Evidence:** `frontend/dist` is ignored (`.gitignore:4`) and absent in a fresh checkout (verified: `ls frontend/dist`
  returns missing); the daemon only looks for `ZERODECK_FRONTEND_DIR`, `frontend/dist`, or `/workspace/frontend/dist`
  (`apps/daemon/config.blood:135-150`). The quickstart therefore builds a daemon with no UI assets on a fresh clone; on
  a host UID other than 1000, `HOME=/home/dev` belongs to the image default user while the container runs as the host
  UID, a mismatch only avoided by the cache bind mount.
- **Suggested fix:** either build the frontend (via a container or documented `just check-frontend`) and export
  `ZERODECK_FRONTEND_DIR="${ROOT}/frontend/dist"`, or explicitly state in quickstart/help that only the daemon/CLI are
  built and UI requires `frontend/dist`. Pass `--build-arg DEV_UID="$(id -u)" --build-arg DEV_GID="$(id -g)"` when
  building the image, and check `blood --version` matches `workspace.blood`’s toolchain.

### DXA-09 — P2 — Steam Deck / non-x86_64 feasibility and documentation contradictions

- **Where:** `scripts/dev-run.sh:98-129` (requires Docker or host Blood 0.0.24; no installer/download),
  `justfile:185-195,329-337,359-391` (Docker/Compose/`just` required), `Dockerfile:72-75` and
  `tools/blood/Dockerfile:93-96` (Blood download only `amd64`; other arches fail), `CONTRIBUTING.md:151-152` (“native
  architecture … use `DOCKER_DEFAULT_PLATFORM=linux/amd64` to test that architecture on Apple Silicon”),
  `deploy/update/install.sh:225-227` (hardcoded `zerodeck-install-linux-x86_64`).
- **Evidence:** on stock SteamOS, `just` and Docker are not preinstalled and the root filesystem is read-only by default;
  the first command in README/Steam Deck guide therefore requires a manual prerequisite installation not covered by the
  script. On arm64, the Blood tarball URL selection explicitly errors (`Unsupported architecture for Blood 0.0.24`) unless
  the user forces amd64 emulation; `just dist`/`promote-image-aliases` are host-native (`justfile:512-513,472-473`) and
  would build an x86_64 binary that cannot execute natively on arm64.
- **Suggested fix:** add a short Steam Deck prerequisite section with the exact read-only-rootfs/desktop-mode steps for
  installing Docker or Blood, or ship a host-native prebuilt bootstrap; make `Dockerfile`’s Blood install fail with a
  message matching the docs, or add an arm64 Blood tarball/digest and pass `--platform` automatically; clarify that
  `just dist`/`promote-image-aliases` are Linux/x86_64-only.

### DXA-10 — P2 — Unpinned Docker images in `lint-infra` and `py-test-on`

- **Where:** `justfile:189` (`python:{{ version }}-slim-bookworm`), `justfile:333,335,336`
  (`rhysd/actionlint:1.7.12`, `ghcr.io/zizmorcore/zizmor:1.33.1`, `hadolint/hadolint:v2.15.1`).
- **Evidence:** `_toolchain-sync` enforces digest pins on every `FROM` image in `Dockerfile` and
  `tools/blood/Dockerfile` (`justfile:937-944`), but the lint/test tools above are tags only; a rebuilt tag changes the
  gate without any repo change (and `actionlint`/`hadolint` are not even version-pinned by repo file).
- **Suggested fix:** pin these images by digest in env/constants checked by `_toolchain-sync`, or move them into the
  pinned dev image (`tools/blood/Dockerfile`/`Dockerfile`) and call them without `docker run`.

### DXA-11 — P2 — `just --list` help is truncated for multi-line recipe comments

- **Where:** recipe comments such as `justfile:54-57` (`ci`), `:207-211` (`check-release-scripts`), `:307-311`
  (`qualify-release`), `:422-425` (`build-browser-harness`), `:475-478` (`verify-managed-image`).
- **Evidence:** `just --list --unsorted` (R6) prints `ci # root-only tests`,
  `check-release-scripts # blood job already runs the Blood apps/release suite natively)`,
  `verify-managed-image # importable Python worker host`, etc.; the first lines of the intended descriptions are lost.
  This is `just 1.59.0`’s last-line comment behavior, not a typo in the comments.
- **Suggested fix:** make the line immediately before every recipe a complete one-line summary, or use an explicit
  single-line doc attribute (keep detailed explanations above the attribute).

### DXA-12 — P2 — `check-graph.sh` rule 10 silently skips `blood map` when `blood` is absent

- **Where:** `tools/check-graph.sh:26` (“local DFS + `blood map` when available”) and `:1051-1061`
  (`if shutil.which("blood") is not None`).
- **Evidence:** in a PATH without Blood, `env PATH=/usr/bin:/bin bash tools/check-graph.sh` prints `check-graph: ok (43
  packages)` (exit 0), omitting the compiler’s own graph validation. That is a fail-open difference between CI/Blood-image
  runs and a direct local run, and the wrapped `justfile` commands normally have Blood on PATH so only bare local
  invocations are affected.
- **Suggested fix:** make missing `blood` an error when running as the CI/default gate (or print an explicit warning;
  add a `--allow-missing-blood` flag for bootstrap/unit-test use), and make `test-check-graph.py` run `blood pkg fetch`
  in its isolated fixture or use the gate’s own parser-only mode.

## 6. Reproduced errors and verified baselines

All commands ran in Docker on this worktree; no host packages were installed. Image:
`zerodeck-blood-dev:0.0.24-verify` for Blood checks, `zerodeck-dev:local` for the dev-script checks.

### R1 — Missing host Blood cache becomes root-owned; `blood pkg fetch` fails (DXA-01)

```sh
rm -rf /tmp/opencode/dx-cache-missing
docker run --rm --user 1000:1000 \
  -e HOME=/home/dev -e BLOOD_CACHE_DIR=/home/dev/.cache/blood \
  -v /tmp/opencode/dx-cache-missing:/home/dev/.cache/blood \
  -v "$PWD":/workspace -w /workspace zerodeck-blood-dev:0.0.24-verify \
  sh -lc 'export PATH=/opt/blood/bin:$PATH; blood pkg fetch'
echo "exit=$?"
ls -ld /tmp/opencode/dx-cache-missing
```

Output:

```text
pkg: cache path "/home/dev/.cache/blood" is not usable: owned by another user
exit=1
drwxr-xr-x 2 root root 40 Dec 27 06:13 /tmp/opencode/dx-cache-missing
```

This is the mount behaviour of `justfile:31` on a fresh `$HOME`; CI avoids it by pre-creating `~/.cache/blood`
(`.github/actions/blood-image/action.yml:39`).

### R2 — Browser recipes fail with only Docker + `just` prerequisites (DXA-02)

```sh
env PATH=/usr/local/bin:/usr/bin:/bin just browser-e2e 2>&1; echo "exit=$?"
env PATH=/usr/local/bin:/usr/bin:/bin just browser-smoke 2>&1; echo "exit=$?"
```

Output (current worktree has `node`/`pnpm` from `/root/.hermes/tools`; restricting PATH models the documented host):

```text
ZERODECK_E2E_URL="http://127.0.0.1:1337" pnpm --dir frontend exec playwright test
bash: line 1: pnpm: command not found
error: recipe `browser-e2e` failed on line 224 with exit code 127
exit=127
just _browser-smoke "http://127.0.0.1:1337"
node deploy/update/tests/browser-smoke.mjs "http://127.0.0.1:1337"
bash: line 1: node: command not found
error: recipe `_browser-smoke` failed on line 991 with exit code 127
error: recipe `browser-smoke` failed on line 218 with exit code 127
exit=127
```

### R3 — `release.sh` current-doc detection drops a match on SIGPIPE (DXA-04)

A synthetic 30,000-entry tar with `wrapper/docs/README.md` first, then the exact condition from
`deploy/update/tests/release.sh:78`:

```sh
python3 - <<'PY'
import io, tarfile
p='/tmp/opencode/pipesig.tar.gz'
with tarfile.open(p,'w:gz') as tf:
    for name in ['wrapper/docs/README.md'] + [f'wrapper/filler/file{i:05d}.txt' for i in range(30000)]:
        data=b'x'
        ti=tarfile.TarInfo(name); ti.size=len(data); ti.mode=0o644
        tf.addfile(ti, io.BytesIO(data))
PY
bash -c 'set -euo pipefail; if tar -tzf "$1" | grep -q "/docs/README\.md$"; then echo MATCH; else echo MISS; fi' _ /tmp/opencode/pipesig.tar.gz
echo "exit=$?"
```

Output:

```text
MISS
exit=0
```

(The pipeline returns false because `tar` is killed by SIGPIPE after `grep -q` exits early; `release.sh` then takes its
else path and skips `--current` validation and the docs-links check.)

### R4 — `.dev-home` is not ignored (DXA-05)

```sh
git check-ignore -v .dev-home; echo "exit=$?"
grep -n 'dev-home' .gitignore
```

Output:

```text
exit=1
18:.dev-homebrew/
```

### R5 — Orphaned regression scripts have no caller (DXA-03)

```sh
grep -rnE 'security_w4_|release-fixture|fixtures\.sh|test-check-graph|test-check-symbol-floor' .github justfile \
  || echo 'NO REFERENCES in .github/ or justfile'
```

Output:

```text
NO REFERENCES in .github/ or justfile
```

### R6 — `just --list` truncates multi-line recipe docs (DXA-11)

```sh
just --list --unsorted | grep -E 'ci  |check-release-scripts|verify-managed-image|qualify-release'
```

Output:

```text
    ci                                          # root-only tests
    check-release-scripts                       # blood job already runs the Blood apps/release suite natively)
    # protected main and write the scenarios file; never pass arbitrary caller strings.
    qualify-release dist tag profile source_sha source_ref release_id run_id run_attempt harness_sha manual_sha256 managed_sha256 scenarios_file
    verify-managed-image image archive          # importable Python worker host
```

### R7 — `check-graph.sh` passes without invoking `blood map` when Blood is absent (DXA-12)

```sh
env PATH=/usr/bin:/bin bash tools/check-graph.sh
```

Output:

```text
check-graph: ok (43 packages)
```

### Verified baselines (no failures)

```text
# all shell syntax
bash -n scripts/dev-run.sh scripts/install.sh scripts/qam-auth-probe.sh \
  deploy/perf/measure.sh deploy/update/install.sh deploy/update/uninstall.sh \
  deploy/update/tests/*.sh tools/*.sh tools/blood/glibc-sysroot-clang \
  deploy/polkit/zerodeck-authorize
# -> exit 0 (no output)

# dev-image shell tests, run in zerodeck-dev:local
bash deploy/update/tests/entrypoints.sh          -> install/uninstall entrypoint test passed (exit 0)
bash deploy/update/tests/install-local-e2e.sh    -> install.sh local and online e2e passed (exit 0)
bash deploy/update/tests/git_cliff_baseline.sh   -> git-cliff baseline test passed (exit 0)

# policy gates, run in zerodeck-blood-dev:0.0.24-verify with /root/.cache/blood mounted
blood pkg fetch && ./tools/check-graph.sh        -> check-graph: ok (43 packages) (exit 0)
./tools/check-license.sh                         -> check-license: ok (6 locked dependencies, licenses and origins verified) (exit 0)
./tools/check-version.sh                         -> check-version: ok (0.1.7) (exit 0)
./tools/check-sysroot-sync.sh                    -> check-sysroot-sync: ok (glibc-sysroot stage and sysroot block in sync) (exit 0)
python3 tools/test-check-symbol-floor.py         -> test-check-symbol-floor: ok (14/14) (exit 0, manual run; unwired)
python3 tools/test-check-graph.py                -> test-check-graph: ok (6/6) (exit 0, after blood pkg fetch; unwired)

# host lint gate
just lint-infra                                  -> toolchain pins in sync / sysroot ok / compose + actionlint + zizmor + hadolint (exit 0)
```

## 7. Prioritized conversion proposal

### 7.1 Minimal contributor command set

Reduce the contributor-facing surface to **5 commands** (4 daily + housekeeping), with all other public recipes either
removed or marked maintainer-only in a separate group:

1. **`just setup`** — one-time build of pinned images and workspace dependencies (create `~/.cache/blood` here too, fixing
   DXA-01).
2. **`just dev [--port N]`** — one implementation shared with `scripts/dev-run.sh`: build daemon/CLI (and frontend assets
   or clearly state none), start on loopback, poll `/healthz`. `just dev` should delegate to the bootstrap script rather
   than keeping a second compose-only path (`DXA-05`, `DXA-08`).
3. **`just check [blood|python|frontend|website|infra|release]`** — the default all-lanes gate; no duplicate `check-policy`/
   `check-blood`/`check-frontend`/etc. public aliases. Each lane runs in the selected container and reports one result;
   `check` includes the non-duplicated Blood policy, Python, frontend, website, release-script and infra gates.
4. **`just test [blood|python|frontend|website]`** — fast test-only lane (optional if `check` is fast enough; keep for the
   inner dev loop).
5. **`just clean`** — remove containers/volumes (housekeeping).

Maintainer-only release commands (`release`, `dist`, `update-channels`, `preview-*`, `qualify-release`,
`verify-managed-image`, `test-release-package`, `build-browser-harness`, `promote-image-aliases`) remain in a separate
`[group('release')]`/`[group('ci')]` section and are not advertised as contributor commands. `py-matrix` can become an
internal prerequisite of `check`/CI rather than a public recipe; `lint`/`test`/`fmt` collapse into `check`/`test`.

### 7.2 Order of work (contributor impact first)

1. **Fix immediate P1 gates (tiny PR):** create the Blood cache before `docker run` (DXA-01); wrap `browser-*` in the
   dev container or document/guard host Node/pnpm (DXA-02); fix `release.sh:78` SIGPIPE (DXA-04); add `.dev-home/` to
   `.gitignore` (DXA-05). These are small diffs with immediate quickstart impact.
2. **Delete dead shell + decide orphan tests:** remove `tools/check_licenses.sh` (5), `scripts/install.sh` (11),
   `deploy/update/tests/fixtures.sh` (467), `release-fixture.sh` (46), `security_w4_preview_artifact.sh` (48) = 577 LOC;
   wire `security_w4_install_manifest_binding.sh` and `security_w4_p0_02_cwd_probe.sh` into the appropriate jobs (or port
   their unique assertions), wire `test-check-graph.py`/`test-check-symbol-floor.py` into `just check`, and update
   `docs/architecture/compatibility-matrix.md` so “Tested” is true.
3. **Merge version tooling into Blood (low risk, 254 LOC removed):** extend `apps/release/sync.blood` with the
   app-constant check, route `check-version`/`sync-release-locks` to `zerodeck-release versions check|sync`, and delete
   `tools/gen-version.sh` and `tools/check-version.sh`.
4. **Port license policy to Blood (medium-low risk, 277 LOC removed):** add a Blood `policy license` command (new
   `tools/policy` binary or subcommand in a Blood dev-tool package) using `std.sys.Fs` + `std.json`; keep
   `check-license.sh` as a thin temporary wrapper only if an old invocation path must remain, then remove it.
5. **Port graph policy to Blood (high effort/high reward, 1,066 LOC removed):** implement the AGENTS §5.2 matrix in the
   same Blood policy tool, preserve the allowlists/error messages, run `blood map` via `std.sys.Process`, and port the
   six `test-check-graph.py` cases to Blood tests. This removes Python from the policy path and eliminates the largest
   bash/Python source file in the repo.
6. **Merge release validation and perf probe:** move `release.sh` orchestration into `zerodeck-release archive self-test`
   (137 LOC) and `measure.sh` into a Blood dev-tool `perf` subcommand (136 LOC); move `qam-auth-probe.sh` checks into
   `zerodeck doctor`/`qam` (38 LOC) and update the QAM QA docs.
7. **Keep and harden the remaining 12 shell scripts:** bootstrap `install.sh`, `uninstall.sh`, `dev-run.sh`,
   `glibc-sysroot-clang`, `zerodeck-authorize`; CI-only `check-symbol-floor.sh`, `check-sysroot-sync.sh`,
   `entrypoints.sh`, `install-local-e2e.sh`, `git_cliff_baseline.sh`, `security_w4_install_manifest_binding.sh`,
   `security_w4_p0_02_cwd_probe.sh`. Document them as bootstrap/CI layers in `AGENTS.md`/`CONTRIBUTING.md` and pin
   remaining mutable Docker tags (DXA-10).

### 7.3 Shell files that should disappear in this PR series

**Deleted (5 files, 577 LOC):** `tools/check_licenses.sh`, `scripts/install.sh`, `deploy/update/tests/fixtures.sh`,
`deploy/update/tests/release-fixture.sh`, `deploy/update/tests/security_w4_preview_artifact.sh`.

**Merged/converted and removed (7 files, 1,908 LOC):** `tools/check-graph.sh`, `tools/check-license.sh`,
`tools/check-version.sh`, `tools/gen-version.sh`, `deploy/update/tests/release.sh`, `deploy/perf/measure.sh`,
`scripts/qam-auth-probe.sh`.

Together that removes **12 of 24 shell files and 2,485 of 3,972 shell LOC (62.6%)**, leaving 12 files (1,487 LOC) that
must stay shell: 5 bootstrap/root shims and 7 CI/test scripts (the last two security integration scripts only after
they are wired into CI or replaced by Blood tests).
