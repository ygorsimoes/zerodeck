# Documentation audit — Blood migration

Date: 2026-12-24
Scope: every `.md` file in the repository plus contributor/CI templates and textual config.
Historical records keep their original text; accepted ADRs gain an implementation note pointing to
[ADR 0023](../architecture/adr/0023-blood-migration-in-one-pull-request.md).

## Changed files

| File | What changed | Category |
|---|---|---|
| `README.md` | Blood banner/tagline/badge, core description, license wording, Blood build/test commands and toolchain note | current |
| `CONTRIBUTING.md` | Blood dev image/toolchain, functional Blood build/test commands, focused checks, CI/tooling/release notes, removed Rust coverage claim | current |
| `AGENTS.md` | Blood identity, package graph/boundaries, Blood toolchain/fences, FFI/crypto/CI/release rules, verification commands | current |
| `SECURITY.md` | Blood package names in report scope, supply-chain policy (`package.lock`, `check-graph.sh`), durable-write wording | current |
| `.github/pull_request_template.md` | Blood area/checklist entries, FFI/safety wording, removed Rust/cargo clauses | current |
| `.github/ISSUE_TEMPLATE/01_bug_report.yml` | Blood component names and `Blood 0.0.22` toolchain placeholders | current |
| `.github/ISSUE_TEMPLATE/03_feature_request.yml` | Blood daemon area label | current |
| `.github/dependabot.yml` | Removed Cargo ecosystems/labels and Rust-toolchain comment; documented `package.lock` pkg policy | current |
| `.github/workflows/ci.yml` | Revised comments/step labels to the pinned Blood dev image and live inspection; kept required job ids stable | current |
| `.github/workflows/fuzz-nightly.yml` | Revised comment/step label to Blood seeded fuzz campaign | current |
| `.github/actions/dev-image/action.yml` | Revised description/comments/step labels for the managed build caches; functional cache keys/inputs unchanged | current |
| `.devcontainer/devcontainer.json` | Removed Rust-analyzer extension/settings | current |
| `website/src/pages/index.astro` | Replaced Rust copy/version fact with Blood 0.0.22 | current |
| `docs/README.md` | Removed Rust test path from docs-links rule | current |
| `docs/guides/steamdeck.md` | Pinned Blood installer wording | current |
| `docs/guides/lifecycle-stabilization.md` | Blood process wording and `.blood/` build-cache note | current |
| `docs/architecture/compatibility-matrix.md` | Replaced cargo/Rust evidence paths with Blood packages/tests; dashboard row marked partial | current |
| `docs/architecture/performance-budget.md` | Marked baseline pre-Blood; Blood build/perf and new test evidence | current |
| `docs/architecture/preview-descriptors.md` | Clarified the retained `rust` check id runs Blood verification | current |
| `docs/architecture/qam-qa.md` | Replaced cargo admin test command with Blood test; Blood check/ci criteria | current |
| `docs/architecture/steam-ui-bridge.md` | Blood CEF supervisor wording | current |
| `docs/architecture/wire-protocol.md` | Debug frontend path no longer uses `CARGO_MANIFEST_DIR` | current |
| `deploy/update/README.md` | `apps/release` and Blood release tooling/commands | current |
| `deploy/update/RELEASE.md` | Blood installer assets, `just release` commands, Blood tooling wording, retained check ids explanation | current |
| `deploy/update/ARCHIVE-README.md.in` | Blood installer wording | current |
| `contracts/dto/README.md` | Described `tools/dto-gen` Blood generator and frozen schema keys (`rust_name`, `source`) | current |
| `frontend/src/protocol/README.md` | Blood generator command/verification and static fixtures; removed ts-rs/cargo generation path | current |
| `docs/architecture/adr/README.md` | Added ADR 0023 entry and implementation-note explanation | historical index |
| `docs/architecture/adr/0001` … `0022` (19 accepted ADRs) | Kept original bodies; added implementation-note line linking ADR 0023 | historical |
| `docs/migration/docs-audit.md` | This audit report | current |

## Historical files left untouched

- `CHANGELOG.md` — release history for past versions.
- `docs/migration/zerodeck-blood-analysis.md`, `docs/migration/blood-idioms.md`,
  `docs/migration/ci-status.md`, `docs/migration/vertical-slice.md`,
  `docs/migration/test-inventory.md`, `docs/migration/perf-review.md` — migration analysis,
  snapshots and measurements.
- `docs/architecture/adr/0023-blood-migration-in-one-pull-request.md` — the migration decision
  record itself.
- `notes/blood-review-lifecycle-1.md`, `notes/blood-review-runtime-1.md` and
  `notes/validation-found01-11.md`, `validation-found02.md`, `validation-found03-12.md`,
  `validation-found04.md`, `validation-found05-07.md`, `validation-found08-10.md`,
  `validation-found13-14-compat.md` — review/validation evidence recorded against an earlier commit.

## Intentional remaining references

- 20 markdown files still mention `rust`/`cargo`/`crates` only as historical record: the 9
  `notes/*` reports, `CHANGELOG.md`, 4 legacy ADR bodies (`0010`, `0016`, `0017`, `0020`), the ADR
  migration body `0023`, the ADR index title, and 4 `docs/migration/*` analysis/report files.
  Accepted ADRs were not rewritten; they carry the Blood implementation note instead.
- Current docs intentionally keep identifiers that are not language claims: the retained required
  CI check id `rust` (branch-protection compatibility; it runs the Blood verification), the frozen
  DTO schema keys `rust_name`/`source`, and the frozen `ts-rs` header text in the generated
  TypeScript goldens.
- `contracts/dto/*.json` and `frontend/src/protocol/generated/*.ts` are frozen contract data and
  were not edited.
- Runtime/CI plumbing (`Dockerfile`, `compose.yaml`, `justfile`, workflow `run:` commands and cache
  variable names, `.devcontainer` package commands) still wires the legacy Rust workspace on this
  branch; only contributor-facing descriptions/labels were switched in the CI files, and required
  job ids stayed stable for branch protection. `crates/`, `packages/`, `apps/` and `VERSION` were not
  touched.
