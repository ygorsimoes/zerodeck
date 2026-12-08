# ZeroDeck loader release, publication and channel runbook

This runbook is the operational contract for maintainers. It covers the release train, the
immutable GitHub publication, the automatically signed update channels, administrative bootstrap
and conversion. Users should read the
[Steam Deck guide](https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/steamdeck.md)
instead; it is the canonical page for install, update, diagnostics and uninstall on a device.

The release source of truth is the **git tag plus the GitHub Release**. There is no release pull
request and nothing is pushed to `main`. Varying `main` is a development branch: do not hand-bump
version markers, and do not expect its `CHANGELOG.md` to track the latest released tag.

## Assets and identities

Every release publishes the two archives, the verified installer and its checksum:

| Asset | Layout | Purpose |
|---|---|---|
| `zerodeck-<tag>-linux-x86_64.tar.gz` | one `zerodeck-<tag>-linux-x86_64/` wrapper with `bin/zerodeckd`, `bin/zerodeckctl`, `bootstrap.sh`, `install.sh`, `ZeroDeck-Install.desktop`, `release.json`, `python/`, `frontend/`, `systemd/`, `docs/`, `LICENSE`, `README.md` | manual/diagnostic install and bootstrap controller payload |
| `zerodeck-<tag>-linux-x86_64.managed.tar.gz` | archive root exactly `release.json`, `bin/zerodeckd`, `python/`, `frontend/` | generation payload followed by `zerodeckctl update` |
| `install.sh` | the release installer with the pinned channel public key(s) embedded | download-and-verify entry point used by `ZeroDeck-Install.desktop` |
| `install.sh.sha256` | `install.sh` digest | the launcher verifies the downloaded script before running it |
| `ZeroDeck-Install.desktop` | a Plasma desktop launcher for `install.sh` | the double-click path for Steam Deck Desktop Mode |
| `candidate.json` | the attested candidate manifest | ties the tag, version, source, build, image digest, profile and every asset together |

`release.json` is schema `1` and contains the workspace SemVer version and the non-empty
`ZERODECK_BUILD_ID`, which release automation sets to `<tag>-<commit-sha>`. The daemon refuses to
serve a generation whose manifest build ID or version differs from its compiled values. The
managed archive's SHA-256 is the generation identity; the signed channel document names that digest
and the archive's length and release path (`<tag>/<asset name>`).

`candidate.json` is schema `1` and contains the tag, version, channel, release id, source/release
SHA, build ID, OCI image digest, the **required** qualification profile and an asset table with
size and SHA-256. It is attested with build provenance and is deliberately **not** part of
`SHA256SUMS.txt` (the manifest hashes `SHA256SUMS.txt`, so including the manifest in that file
would be circular). The VM attestation proves the profile that actually ran.

`just test-release-package <archive>` validates the exact archive bytes: safe tar members, no
symlinks, required files, no wrapper in the managed archive, release identity, executable modes,
checksum coverage, and the negative/missing-component and publication-retry scenarios. It is the
same test release automation runs before upload.

## The three operations

`Actions → Release` has one operation and one channel:

| Operation | What it does |
|---|---|
| `prepare` | cuts or resumes a candidate, builds when needed, attests, qualifies and leaves the draft unpublished |
| `release` | same as prepare, then publishes the qualified bytes |
| `publish` | publishes an already prepared candidate without rebuilding; a published release is only reconciled |

The channel is `stable` or `beta`. The only normal input is the operation and channel:

```bash
gh workflow run release.yml --ref main -f operation=release -f channel=stable
gh workflow run release.yml --ref main -f operation=prepare -f channel=beta
gh workflow run release.yml --ref main -f operation=publish -f channel=stable
```

`version` and `sha` exist only for unusual cases. A version must match the version the planner
derives; a SHA must be on `main`. Neither is needed for a normal cut.

The cut workflow creates the release commit, tag and draft, dispatches
`release-pipeline.yml` at the exact tag, records the run URL in the job summary and ends. The
pipeline run is the definitive success reference; it does not share a runner with the cut.

## Versioning and baselines

`deploy/update/release.py plan` separates these concepts:

| Field | Meaning |
|---|---|
| `version_floor` | highest reserved or published version, including beta bases |
| `version_base_sha` | commit whose history determines the bump |
| `previous_stable_tag` / `previous_stable_source_sha` | last Stable actually distributed |
| `notes_base_sha` | last release distributed on the target channel (stable or testing) |
| `changelog_base_ref` | ref whose `CHANGELOG.md` is the history base, including reserved versions |

