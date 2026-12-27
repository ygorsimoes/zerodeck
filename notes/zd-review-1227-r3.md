# ZeroDeck — Final verification (r3) of PR #142 (2026-12-27 technical review)

**Reviewed PR:** `#142` (`fix/review-2026-12-27` vs `main` @ `95d8508`)  
**Verified head SHA:** `b8ef4d94051f7e68a37b96926e1f3dd08ccd7c4f` (merges `f86f1ab` and `7450532` over `eca4e31`)  
**Previous review:** `notes/zd-review-1227-rereview.md` (`NO-GO` at `f0995cc` solely for 9 `pyright` strict errors)  
**Reviewer:** independent verification pass (read-only on product code; only this note is committed)  
**Date:** 2026-12-27

## Verdict: **GO**

The 9 `pyright --project hosts/python` strict-mode errors reported in r2 are resolved by typing-only edits in `f86f1ab`, and the non-blocking F09 test-naming suggestion is addressed by `7450532`. No behavior changed, no assertions were weakened, no tests were deleted, and all **12/12** GitHub Actions checks on `b8ef4d9` (including `CI/python`, `CI/blood`, and `CI/lifecycle`) are green. Zero Critical or Warning findings remain.

---

## 1. Diff review (`f0995cc..b8ef4d9`)

Outside `notes/zd-review-1227-rereview.md` (80 insertions from `791bffd`/`eca4e31`), only three files changed (`3 files changed, 22 insertions(+), 10 deletions(-)`):

- `hosts/python/zerodeck_py_host/settings.py` (`+14/-4`): inside `_values_equal`, splits the compound `isinstance(right, dict)` / `isinstance(right, list)` checks into nested guards and binds `left_dict`/`right_dict` via `cast(dict[Any, Any], ...)` and `left_list`/`right_list` via `cast(list[Any], ...)`. Runtime behavior is identical.
- `hosts/python/tests/test_settings.py` (`+7/-5`): imports `cast`, wraps the three `type(...)` arguments to `self.assertIs(...)` in `cast(type[Any], type(...))`, and narrows `fail_main_replace` parameters from `object` to `str | os.PathLike[str]`. No assertion weakened or removed.
- `apps/daemon/f09_io_budget_tests.blood` (`+1/-1`, line 276): renames `"filepicker early cutoff preserves small-dir output and stops statting at budget"` to `"filepicker only early-cuts on max_entries 0 and scans full dir for positive budgets"`. Test body untouched.

No tests deleted, no markers (`TODO`/`FIXME`/`HACK`/`XXX`) introduced in the changed files.

---

## 2. Python checks (Docker) & r1/r2 spot-checks

`just check-python` hit a bind-mount permission error creating `/workspace/.ruff_cache` in this worktree (`os error 13`); running the exact underlying commands in the `dev` container with `--no-cache` passed:

| Command | Result | Exact output |
| --- | --- | --- |
| `ruff check --no-cache hosts/python` (Docker) | PASS | `All checks passed!` |
| `pyright --project hosts/python` (Docker) | PASS | `0 errors, 0 warnings, 0 informations` (`settings.py`: 0, `test_settings.py`: 0) |
| `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=hosts/python python3 -m unittest discover -s hosts/python/tests -v` (Docker) | PASS | `Ran 44 tests in 3.330s` / `OK` |
| `BLOOD_OFFLINE=1 python3 tools/test-harness.py --engine native apps/daemon -k "filepicker"` (Docker) | PASS | `ok listed=0 picked=4 executed=4 passed=4 failed=0 skipped=0 refused=0` |

All r1/r2 items remain in their verified state. The F09 spot-check executed all 4 `filepicker` tests (`f09_io_budget_tests.blood:276,346,389` including the descending-order sort regression test, plus `routes_tests.blood:349`). All F02 regression tests (`test_cached_settings_dict_reference_survives_commit`, `test_bool_int_delta_is_written_nested_and_top_level`, `test_symlink_alias_shares_canonical_lock_file`, `test_retry_after_failed_write_reuses_identical_corrupt_backup`) passed in the 44-test suite.

---

## 3. CI status on `b8ef4d9`

`gh pr checks 142` (GitHub Actions run `52177064504` on `b8ef4d94051f7e68a37b96926e1f3dd08ccd7c4f`):

**All checks were successful** — `0 cancelled, 0 failing, 12 successful, 0 skipped, and 0 pending checks`.

| Check | Status | Elapsed |
| --- | --- | --- |
| `CI/blood` | success | `5m45s` |
| `CI/docker` | success | `4m9s` |
| `CI/frontend` | success | `1m32s` |
| `CI/infra` | success | `12s` |
| `CI/lifecycle` | success | `2m1s` |
| `CI/privileged` | success | `3m29s` |
| `CI/python` | success | `2m0s` |
| `CI/python-tests (3.10)` | success | `17s` |
| `CI/python-tests (3.11)` | success | `16s` |
| `CI/python-tests (3.12)` | success | `18s` |
| `CI/python-tests (3.13)` | success | `16s` |
| `CI/website` | success | `49s` |

---

## 4. Merge-readiness

- **Divergence from `origin/main`:** `git rev-list --left-right --count origin/main...b8ef4d9` → `0` behind, `50` ahead of `origin/main` (`95d8508`).
- **GitHub mergeability:** `mergeable: MERGEABLE`, `mergeStateStatus: CLEAN`.
- **PR title:** `fix(runtime): address the 2026-12-27 technical review (F01–F12, F18, F22, F31–F37)` (Conventional Commit).
- **Deferred register:** intact with 19 findings (`F13`–`F17`, `F19`–`F21`, `F23`–`F27`, `F29`, `F30`, `F32`, `F33`, `F36`, `F38`).
- **Secrets / language:** zero secrets added (regex hits are only pre-existing `BEGIN PRIVATE KEY` parser/test literals in `packages/lifecycle/trust_crypto/`). Zero pt-BR matches in `git diff origin/main..b8ef4d9 -- . ':!notes/'`.

---

## Non-blocking suggestions (carried from r2, no action required to merge)

1. Update the PR #142 body section *"Review wave 1 — deep pre-merge review (NO-GO at `a69dec9`, being fixed)"* so it reflects the resolved r2/r3 status.
2. `hosts/python/zerodeck_py_host/settings.py:48-50`: for a dangling symlink whose resolved target directory does not exist, `commit()` only creates `self.settings_directory`, not `resolved.parent` (acceptable for valid symlinks to existing files).
