# ZeroDeck — Pre-merge re-review (r2) of PR #142 (2026-12-27 technical review)

**Reviewed PR:** `#142` (`fix/review-2026-12-27` vs `main` @ `95d8508`)  
**Reviewed head SHA:** `f0995cc61d35abbc93fcdf05f5f4ca691d10d0b2` (merge of `e79cbde..d1a9c22`)  
**Previous review:** `notes/zd-review-1227-deep-review.md` (`NO-GO` at `a69dec91f1abfdcb30c148238378aaf5d628eb4b`)  
**Reviewer:** independent pre-merge re-review (read-only on product code; only this note is committed)  
**Date:** 2026-12-27

## Verdict: **NO-GO**

All functional findings from the first deep review (`notes/zd-review-1227-deep-review.md`) are **fixed and verified** — including live negative proofs confirming that the old code at `a69dec9` fails the new F09 and F02 regression tests. However, commit `9f5f309` introduced **9 `pyright --project hosts/python` strict-mode errors** across `hosts/python/zerodeck_py_host/settings.py` and `hosts/python/tests/test_settings.py`, causing the required **`CI/python`** check to fail on `f0995cc`. Do not merge until those 9 type errors are fixed and `CI/python` (plus the still-pending `CI/blood` and `CI/lifecycle` checks) go green. No other blocking issues were found.

---

## Blocking finding (Critical / CI regression introduced by `9f5f309`)

| Severity | `file:line` | Finding | Suggested fix |
| --- | --- | --- | --- |
| **Critical** | `hosts/python/zerodeck_py_host/settings.py:60,62,64` | `pyright --project hosts/python` (strict mode) fails with 4 errors inside `_values_equal`: `left` narrowed by `isinstance(left, dict)`/`isinstance(left, list)` produces `dict[Unknown, Unknown]` / `list[Unknown]`, triggering `reportUnknownVariableType` on `key` (`settings.py:60:61`) and `reportUnknownArgumentType` on `len(left)`/`len(right)` (`settings.py:62:47`, `62:60`, `64:84`). **Required `CI/python` job `161341057317` failed on `f0995cc`.** | Cast `left`/`right` to `dict[Any, Any]` and `list[Any]` (or `cast(dict[object, object], ...)` / `cast(list[object], ...)`) inside the `isinstance` branches, matching the existing `cast(dict[str, Any], parsed)` style in `settings.py:126,184`. |
| **Critical** | `hosts/python/tests/test_settings.py:332,334,335,400` | `pyright --project hosts/python` (strict mode) fails with 5 errors in the new F02 tests: `reportUnknownArgumentType` on `type(...)` passed to `assertIs` (`test_settings.py:332:27`, `334:27`, `335:27`) and `reportArgumentType` passing `src: object`/`dst: object` to `os.replace` (`test_settings.py:400:30`, `400:35`). | Type `fail_main_replace(src: str | os.PathLike[str], dst: str | os.PathLike[str]) -> None` (or `Any` if mirroring `os.replace` overloads), and annotate or narrow `on_disk` as `dict[str, Any]` / `cast(type[Any], type(...))` for the `assertIs` checks. |

---

## Item-by-item confirmation of r1 findings (`a69dec9` -> `f0995cc`)

