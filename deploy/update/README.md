# Release tooling

> **Release status:** No Blood-era ZeroDeck release has been published yet; legacy pre-Blood
> `v0.1.x` builds are historical only. The Blood release tooling below is maintained and tested for
> the first Blood-era release.

This directory contains templates and pinned inputs for the Blood release train in
`apps/release`. The user guide is
[`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md); the maintainer runbook is
[`RELEASE.md`](RELEASE.md); the complete documentation map is
[`docs/README.md`](../../docs/README.md).

| Path | Purpose |
|---|---|
| `trusted-root.json` | Pinned ed25519 channel public keys. Root-owned after installation. |
| `qualification-allowlist.json` | Explicit tag/source/digest allowlist for immutable historical releases built before `release-qualification/v2`; `v0.1.8` is the reviewed historical pre-Blood entry. |
| `release-migration.json` | Version/changelog baseline used while `main` declares a version no tag has reserved. |
| `install.sh` | Minimal release installer template; packaging injects the pinned keys, helper digest and launcher tag. |
| `uninstall.sh` | Minimal removal entry point; delegates to the installed `zerodeck uninstall` command. |
| `ZeroDeck-Install.desktop.in` | Launcher template; packaging pins the release tag. |
| `ARCHIVE-README.md.in` | README template placed at the root of every manual archive. |
| `ARCHIVE-DOCS-README.md.in` | Documentation index placed at `docs/README.md` inside every manual archive. |
| `release-notes/body.md.tera` | Release-note body template rendered by `git-cliff`. |
| `RELEASE.md` | The full release, signing, qualification and recovery runbook. |
| `tests/` | Fixture and archive tests for the Blood release tooling. |

## Quick commands

```bash
just dist v0.1.0                 # package both release archives into dist/
just test-release-package dist/<archive>
just check-release               # release entrypoint scripts, git-cliff baseline and apps/release tests
just check-release-scripts       # release entrypoint, local-install, git-cliff and archive self-tests
just check-release-versions      # declared version markers (zerodeck-release versions check)
just docs-links                  # relative links, local anchors and required documentation
just check-policy                # package graph, lock license policy, version markers and badge
just test-lifecycle              # native suites: apps/installer, apps/recover, 13/14 packages/lifecycle/* (omits state)
just test-recovery               # recovery journal and independent binary
just test-qualification          # packaged qualification harness on exact archives
```

`just release -- …` dispatches the Blood `apps/release` subcommands (`versions`, `archive`,
`assets`, `body`, `package`, `manifest`, `plan`, `cut`, `candidate`, `tag`, `publish`, `attest`,
`verify`, `verify-descriptor`, `verify-channel`, `sign-channel`, `update-channels`, `provenance`,
`qualify`, `verify-predicate`, `preview-prepare`, `preview-publish`, `preview-revoke`,
`sign-preview-index`, `verify-preview-index`, `promote-image-aliases`, `docs-links`, `doctor`).
Version checks use `zerodeck-release versions check` (or `just check-release-versions`) instead of
the removed shell helpers.
The release, qualification, channel, preview and online `install.sh` workflows are implemented and
tested; `install.sh` verifies the pinned helper, signed metadata and bounded archive downloads
before delegating to the authenticated host transaction.

`update-channels` uses `trusted-root.json` to authenticate the previous channel and descriptor
signatures before renewal. It considers only immutable `v<SemVer>` releases; preview tags and mutable
releases are ignored, and signing runs only from protected `main`. Metadata writes are atomic and
replace symlinks rather than following them. The private key is delivered to the pinned Blood
container as a read-only mount and never enters the workspace.

## Documentation ownership

- Project overview: [`README.md`](../../README.md).
- User procedures: [`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md).
- Documentation map: [`docs/README.md`](../../docs/README.md).
- Maintainer publication and recovery: [`RELEASE.md`](RELEASE.md).
- Security reports: [`SECURITY.md`](../../SECURITY.md).

Do not duplicate a user procedure here. Link to the canonical page and keep only maintainer-specific
details.
