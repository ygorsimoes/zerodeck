# ZeroDeck release runbook

The Release workflow (`.github/workflows/release.yml` → `release-pipeline.yml`) is the only release
train. The git tag and the GitHub Release are the source of truth. Nothing is pushed to `main` or to
a branch, and there is no release pull request.

## Assets

`zerodeck-release package` builds every asset from one immutable runtime image:

| Asset | Contents |
|---|---|
| `zerodeck-<tag>-linux-x86_64.tar.gz` | one `zerodeck-<tag>-linux-x86_64/` wrapper with `bin/zerodeckd`, `bin/zerodeckctl`, `bin/zerodeck-install`, `bin/zerodeck-recover`, `install.sh`, `ZeroDeck-Install.desktop`, `release.json`, `python/`, `frontend/`, `systemd/`, `docs/`, `LICENSE`, `README.md` |
| `zerodeck-<tag>-linux-x86_64.managed.tar.gz` | the managed generation root: `release.json`, `bin/zerodeckd`, `python/`, `frontend/` |
| `zerodeck-install-linux-x86_64` | the Rust installer verified by the minimal `install.sh` |
| `zerodeck-recover-linux-x86_64` | independent journal recovery binary |
| `install.sh`, `install.sh.sha256`, `ZeroDeck-Install.desktop` | user entry point and detached installer digest |
| `candidate.json` | attested candidate identity and asset table |
| `SHA256SUMS.txt` | checksums for every asset except `candidate.json` and the manifest itself |

The managed archive digest is the generation identity. Packaging refuses a tag that disagrees with
the workspace version, a real `v*` tag without `ZERODECK_BUILD_ID`, a wrong architecture, a missing
frontend bundle, or a managed build on anything other than `linux-x86_64`.

## Cutting a release

`zerodeck-release` replaces the retired Python/Bash release scripts. The Release workflow runs it
from a reviewed `main` commit:

1. `plan` derives the stable floor from tags, the migration baseline and published releases, then
   uses `git-cliff` for the next version and changelog ranges.
2. `cut` clones the source, bumps every version marker, synchronizes both lockfiles, prepends the
   changelog, commits and pushes **only the tag**, creates a draft with the same tag, and dispatches
   the pipeline at that tag. Any later draft PATCH resends `tag_name`; a body-only PATCH would make
   GitHub replace the identity with an `untagged-*` placeholder.
3. `prepare` downloads the draft `candidate.json`, verifies its build attestation, checks that the
   draft still targets the reviewed source, and decides whether a build or qualification is needed.
4. `build` packages and attests the assets once. Re-run operations never rebuild a candidate whose
   digest or attestation already exists.
5. `qualify` downloads the draft archives and runs the lifecycle suite from protected `main`.
6. `publish` uploads by release id, re-downloads and verifies every byte, publishes only after the
   isolated immutable-release policy check, and deletes a mutable release rather than leaving
   mutable bytes public.
7. `channels` re-signs Stable, Beta and the compatibility Testing document from immutable release
   history, then the final job re-checks the requested operation's postconditions.

Useful commands:

```bash
cargo run -p zerodeck-release -- --repo owner/repo plan --channel stable
cargo run -p zerodeck-release -- --repo owner/repo cut --channel stable --operation release --sha <sha>
cargo run -p zerodeck-release -- --repo owner/repo candidate --verify --channel stable \
  --operation release --tag v0.2.0 --release-id 123 --source-sha <sha> --work-dir /tmp/candidate
cargo run -p zerodeck-release -- --repo owner/repo verify --channel stable \
  --operation release --tag v0.2.0 --release-id 123
```

## Qualification (`release-qualification/v2`)

The retired VM/QEMU/KVM gate is gone. `.github/workflows/qualify-release.yml`:

