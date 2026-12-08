# ZeroDeck loader release, publication and channel runbook

This runbook is the operational contract for maintainers. It covers the release assets, immutable
GitHub publication, the automatically signed update channels, administrative bootstrap and
conversion. Users should read the
[Steam Deck guide](https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/steamdeck.md) instead; it is the
canonical page for install, update, diagnostics and uninstall on a device.

Version numbers belong to Release Please; never edit `Cargo.toml`, `.release-please-manifest.json`,
`hosts/python/pyproject.toml`, `frontend/package.json`, or the `Dockerfile` release markers by hand.

## Assets and identities

Every release publishes the two archives, the verified installer and its checksum:

| Asset | Layout | Purpose |
|---|---|---|
| `zerodeck-<tag>-linux-x86_64.tar.gz` | one `zerodeck-<tag>-linux-x86_64/` wrapper with `bin/zerodeckd`, `bin/zerodeckctl`, `bootstrap.sh`, `install.sh`, `ZeroDeck-Install.desktop`, `release.json`, `python/`, `frontend/`, `systemd/`, `docs/`, `LICENSE`, `README.md` | manual/diagnostic install and bootstrap controller payload |
| `zerodeck-<tag>-linux-x86_64.managed.tar.gz` | archive root exactly `release.json`, `bin/zerodeckd`, `python/`, `frontend/` | generation payload followed by `zerodeckctl update` |
| `install.sh` | the release installer with the pinned channel public key(s) embedded | download-and-verify entry point used by `ZeroDeck-Install.desktop` |
| `install.sh.sha256` | `install.sh` digest | the launcher verifies the downloaded script before running it |
| `ZeroDeck-Install.desktop` | a Plasma desktop launcher for `install.sh` | the double-click path for Steam Deck Desktop Mode |

`release.json` is schema `1` and contains the workspace SemVer version and the non-empty
`ZERODECK_BUILD_ID`, which release automation sets to `<tag>-<commit-sha>`. The daemon refuses to
serve a generation whose manifest build ID or version differs from its compiled values. The
managed archive's SHA-256 is the generation identity; the signed channel document names that digest
and the archive's length and release path (`<tag>/<asset name>`).

`just test-release-package <archive>` validates the exact archive bytes: safe tar members, no
symlinks, required files, no wrapper in the managed archive, release identity, executable modes,
checksum coverage, and the negative/missing-component and publication-retry scenarios. It is the
same test release automation runs before upload.

## Publication order

1. **Release Please creates a draft.** `release-please-config.json` sets `"draft": true`. It still
   owns versions, the tag, and the changelog. Because GitHub drafts do not create a git tag until
   publication, `deploy/update/release-please-guard.sh` sets `skip-github-pull-request: true`
   whenever the release commit just bumped `.release-please-manifest.json` or that version already
   has an unpublished draft on GitHub; otherwise Release Please would not find the tag and would
   walk commit history past the unreleased draft. `bootstrap-sha` in `release-please-config.json`
   provides a hard floor (`v0.1.4`) if a draft is ever deleted/superseded without being published.
2. **The release branch gets synchronized lockfiles and `bootstrap-sha`.** The same workflow runs
   `deploy/update/tests/release-versions.py sync` and `deploy/update/sync-release-bootstrap.sh`
   against the generated branch, updating only the local crate versions in `Cargo.lock` and
   `fuzz/Cargo.lock` plus `"bootstrap-sha"` in `release-please-config.json` to the newest published
   Stable release commit. Release Please's `simple` strategy does not update Rust lockfiles, so
   without lockfile sync the generated branch fails `cargo --locked`; keeping `bootstrap-sha`
   current ensures an abandoned draft never falls back further than the latest published release.
   `just check-release-versions` fails on drift; `just sync-release-locks` reproduces the lockfile
   fix locally. The push uses `RELEASE_PLEASE_TOKEN` because a `GITHUB_TOKEN` push would not start
   CI for the updated release commit.
3. **Build from the exact commit.** Draft releases have no git tag. The release workflow builds from
   Release Please's `sha` output (or `GITHUB_SHA` on a push), checks out that commit, and verifies
   `HEAD` matches it. It sets `ZERODECK_BUILD_ID=<tag>-<sha>`; the Dockerfile receives
   `ZERODECK_REQUIRE_BUILD_ID=1`, so a release build without an explicit identity fails.
4. **Push and package by digest.** The runtime image is pushed once without a tag and every later step
   uses `ghcr.io/<repo>@sha256:<digest>`, never a mutable tag. `just dist` extracts both archives,
   generates `install.sh`, `install.sh.sha256` and `ZeroDeck-Install.desktop`, and writes
   `SHA256SUMS.txt` covering every published asset.
5. **Validate before upload.** Both archives pass `just test-release-package`; the archives and the
   installer assets are attested with GitHub build provenance.
