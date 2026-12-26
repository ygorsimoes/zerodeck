# 0006 — Stream plugin archives to disk instead of buffering them

> **Implementation note (2026):** runtime now lives in Blood — see [ADR 0023](0023-blood-migration-in-one-pull-request.md).

## Context

Remote plugin installs read the whole archive into memory (up to 128 MiB) before hashing and
extracting it. Several installs in flight, or a larger configured limit, multiply that peak and put
pressure on the daemon the plugins also depend on.

## Decision

Download a remote archive into a hidden temporary file next to `plugins/`, hashing and enforcing the
size limit while it streams. Verify the digest, then extract from the open file with
`extract_zip_safely_from_reader`. A guard removes the temporary file even when hashing, policy or
extraction fails. A local archive is hashed and extracted through the same open file handle, which
also closes the window in which it could be replaced between verification and extraction.

## Consequences

- Peak memory per install no longer grows with the archive size; disk usage does.
- The temporary file lives inside the plugin jail and is removed on success and failure.
- `remote_binary` downloads still use the bounded in-memory path; they are small and staged
  separately.

## Status

Accepted.
