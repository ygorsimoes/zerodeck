# Steam Deck experience implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make ZeroDeck installable, understandable and maintainable from the Steam Deck Desktop with
the same verified machinery the daemon already uses, and document the real SteamOS/Steam client
compatibility instead of promising a universal one.

**Architecture:** The user-facing layer is a signed install manifest (`stable-install.json`), a
download-and-verify installer, and one controller command per lifecycle action. The daemon keeps its
existing signed channel, generation, apply and rollback machinery; `update --apply` composes them,
`uninstall` reverses only managed artifacts, and the installer reuses `bootstrap.sh` after verifying
the exact bytes it will execute. Documentation is split into a short README, a Steam Deck guide,
reference pages and an operations runbook, with a link checker that also runs against the packaged
manual archive.

**Tech Stack:** Rust 1.100, bash + Python 3 stdlib for the installer and release tooling, TypeScript
for the panel, `just` for every task.

**Spec:** the approved design in the session (documentation polish, automatic Steam client
adaptation, simple lifecycle). No separate spec file exists.

## Global Constraints

- MIT clean-room; never copy GPL/copyleft code or text from Decky Loader or its forks.
- `just check` after the final edit; `just ci` when `Dockerfile`, `compose.yaml`, `justfile`,
  `.devcontainer/` or `.github/**` change.
- Keep the required CI job ids `rust`, `deny`, `python`, `frontend`, `docker` unchanged.
- Preserve `# x-release-please-version` markers; never bump versions by hand.
- Pin new tools and Actions; no new third-party Rust or Python dependencies.
- Never weaken `SafePath`, atomic writes, archive checks, privilege drop, CORS or auth.
- Every path the installer executes after `sudo` is a root-owned verified copy.
- The installer never creates a sudo password, never disables the SteamOS read-only root and never
  edits Steam's remote-debugging configuration.
- Existing releases must remain usable as VM baselines; new packaging checks apply to newly built
  archives.

## Review Focus

- A downloaded installer whose manifest, archive or signature was modified must fail before any
  `sudo` prompt or mutation.
- An uninstall interrupted between stopping units and moving the update root must be resumable and
  must never delete `/home/deck/homebrew`, plugins, settings or data.
- `update --apply` with nothing newer must not download, restart or report a change.
- A Steam client in Beta with a working Stable ZeroDeck must stay on Stable; Testing is only offered
  when signed evidence names that exact client capability and the user confirms.
- The packaged README/guide must not link outside the archive for required instructions.

---

## Task 1: Documentation rewrite and package documentation

**Files:** `README.md`, `docs/guides/steamdeck.md`, `docs/README.md`, `CONTRIBUTING.md`,
`SECURITY.md`, `deploy/update/RELEASE.md`, `deploy/update/README.md`,
`deploy/update/package-release.sh`, `deploy/update/tests/archive.py`,
`deploy/update/tests/docs-links.py`, `deploy/update/tests/release.sh`, `justfile`.

**Interfaces:** `docs-links.py check <root> [--require <path>...]` exits non-zero on a broken
relative link or missing required file; `package-release.sh` stages `docs/README.md`,
`docs/guides/steamdeck.md`, `docs/RELEASE.md` and `docs/PERFORMANCE.md`.

- [ ] Write the failing link test: fixture with a missing local target fails; complete fixture
      passes; packaged manual archive includes every required doc and no broken local link.
- [ ] Run it and confirm the fixture fails.
- [ ] Rewrite `README.md` around Install → Gaming Mode → Compatibility → Help → Contribute; remove
      duplicated procedures; correct the timer, `adopt-plugin` and workload claims.
- [ ] Add `docs/guides/steamdeck.md` with install, first use, update, rollback, safe mode,
      diagnostics, uninstall and what is preserved.
- [ ] Add `docs/README.md` as the documentation map; point `CONTRIBUTING.md` and `SECURITY.md` at
      the canonical pages instead of repeating them.
- [ ] Split `deploy/update/RELEASE.md` into user-safe maintenance and maintainer release sections;
      add `deploy/update/README.md` as the archive-facing entry point.
- [ ] Update `package-release.sh` and `archive.py`; wire `docs-links.py` into
      `just check-release`/`_release-scripts`.
- [ ] Run `just check-release` and the link test; commit.

## Task 2: SteamOS and Steam client environment detection

**Files:** `crates/zerodeck-platform/src/environment.rs`, `crates/zerodeck-platform/src/lib.rs`,
`crates/zerodeck-cef/src/state.rs`, `crates/zerodeck-cef/src/lib.rs`,
`crates/zerodeck-server/src/routes/mod.rs`, `crates/zerodeck-updater/src/doctor.rs`,
`frontend/src/qam/view.ts`, `frontend/src/qam/app.ts`, tests.

**Interfaces:** `SteamOsRelease { id, version_id, build_id, variant_id, release_type }` and
`detect_steam_environment(home: &Path) -> SteamEnvironment` in `zerodeck-platform`;
`SteamEnvironment { os: Option<SteamOsRelease>, client_channel: Option<String>,
client_running: bool }` serialized as `environment` in `/cef/status` and printed by `doctor`.