6. **Upload and download-verify the draft by release ID.** `deploy/update/publish-release.sh` takes
   the numeric release ID (from Release Please's `upload_url` or the releases list), refuses a
   published release, re-checks draft status before every asset mutation, uploads without a
   clobber, downloads every asset again, checks `SHA256SUMS.txt`, and rejects unexpected assets.
   Never use `releases/tags/<tag>` for a draft.
7. **Qualify and publish the immutable release.** Every release, Stable or Beta, runs the VM gate
   against the draft's exact bytes; a cancelled or failed gate leaves the draft unpublished. Stable
   uses the `full` scenario set (uninstall reboot proof and the published installer); a prerelease
   uses the merge-gating `pr` set and skips the published-installer scenario. Qualification and
   publication both check the archive digests recorded at build time. After qualification and an
   explicit `gh attestation verify` for both archives, the workflow publishes that release ID. A
   Stable release publishes as a normal release; a `-beta.N` tag publishes with
   `publish-release.sh --prerelease`, which sets `prerelease=true` so GitHub never treats it as
   `latest`. If the upload or qualification fails, the draft remains unpublished and can be retried
   by the same release ID. A failed retry never changes a published digest; once published, the
   script only verifies and refuses mismatches. Workflow concurrency plus GitHub immutable releases
   are required; a human publishing at the same instant is an unavoidable external race.
   `publish-release.sh` reads `GET /repos/<owner>/<repo>/immutable-releases` before any mutation and
   requires `enabled: true`. That endpoint needs admin read: configure `RELEASE_PLEASE_TOKEN` with
   it (or grant the release token that permission). A fine-grained token without it cannot read the
   policy, so the upload proceeds with a warning and the publish path re-checks the published
   release's `immutable` field, deleting the release and its tag if it is mutable; a mutable
   release is therefore never left published.
8. **Tag the published image.** After publication, the workflow tags the digest from step 4 with
   the image version. For GitHub's current latest Stable release it also sets the OCI `latest`
   and major/minor aliases. A prerelease moves only the `beta` alias and never `latest` or a
   Stable major/minor alias. Re-run the image tagging job if the registry operation fails after
   publication.
9. **Channels follow automatically.** Right after publishing (and once a day as a safety net), the
   `Channels` workflow runs `just update-channels`: it finds the newest published, immutable release per
   channel, re-verifies the archive digest, `release.json` and GitHub build provenance, and writes
   `stable.json` / `testing.json` plus a detached ed25519 signature to the `channels` branch.
   Nothing is promoted by hand: merging the Release Please PR is the only human step. A release
   whose version has a prerelease suffix only reaches Testing.

### Beta (prerelease) candidates

A Beta is cut on demand from a commit on `main`; it is not produced by Release Please and never
changes the Stable manifest, `CHANGELOG.md` or `bootstrap-sha`. No version is typed:

```bash
gh workflow run beta.yml --ref main
```

The base is the next Stable version from the open Release Please PR: `beta.yml` reads
`Cargo.toml` on `release-please--branches--main`, the file Release Please itself commits. `N` is the
highest existing `v<base>-beta.N` tag plus one. Auto mode refuses to guess when no release PR is
open, because there would be no Stable for the beta to lead. `-f version=0.1.8-beta.2` forces a
specific prerelease (its base must still match the open release PR), and `-f sha=<commit>` pins the
source commit instead of the current `main` head; the commit must already be on `main`.

Because the daemon embeds the crate version, `cut-beta.sh` writes `0.1.8-beta.1` into every release
marker on a generated commit (`beta/v0.1.8-beta.1`; `hosts/python/pyproject.toml` takes the PEP 440
form `0.1.8b1`), synchronizes both Rust lockfiles, tags that commit and creates an unpublished
draft. Exactly the six markers may change (`Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
`Dockerfile`, `frontend/package.json`, `hosts/python/pyproject.toml`); any other modified or
untracked path aborts before the atomic branch+tag push. The Release Please workflow is then
dispatched **at the tag**, so the existing build, attestation, qualification and publication path
runs with the beta commit as the provenance source. The Stable Release Please manifest and
`bootstrap-sha` are not modified.

What a successful Beta run changes:

- a GitHub **prerelease** (`prerelease=true`, never `latest`);
- the `testing` channel (a prerelease can lead Testing but never Stable);
- the `beta` container alias; `latest` and Stable major/minor aliases are untouched.

Users opt in with `install.sh --channel testing` (or the CLI/panel Testing selection). Promote the
same work to Stable by merging the Release Please PR for `0.1.8`; the resulting Stable is a distinct
build with its own build ID, qualified by the full VM scenario set.

Retrying is the same command. When the source commit did not change, the existing tag, generated
commit and draft are reused; a newer commit cuts the next `-beta.N`. A beta that is already
published at that commit is reported and left untouched, never rebuilt. A failed run leaves the
draft unpublished. To abandon a beta, delete the draft release, the tag and the generated
`beta/v<tag>` branch, then cut the next number. Never re-point or reuse a published prerelease tag.

### Manual retry

Re-run the release workflow for the same draft tag:

```bash
gh workflow run release-please.yml -f tag=v0.1.0 \
  -f release_id=<the numeric draft release ID> -f publish=true
```

Release Please drafts do not create a git tag until publication. A manual retry should provide the
numeric draft release ID; if it is omitted, the workflow finds the draft by `tag_name` in the
releases list (never `releases/tags`). The workflow builds exactly `GITHUB_SHA` and uses
`github.sha`/`github.ref` as the provenance identity, so dispatch the retry from the exact release
commit on `main`; it refuses if the Release Please/tag target differs. It cannot rebuild an
arbitrary input commit. The workflow refuses if the release is already published. To verify a draft
without publishing, pass `-f publish=false`. Retrying rebuilds the assets, but
`publish-release.sh` only replaces assets while the release is still a draft; a published release
is never rewritten.

If release *tooling* had to be fixed after the draft was created, the retry runs from the fix
commit. Re-point the unpublished draft first, then dispatch from that commit, so the tag and the
provenance identity agree:

```bash
gh api --method PATCH "repos/<owner>/<repo>/releases/<id>" -f target_commitish=<fix-commit-sha>
gh workflow run release-please.yml --ref main -f tag=<tag> -f release_id=<id> -f publish=true
```

Only do this before publication: a published release is immutable and is never re-pointed.

If you choose to abandon and supersede an unpublished draft instead of retrying it, delete that
draft release on GitHub, then refresh the Release PR by running `Release Please` via
`workflow_dispatch` with an empty `tag` (`bootstrap-sha` already points to the newest published
Stable release). `publish` also dispatches `release-please.yml` automatically after a successful
publication so commits landed while qualification was running open the next Release PR right away.

### Manual verification of a draft

Find the draft's numeric ID from the releases list, then download by ID; drafts have no tag:

```bash
release_id="$(gh api 'repos/OWNER/zerodeck/releases?per_page=100' \
  --jq '.[] | select(.tag_name == "v0.1.0" and .draft) | .id')"
gh api "repos/OWNER/zerodeck/releases/${release_id}" --jq '{id,tag_name,draft,assets}'
gh api "repos/OWNER/zerodeck/releases/${release_id}" \
  --jq '.assets[] | "\(.id)\t\(.name)"' |
while IFS=$'\t' read -r asset_id asset_name; do
  gh api "repos/OWNER/zerodeck/releases/assets/${asset_id}" \
    -H 'Accept: application/octet-stream' >"verify/${asset_name}"
done
just test-release-package verify/<downloaded-archive>
gh attestation verify verify/zerodeck-v0.1.0-linux-x86_64.managed.tar.gz \
  --repo OWNER/zerodeck \
  --signer-workflow OWNER/zerodeck/.github/workflows/release-please.yml \
  --source-digest <release-commit-sha> --source-ref refs/heads/main
```

Do not publish until every command above succeeds and the source commit is the intended one.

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
- Stable also requires a VM attestation for that same managed archive digest from
  `Qualify Stable` on `main`. Qualification always updates from the newest published Stable
  release that already has VM evidence; a lower-version fixture is allowed only when no previous
  immutable stable release exists. The channels job selects the newest qualified Stable release
  directly from immutable release history. It never reads the mutable `channels` branch to choose
  a target, so rewriting that branch cannot redirect signing or downgrade Stable. A published
  candidate can enter Testing while Stable waits for a passing result. The release workflow
  dispatches qualification after publication; a passing qualification asks the channels workflow
  to sign immediately. If it fails, rerun `Qualify Stable` for the same tag. If no release has a
  qualified result, the channels run leaves Stable unchanged, so qualify the intended release
  before its 90-day document expires. The qualification
  workflow enforces the baseline from immutable release history, and `sign-channel.sh` trusts only
  attestations from that workflow on `main`. The qualification VM also installs the candidate's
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

Testing needs no additional evidence: an immutable release with verified provenance and archive
identity may enter Testing once it is published. Stable additionally requires the `Qualify Stable`
VM attestation for the **same** managed archive digest, selected from immutable release history.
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
- **Release ordering:** the release workflow builds and uploads to an unpublished draft, then calls
  `Qualify Stable` with the draft release ID and exact source SHA. The candidate stays private until
  the VM scenarios pass; a failed, cancelled or missing required gate leaves it as a draft. Only
  then does a separate publication job download the same `dist/` artifact, re-verify it and publish
  the immutable release. A reusable `Channels` job signs and promotes afterwards, and the release
  run fails unless the signed `stable.json` selects the expected tag. Prereleases skip qualification
  and promote through the same channels job.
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