| r1 Severity | Finding | Status | Evidence at `f0995cc` (`file:line`) |
| --- | --- | --- | --- |
| **High** | F09 `filepicker.blood` early `break` on unsorted `readdir` order | **FIXED** | `apps/daemon/filepicker.blood:93-98` now breaks only when `accepted && normalized.max_entries == 0u64`; larger budgets scan the full directory before `inventory.select_and_sort_entries`. `apps/daemon/f09_io_budget_tests.blood:326-328` expects `83u64` stats (3 fixed + 40 × 2) for `max_entries: 5` and `5u64` for `max_entries: 0`. New test `filepicker truncation returns sorted top entries regardless of readdir order` (`f09_io_budget_tests.blood:346-387`) reverses listing order via `ProbeHandle.set_descending_list(true)` and asserts exact names `["adir", "bdir", "a.txt"]`. **Negative proof (Docker):** running that test against `a69dec9:apps/daemon/filepicker.blood` in an isolated temp copy failed at `f09_io_budget_tests.blood:383` with `"z4.txt" != "adir"`. |
| **Medium** | F02 `settings.py` `_commit_locked()` reassigns `self.settings` | **FIXED** | `hosts/python/zerodeck_py_host/settings.py:166-168` updates in place (`self.settings.clear(); self.settings.update(deepcopy(merged))`) while keeping `self._baseline = deepcopy(merged)` detached. New test `test_cached_settings_dict_reference_survives_commit` (`hosts/python/tests/test_settings.py:300-315`) verifies `cached is manager.settings` across two commits and `{"a": 1, "b": 2}` on disk. **Negative proof:** `a69dec9:settings.py` yields `cached is m.settings: False` and drops `"b"` (`{'a': 1}` on disk). |
| **Medium** | F02 `settings.py` `bool`/`int` delta comparison | **FIXED (CI type regression — see above)** | `hosts/python/zerodeck_py_host/settings.py:53-65,148` introduces recursive `_values_equal` checking `type(left) is not type(right)`. New test `test_bool_int_delta_is_written_nested_and_top_level` (`hosts/python/tests/test_settings.py:317-335`) verifies `0 -> False` and nested `{"count": 1, "items": [0, True]} -> {"count": True, "items": [False, 1]}`. **Negative proof:** `a69dec9:settings.py` keeps `0` (`int`) and `{'count': 1, 'items': [0, True]}` on disk. Must fix 4 `pyright` errors in `settings.py:60-64` and 3 in `test_settings.py:332-335`. |
| **Medium** | F03/F22 `plugin_transaction.blood` `lstat_optional` `.Err(_)` treated as absent | **FIXED** | `apps/daemon/plugin_transaction.blood:112-119` explicitly matches `.Ok(.None) => true`, `.Ok(.Some(_)) => remove_tree`, `.Err(_) => false`. New test `F03 restore_pending_trees aborts on stat error and keeps the journal` (`apps/daemon/plugin_uninstall_tests.blood:583-626`) injects `EACCES` on `stat` and asserts `false` return, `fs.failures() == 1`, target still absent, backup and journal preserved. |
| **Medium** | F03/F22 `uninstall_plugin_managed` discards RPCs before durable purge | **FIXED** | `apps/daemon/plugin_runtime.blood:1995-1999` calls `coord.discard_and_queue_outputs(now_ns, plugin.name.clone())` only after journal cleanup, backup/tree/data removal, durable `loader.json` persistence, `commit_prepared_strip`, and `remove_plugin_entry`. New test `F03 uninstall partial purge keeps pending RPCs until durable purge succeeds` (`apps/daemon/plugin_uninstall_tests.blood:551-581`) injects `EIO` on `remove_tree`, asserts `pending.len() == 1`, `deferred_ws_outputs.len() == 0`, plugin still in catalog, then retries and asserts `.Ok("true")`, `pending.len() == 0`, `deferred_ws_outputs.len() == 1`, and `"\"type\":2"` DISCARD frame. |
| **Low** | WS upgrade quota checked before auth | **FIXED** | Early `try_admit_upgrade` removed from `GatewayStreamAppWithQueue.handle` (`packages/runtime/gateway_http/ws_queue.blood:590-599`) and moved after `validate_ws_upgrade_request` in `handle_stream_request_with_queue` (`packages/runtime/gateway_http/ws_upgrade.blood:250-256`), matching `server.blood:712,747`. New test `unauthenticated /ws is rejected with 403 before capacity admission` (`packages/runtime/gateway_http/gateway_tests.blood:836-901`) asserts `HTTP/1.1 403 `, `rejected_connections() == 0`, and `queue.len() == 1`. |
| **Low** | Four dead F37 constants + tautological test | **FIXED** | Removed from `apps/daemon/filepicker.blood`, `packages/runtime/gateway_http/gateway.blood`, and `apps/daemon/f09_io_budget_tests.blood`. `git grep` finds zero code references remaining (only historical `notes/zd-review-1227-deep-review.md:24`). |
| **Low** | F02 `_lock_path` missing `realpath` (+ corrupt backup dedupe) | **FIXED (CI type error in new test — see above)** | `hosts/python/zerodeck_py_host/settings.py:48-50` resolves `os.path.realpath(path)` matching `_in_process_lock`; lines `187-196` deduplicate identical `.corrupt-*.bak` raw bytes. Tests added at `hosts/python/tests/test_settings.py:338-417`. **Negative proof:** `a69dec9:_lock_path` returned distinct lock paths for symlink alias vs real path. Must fix 2 `pyright` errors at `test_settings.py:400`. |
| **Low** | `importTimeoutMs` dormant default undocumented | **FIXED** | `docs/architecture/plugin-frontend-abi.md:69-71` explicitly documents `importTimeoutMs` as an opt-in diagnostic option not configured by the shipped frontend. |
| **Low** | Harness `skip categories:` counts markers, not unique tests | **FIXED** | `tools/test-harness.py:177-187,257,277` adds `count_skip_categories` deduplicating by `record.test` (excluding `<unknown>`). New test `test_skip_categories_counts_unique_tests_across_blocks` (`tools/test-test-harness.py:154-172`) asserts `{"root": 2}` and `skip categories: root=2` for 3 markers across 2 tests. |
| **Low** | `set_plugin_order_managed` missing reservation check | **FIXED** | `apps/daemon/plugin_runtime.blood:1759-1763` rejects with `OperationConflictError` if any name in `order` is blocked by `install_reservation_blocks`. Verified by `apps/daemon/plugin_install_reservation_tests.blood:444-452,493-501`. |
| **Low** | `reserve_plugin_install_directory` updated only last matching entry | **FIXED** | `apps/daemon/plugin_runtime.blood:929-955` updates every reservation entry matching `owner_ipc_id`. Verified by `directory reservation applies to every name reservation held by the same job` (`apps/daemon/plugin_install_reservation_tests.blood:323-371`). |

---

## Fresh diff review (`a69dec9..f0995cc`)

