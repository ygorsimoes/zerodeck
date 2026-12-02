# 0004 — Back up settings and data, never plugin code

## Context

Upgrades and recovery had no supported way to preserve `loader.json`, plugin settings and plugin
data. Plugin code is replaceable from its verified package; user data is not.

## Decision

`zerodeckctl backup` writes `settings/` and `data/` to a gzip tar with a schema manifest and prints
its SHA-256. `restore` requires that digest, refuses while the managed service is active, rejects
traversal, symlink and oversized entries, extracts into a staging tree and swaps each root
atomically. As root it chowns restored files to the owner of the existing data.

## Consequences

- Restoring replaces whole trees; it is not a merge.
- Plugin code under `plugins/` is not in the archive and must be reinstalled from its package.
- A backup taken while a plugin writes data can capture a partial file; the digest covers the
  archive, not the plugin's write consistency.

## Status

Accepted.