The bump therefore uses the stale-but-reserved development line, while the release notes use the
last bytes users actually received. At migration time, v0.1.4 was the last published
Stable, `main` declared 0.1.7, and v0.1.5–v0.1.7 were never released: the first Stable of the new
train was 0.1.8, with notes since v0.1.4. The one-time baseline is recorded in
`deploy/update/release-migration.json` (`0.1.7` at the validated release commit); it is not a
remote tag and is ignored once the release floor advances.

Version policy is the one the project already used: before 1.0 a feature bumps patch and a breaking
change bumps minor; after 1.0 standard SemVer applies. `fix`, `perf` and `revert` bump patch;
`docs`, `chore`, `style`, `test`, `build`, `ci` and `refactor` do not manufacture a release.
`git-cliff` proves the bump from a temporary local baseline reference inside an isolated clone;
that reference is never pushed.

Beta numbering counts every tag for the base, including an abandoned reservation. A published tag
is never re-pointed or reused. Keeping an abandoned tag as a reservation is intentional: the next
candidate skips that number.

## Candidate lifecycle

There is exactly **one active draft candidate globally**. A new cut is blocked while a draft for
another source or channel exists; the plan reports the draft tag and tells you to publish or
abandon it. A published release whose channel promotion is still pending also blocks a new cut
until `publish` reconciles the channels.

The pipeline validates the candidate before touching it:

| Candidate state | Action |
|---|---|
| no build yet (no manifest, no assets) | build |
| partial upload without a manifest | fail closed; abandon the draft |
| valid manifest and assets | reuse |
| valid manifest but no VM evidence | qualify |
| valid VM evidence | reuse |
| digest or provenance mismatch | fail; never rebuild silently |
| published release | reconcile channels/aliases only |

A candidate is never rebuilt on an integrity error. The failure is the signal that something is
wrong; delete the unpublished draft and keep its tag as a reservation, or investigate before
starting a new version.

## Pipeline order

1. **Cut.** `release.yml` plans the version, writes the release commit (version markers and, for
   Stable, the changelog), creates a lightweight tag, waits until the tag is visible through the
   API, creates the draft targeting the release commit with the composed release notes, and
   dispatches the pipeline at the tag. The tag is the only remote ref: nothing is pushed to `main`
   or to a branch.
2. **Validate.** `release-pipeline.yml` checks the tag, draft/published state, exact source SHA,
   channel, `candidate.json` and the VM evidence. It decides build/qualify/reuse/reconcile.
3. **Build.** Only when needed. The runtime image is pushed once by digest; both archives are
   packaged and validated; `candidate.json` and the final body (with the asset table) are generated;
   the asset set is uploaded, downloaded and verified by release ID. Buildx/cargo-chef caches are
   shared with the other channel. Updating the draft body must resend `tag_name`: GitHub replaces a
   draft's tag with an `untagged-*` placeholder on any PATCH that omits it, and publishing that
   draft would create an immutable release under the wrong tag. `publish-release.sh` resends the
   tag and asserts it again after the body update.
4. **Qualify.** Beta runs the merge-gating `pr` VM profile; Stable runs the full uninstall/reboot
   and published-installer profile. Qualification is bound to the exact managed archive digest.
5. **Publish.** The policy step reads `GET /repos/{owner}/{repo}/immutable-releases` with
   `PAT_ADM_READ` (Administration: read only) and sets `IMMUTABLE_RELEASES_CONFIRMED=1`. The script
   then downloads the draft bytes, verifies build provenance, the required VM profile, the manifest,
   checksums and the installer pair, and only then publishes. It never builds.
6. **Promote.** Channels and OCI aliases run after publication. Testing follows the highest SemVer
   published release (prerelease included); Stable follows the newest qualified immutable Stable.
   The beta alias never moves backwards. A re-run after a promotion failure reconciles without a
   rebuild.
7. **Verify final state.** A lightweight job runs even when earlier jobs were skipped. `release`
   requires a published immutable qualified release with reconciled channels and aliases;
   `prepare` requires a complete attested qualified draft and no publication; `publish` requires
   publication and reconciliation. A green run with a missing postcondition is a failure.

## Release notes

`git-cliff` renders the changes section for both the GitHub Release body and the `CHANGELOG.md`
entry. A trailing `(#N)` from a squash merge is stripped before the linked PR is added, so each
change references its PR once. Changes scoped `release` or `ci` are grouped under
`🛠️ Release Tooling`; the release page collapses that group in a `<details>` block, while the
changelog keeps it expanded. The changelog omits author attribution; the release page includes it.
Bot accounts are not listed as contributors. Stable releases link both the changelog at the tag
and the compare view; prereleases link the compare view.

