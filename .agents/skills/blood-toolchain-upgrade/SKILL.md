---
name: blood-toolchain-upgrade
description: Use when changing the pinned Blood toolchain (tools/blood/toolchain.env, workspace.blood toolchain, or the blood-upgrade recipe) or upgrading Blood packages that require blood pkg update or blood rewrite.
---

# Blood toolchain upgrade

**Trigger:** a task changes the pinned Blood compiler/toolchain in `tools/blood/toolchain.env` or
`workspace.blood`, runs `just blood-upgrade`, or upgrades Blood packages requiring
`blood pkg update`/`blood rewrite`.

**Canonical procedure:** follow [`tools/blood/README.md`](../../../tools/blood/README.md#re-pinning-the-toolchain)
step by step. This skill is a checklist and pitfall summary, not a second procedure.

## Steps

1. Read the canonical procedure and `tools/blood/toolchain.env`; work on a clean branch. Never
   hand-edit copied pin literals in `Dockerfile`, `tools/blood/Dockerfile`, `justfile`,
   `scripts/dev.sh` or `.github/actions/blood-image`.
2. Show the current pin with `just blood-pin`, then bump with `just blood-upgrade <version>`
   (offline: `just release pin upgrade <version> --sums-file SHA256SUMS.txt`). Review the rewrite
   report and leftover list; update `workspace.blood` grants (`source: .Blood`/`.Git`/`.Path`) as
   required by the new grammar.
3. Rebuild both images (`just setup` or both `docker build` commands) and verify `blood --version`
   matches `just blood-pin`. The image rebuild is mandatory because the images bake the compiler.
4. In the new image run `blood pkg update`, then `blood pkg fetch` (verify `BLOOD_OFFLINE=1
   blood pkg fetch`), and review the `package.lock` diff, including promoted direct dep pins.
5. Run `blood rewrite --to <version> --from <old> --apply --allow-dirty` only after a dry run.
   Rewrite notes are advisory — the 0.0.29 rehearsal had 195/200 false positives — so validate
   against `blood check` errors instead of applying every note site.
6. Update `package-licenses.json` with `just release pin sync-licenses --force-hashes` (without
   `--force-hashes` it fails closed on changed `blake3:` hashes). Inspect every changed entry,
   its pinned origin and the `license_source` sentence.
7. Apply release-mandated capability/policy changes (for example an explicit `tls.Tls` capability
   grant) only as the release requires; never weaken `allow_ffi`, the ban list or the license
   allowlist. Update `apps/policy` only for the narrow documented exception.
8. Run the gates in order: `just check-policy`, `just lint-infra`, `just check-blood`,
   `just docs-links`. Regenerate the badge with `zerodeck-release website badge` and update any
   CI/smoke fixtures that hard-code the old version.
9. Manually review documentation the prose allowlist cannot rewrite: measured numbers in
   `docs/architecture/performance-budget.md`, binary-size references, image sizes and any
   remaining prose allowlist leftovers. Verify the `ldd`/`GLIBC_`/`OPENSSL_` symbol floor and DTO
   parity if package APIs changed.

## Pitfalls

- Skipping the image rebuild leaves `just` recipes running the old compiler in the pinned image.
- `package.lock` and `package-licenses.json` drift if `blood pkg update` and
  `sync-licenses --force-hashes` are not both reviewed.
- Applying rewrite notes blindly creates false-positive edits; `blood check` and focused tests
  decide whether a rewrite is correct.
- `docs/architecture/performance-budget.md` measured-version prose is intentionally excluded from
  the automatic rewrite and must be refreshed by hand.
- Report leftover failures or required policy changes instead of weakening a gate.