- checks out protected `main` and records its commit as `harnessSha`;
- downloads the candidate by release id (never executes candidate test code);
- compares the downloaded archives with the digests in the signed `candidate.json`;
- runs `just test-lifecycle` and `just test-qualification` in the pinned Docker dev image;
- writes and attests a predicate bound to the tag, source SHA/ref, release id, run/attempt,
  `harnessSha`, platform, profile, scenario list, and the manual, managed, installer, host, units,
  launcher, install-script and recovery digests.

`just test-qualification` refuses to run unless the host is Linux/x86_64 and both expected archive
digests are supplied. The packaged test starts the real packaged daemon, fetches `/auth/token`, and
checks `/readyz` with the full identity. A daemon that cannot start, load Python or answer readiness
fails qualification.

Published releases built before schema 2 are accepted only through an explicit
`tag + sourceSha + manualSha256 + managedSha256 + profile` entry in
`deploy/update/qualification-allowlist.json`. There is no implicit fallback.

## Channels

`zerodeck-release update-channels` signs from immutable release history; it never follows the mutable
channels branch to choose a target.

- **Stable** selects the newest published immutable non-prerelease with `full` qualification.
- **Beta** selects the newest published immutable prerelease with `pr` qualification.
- **Testing** remains a compatibility document for older controllers and selects the newest
  published immutable release of any kind.

Each document carries a never-decreasing `sequence` and an expiry. The client persists the highest
sequence and trusted time in the root-owned `state/trust.json`; rollback and install recovery never
restore that file. Beta never silently returns Stable: leaving Beta requires an explicit
`zerodeck switch stable`. `zerodeck switch vX.Y.Z` pins the exact installed identity, and a later
channel upgrade does not move it.

## Installer and host transaction

`install.sh` is a minimal entry point. It verifies the pinned Rust installer digest, then
`zerodeck-install`:

1. verifies the signed `<channel>-install.json` and its detached signature;
2. plans the download and free-space requirement without changing anything;
3. downloads the exact archives with bounded size and SHA-256 verification;
4. extracts the manual archive with path and entry-type checks;
5. elevates only for `zerodeck-install host`, which backs up the controller, units, state and
   current reference, installs the managed generation, starts/enables the units, waits for the real
   authenticated readiness identity, and records `UpdateState.host`.

No Bash recovery shim exists. `zerodeck-recover` is a standalone binary that reads only the recovery
journal and commit marker, restores controller/units/recover/state backups unless the transaction
committed, and never touches `state/trust.json`.

## Recovery and rollback

- An in-flight transaction has one journal under `state/`. `prepared`/`journaled`/`switched` phases
  are recoverable; `committing` writes the transaction id to `state/last-committed`.
- `zerodeckctl recover`, `zerodeckctl recover-boot` and `zerodeck-recover --root <root>` reconcile an
  interrupted transaction. Recovery restores the previous generation and leaves the managed service
  stopped when no good generation exists.
- `zerodeck rollback` restores the retained generation and its recorded selection. A rollback never
  consults the catalog and never rewinds trust state.

## Previews

The signed-index model lives in `crates/zerodeck-release` (`PreviewIndex`, `sign-preview-index` and
`verify-preview-index`): monotonic sequence, expiry and explicit revocations. The client-side
descriptor/session path already enforces managed versus full scope. The automated `just preview N`
publisher that creates the immutable release and uploads the descriptor/index is **not complete** in
this branch; see `IMPLEMENTATION-NOTES.md`. Until it lands, do not announce preview publication as
available. Managed previews replace only the daemon, frontend and Python host; Full previews replace
the controller, units and host transaction and are not a sandbox. `zerodeck switch back` restores
the official Stable anchor.

A branch can be installed on a physical Deck before merge through the dev key/root and the Full
preview/host transaction. Official protections stay enabled; there is no unsigned root script.

## Verification

Run from the repository root:

```bash
just check
just test-lifecycle
just test-recovery
just test-qualification   # requires linux/x86_64 and expected digests
just ci
```

`just check-release` covers the Rust release tooling, archive identity, version markers, channel
signing, install manifest and documentation links. `just ci` adds the Python matrix, infra lint,
lifecycle/recovery, runtime smoke and root-only tests.
