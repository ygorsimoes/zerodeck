# Security Policy

Security is a foundational pillar of **ZeroDeck**. Because `zerodeckd` manages privileged plugin execution, local HTTP/WebSocket endpoints, archive extraction, and Steam CEF injection, we take every vulnerability report seriously.

## Supported Versions

During pre-1.0 (`0.x.y`) development, security fixes target the latest minor/patch release on `main`.

| Version | Supported |
|---|---|
| Latest `0.x.y` / `main` | ✅ Yes |
| Older snapshots | ❌ No |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues or pull requests.**

Instead, report vulnerabilities privately via **[GitHub Security Advisories](https://github.com/ygorsimoes/zerodeck/security/advisories/new)**.

Please include as much of the following as possible:
- Affected crate, component, or route (e.g., `zerodeck-core`, `zerodeck-server`, `zerodeck-py-host`)
- Reproduction steps or a minimal proof-of-concept
- Potential security impact (e.g., path traversal, privilege escalation, Zip-Slip, auth/CORS bypass)
- Suggested mitigation or patch, if available

## What to Expect

- **Acknowledgment:** Within 72 hours of submission.
- **Triage & Assessment:** Confirmation of scope, severity, and remediation plan.
- **Coordinated Disclosure:** A fix is prepared, verified against regression tests, and released before public advisory details are disclosed.

## Security Design Scope

ZeroDeck enforces defense-in-depth across the following areas. Assets, actors, trust boundaries,
mitigations and residual risks are recorded in
[`docs/architecture/threat-model.md`](docs/architecture/threat-model.md).

**In place today** (covered by tests and CI):
- Path-jail canonicalization (`SafePath`): canonicalized paths that cannot escape their root, symlinks included (across plugin `dist/`, `assets/`, `data/`, frontend static bundles, `file://` sideloads, and `FilePicker` roots)
- Atomic settings writes (temp file + `fsync` + rename)
- Zip-Slip (`enclosed_name()`), symlink, size, and `UMask=0077` permission (`0755`/`0644`) checks during archive extraction, with staged atomic swaps and rollback on failed installs/upgrades
- Fail-closed SHA-256 verification for remote plugin archives and `remote_binary` downloads (unless explicitly disabled via `developer.allow_unverified_installs`)
- Out-of-process plugin workers with explicit `uid`/`gid` privilege dropping for plugins without the `"root"` flag
- Root plugins only start from root-controlled trees: before every launch, including automatic restarts, a root daemon checks the plugin tree and its ancestors for uid 0 ownership, no group or world write permission, and no symlinks. The development override `--allow-unsafe-root-plugins` / `ZERODECK_ALLOW_UNSAFE_ROOT_PLUGINS` comes only from the daemon's command line or environment, never from `loader.json`.
- Private plugin IPC over inherited `socketpair()` FDs with sanitized `env_clear()` worker environments (no predictable `/tmp` socket paths)
- Ephemeral auth token (`X-Decky-Auth` / `?auth=`) on mutating, IPC, `/ws` and `/fetch` endpoints, compared in constant time, plus strict `https://steamloopback.host` CORS and loopback `Host` DNS-rebinding protection
- Loopback-only listener by default: `zerodeckd` refuses to bind a non-loopback address unless started with `--allow-non-loopback` / `ZERODECK_ALLOW_NON_LOOPBACK`, because the `Host` check can be spoofed by a remote client and `/auth/token` would then hand out the token (and with it plugin installs). The container image sets the opt-in because it must bind `0.0.0.0` inside the container; publish its port on `127.0.0.1` only
- SSRF-hardened outbound HTTP policy (`OutboundHttpPolicy` + `CheckedHttpClient`): blocks loopback and link-local/metadata addresses (including DNS-rebinding pinning, IPv4-mapped IPv6 forms, and up to 5 redirect hops), strips sensitive headers across cross-origin redirects, and blocks hop-by-hop / auth `X-Decky-Header-*` translations on `/fetch`
- Fuzzing of the untrusted-input parsers (WebSocket frames, worker IPC, manifests, ZIP extraction): 30 s per target on every pull request and 5 min per target nightly with a persistent corpus
- Root-only behavior (privilege drop, worker reaping on daemon death, root plugin ownership) exercised in CI by a dedicated root container with minimal capabilities
- Supply chain: `cargo-deny` license, advisory and source policy (`deny.toml`); GitHub Actions pinned by commit SHA and audited with `zizmor`; toolchain binaries pinned by SHA-256; release images and tarballs ship with signed build-provenance attestations and an SBOM
- CEF isolation: loopback-only debugger and WebSocket validation, a `Runtime.evaluate`-only CDP allowlist, daemon/context/attempt-bound confirmations, heartbeat expiry and safe mode that never gates `/healthz` or `/readyz`
- QAM enable/disable/reload actions never change a plugin's `"root"` flag; privileged execution still requires the manifest flag and a root-controlled `PRIVILEGED_PATH`

The default `~deck/homebrew/plugins` remains usable for unprivileged plugins. To run privileged
plugins, the operator must configure a root-controlled `PRIVILEGED_PATH`; the daemon does not
automatically promote existing plugins or move user data. Privileged plugin code is installed,
replaced and removed only by the root-only `zerodeckctl adopt-plugin` command with a verified local
archive; the authenticated UI receives `PluginAdministrationRequiredError` for those operations and
can still enable, disable and reload adopted plugins.

**Planned** (see the [roadmap](README.md#roadmap)):
- Native Steam QAM tab integration
