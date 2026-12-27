# 0010 — Installer trust boundary and shared install planning

## Context

The Steam Deck installer verifies a signed install manifest, downloads two archives and hands the
verified host transaction to root. The checks are split between the minimal shell entry and the
Blood installer/controller. Two implementations of the same rules drift: the shell accepted fields
the controller would reject, and installing a newer launcher over an older Stable payload exposed
different controller capabilities.

## Decision

- The release page remains the first trust anchor: the launcher downloads an immutable
  `install.sh` and its pinned SHA-256, then executes it with `bash`.
- The installer tag publishes `zerodeck-install-linux-x86_64` as its own immutable asset. The
  digest is embedded in the rendered `install.sh`, so the helper is verified before it parses the
  channel manifest. The helper cannot authenticate itself; it inherits trust from the launcher and
  the installer's pinned digest.
- `packages/lifecycle/host` owns the pure `InstallManifest`/`InstallPlan` validation and planning:
  optional sequence-floor checks, asset name/size/digest bounds, downgrade refusal and the
  disk-space plan. `apps/installer` verifies detached signatures with `trust_crypto` before passing
  the pre-verified result. The helper accepts `--min-sequence` for callers that have a floor, but
  the unprivileged installer cannot read the root-owned persisted floor and does not pass one
  today. Install replay is therefore bounded by the manifest expiry and the installed-version
  downgrade check; the signed channel/release path continues to enforce its own persisted floors
  independently. `install.sh` keeps the no-toolchain shell floor, the `/dev/stdin` privileged
  handoff and root-side re-verification for older payloads.
- The helper never downloads, extracts, elevates or mutates. The signed manifest still names both
  archives, and the Blood host transaction (`apps/installer`) still re-verifies every byte as root.
- An older release without the helper continues through the legacy shell checks; a newer release
  fails closed if its helper asset is missing or mismatched.

## Consequences

- The same validation is testable as Blood unit tests and usable by release tooling.
- The trust chain has one more pinned digest, not a new signing authority.
- A compromised release page can still replace both the installer and its checksum; immutable
  releases, pinned channel roots and root-side verification remain the defenses for that case.
- The packaged manual archive ships `zerodeck-install` and the independent `zerodeck-recover`
  binary; the host transaction re-verifies both archives as root before mutation.
