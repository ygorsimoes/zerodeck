# ZeroDeck — Block 12 integration verification report

Date: 2026-12-27. Docker-first verification of the merged PR branch `fix/review-2026-12-27`
(worktree `zd-rev-b12-integ`) against `origin/main`. Every command below ran inside the repo's
Docker recipes (`dev`, `privileged-test`, and the pinned runtime/linter images); no host-native
`ZERODECK_NATIVE=1` runs were used.

All gates were green on the final tree. The only integration-level repository fix was the plan
audit F language cleanup; the initial `just check` failure was a workspace ownership mismatch
between the root-owned checkout and the uid-1000 dev container, repaired outside git.

## Branch state

- Block start head: `188079e` (docs block merge; includes blocks 1–11 and the two audit notes).
- `origin/main..HEAD` at block start: **33 commits**, **56 files changed**, +8122 / -403.
- Integration fix: `4a94e9e` (`docs(notes): translate remaining pt-BR labels in plan audit F`).
- Final head: the commit that adds this report (`git log -1`), on top of `4a94e9e`:
  **35 commits**, **57 files changed**. No push.

## Command results

| Command | Result | Counts / evidence |
|---|---|---|
| `just check` (initial run) | Environment failure, fixed | Container `dev` runs as uid 1000 while the checkout/volumes were root-owned (`ruff` cache and `node_modules/.bin` EACCES). Chowned checkout files and named volumes to `dev`; no repo change needed. |
| `just check` (final) | PASS | Blood native lane: `picked=925 executed=898 passed=898 failed=0 skipped=27 refused=0`; Blood VM lane (`BLOOD_TEST_VM=1`): same `picked=925 executed=898 passed=898 failed=0 skipped=27 refused=0`; policy graph `ok (45 packages)`, license `ok (6 locked dependencies)`, version `0.1.7`, symbol-floor `14/14`; DTO parity `44` golden / `44` generated; 7 app builds + `dto_gen.main` + `policy.main` + `release.main`; release security script passed; `ruff` passed + `pyright` `0 errors, 0 warnings`; Python unittest `Ran 40 tests ... OK`; frontend biome/tsc/build/build:e2e passed, `node --test frontend/tests/` `tests 404 / pass 404 / fail 0 / skipped 0`; website biome/check/build passed, website unit `tests 34 / pass 34 / fail 0`, Playwright `40 passed`; release scripts 4/4 passed. |
| `just lint-infra` | PASS | Toolchain pins in sync (Blood `0.0.24`, pnpm `12.29.0`, Ubuntu base digest); sysroot sync ok; `docker compose config` ok; actionlint 0 findings; zizmor 0 findings (28 suppressed); hadolint 0 errors (3 info remarks). |
| `just py-matrix` | PASS | Interpreters 3.10, 3.11, 3.12, 3.13: each `Ran 40 tests ... OK` (160 test runs total). |
| `just smoke` | PASS | Built `zerodeck:runtime` (148.4 s final build steps), container started and healthy, `/healthz` returned `{"status":"ok"}`, `smoke: zerodeckd is healthy`. |
| `just test-privileged` | PASS | `daemon.main` build + cwd-probe security script passed; full root Blood native suite `picked=925 executed=925 passed=925 failed=0 skipped=0 refused=0` (fuzz/seed tests `pass cases=8` each). |
| `just test-lifecycle` | PASS | `picked=202 executed=202 passed=202 failed=0 skipped=0 refused=0`. |
| `just test-recovery` | PASS | `picked=45 executed=45 passed=45 failed=0 skipped=0 refused=0`. |
| `just docs-links` | PASS | `documentation links ok: /workspace` (re-run after this report and the audit-F edit). |
| `just check-policy` | PASS | Graph `45` packages, license `6` locked dependencies, version `0.1.7`, symbol-floor `14/14`, Blood badge matches `0.0.24`. |
| `just check-release` | PASS | Entrypoint, local-install e2e, git-cliff baseline and release self-test passed; Blood `apps/release` `picked=56 executed=56 passed=56 failed=0 skipped=0 refused=0`. |
| `just fuzz-all 5` | PASS | 3/3 lanes passed: archives seeds `picked=2 executed=2 passed=2`, archives fuzz `1/1/1`, ws_session fuzz `2/2/2`; summary `passed=3 failed=0`; zero-executed fail-closed wrapper active. |
| `python3 tools/test-fuzz-check.py` (dev container) | PASS | Fuzz checker unit tests: `Ran 10 tests ... OK`. |
| `python3 tools/test-test-harness.py` (dev container) | PASS | Harness unit tests: `Ran 15 tests ... OK`. |

`just check` runs the `_blood-lint` + `_blood-test` prerequisites of `just check-blood`; the
parked `just check-policy` and `just docs-links` recipes were also run explicitly. Not run:
`just test-qualification`, because it requires signed candidate manual/managed archives and their
SHA-256 digests (`ZERODECK_LIFECYCLE_MANUAL/MANAGED*`), which are not present in this workspace.

## Sanity checks, pt-BR and debug audit

- Diff scan: `git diff --stat origin/main..HEAD`; accent grep
  `[áàâãéêíóôõúçÁÀÂÃÉÊÍÓÔÕÚÇ]` and accent-less Portuguese word grep
  (`pacote|dependencia|licenca|travad|verificad|arquivo|binario|saida|nenhum|contagem`)
  over all changed paths.
- Found and fixed: `notes/zd-review-plan-audit-f.md` still had Portuguese labels/quotes
  (`Confirmado`, `Risco`, `Melhoria`, `não misturar ...`, `provavelmente`, `reprodução`,
  `estruturalmente`). Translated to English in `4a94e9e`; post-fix accent/terms grep is clean
  (only a false positive `DoS` matching the accent-less word `dos`).
- No stray debug files, committed temp paths or leftover scratch artifacts were added. The
  audit notes retain historical references to the review source and audit scratch directories;
  no build/test output was committed.
- No `|| true` or `continue-on-error` hides a failure in the changed files. The only added
  `|| true` is `find bench/results ... | tail -n 1 || true` in the bench-smoke summary step,
  which only tolerates an empty results directory; `just check`, tests and fuzz wrappers still
  fail closed.
- No asserts, timeouts, skips or policy counts were weakened. No integration-level code changes
  were needed beyond the audit-note language fix and this report.