- **Error handling:** `restore_pending_trees` is now strictly fail-closed on `lstat_optional` errors; `_backup_corrupt` ignores `OSError` when reading candidate existing backups; `uninstall_plugin_managed` preserves pending RPCs on any partial purge error.
- **Test quality / weakening:** No assertions weakened or timeouts relaxed. Every fix added targeted behavioral tests, and both F09 and F02 new tests were empirically proven to fail against `a69dec9`.
- **Wire compatibility:** No wire-breaking changes; WS auth-before-quota aligns `GatewayStreamAppWithQueue` with `server.blood`; uninstall emits the existing DISCARD frame (`"type":2`) only after durable purge.
- **Project invariants:** Zero diffs to `workspace.blood`, `package.lock`, `package-licenses.json`, any `package.blood`, `packages/contracts/`, `apps/recover/`, `apps/policy/`, or `deploy/systemd/`. Zero `std.crypto` imports added. Zero secrets found. Zero pt-BR hits in tracked product files (the single regex hit in `origin/main..f0995cc` outside `notes/` is `"example.com"` matching `.com`).
- **Static typing regression:** `pyright --project hosts/python` fails with 9 strict errors introduced by `9f5f309` (blocking `CI/python` as detailed above). `ruff check --no-cache hosts/python` passes.

---

## Non-blocking Suggestions

1. **Test naming (`apps/daemon/f09_io_budget_tests.blood:276`):** Rename `"filepicker early cutoff preserves small-dir output and stops statting at budget"` to reflect that only `max_entries: 0` stops early while `max_entries > 0` scans all entries to preserve sort order.
2. **PR #142 body accuracy:** The *"Review wave 1 — deep pre-merge review (NO-GO at `a69dec9`, being fixed)"* section is now stale; update it once the `pyright` fix lands so reviewers see the current wave status.
3. **Symlink edge case (`hosts/python/zerodeck_py_host/settings.py:48-50`):** For a dangling symlink whose resolved target directory does not yet exist, `commit()` only creates `self.settings_directory`, not `resolved.parent`. Fine for valid symlinks pointing to existing files.

---

## Verification commands run

| Command | Result | Exact counts / notes |
| --- | --- | --- |
| `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=hosts/python python3 -m unittest discover -s hosts/python/tests -v` | PASS | `Ran 44 tests in 3.320s OK` (up from 40) |
| `python3 tools/test-fuzz-check.py` | PASS | `Ran 10 tests in 0.224s OK` |
| `python3 tools/test-test-harness.py` | PASS | `Ran 16 tests in 0.345s OK` (up from 15) |
| `ruff check --no-cache hosts/python` (Docker) | PASS | `All checks passed!` |
| `pyright --project hosts/python` (Docker) | **FAIL** | `9 errors, 0 warnings, 0 informations` (`settings.py:60,62,64`; `test_settings.py:332,334,335,400`) |
| `blood check` (Docker) | PASS | `ok: check` |
| `BLOOD_OFFLINE=1 python3 tools/test-harness.py --engine native apps/daemon packages/runtime/gateway_http` (Docker) | PASS | `listed=0 picked=167 executed=164 passed=164 failed=0 skipped=3 refused=0`; `skip categories: root=3` |
| `just docs-links` (Docker) | PASS | `documentation links ok: /workspace` |
| `just lint-infra` (Docker) | PASS | Toolchain pins in sync, sysroot sync ok, compose config ok, actionlint 0 findings, zizmor 0 findings (28 suppressed), hadolint 0 errors (3 info) |
| Negative proof: `a69dec9:apps/daemon/filepicker.blood` + new F09 test (Docker temp copy) | Confirmed fail | `f09_io_budget_tests.blood:383`: `"z4.txt" != "adir"` (`executed=1 passed=0 failed=1`) |
| Negative proof: `a69dec9:hosts/python/zerodeck_py_host/settings.py` (in-memory) | Confirmed fail | `cached is m.settings: False` (drops `'b'`), `0 -> False` stays `0 int`, nested unchanged, symlink `_lock_path` mismatch |
| `git rev-list --left-right --count origin/main...f0995cc` | PASS | `0` behind, `45` ahead of `origin/main` |
| `gh pr view 142` | Checked | Title `fix(runtime): address the 2026-12-27 technical review (F01–F12, F18, F22, F31–F37)` (Conventional Commit); deferred register lists exact 19 findings (`F13`–`F17`, `F19`–`F21`, `F23`–`F27`, `F29`, `F30`, `F32`, `F33`, `F36`, `F38`) |
| `gh pr checks 142` (snapshot on `f0995cc`) | **FAIL** | 1 failing (`CI/python`), 9 successful (`docker`, `privileged`, `frontend`, `website`, `infra`, `python-tests 3.10–3.13`), 2 pending (`CI/blood`, `CI/lifecycle`) |

Not run locally: full workspace `blood test --engine native`, VM lane, `just test-privileged`, `just test-lifecycle`, `just test-recovery`, `just smoke`, `just check-frontend` (`docker`, `privileged`, `frontend`, `website`, `infra`, `python-tests` are green on PR #142 CI).
