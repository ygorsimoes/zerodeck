# ZeroDeck release runbook

> **Release status:** No Blood-era ZeroDeck release has been published yet; legacy pre-Blood
> `v0.1.x` builds are historical only. The workflow and tooling below are maintained and tested for
> the first Blood-era release.

The Release workflow (`.github/workflows/release.yml` → `release-pipeline.yml`) is the only release
train. The git tag and the GitHub Release are the source of truth. Nothing is pushed to `main` or to
a branch, and there is no release pull request.

## Assets

`zerodeck-release package` builds every asset from one immutable runtime image:

| Asset | Contents |
|---|---|
| `zerodeck-<tag>-linux-x86_64.tar.gz` | one `zerodeck-<tag>-linux-x86_64/` wrapper with `bin/zerodeckd`, `bin/zerodeckctl`, `bin/zerodeck`, `bin/zerodeck-install`, `bin/zerodeck-recover`, `install.sh`, `uninstall.sh`, `ZeroDeck-Install.desktop`, `trusted-root.json`, optional `preview-root.json`, `polkit/`, `release.json`, `python/`, `frontend/`, `systemd/`, `docs/`, `LICENSE`, `README.md` |
| `zerodeck-<tag>-linux-x86_64.managed.tar.gz` | the managed generation root: `release.json`, `bin/zerodeckd`, `python/`, `frontend/` |
| `zerodeck-install-linux-x86_64` | the Blood installer verified by the minimal `install.sh` |
| `zerodeck-recover-linux-x86_64` | independent journal recovery binary |
| `install.sh`, `uninstall.sh`, `install.sh.sha256`, `ZeroDeck-Install.desktop` | one-command install/remove entry points and detached installer digest; not yet published as release assets (no Blood-era release has been published yet; legacy pre-Blood `v0.1.x` builds are historical only) |
| `candidate.json` | attested candidate identity and asset table |
| `SHA256SUMS.txt` | checksums for every asset except `candidate.json` and the manifest itself |

The managed archive digest is the generation identity. Packaging refuses a tag that disagrees with
the workspace version, a real `v*` tag without `ZERODECK_BUILD_ID`, a wrong architecture, a missing
frontend bundle, or a managed build on anything other than `linux-x86_64`.

## Cutting a release

`zerodeck-release` replaces the retired Python/Bash release scripts. The Release workflow runs it
from a reviewed `main` commit:

1. `plan` derives the stable floor from tags, the migration baseline and published releases, then
   uses the native Blood `pkg/git` changelog engine for the next version and changelog ranges.
2. `cut` clones the source, bumps every version marker, synchronizes both lockfiles, prepends the
   changelog, commits and pushes **only the tag**, creates a draft with the same tag, and dispatches
   the pipeline at that tag. Any later draft PATCH resends `tag_name`; a body-only PATCH would make
   GitHub replace the identity with an `untagged-*` placeholder. The pipeline refuses a dispatch whose
   `GITHUB_REF` is not exactly `refs/tags/<tag>`.
3. `prepare` downloads the draft `candidate.json`, verifies its build attestation, checks that the
   draft still targets the reviewed source, and decides whether a build or qualification is needed.
   A complete release asset set, including `SHA256SUMS.txt`, is required; a partial draft is
   rejected rather than published.
4. `build` packages and attests the assets once. Re-run operations never rebuild a candidate whose
   digest or attestation already exists.
5. `qualify` downloads the draft archives and runs the lifecycle suite from the protected `main`
   harness with the workflow run targeting the release tag and the caller source ref matching
   `refs/tags/<tag>`.
6. `publish` uploads by release id, re-downloads and verifies every byte, publishes only after the
   isolated immutable-release policy check, and deletes a mutable release rather than leaving
   mutable bytes public. A `--from-draft` reconciliation re-downloads every release asset before
   validating them, so leftover local files never become publication input. `candidate.json`
   records every release asset except itself; its own integrity is
   covered by the build attestation, avoiding a circular self-reference. Every authenticated
   `candidate.json` asset record (SHA-256 and size) is compared with the local bytes, and
   `SHA256SUMS.txt` must list exactly the checksummed release assets.
7. `channels` re-signs Stable, Beta and the compatibility Testing document from immutable release
   history, then the final job re-checks the requested operation's postconditions. Signing runs only
   from protected `main`; preview tags and mutable releases are never candidates. Metadata writes are
   atomic and replace symlinks rather than following them.