## Provenance policy

New archives must be attested by `.github/workflows/release-pipeline.yml` and built from
`refs/tags/<tag>`. New VM evidence must be attested by
`.github/workflows/qualify-stable.yml`, from the same tag ref, with predicate type
`https://github.com/<owner>/<repo>/attestations/stable-vm/v1` and the channel's profile (`full` for
Stable, `pr` for Beta). `deploy/update/provenance.sh` centralizes those checks.

The only legacy exception is the explicit list `v0.1.1`, `v0.1.2`, `v0.1.3` and `v0.1.4`: those
attestations were produced by the old `release-please.yml` on `refs/heads/main` and have no
`qualificationProfile`. The exception is a named allowlist, not a fallback for a new tag.

Publishing fails closed when the immutable policy cannot be confirmed. `PAT_ADM_READ` is a
repository-scoped fine-grained token with only `Administration: read`; it is exposed only to the
policy step. Everything else uses `GITHUB_TOKEN`.

## Beta (prerelease) candidates

A Beta is cut on demand from a reviewed commit on `main`. Its base is the next Stable derived by
the planner; `N` continues the reserved `v<base>-beta.N` tags. At migration time, `v0.1.8-beta.1`
and `v0.1.8-beta.2` were kept as abandoned reservations (their drafts were removed; neither had a
published Release), so the first published Beta was `v0.1.8-beta.3`.

A successful Beta run publishes a GitHub prerelease (`prerelease=true`, never `latest`), signs the
`testing` channel, and moves only the `beta` OCI alias. It never changes `main`, the Stable channel,
the Stable aliases, or the Stable changelog. Stable is a distinct build with its own build ID and
the full VM gate.

## Retry, recovery and abandonment

- Re-run failed jobs from the pipeline; the prepared candidate is reused when valid.
- Re-running `publish` for a published release reconciles channels and aliases without rebuilding.
- A failed build or qualification leaves the draft unpublished. Retry the same operation; do not
  hand-edit assets.
- To abandon an **unpublished** candidate, delete the draft release and any auxiliary branch, but
  keep the tag. The tag reserves the version/number; the next cut skips it. A published release is
  immutable and must never be deleted or re-pointed. The only exception is a release GitHub still
  reports as mutable after the publish request (policy misconfiguration): the script removes the
  release so mutable bytes are not public, but keeps its tag as the reservation.
- A digest or attestation disagreement is not an operational retry: investigate it, then abandon
  the draft as above.
- If the cut dispatch fails after the tag/draft exist, re-dispatch the pipeline at the tag with the
  release ID shown in the summary.

## Migration note (2026-12-08)

The old Release Please PR #63 and the unpublished `v0.1.8-beta.1` draft are retired by the
migration. The draft and the Release Please branch are deleted; the tag remains as the reservation.
No `v0.1.5`, `v0.1.6` or `v0.1.7` release is fabricated; the first Stable of the train is `0.1.8`
with notes since `v0.1.4`. The migration does not run automatically: the maintainer must explicitly
authorize the remote cleanup after reviewing the captured evidence.

## Development previews

A preview is an explicitly opted-in, development-only candidate from one pull request. It is not a
release and never enters Stable or Testing. The signed descriptor format, the separate preview
keyring and the read-only verification command are documented in
[`docs/architecture/preview-descriptors.md`](../../docs/architecture/preview-descriptors.md). Only
verification ships today: `zerodeckctl preview show` checks the signature, the exact tested commit,
run/attempt, artifact id, digest, size and expiry without staging or activating anything.

## Channels and signing

`zerodeckctl update` follows one small signed document per channel, served from the `channels`
branch (`https://raw.githubusercontent.com/<owner>/<repo>/channels/<channel>.json` and
`<channel>.json.sig`):

```json
{
  "schema": 1, "channel": "stable", "sequence": 7, "expires": 1767225600,
  "version": "0.2.0", "digest": "<managed archive sha256>", "size": 123456,
  "build_id": "v0.2.0-<commit>", "min_updater": "0.1.0",
  "target": "v0.2.0/zerodeck-v0.2.0-linux-x86_64.managed.tar.gz"
}
```

The client pins one or more ed25519 public keys (`/etc/zerodeck/trusted-root.json`, shipped in the
manual archive as `trusted-root.json`) and rejects a document unless the signature verifies over the
exact bytes, the channel name matches, it has not expired and its `sequence` is not lower than the
last one it accepted (replay and freeze protection). The archive is then downloaded from the release
and must match `digest` and `size` before anything is extracted.

