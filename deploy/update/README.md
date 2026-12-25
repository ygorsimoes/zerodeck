# Release tooling

This directory contains templates and pinned inputs for the Blood release train in
`apps/release`. The user guide is
[`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md); the maintainer runbook is
[`RELEASE.md`](RELEASE.md); the complete documentation map is
[`docs/README.md`](../../docs/README.md).

| Path | Purpose |
|---|---|
| `trusted-root.json` | Pinned ed25519 channel public keys. Root-owned after installation. |
| `qualification-allowlist.json` | Explicit tag/source/digest allowlist for immutable historical releases built before `release-qualification/v2`; `v0.1.8` is the current reviewed entry. |
| `release-migration.json` | Version/changelog baseline used while `main` declares a version no tag has reserved. |
| `install.sh` | Minimal release installer template; packaging injects the pinned keys, helper digest and launcher tag. |
| `uninstall.sh` | Minimal removal entry point; delegates to the installed `zerodeck uninstall` command. |
| `ZeroDeck-Install.desktop.in` | Launcher template; packaging pins the release tag. |
| `ARCHIVE-README.md.in` | README template placed at the root of every manual archive. |
| `RELEASE.md` | The full release, signing, qualification and recovery runbook. |
| `tests/` | Fixture and archive tests for the Blood release tooling. |

## Quick commands

```bash
just dist v0.1.7                 # gated TODO(#17): archive packaging awaits apps/release package
just test-release-package dist/<archive>
just check-release                     # Blood release tests, version markers and documentation links
just test-lifecycle                    # packaged fixture with the real daemon and controller
just test-recovery                     # recovery journal and independent binary
just test-qualification                # gated TODO(#17): packaged qualification harness
```

`just release -- …` already dispatches the Blood `apps/release` subcommands that exist
(`versions`, `archive`, `assets`, `manifest`, `candidate`, `tag`, `publish`, `attest`, `verify`,
`doctor`). Release/qualification/preview/channel jobs that depend on the not-yet-ported `package`,
`body`, `cut`, `verify-channel`, `provenance`, `qualify`, `update-channels`, `preview-prepare`,
`preview-publish` and `promote-image-aliases` subcommands are gated with `if: ${{ false }}` and
`TODO(#17)` comments in the workflows.

`update-channels` uses `trusted-root.json` to authenticate the previous channel and descriptor
signatures before renewal. It considers only immutable `v<SemVer>` releases; preview tags and mutable
releases are ignored, and signing runs only from protected `main`. Metadata writes are atomic and
replace symlinks rather than following them. The private key is delivered to the pinned dev container
as a read-only mount and never enters the workspace.

## Documentation ownership

- Project overview: [`README.md`](../../README.md).
- User procedures: [`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md).
- Documentation map: [`docs/README.md`](../../docs/README.md).
- Maintainer publication and recovery: [`RELEASE.md`](RELEASE.md).
- Security reports: [`SECURITY.md`](../../SECURITY.md).

Do not duplicate a user procedure here. Link to the canonical page and keep only maintainer-specific
details.