Useful commands:

```bash
just release -- --repo owner/repo plan --channel stable
just release -- --repo owner/repo cut --channel stable --operation release --sha <sha>
just release -- --repo owner/repo candidate --verify --channel stable \
  --operation release --tag v0.2.0 --release-id 123 --source-sha <sha> --work-dir /tmp/candidate
just release -- --repo owner/repo verify --channel stable \
  --operation release --tag v0.2.0 --release-id 123
```

## Qualification (`release-qualification/v2`)

The retired VM/QEMU/KVM gate is gone. Repository branch protection must require the CI job ids
`blood` (running the Blood verification), `infra`, `python`, `frontend` and `docker` for `main`.
The preview publisher additionally requires the `lifecycle` job (the packaged host/recovery run)
from the same CI run; that is an extra preview requirement, not a branch-protection check on
`main`.
`.github/workflows/qualify-release.yml`:

- checks out protected `main` and records its commit as `harnessSha`; the workflow run itself must
  target the release tag (`gh workflow run ... --ref <tag>`), so the attestation source ref is
  `refs/tags/<tag>`, and a caller-supplied source ref that disagrees is rejected;
- downloads the candidate by release id (never executes candidate test code);
- compares the downloaded archives and the installer/launcher/install/recover/unit digests with
  the signed `candidate.json`;
- runs `just test-lifecycle` and `just test-qualification` in the pinned Docker dev image;
- writes and attests a predicate bound to the tag, source SHA/ref, release id, run/attempt,
  `harnessSha`, platform, profile, scenario list, and the manual, managed, installer, host, units,
  launcher, install-script and recovery digests.

`just test-qualification` refuses to run unless the host is Linux/x86_64 (or
`ZERODECK_LIFECYCLE_ALLOW_NON_X86_64=1` is set for a non-qualifying local run) and both expected
archive digests are supplied. The packaged scenarios emit their own result files; the recipe fails
when a required scenario did not run and writes `dist/lifecycle-result.json` from the observed set.
The packaged test starts the real packaged daemon, fetches `/auth/token`, and checks `/readyz` with
the full identity, including the systemd invocation. A daemon that cannot start, load Python or
answer readiness fails qualification. Upgrade/rollback use packaged bytes on both sides, and the
recovery scenario interrupts a real host transaction and finishes it with `zerodeck-recover`.

Published releases built before schema 2 are accepted only through an explicit
`tag + sourceSha + manualSha256 + managedSha256 + profile` entry in
`deploy/update/qualification-allowlist.json`. There is no implicit fallback. The `v0.1.8`
entry is the historical bridge for the last pre-Blood release published before schema 2: it is
backed by the verified `stable-vm/v1` attestation (`archiveSha256`, `sourceCommit` and profile
`full`) and by the exact manual/managed digests. It is not evidence of a
`release-qualification/v2` run and does not mean a Blood-era release has been published.

## Channels

`zerodeck-release update-channels` signs from immutable `v<SemVer>` release history; it never follows
the mutable channels branch to choose a target, and it ignores preview tags and mutable releases.
Before renewing anything it verifies the existing detached signatures with `trusted-root.json`,
checks the document identity against the immutable release and uses only an authenticated
`sequence`. A tampered or mismatched document fails closed instead of being re-signed. The workflow
runs only from protected `main`; the private key is written to `RUNNER_TEMP` and mounted read-only
into the pinned Blood container, and it never enters the workspace.

- **Stable** selects the newest published immutable non-prerelease with `full` qualification.
- **Beta** walks published immutable prereleases in descending version order with `pr`
  qualification, so an older qualified beta is still selected when the newest candidate lacks
  evidence. If none qualifies, the workflow leaves `beta.json` absent.
- **Testing** remains a compatibility document for older controllers and selects the newest
  published immutable release of any kind.

The workflow refuses to sign unless the private key's public half is present in
`trusted-root.json`. The final channel check (`zerodeck-release verify-channel`) authenticates both
the channel document and its install manifest, and requires their sequence, expiry, version, build
identity, managed digest/size and target to agree. It is run before publishing and again against the
published `channels` branch after the push; the release-pipeline `verify` job performs the same
authenticated check. Qualification verification passes the expected source digest to the attestation
verifier and compares the predicate's source SHA/ref, release id, manual/installer/launcher/install/
host/recovery digests against the release assets, so valid evidence for another release is rejected.
Metadata paths and their signatures must be regular files; symbolic links in the untrusted checkout
are rejected. Release discovery follows GitHub pagination, so a growing preview history cannot push
Stable or Beta out of the first page.