The same signing run writes `<channel>-install.json` and its `.sig`. That document binds the manual
archive and the managed archive to one version, build ID and tag, so the installer verifies both
files before running `bootstrap.sh`:

```json
{
  "schema": 1, "channel": "stable", "sequence": 7, "expires": 1767225600,
  "version": "0.2.0", "build_id": "v0.2.0-<commit>", "tag": "v0.2.0",
  "manual": {"name": "zerodeck-v0.2.0-linux-x86_64.tar.gz", "digest": "<sha256>", "size": 7915424},
  "managed": {"name": "zerodeck-v0.2.0-linux-x86_64.managed.tar.gz", "digest": "<sha256>", "size": 4581975}
}
```

Both the manual and managed archives are checked for GitHub build provenance for the same source
commit and build identity before either document is signed. A manual archive with a different
`release.json` build ID is refused, so the installer cannot receive a controller from another build.

Signing is automatic and lives only in `.github/workflows/channels.yml`:

- the private key is the `CHANNEL_SIGNING_KEY` secret of the `release-signing` environment, which is
  restricted to protected branches; no person holds it and nothing is signed on a laptop;
- `deploy/update/sign-channel.sh` refuses to sign unless both the managed and manual archive digests,
  `release.json` identities and GitHub build provenance (exact repository, signer workflow, source
  commit) verify; it requires `--manual` so the install manifest is never left stale;
- Stable also requires a VM attestation for that same managed archive digest from a
  `Qualify Stable` run at `refs/tags/<tag>` with profile `full`. A manual rerun must be dispatched
  at the tag (`gh workflow run qualify-stable.yml --ref <tag> -f tag=<tag> -f profile=full`); a
  `main` run is accepted only for the legacy allowlist. Qualification always updates from the
  newest published Stable release that already has VM evidence; a lower-version fixture is
  allowed only when no previous immutable stable release exists. The channels job selects the
  newest qualified Stable release directly from immutable release history. It never reads the
  mutable `channels` branch to choose a target, so rewriting that branch cannot redirect signing
  or downgrade Stable. A published candidate can enter Testing while Stable waits for a passing
  result. The release pipeline qualifies the draft before publication and waits for the channel
  dispatch; if it fails, rerun `Qualify Stable` for the same tag at the tag. If no release has a
  qualified result, the channels run leaves Stable unchanged, so qualify the intended release
  before its 90-day document expires. The qualification workflow enforces the baseline from
  immutable release history, and `sign-channel.sh` trusts only attestations from that workflow at
  the tag (legacy tags at `main`). The qualification VM also installs the candidate's
  packaged `bootstrap.sh` through the production stdin handoff, and, when a signed Stable manifest
  exists, runs the candidate's published `install.sh` against that manifest and the Stable archives in
  a clean VM before uninstalling it. A launcher that fails after `sudo`, or a Stable target that does
  not start, therefore blocks Stable instead of reaching users;
- documents are valid for 90 days and the daily run re-signs the selected release, so a channel
  that has a qualified target does not expire. A release that was never made immutable or is still
  a draft is never signed.

The qualification VM runs generic Linux with systemd and is the automated release gate. Physical
Steam Deck / SteamOS validation is optional: it may be recorded in a pull-request description when
the author runs it, and a maintainer may choose to do additional manual checks before announcing a
release. Neither gates Testing, Stable or publication.

## Qualification policy

A release is implementation-complete when CI passes and the packaged artifacts are valid:

- `just check` passes; changes to `Dockerfile`, `compose.yaml`, `justfile`, `.devcontainer/` or
  `.github/**` also pass `just ci`.
- The frontend functional and strict suites pass, including the clean-room ABI, ESM/legacy bundle
  loading, asset URLs, unload/reload and CEF confirmation.
- The CEF supervisor tests pass, including stale confirmations, context changes, bounded backoff,
  safe mode and the 100-reinjection soak.
- `ZERODECK_NATIVE=1 just perf` records a budget report, and the release package contains
  non-empty, parseable `frontend/index.js`, `frontend/bootstrap.js` and `frontend/fallback.js`.
- The Linux/KVM updater gate passes the exact published managed archive digest.

Testing is gated by the merge-gating `pr` VM profile before publication. Stable additionally
requires the `full` profile, including the uninstall/reboot and published-installer scenarios, for
the **same** managed archive digest and the exact tag ref.
`sign-channel.sh` verifies provenance and, for Stable, that VM attestation; nothing is promoted by
hand.

SteamOS-specific behavior is outside the automated gate. The QAM host is an in-page overlay until a
native Steam-tab adapter is adopted. Anyone validating on a real device should record the observed
Steam/SteamOS build, filesystem state, and what was tested in the pull request or release notes;
that record is welcome evidence, never a prerequisite.

