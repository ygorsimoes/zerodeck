# 0004 — Back up settings and data, never plugin code

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

Upgrades and recovery had no supported way to preserve `loader.json`, plugin settings and plugin
data. Plugin code is replaceable from its verified package; user data is not.

## Decision

`zerodeckctl backup` writes `settings/` and `data/` to a gzip tar with a schema manifest and prints
its SHA-256. `restore` requires that digest, refuses while the managed service is active, rejects
traversal, symlink and oversized entries, extracts into a staging tree and swaps each root
atomically. As root it chowns restored files to the owner of the existing data.

### Manifest schema 2

The manifest records `schema: 2`, `created_unix`, `source`, the covered `roots`, and a
`root_states` entry per covered root with one of three states:

- `present`: the tar carries the full tree for that root; restore requires its contents.
- `empty`: the root existed and was empty at backup time; restore recreates it empty.
- `absent`: the root did not exist; restore removes it from the target.

`manifest.roots` and `root_states` are authoritative: entries for a root outside `roots` are not
swapped, and a schema 2 archive that carries tree entries for an `empty` or `absent` root is
rejected as invalid (fail-closed) instead of being silently discarded. A schema 2 manifest must
record exactly one state for every covered root.

### Schema 1 compatibility

Schema 1 archives have no `root_states` and cannot distinguish an absent root from an empty one.
Restore still accepts them and replaces roots whose trees are present in the archive, but when a
covered root has no entries it warns and preserves the existing tree instead of inferring that it
should be deleted or emptied.

### Archive and transaction safety

The backup archive is written to an exclusive sibling temporary file (`create_new`, mode `0600`)
because settings can contain secrets, fsynced, and published without overwriting: an existing
file, symlink or directory, and any destination inside `settings/` or `data/`, is refused.
Restore opens the archive once (refusing symlinks and non-regular files), hashes that same handle
and rewinds it for extraction, so the verified bytes are the extracted bytes. Staging uses private
modes (`0700` directories, `0600` files); the modes recorded in the archive are applied immediately
before the commit. Restore stages the archive under the homebrew, parks each replaced root as
`.<root>.previous-<transaction>`, installs the staged root, and only then writes an exclusive
`0600` confirmation marker. Renames and cleanup are followed by directory `fsync`; a rename that
took effect is tracked before the directory sync so a durability failure rolls it back, and a
confirmation marker whose directory sync fails is withdrawn before rollback. On the next restore,
stale artifacts are recovered before anything else: a parked previous tree without a confirmation
marker (or with an explicit `.restore-abort-<transaction>` marker) is put back, rolling back an
unconfirmed transaction including when the target is missing, while a confirmed transaction
discards its parked trees. Rollback moves the target aside instead of deleting it first, so a
failed rename never leaves the previous tree stranded.

## Consequences

- Restoring replaces whole trees; it is not a merge.
- Plugin code under `plugins/` is not in the archive and must be reinstalled from its package.
- A backup is not a consistent snapshot against concurrent writers: roots are classified before
  their trees are walked, so a plugin or the daemon writing data can produce a partial capture.
  A `present` root that becomes empty between classification and traversal is rejected fail-closed
  on restore. Stop the managed service for a consistent backup; the digest covers the archive,
  not the plugin's write consistency.
- Restoring a schema 1 archive cannot remove or empty a root that has no entries in the archive;
  users who need that must take a schema 2 backup.
- Backups are created world-inaccessible (`0600`) and never overwrite a destination; callers must
  choose a fresh path (or remove the old archive first).

## Status

Accepted.
