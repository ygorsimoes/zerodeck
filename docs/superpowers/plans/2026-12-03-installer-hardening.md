# Installer Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the default Steam Deck install path reliable, observable and covered by the real
installer-to-bootstrap handoff, so a published launcher cannot silently fail after `sudo`.

**Architecture:** Keep the shell installer as the unprivileged download/verify front end and the
packaged `bootstrap.sh` as the only privileged path. Fix the stdin handoff, show launcher/channel/target
before spending bytes, bound downloads and disk use, and move the qualification gate onto the exact
production path instead of a file-based approximation.

**Tech Stack:** Bash, Python 3 (stdlib), curl, OpenSSL, systemd, QEMU VM harness, GitHub Actions.

**Spec:** https://github.com/ygorsimoes/zerodeck/issues/46

## Global Constraints

- Preserve the signed manifest, archive digest, provenance and Stable-qualification trust model.
- Never execute a user-writable script as root; keep the verified stdin handoff.
- Keep downloads as the invoking user and use `sudo` only for the packaged bootstrap.
- Keep the release assets immutable; no mutation of published tags.
- `just check` must pass; workflow/justfile changes also require `just ci`.

## Review Focus

- A `bootstrap.sh` executed through `bash /dev/stdin` or `bash -s` must never resolve its trusted
  root from the caller's working directory; it must require an explicit `--trusted-root`.
- A launcher whose tag is newer than the signed channel target must explain the lag and never fall
  back to Testing silently.
- A first-time `deck` account without a sudo password must see `passwd` guidance before the large
  downloads.
- A failed install must leave no temporary installer directory and no half-written menu entries.
- The Stable qualification VM must run the published installer bytes against the real signed Stable
  manifest and a clean installation root.

---

### Task 1: Fail-closed bootstrap stdin handoff

**Files:**
- Modify: `deploy/update/bootstrap.sh:31-36`, `:117-123`
- Test: `deploy/update/tests/bootstrap.sh`

**Interfaces:**
- Consumes: existing bootstrap CLI (`--trusted-root`, `--trusted-root-sha256`).
- Produces: `script_dir` is empty when `BASH_SOURCE[0]` is unset; a missing trusted root exits with
  `pass --trusted-root` guidance.

- [ ] Add a test that pipes `bootstrap.sh` into `bash -s` without `--trusted-root` and expects a
      refusal mentioning `--trusted-root`.
- [ ] Add a test that pipes it with an explicit trusted root and `--dry-run`, expecting the
      `would install generation` line.
- [ ] Run `bash deploy/update/tests/bootstrap.sh` and confirm the first test fails.
- [ ] Guard `script_dir` on a non-empty `BASH_SOURCE[0]` and fail closed in the default trusted-root
      branch.
- [ ] Run the bootstrap tests; commit.

### Task 2: Installer UX, bounds and cleanup

**Files:**
- Modify: `deploy/update/install.sh`
- Modify: `deploy/update/ZeroDeck-Install.desktop.in`
- Modify: `deploy/update/package-release.sh:129-140`
- Test: `deploy/update/tests/install.sh`

**Interfaces:**
- Consumes: `__ZERODECK_TAG__` and `__ZERODECK_TRUSTED_KEYS__` packaging substitutions.
- Produces: `INSTALLER_TAG`, launcher/channel/target summary, early confirmation, per-asset size
  limit, disk-space check, retrying curl, private launcher temp directory and a transcript-safe exit.

- [ ] Add a failing test for the full install path with a stub `sudo` that receives the verified
      bootstrap on stdin.
- [ ] Add failing tests for the version note, `passwd` guidance, cancellation before archive
      downloads, cleanup after a failed start, and the launcher's `mktemp` handoff.
- [ ] Verify they fail.
- [ ] Implement the installer and launcher changes.
- [ ] Run `bash deploy/update/tests/install.sh`; commit.

### Task 3: Qualification uses the packaged artifacts

**Files:**
- Modify: `deploy/update/tests/qualify-stable.sh`
- Modify: `deploy/update/tests/vm-ci.sh`
- Modify: `deploy/update/tests/vm.sh`
- Modify: `justfile:150-157`
- Modify: `.github/workflows/ci.yml:232-272` (candidate manual)

**Interfaces:**
- `vm-ci.sh <dist> <tag> <candidate> [candidate-sha256] [candidate-manual] [installer-bundle]`
- `vm.sh --candidate-manual PATH --installer-bundle DIR`
- Candidate bundle layout: `install.sh`, `metadata/<channel>-install.json[.sig]`,
  `targets/<tag>/<manual+managed>`.

- [ ] Extend the VM harness self-test so the fake bootstrap is invoked via stdin and a missing
      candidate manual does not add scenarios.
- [ ] Add a clean candidate bootstrap scenario using the candidate manual's `bootstrap.sh` through
      `bash /dev/stdin`, then run uninstall with the candidate controller.
- [ ] Add a published-installer scenario that serves the bundle on loopback, runs the installer with
      `--allow-http --yes`, verifies the signed target identity, then uninstalls.
- [ ] Make qualification download the candidate manual and build the installer bundle when Stable
      exists; skip only when no signed Stable manifest exists.
- [ ] Pass the PR manual into the PR VM gate.
- [ ] Run `just test-updater-vm-selftest`; commit.

### Task 4: Documentation and issue template

**Files:**
- Modify: `README.md:30-54`
- Modify: `docs/guides/steamdeck.md:12-52`, `:113-130`
- Modify: `deploy/update/RELEASE.md:247-298`, `:473-496`
- Modify: `deploy/update/README.md:14`
- Modify: `deploy/update/tests/README.md:104-131`
- Modify: `.github/ISSUE_TEMPLATE/01_bug_report.yml:20-26`

- [ ] Document the installer summary, sudo-password guidance, Stable lag and Testing opt-in.
- [ ] Document the new qualification scenarios and bundle contract.
- [ ] Add the Installer/Release/Updater component.
- [ ] Run link and release-version checks; commit.

### Task 5: Verification

- [ ] Run `just check`.
- [ ] Run `just test-updater-vm-selftest`, `bash deploy/update/tests/install.sh`,
      `bash deploy/update/tests/bootstrap.sh`, and `bash deploy/update/tests/qualification.sh`.
- [ ] Because `.github/**`, `justfile` and release scripts changed, run `just ci` when Docker/QEMU
      are available; otherwise record the missing prerequisite.
- [ ] Review the diff for trust-model regressions, then open the PR against `main`.