What this protects: a compromised download host cannot substitute bytes (digest and length are
signed), nobody can replay an older channel, and a push to the `channels` branch alone cannot forge
a release. What it does not: someone who can modify workflows on `main` or read environment secrets
can sign. Keep `main` protected and the `release-signing` environment restricted.

**Rotating the key.** Managed `update` and `upgrade` replace the daemon generation; they never change
the pinned `/etc/zerodeck/trusted-root.json`. Key rotation is an administrative bootstrap operation:

1. Publish a manual archive with both the current and replacement public keys. Keep signing the
   channels with the current key during this transition.
2. On each installation, independently verify the manual and matching managed archive's build
   provenance and SHA-256, then run the packaged bootstrap with `--convert-existing-zerodeck`
   and the verified digests. Pass `--start` if the existing daemon is running. This updates the
   pinned keys without resetting the catalog's replay protection.
3. After confirming that the target installations trust the replacement key, change the CI signing
   secret and verify that a client from step 2 can check the newly signed channel. Publish and deploy
   a manual archive without the retired key to remove the old trust.

If a key leaks, replace the CI secret immediately. Re-bootstrap affected installations with an
independently verified manual archive that omits the leaked key; do not use the compromised
channel to establish replacement trust.

## First install bootstrap

The release ships `install.sh` and `ZeroDeck-Install.desktop` for the normal device path. They
download and verify the signed install manifest, both archives and the build identity, then run the
packaged `bootstrap.sh` from a verified copy and confirm readiness. Before downloading the archives,
the installer prints the launcher tag, channel and selected release, explains when Stable lags a newer
published release, prompts once, and gives actionable `passwd` guidance when `sudo -n` shows that no
password is available. The installer refuses a running Decky, a port conflict and an existing
installation it does not recognize.

A versioned `ZeroDeck-Install.desktop` pins its own tag: if the signed channel still selects another
release, the installer stops before downloading and tells the user which installer to use. It never
substitutes Stable N−1 for a launcher published as N. Re-running the installer for the exact build
already active is a repair of user-level items only (link, PATH blocks, menu entries) and does not
run the privileged bootstrap; `--force-reinstall` opts into the full transaction.