Each document carries a never-decreasing `sequence` and an expiry. A document whose selected release
and expiry are still current is left untouched, so an unchanged daily run does not create a commit.
The client persists the highest
sequence and trusted time in the root-owned `state/trust.json`; rollback and install recovery never
restore that file. Beta never silently returns Stable: leaving Beta requires an explicit
`zerodeck switch stable`. `zerodeck switch vX.Y.Z` verifies
`channels/releases/<tag>/install-release.json`, installs that exact release through the host
transaction and pins it; a later channel upgrade does not move it.

## Installer and host transaction

Users install and remove with the `install.sh` and `uninstall.sh` release assets. No Blood-era
ZeroDeck release has been published yet; legacy pre-Blood `v0.1.x` builds are historical only.
Pre-release users build from `main` with `./scripts/dev` (see the
[Steam Deck guide](../../docs/guides/steamdeck.md) and the
[Contributor quickstart](../../docs/guides/quickstart.md)).

`uninstall.sh` delegates to the installed `zerodeck uninstall` command and keeps the same interactive
confirmation and data-preservation rules as the CLI.

`install.sh` is a minimal entry point. It verifies the pinned Blood installer digest, then runs
`zerodeck-install`. Channel installs use `--channel stable|beta|testing` (`--beta` is an alias);
`--version vX.Y.Z` follows the signed `channels/releases/<tag>/install-release.json` descriptor; and
`--pr N [--full]` installs the official baseline and then runs the approved preview switch with the
requested scope. There is no manual two-step requirement. The helper reports progress stages and
maps failures to a stage, stable error code, detail and next action. Its bounded desktop reports use
a private `0600` directory and record the mapped stage, target identity, warnings and recovery state
when reported.

1. `zerodeck-install install` requests elevation once through `sudo`, then re-executes the helper as
   root from a root-owned temporary directory after copying and hashing both the helper and the
   keyring;
2. the elevated helper verifies the signed channel descriptor and detached signature, enforces the
   root-owned sequence floor and trusted clock, and checks the installed generation and integrity;
3. it plans the download and free-space requirement without changing anything, then downloads the
   exact archives with bounded size and SHA-256 verification;
4. `install_host_checked` copies the verified archives into a root-only work directory, preflights
   actual peak storage for the update and temporary filesystems, extracts and validates both archive
   layouts and the shared build identity, and records the authenticated generation integrity
   inventory;
5. the host transaction journals every controller/unit/config/current path, switches `current`
   before stopping the old unit, starts the new unit, verifies its full authenticated readiness
   identity, and only then commits `UpdateState.host`. A failure stops/disables what the transaction
   started and restores every journaled path. A marker or committed-cleanup failure is reported as a
   warning but does not turn the committed transaction into an error. `update.env` keeps custom
   installed endpoints unless an explicit environment override is supplied, and a lower `data_schema`
   copies plugin data under `<root>/backups/` before activation.

No Bash recovery shim exists. `zerodeck-recover` is a standalone binary that reads only the recovery
journal and commit marker, restores controller/units/recover/state backups unless the transaction
committed, and never touches `state/trust.json`.

The public command is installed at `/home/.zerodeck/bin/zerodeck`; the installer does not create a
`~/.local/bin` link or edit shell profiles, so add `/home/.zerodeck/bin` to `PATH` if you want the
short command. `zerodeck update` is advisory and does not write catalog/trust/update state (it is
authorized because it reads root-owned state); `zerodeck upgrade` is the one-shot
check+download+activate; `zerodeck repair` explicitly delegates to the pinned installer with the
installed endpoints and the exact installed release. `zerodeckctl` keeps the administrative
update/upgrade semantics.

Full previews use the same journaled host transaction and retain the anchor controller/units/update
endpoints. `switch pr N --full` is the explicit opt-in; `switch back` and `preview leave --offline`
restore the anchor host, generation and selection under one lock, with a daemon reload and readiness
check. The host installs `/etc/zerodeck/preview-root.json` from the manual archive when it is present;
release packaging writes it from `ZERODECK_PREVIEW_PUBLIC_KEY` or `deploy/update/preview-root.json`
when configured. Development runs can set `ZERODECK_PREVIEW_ROOT` to a local keyring.

