# Release tooling

This directory builds, verifies, signs and publishes a ZeroDeck release. It is maintainer
documentation; the user guide is [`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md).

| Path | Purpose |
|---|---|
| `bootstrap.sh` | Verified administrative installer used by the release installer and for manual recovery. |
| `trusted-root.json` | Pinned ed25519 channel public keys. Root-owned after installation. |
| `package-release.sh` | Builds the manual and managed archives from one runtime image. |
| `publish-release.sh` | Uploads to a draft release, re-downloads and verifies, then publishes. |
| `sign-channel.sh` | Verifies a published archive and writes the signed channel documents. |
| `update-channels.sh` | Selects and signs Stable/Testing from immutable release history. |
| `install.sh` | Release installer template; packaging injects the pinned channel keys and the launcher tag, then emits the release asset. |
| `ZeroDeck-Install.desktop.in` | Launcher template; packaging pins the release tag. |
| `ARCHIVE-README.md.in` | The README template placed at the root of every manual archive. |
| `RELEASE.md` | The full release, signing and recovery runbook. |
| `tests/` | Shell and VM tests for the release tooling and updater. |

## Quick commands

```bash
just dist v0.0.0-local                 # build both archives and SHA256SUMS into dist/
just test-release-package dist/<archive>
just check-release                     # release tooling without a VM
just test-updater-vm-selftest
just test-updater-vm <image> <key> <user> <manual> <managed>
```

The manual archive ships `ARCHIVE-README.md` as its `README.md`, the Steam Deck guide, the
documentation map, this directory's runbook and the performance method. `archive.py` and
`docs-links.sh` verify that the packaged documentation is complete and that relative links resolve
inside the extracted archive.

## Documentation ownership

- User procedures: [`docs/guides/steamdeck.md`](../../docs/guides/steamdeck.md).
- Documentation map: [`docs/README.md`](../../docs/README.md).
- Maintainer publication and recovery: [`RELEASE.md`](RELEASE.md).
- Security reports: [`SECURITY.md`](../../SECURITY.md).

Do not duplicate a user procedure here. Link to it and keep only maintainer-specific details.
