# Blood Migration CI Status

- **Date:** 2026-12-24
- **Base branch:** `refactor/zerodeck-blood` (PR #127), base commit `d3b032b`
- **Workspace:** 7 apps (`cli`, `controller`, `daemon`, `installer`, `recover`, `release`, `signer`), 32 packages under `packages/`, 1 tool (`tools/dto-gen`) = 40 `package.blood` manifests
- **Tests:** 65 `*_tests.blood` files, 538 tests executed and passed natively

## Image Toolchain

| Component | Version |
| --- | --- |
| Blood | `0.0.22` (pinned in `workspace.blood` and `tools/blood/Dockerfile`) |
| Verification image | `zerodeck-blood-dev:0.0.22-verify` |
| Clang | 18.1.3 |
| Python | 3.12.3 |
| glibc (image) | 2.39 |

## Verification Summary

| Check | Result | Notes |
| --- | --- | --- |
| `./tools/check-version.sh` | pass | `check-version: ok (0.1.7)`; `gen-version.sh --check` covers all Blood manifests, `packages/contracts/version.blood` and generated `apps/recover/version.blood` |
| `./tools/check-graph.sh` | pass | `check-graph: ok (40 pacotes)`; enforces the §5.2 permission matrix, caps ceilings, `test_deps`, `pkg/http` gateway exception, transitive crypto block, recover independence, FFI rules and `std.crypto` isolation |
| `blood check` (offline, native image) | pass | `ok: check` |
| `blood test --engine native` (offline) | pass | `executed=538 passed=538 failed=0 skipped=0 refused=0` |
| `tools/dto-gen` golden corpus | pass | all 44 generated TypeScript files (43 DTOs + `index.ts`) byte-for-byte identical to `frontend/src/protocol/generated/` |

## Coverage Highlights

- **DTO generator:** metadata validation for `rename_all`, `untagged`, `optional_fields_nullable`,
  `skip_serializing_if_none`, `default`, `tag` and `flatten` cycles; atomic `write_durable` output
  and stale `.ts` cleanup tested.
- **CLI contract:** full `PublicStatus` JSON (including pending/preview/update), all five
  `UpdateCheckReport` shapes, clap-compatible parsing (missing values, duplicates, `--`),
  plain `uninstall` forwarding and direct `repair` installer flow.
- **Version:** single `VERSION` writer via `tools/gen-version.sh`; no cwd `VERSION` reads or
  literal `VERSION_TEXT` in `apps/cli`/`apps/recover`.
- **Installer / CEF CDP:** SHA-256 and SHA-1 helper implementations live outside `std.crypto`
  (`packages/platform/hash`, `packages/runtime/cef_cdp/sha1.blood`); only
  `packages/lifecycle/trust_crypto/trust_crypto.blood` references `std.crypto`.

## Known Open Gaps

- `pkg/tls` remains outside the production graph; outbound HTTPS and native TLS provider work are
  deferred (`TODO(tls_native)`).
- `pkg/verify` is not cached in the offline dev image, so seeded property/model campaigns beyond
  the current inline tests remain deferred.
- Blood 0.0.22 has no line-coverage tool; verification relies on the native suite, per-package
  test inventory and targeted property tests.
- No Steam Deck / Game Mode hardware run has been performed yet.