## Recovery and rollback

- An in-flight transaction has one journal under `state/`. `prepared`/`journaled`/`switched` phases
  are recoverable; `committing` writes the transaction id to `state/last-committed`.
- `zerodeckctl recover`, `zerodeckctl recover-boot` and `zerodeck-recover --root <root>` reconcile an
  interrupted transaction. Recovery restores the previous generation and leaves the managed service
  stopped when no good generation exists.
- `zerodeck rollback` restores the retained generation and its recorded selection. A rollback never
  consults the catalog and never rewinds trust state.

## Previews

Previews are published manually and only from an approved same-repository PR:

```bash
just preview 123          # managed
just preview 123 --full   # full host transaction
```

`.github/workflows/preview.yml` is the only publisher. It runs only from protected `main`, checks out
`main`, never checks out or executes PR code, and validates:

- the PR belongs to this repository (forks are rejected) and targets `main`;
- the PR is approved (review decision `APPROVED` or the `preview-approved` label);
- the exact successful `ci.yml` pull-request run/attempt: the run's `head_sha` is the current PR head,
  and `tested_sha` is derived from the artifact's `ci-<run>-<sha>` build id, never by comparing the
  PR head with the synthetic `refs/pull/<n>/merge` ref;
- the artifact was created after the current attempt started, belongs to this run, and still has at
  least 14 days of retention.

It downloads only that artifact, builds a schema 1 descriptor for Managed (`digest` and `size` only)
or a schema 2 descriptor for Full (`managed`, `manual`, `installer`, `recover` and the deterministic
`units` digest), and signs it with the dedicated preview key in the `release-preview` environment.
The key is written to `RUNNER_TEMP` and mounted read-only into the pinned Blood container; it never
enters the workspace or `dist/`. The workflow derives the key's public half and requires it to equal
`PREVIEW_PUBLIC_KEY`, and requires the `lifecycle` CI job as well as the core jobs. A tested merge
commit must have the approved head as one parent, and the other parent becomes the descriptor's
`base_sha`. A reused descriptor must match the requested PR, head, tested merge, base, run id, run
attempt, artifact id, version, build id and scope, and the uploaded archives must match the signed
descriptor digests. It creates one immutable prerelease tagged
`preview-pr-<pr>-run-<id>-attempt-<attempt>`, uploads the exact assets, and updates the signed index
`previews.json`/`previews.json.sig` on the `channels` branch **last**. If the index update fails, the
release exists but is not selectable. Re-running the same build is idempotent: it reuses the
existing signed descriptor, matching assets and the same index entry; a digest mismatch fails rather
than overwriting an immutable release. A failed index fetch is distinguished from an absent index:
only an explicit HTTP 404 starts a new index, so an operational failure cannot erase the signed
history or revocations.

The client (`zerodeck switch pr <n>`) verifies the index with the preview keyring and the monotonic
`TrustState.preview_sequence`, selects the newest non-revoked entry, downloads and verifies the
descriptor, signature, managed archive and (for Full) manual/installer/recover assets. Managed uses
the existing managed preview path. Full runs the native host transaction, records `anchor`,
`anchor_host` and the retained anchor-host backup, and installs the controller/units/recover from the
preview manual archive. Full preview is not a sandbox.

`zerodeck switch back` leaves an active preview and restores the anchor generation, selection and
(for Full) host files offline from the retained backup. Replacing a preview preserves the original
anchor. With no active preview, `switch back` falls back to the ordinary rollback.

## Verification

Run from the repository root:

```bash
just check
just test-lifecycle
just test-recovery
just test-qualification   # requires linux/x86_64 and expected digests
just ci
```

`just check-release` runs the release entrypoint script checks and the `apps/release` suite
(archive identity, qualification, channel signing, install manifest, preview publishing, native
changelog rendering and release tooling). `just check-release-scripts` runs only the installation
entrypoint and archive self-test checks, while `just check-release-versions` verifies declared version markers
with `zerodeck-release versions check`. `just docs-links` checks the repository documentation links,
`just check-policy` enforces the package graph, license and version-marker policy through the Blood
`zerodeck-policy` and `zerodeck-release` tools, and `just check` aggregates the Blood, Python,
frontend, website and release checks. `just ci` adds the Python matrix, infra lint,
runtime smoke and root-only tests.
