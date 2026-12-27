# Security policy

Security is foundational to ZeroDeck. The daemon manages privileged plugin execution, local
HTTP/WebSocket endpoints, archive extraction and Steam CEF injection, so every report is taken
seriously.

**Report privately:** [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new) ·
**Read more:** [Threat model](docs/architecture/threat-model.md) ·
**Documentation:** [Docs map](docs/README.md)

## Supported versions

During pre-1.0 development, security fixes target the latest release and `main`.

| Version | Supported |
|---|:---:|
| Latest `0.x.y` / `main` | ✅ |
| Older snapshots | ❌ |

## Report a vulnerability

**Do not open a public issue or pull request for a security vulnerability.**

Use [GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new) and
include:

- the affected Blood package, app or route (`packages/runtime/*`, `packages/lifecycle/*`, `apps/daemon`, `zerodeck-py-host`, …);
- reproduction steps or a minimal proof of concept;
- potential impact (path traversal, privilege escalation, Zip-Slip, auth/CORS bypass, …);
- a suggested mitigation or patch, if you have one.

### What to expect

| Stage | Commitment |
|---|---|
| Acknowledgment | Within 72 hours |
| Triage | Confirmation of scope, severity and remediation plan |
| Coordinated disclosure | Fix prepared, verified by regression tests and released before public details |

## Security design

The [threat model](docs/architecture/threat-model.md) records assets, actors, trust boundaries,
mitigations and residual risks. This is the short version.

| Boundary | Protections in place |
|---|---|
| **Path jail** | `SafePath`/`SafePathSet` (`packages/platform/storage`) canonicalizes plugin static, asset, data, frontend and `FilePicker` paths; served files are opened by descriptor and symlinks, directories, FIFOs and sockets are rejected. Hardlinks remain outside that guarantee. |
| **Atomic writes** | Settings and state use durable temp file + `fsync` + rename (`std.sys.Fs.write_durable`/`write_private_atomic`), so power loss cannot leave truncated JSON. |
| **Archives and updates** | Archive path guard (`packages/platform/archives`), Zip-Slip, symlink, size and permission checks (`0755`/`0644`, never `0777`), staged swaps and rollback on failed installs. Remote archives and `remote_binary` downloads fail closed without a valid SHA-256 unless the developer opt-in is set. Signed install manifests, host transaction journals and generation integrity inventories bind every published byte before activation. |
| **Process isolation** | Plugins without the `"root"` flag run as the unprivileged host user over an inherited `socketpair()` FD with a cleared environment. Root plugins start only from a root-owned, non-symlinked tree checked on every launch, including restarts. The authenticated UI cannot install, replace or remove privileged code; that requires the root-only `adopt-plugin` path with a verified archive. |
| **Network boundaries** | The ephemeral `X-Decky-Auth` / `?auth=` token protects mutating, IPC, `/ws` and `/fetch` routes and is compared in constant time. CORS is restricted to `https://steamloopback.host`, the `Host` header is checked against loopback, and the daemon binds `127.0.0.1` by default; exposing a non-loopback bind (`SERVER_HOST`/`--host`) or publishing the container port beyond loopback is an operator decision that exposes the token. The `/fetch` proxy blocks loopback, link-local and metadata addresses, including DNS rebinding, and strips sensitive headers across redirects. |
| **CEF** | The debugger must be loopback, WebSocket targets must use the same host and port, only `Runtime.evaluate` is allowed, confirmations are bound to the daemon instance, target and attempt, heartbeats expire, and safe mode never gates `/healthz` or `/readyz`. |
| **Supply chain** | `package.lock` pins every fetched Blood package by commit and hash, `package-licenses.json` records the reviewed SPDX license and source metadata checked by `zerodeck-policy license` (`just check-policy` / `just check-blood`), `zerodeck-policy graph` enforces capabilities and blocks unaudited TLS/crypto from production paths, and the repository license policy rejects copyleft dependencies. Actions are pinned by commit SHA and audited with `zizmor`; downloaded tools are pinned by SHA-256. Releases are immutable and carry signed build-provenance attestations; the container image ships an SBOM. Release planning ignores preview tags and mutable releases. Channels are signed with ed25519 from protected `main` and clients pin the public keys outside the generation. Previews are published manually from approved same-repository PRs with a separate key, and every uploaded archive is bound to the signed descriptor. |

## Residual risks

These are known and documented, not silently accepted:

- Plugin backends are not sandboxed beyond the privilege drop; they can read and write what the
  running user can.
- Plugin frontends share the Steam page with the loader; a malicious frontend is a page compromise.
- A validate-then-open race remains possible on a tree an attacker can write concurrently.
- A local same-user process can read the token by design.
- A timed-out call may keep running in the worker.
- A `"root"` plugin is root; the ownership check protects the launch path, not the code's behavior.

The [threat model](docs/architecture/threat-model.md) explains each one and the conditions that
would require a design change.