Use the packaged helper directly for recovery, offline installation or when the installer is not
available. Obtain the two archives and `SHA256SUMS.txt` from the release, compare the digests with
the release page, then run the helper as root (the channel public key and the channel and release
URLs come from the manual archive and the project's defaults):

```bash
sudo ./bootstrap.sh \
  --package zerodeck-v0.1.0-linux-x86_64.tar.gz \
  --sha256 <manual-sha256-from-trusted-channel> \
  --generation zerodeck-v0.1.0-linux-x86_64.managed.tar.gz \
  --generation-sha256 <managed-sha256-from-trusted-channel> \
  --start
```

The helper first copies the package, generation and trusted keys into a root-only work directory
and verifies those copies. No caller-controlled path is re-opened for extraction or execution, so a
file swapped after a hash check cannot be installed. Before extracting anything it also verifies the
archive SHA-256 digests and parses the keys file. It refuses if an install path or any of its ancestors is
a symlink, non-root-owned, or group/other-writable. `/usr/local` is read-only on SteamOS, so no PATH
link is installed unless `--bin-link` asks for one; call `/home/.zerodeck/bin/zerodeckctl` directly. It then validates both
archives and refuses if:

- `decky.service` or `plugin_loader.service` is active (Decky files are never stopped or rewritten);
- a ZeroDeck install exists and `--convert-existing-zerodeck` was not supplied;
- `zerodeck.service` is running and `--start` was not supplied;
- `zerodeckctl bootstrap --check` reports a pending activation, an unconsumed apply request,
  corrupt state, or an unhealthy previous generation;
- the manual and managed archives disagree on version/build ID, a required component is missing, or
  a path/mode is unsafe.

The helper installs the verified generation under `/home/.zerodeck/generations/<sha256>`, the
controller at `/home/.zerodeck/bin/zerodeckctl`, units in `/etc/systemd/system`, the trusted root and
update endpoints in `/etc/zerodeck/`, and (when `/etc/atomic-update.conf.d` exists, as on SteamOS
3.6+) `/etc/atomic-update.conf.d/zerodeck.conf`, which lists the units, their `*.wants` enablement
symlinks and itself so they survive an OS update (`--keep-list-dir` overrides the location), and prepares `state/update.json` through `zerodeckctl bootstrap --prepare`. It
fsyncs the complete generation tree before switching `current`. It does not create or modify
`/home/deck/homebrew` during a clean install. Without `--start` it installs units but neither
enables nor starts anything, and immediately runs `bootstrap --confirm` because no process exists
to probe.

With `--start`, the helper waits for `ActiveState=active` and a non-zero `MainPID`, then polls the
authenticated `/readyz` endpoint (`--ready-url`, default `http://127.0.0.1:1337`) until the
version, build ID, `python_host_ready` and systemd `INVOCATION_ID` all match. Only then does it run
`bootstrap --confirm`. A start, readiness or confirmation failure restores the backup, removes or
restores the controller link, and restarts the previous unit when it was running.

### Conversion of an existing ZeroDeck install

```bash
sudo ./bootstrap.sh ... --convert-existing-zerodeck --start
```

Before replacing anything, the helper snapshots the controller, units, unit drop-ins,
`/etc/zerodeck` files, `current`, and update/apply state under
`/home/.zerodeck/backup/bootstrap-<timestamp>-<pid>/`. The previous generation is retained as the
rollback target. If start/readiness fails, the old controller, units, drop-ins, config, `current`
and state are restored and the previous service is restarted when it was running. Data under
`/home/deck/homebrew` is never rewritten. Keep the backup until the managed generation has been
confirmed on the deck.

A pending activation blocks controller replacement: the helper uses the new controller's
`bootstrap --check` before touching the installed controller.

### Importing an inactive Decky tree

```bash
sudo ./bootstrap.sh ... --import-inactive-decky /path/to/inactive/homebrew --start
```

The source must not have an active Decky service, and the helper never writes into
`/home/deck/homebrew`. It copies the tree with `cp -a` into a root-only staging directory
(`/home/.zerodeck/import/decky-<timestamp>-<pid>/`, mode `0700`) and records `state/import.json`
with the staged path, `root_plugins: "blocked"`, `activated: false`, and the expected host data
root. Imported code is not on any plugin search path and cannot be activated implicitly; review the
staged copy and install individual plugins with a verified package before adopting them. The host
data root is left untouched, so the unprivileged plugin process never receives a root-owned
`0700` home. There is no implicit trust-on-import.

### Recovery of a failed conversion

1. Inspect `zerodeckctl status` and the backup `MANIFEST`.
2. The helper normally restores automatically. If interrupted before it can, copy the backed-up
   controller, units, drop-ins, config, `current`, and `state/update.json` back from the backup,
   run `systemctl daemon-reload`, and start the previous unit only if it was previously running.
3. Keep the orphaned new generation directory for diagnosis; `current` and state select the old
   generation. Remove it only after the old service is confirmed.

## Updater upgrades

After a confirmation, recovery or explicit rollback completes under the exclusive lock, the
controller collects generations that are not `current`, `last_confirmed`, `rollback_target`, a
pending candidate, or a currently authorized staged candidate. The active reference is read from
disk, so stale state cannot cause deletion of the running generation.

`min_updater` in the signed channel document prevents an old controller from activating a newer generation.
To replace the controller itself, use the verified bootstrap helper with
`--convert-existing-zerodeck`; it refuses during a pending activation or when the persisted state
cannot be read. Do not replace `/home/.zerodeck/bin/zerodeckctl` by hand while an apply is
pending. An offline rollback uses the retained generation and does not consult the channel or the network.

```bash
sudo zerodeckctl update --check-only
sudo zerodeckctl update --apply     # download, verify and activate; no-op when already current
sudo zerodeckctl update             # explicit two-step: stage only
sudo zerodeckctl upgrade            # stopped service: add --start for an explicit first start
sudo zerodeckctl upgrade --channel testing   # explicit Testing opt-in
sudo zerodeckctl status
sudo zerodeckctl doctor             # read-only: generation, state, units, daemon, Steam, plugins
sudo zerodeckctl backup --output /home/deck/zerodeck-settings-$(date +%F).tar.gz
sudo systemctl stop zerodeck.service
sudo zerodeckctl restore --archive /home/deck/zerodeck-settings.tar.gz --sha256 <digest>
sudo zerodeckctl rollback           # offline, retained confirmed generation
sudo zerodeckctl recover            # reconcile an interrupted activation
sudo zerodeckctl recover --discard-request  # clear a stale request when nothing is pending
sudo zerodeckctl unquarantine <generation-digest>  # only after review
sudo zerodeckctl uninstall          # confirmation; preserves ~/homebrew
sudo zerodeckctl adopt-plugin --plugin-root <root> --archive <zip> --sha256 <digest> \
  --directory <dir> --expected-name <manifest name>  # root-only privileged plugin code
```

`update --apply` stages the selected release and activates that exact generation. It refuses to
activate a candidate when another operation changed the active generation or a different candidate
was staged in between. With no newer release it exits successfully without downloading an archive or
restarting the daemon.

`doctor` prints one `ok`/`warn`/`fail` line per check and exits `1` only when a check fails. It
covers the update root, active generation files and executable bits, pending and quarantined
transactions, whether `current` is the last confirmed generation, systemd units, interrupted plugin
replacements and abandoned downloads, privileged-plugin readiness, daemon readiness (including a
running build that no longer matches the active generation) and Steam integration. `--json` prints
the same report for tooling. It never writes to disk, restarts a unit or contacts a release host.
`--ready-url`, `--systemd-dir` and `--plugin-root` override the probes for a non-default layout.

`update --check-only` writes `state/update-check.json` (schema `1`, mode `0644`) after each
`--check-only` verification (a plain `update` does not write it): the channel, the eligible version
and digest (if any), the verification and expiry timestamps, and a coarse failure code when the
catalog check failed. A failed catalog check also records the failure, so the panel can tell
"checked and failed" from "never checked"; a local problem such as a held maintenance lock or an
unwritable root leaves the previous result untouched. A successful check whose snapshot cannot be
written only logs a warning. The document never contains a path, URL or raw error text. `zerodeckd` serves it read-only over the
`zerodeck/update_status` WebSocket route, and the panel's **ZeroDeck → Atualizações** area renders
the running version, that result and whether the authorization is still valid. A missing,
malformed or expired result is never shown as "up to date". The daily `zerodeck-check.timer` is
prepared by `bootstrap.sh` but **not enabled** by it, so the panel does not promise automatic
checks; enable the timer explicitly if you want them. Installing, changing channels and rolling
back stay in `zerodeckctl`.

Start the daemon with `--safe-mode` (`ZERODECK_SAFE_MODE=1`) to bring the loader up without executing
third-party plugins or loading their frontends. `/readyz` then reports `"safe_mode": true`, and
install, enable and reload actions are refused with `SafeModeError` until the flag is removed.

`backup` writes `settings/` and `data/` — the `loader.json` settings, plugin settings and plugin
data — to a gzip-compressed tar with a manifest and refuses symlinks or special files. It does not
include plugin code under `plugins/`; reinstall code from its verified package. `restore` requires
the archive SHA-256 printed by `backup`, refuses to run while the managed service is active, and
swaps each tree atomically, keeping the previous tree until the swap succeeds. When run as root it
chowns the restored files to the owner of the existing data, so the daemon user keeps access.

`adopt-plugin` holds the maintenance lock and refuses while the managed service is active. It
verifies the archive digest (mandatory) and manifest name, then uses the same extraction, wrapper
and `package.json` validation rules as a normal install before replacing the target directory
atomically; an interrupted replacement is reconciled on the next run. An archive that declares
`remote_binary` assets is refused rather than half-installed. `--plugin-root` is the
`PRIVILEGED_PATH` store: the daemon discovers every plugin under `<PRIVILEGED_PATH>/plugins`, so
move the existing plugin directories there as well and keep `UNPRIVILEGED_PATH` pointed at the
existing settings, data and logs. The daemon never installs, replaces or removes a `"root"` plugin
through its authenticated interface.

A terminal pre-intent apply failure (stale request, quarantined candidate, missing generation,
authorization expired/superseded, stopped service without `--start`, or a malformed request)
removes its own request so later upgrades are not wedged. That includes a maintenance lock that
stays held for the whole wait: the request is discarded (the reason is in
`journalctl -u zerodeck-apply.service`) and `sudo zerodeckctl upgrade` must be run again. If a
request remains after an interrupted helper, run `sudo systemctl start zerodeck-apply.service` to
retry it, or
`sudo zerodeckctl recover --discard-request` after confirming no apply is running. The updater
rechecks the persisted selection channel, the signed release channel, the installed version and
`min_updater` under the exclusive lock; Stable refuses a Testing selection, a downgrade, a reused
version with a different digest, or a release that requires a newer controller.

## Safe uninstall

ZeroDeck never owns `/home/deck/homebrew` or Decky's files. The supported sequence is the controller
command, which prints the plan, requires confirmation (or `--yes`) and keeps plugin data and
generations for inspection:

```bash
sudo zerodeckctl uninstall
```

The controller stops the timer first, lets an in-flight apply finish, disables and stops the daemon
and recovery units, removes the packaged units, the keep-list entry and `/etc/zerodeck`, and renames
the update root to `/home/.zerodeck.removed-<timestamp>`. A durable intent file makes a rerun resume
after an interruption. `--retain <dir>` selects another retained path; `--yes` skips the prompt.

If the controller is missing or unusable, the manual fallback is:

```bash
# Stop the timer first, then let an in-flight apply finish. Its ExecStopPost may restart the
# daemon once; disable the daemon and recovery only after that recovery path has completed.
sudo systemctl stop zerodeck-check.timer
sudo systemctl stop zerodeck-apply.service 2>/dev/null || true
sudo systemctl disable --now zerodeck.service zerodeck-recovery.service
sudo systemctl reset-failed zerodeck-apply.service 2>/dev/null || true
sudo rm -f /etc/systemd/system/zerodeck.service \
  /etc/systemd/system/zerodeck-apply.service \
  /etc/systemd/system/zerodeck-recovery.service \
  /etc/systemd/system/zerodeck-check.service \
  /etc/systemd/system/zerodeck-check.timer
sudo rm -rf /etc/zerodeck
sudo rm -f /etc/atomic-update.conf.d/zerodeck.conf
sudo systemctl daemon-reload
sudo mv /home/.zerodeck "/home/.zerodeck.removed-$(date +%s)"
```

Review `zerodeckctl status` and the retained generation before deleting the moved directory. To
reinstall, use the verified installer; do not recreate `/etc/zerodeck` or the units by hand. Deleting
the moved directory is the only destructive step and is intentionally manual.

## Verification

- **VM profiles:** CI runs a one-boot lifecycle check on PRs and adds unhealthy-candidate rollback
  and hard power loss on pushes to `main`. The full profile additionally checks `SIGKILL` of the
  apply helper, reboot during recovery, a second recovery pass and reboot after uninstall:
  `just test-updater-vm-ci dist <tag> <candidate> <candidate-sha256> <candidate-manual>`, where the
  candidate is the exact managed and manual archive built for the commit under test and the installed
  baseline is an older fixture. Stable qualification additionally passes `--installer-bundle` built by
  `qualify-stable.sh`, which serves the published installer and the signed Stable manifest in the
  guest. To run it against another image use
  `just test-updater-vm <image> <key> <user> <manual> <managed> [<next-managed>]`;
  it exits `77` with `skipped: no qemu/image` when the host cannot run it, and a skip is not a pass.
  The update scenarios write the catalog authorization directly instead of fetching a channel; the
  channel verifier is covered by the Rust catalog tests and the signing script by
  `deploy/update/tests/sign-channel.sh`. See the source tree's `deploy/update/tests/README.md`.
- **Release ordering:** the cut creates a release commit reachable only from its tag, a draft and an attested
  `candidate.json`. The pipeline validates the draft, builds only when no valid candidate exists,
  qualifies the exact draft bytes (`pr` for Beta, `full` for Stable), publishes those bytes
  (`--from-draft`, never a rebuild), dispatches the `Channels` workflow from `main`, promotes the
  OCI aliases and then runs `verify-final-state`. A failed, cancelled or missing required gate
  leaves the candidate as a draft. The pipeline is the success reference; a run is not green
  unless the requested operation's postconditions are true.
- **Release install descriptor:** `update-channels.sh` writes and signs
  `releases/<tag>/install-release.json` on the channels branch. It binds the tag, version, build ID,
  source SHA, expiry and exact manual/managed/installer/launcher/helper digests. `ZeroDeck-Install.desktop`
  passes its descriptor URL and tag; the installer verifies the signature and freezes those bytes,
  so a versioned launcher keeps working after Stable advances. A missing or expired descriptor fails
  closed; publish a fresh signature for the same immutable digest to renew it. The universal
  installer without a descriptor continues to follow the signed channel.
- **Optional on-device checks:** nothing requires a physical Steam Deck. If you choose to validate
  on one, record the Steam/SteamOS build, the digest you installed, and what you observed (update,
  offline rollback, plugin inventory, Game Mode rendering) in the pull request or release notes.
- **Retry:** `deploy/update/tests/publish.sh` injects an upload failure, confirms the draft remains
  unpublished and that a retry never changes a published digest.
- **Expiry and freeze:** an expired or replayed (lower `sequence`) channel document makes
  `zerodeckctl update` fail closed while `rollback` still works offline from a retained generation.

The local shell tests exercise bootstrap refusal/conversion/import, release-ID upload retry and
channel signing with provenance refusal: `deploy/update/tests/{bootstrap,publish,sign-channel}.sh`.
Rust catalog tests cover signature, expiry, replay and selection. The VM gate is
`deploy/update/tests/vm.sh`; its fake-QEMU self-test is part of `just check`.
