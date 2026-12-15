# Release tooling

This directory contains templates and pinned inputs for the Rust release train in
`crates/zerodeck-release`. The user guide is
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
| `tests/` | Fixture and archive tests for the Rust release tooling. |

## Quick commands

```bash
just dist v0.1.7                 # build both archives, installer assets and SHA256SUMS
just test-release-package dist/<archive>
just check-release                     # Rust release tests, version markers and documentation links
just test-lifecycle                    # packaged fixture with the real daemon and controller
just test-recovery                     # recovery journal and independent binary
just test-qualification                # exact archives; linux/x86_64 only
```

`just dist`, channel signing, publishing, candidate verification, version bumps and qualification
predicates all run through `cargo run -p zerodeck-release -- …`. There are no Python or Bash release
scripts left to maintain.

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