- [ ] Write failing parser tests: os-release with and without `BUILD_ID`, `/etc` precedence,
      missing file, `publicbeta` and `public` beta files, absent Steam home.
- [ ] Run them and confirm they fail.
- [ ] Implement the parser and detection; add `environment` to `CefStatus` with `#[serde(default)]`
      so old clients keep parsing.
- [ ] Print an `environment` check in `doctor` and render OS/client/channel in the panel's
      diagnostics, with an explicit "not verified" state for an unsupported ESM client.
- [ ] Run the focused Rust, doctor and frontend tests; commit.

## Task 3: `update --apply`

**Files:** `crates/zerodeck-updater/src/main.rs`, `crates/zerodeck-updater/src/activation.rs`,
`crates/zerodeck-updater/src/lib.rs`, tests.

**Interfaces:** `update --apply` stages the selected release, enqueues activation for that exact
`GenerationId`, and exits 0 when already current; `--apply` conflicts with `--check-only`.

- [ ] Write failing tests for: no newer release returns `None` and does not enqueue; a staged
      generation is activated only when the request matches it; a mismatch returns an error.
- [ ] Run them and confirm they fail.
- [ ] Refactor `run_update` to return `Option<GenerationId>`; add the flag and the guarded
      activation path; keep the existing commands unchanged.
- [ ] Run the updater tests; commit.

## Task 4: Managed uninstall

**Files:** `crates/zerodeck-updater/src/uninstall.rs`, `crates/zerodeck-updater/src/lib.rs`,
`crates/zerodeck-updater/src/main.rs`, `deploy/update/tests/vm.sh`, tests.

**Interfaces:** `zerodeckctl uninstall [--yes] [--retain <dir>]`; without `--yes` it prints the plan
and exits 2; the update root is renamed to `<root>.removed-<timestamp>` or `--retain`; homebrew is
never touched; a durable intent file makes a rerun resume.

- [ ] Write failing tests for the path plan: managed units/config/root only, homebrew preserved,
      custom root refused unless explicit, interrupted intent resumes, pending apply blocks.
- [ ] Run them and confirm they fail.
- [ ] Implement the plan/execute split with an injectable systemd runner; stop the timer, wait for
      apply, disable/stop the daemon and recovery, remove units/keep-list/config, rename the root,
      remove the intent last.
- [ ] Add a VM scenario that uninstalls, reboots, confirms the daemon is gone and reinstalls.
- [ ] Run the updater tests and the fake-systemctl suite; commit.

## Task 5: Signed install manifest and installer

**Files:** `deploy/update/sign-channel.sh`, `deploy/update/update-channels.sh`,
`deploy/update/install.sh`, `deploy/update/ZeroDeck-Install.desktop`,
`deploy/update/tests/install.sh`, `deploy/update/tests/sign-channel.sh`,
`deploy/update/package-release.sh`, `.github/workflows/channels.yml`.

**Interfaces:** `stable-install.json` (schema 1, channel, sequence, expires, version, build_id,
manual `{digest,size}`, managed `{digest,size}`) signed with the channel key; `install.sh` verifies
the detached signature with the pinned key, verifies both archives, extracts `bootstrap.sh` from
the verified manual archive, and runs it with `--start`; `--check`, `--channel testing`,
`--uninstall` and `--dry-run` are supported.

- [ ] Write failing tests: valid fixture installs into a temp root; a modified manifest, archive,
      signature, expired document or mismatched build is refused before any mutation; a `.desktop`
      launcher invokes the verified script and holds the terminal.
- [ ] Run them and confirm they fail.
- [ ] Extend signing to download and verify the manual asset and emit `<channel>-install.json` plus
      its signature; keep the existing channel documents byte-compatible.
- [ ] Implement `install.sh` with bounded downloads, digest/size checks, pinned key verification and
      the verified-copy bootstrap handoff; implement the `.desktop` launcher and the Desktop menu
      entries for update, doctor and uninstall.
- [ ] Add the installer and launcher to the manual archive; update `archive.py`; run the shell tests
      and `just test-release-package`.
- [ ] Commit.

## Task 6: Release, documentation and verification polish

**Files:** `.github/workflows/release-please.yml`, `.github/workflows/channels.yml`,
`deploy/update/package-release.sh`, `README.md`, `docs/guides/steamdeck.md`, `CHANGELOG.md`.

- [ ] Publish `install.sh` and `ZeroDeck-Install.desktop` as immutable release assets; keep the
      existing archive names and checksums; verify the installer assets in the release workflow.
- [ ] Make the manual archive's README point at the included guide; add a short "verify this
      download" block.
- [ ] Run `just check` and, because workflows changed, `just ci`; run the VM suite and
      `just test-release-package`.
- [ ] Commit and open the PR with the verification evidence.

## Verification

- `just check`; `just ci` (workflow/justfile changes).
- `just test-release-package dist/<manual>` and the new installer shell test.
- VM: clean install, upgrade from v0.1.1, no-op update, interrupted uninstall, reinstall.
- Report installer time-to-first-feedback, downloaded bytes and update downtime separately.
