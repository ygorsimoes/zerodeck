# Blood catalog and language survey

> [!NOTE]
> This page is a **dated snapshot**, not an enforced CI gate and not a current inventory. The
> original survey (`B28-C-17` and `B28-C-18`) was measured against `main` at `8906fe0`
> (Blood `0.0.26` tree, evaluated against the `0.0.28` catalog, `2026-12-30`); the refreshed
> survey was last collected on `feat/blood-0.0.28` at `e8506a0` (`2026-12-31`). Counts, statuses
> and paths may have changed since then — do not cite them as current state. For current
> workspace membership read `workspace.blood` and `package.blood`; for the current locked
> packages read `package.lock` and `package-licenses.json`; for current test inventory use the
> repository test files. The durable decisions live in the ADRs linked below.

For binding architectural decisions on kept-external and kept-custom boundaries, see
[ADR 0023](adr/0023-tls-and-crypto-boundary.md), [ADR 0024](adr/0024-native-dns-resolver.md), and
[ADR 0025](adr/0025-kept-custom-codecs-and-boundaries.md).

## 1. `std` / `pkg` catalog matrix (`B28-C-17`)

Policy rules cited below reflect `apps/policy/graph.blood` and `apps/policy/graph_sources.blood`.
All `std.*` modules are permitted except `std.crypto`, which is banned across the entire graph.
Every `pkg/*` addition requires a `package.lock` entry (pinned via `blood pkg lock`), a reviewed
`package-licenses.json` entry, and an `allowed_deps` edge in `apps/policy/graph.blood`.

| Domain | ZeroDeck code | Blood `0.0.28` catalog facility | Policy status | Survey status at `e8506a0` (historical) |
|---|---|---|---|---|
| JSON encoding | CLI/daemon/controller JSON output | `std.json.Writer`, `@derive(std.Json)` | Allowed (`std`) | **Adopted** (`apps/cli`, `apps/daemon/filepicker.blood`, `apps/controller/operations_logs.blood`, `apps/policy`) |
| JSON decoding | Manual `std.json.Value` traversal | `std.json.decode<T>`, `Cursor`/`Pull` | Allowed (`std`) | **Partial** — typed decode adopted where DTOs are structured; dynamic wire args stay `std.json.Value` |
| CLI parsing & completions | `apps/cli`, `apps/installer`, `apps/release`, `apps/controller`, `apps/signer`, `apps/policy`, `apps/recover`, `bench` | `std.cli` (`parse_spec`, `parse`, `run`, `report`, `complete` for Bash/Zsh/Fish) | Allowed (`std`) | **Adopted** across CLIs; Elvish/PowerShell completions remain custom because `std.cli.Shell` covers Bash/Zsh/Fish only |
| Terminal / TUI | `packages/terminal` (`caps: []`) | `pkg/terminal`, `pkg/tui`, `pkg/ansi` | `pkg/terminal`/`pkg/tui` require `[Env, ffi]`; `packages/terminal` must stay `caps: []` | **Keep custom** ([ADR 0025](adr/0025-kept-custom-codecs-and-boundaries.md), `EXT-40`); `pkg/ansi` is locked only transitively via `pkg/md` |
| Regex | None (explicit fail-closed parsers) | `pkg/regex` (no `std.regex`) | Not in `allowed_deps` or `package.lock` | **Not needed** |
| OS / FS / Process / Time | Pervasive `std.sys.{Fs, Net, Clock, Process, Env, Stdio}`, `std.os`, `std.path`, `std.time` | Same | Allowed (`std`) | **Adopted**; exceptions documented in ADRs `0023`–`0025` |
| Testing & properties | `*_tests.blood`, `*_property_tests.blood` at package root ([ADR 0027](adr/0027-test-placement.md)) | `std.test`, `pkg/verify` (`test_only: true`), `--fuzz`/`--seeds` | Allowed (`verify` is test-only in `package.lock`) | **Adopted** |
| HTTP server/client | `packages/runtime/gateway_http`, `gateway_fetch`, `bench` | `pkg/http` | Restricted to `bench` and `packages/runtime/gateway*` | **Adopted**; `pkg/otel` is not in `allowed_deps`/`package.lock` |
| Crypto / TLS / hashing | `packages/platform/tls_native`, `packages/lifecycle/trust_crypto`, `packages/platform/hash` | `std.crypto`, `pkg/crypto`, `pkg/bls`, `pkg/jwt`, `pkg/secp256k1`, `pkg/tls*` | **`std.crypto`, `pkg/crypto`, `pkg/bls`, `pkg/jwt`, `pkg/secp256k1`, `tls.io`, `tls.awslc` banned**; only `tls.Tls` / `tls.Disabled` allowed in `gateway_http` and `apps/daemon` | **Keep external OpenSSL 3 + libsodium** ([ADR 0023](adr/0023-tls-and-crypto-boundary.md)); duplicate SHA-256/SHA-1 consolidated into `packages/platform/hash` (`8044f9c`) |
| Non-crypto hashing | CRC-32 in `zip_reader.blood` and checksum tests | `std.hash` (`crc32*`, `blake3`, `xxh64`, FNV, WyHash) | Allowed (`std`) | **Adopted** for CRC-32; SHA-256 stays local because `std.crypto` is banned |
| Sorting & containers | `Vec`, `Map`, `Set` | `std.slice.sort`, `sort_by`, `Vec.sort`, `std.BinaryHeap`, `std.BitSet*` | Allowed (`std`) | **Adopted** where needed; insertion sorts removed during B9/B10 sweeps |
| String / ASCII / encoding | `ascii_lower*`, hex, percent-decode, Base64 | `std.text.*`, `std.enc.*` | Allowed (`std`) | **Adopted** (including UTF-8-safe fix `6b00344` for `B28-C-01`) |
| Compression | `archives/zip_reader.blood`, `apps/release/tar_writer.blood` | `std.compress.{gzip, deflate, zstd}` | Allowed (`std`) | **Adopted** for streaming gzip/deflate |
| TAR archives | `packages/platform/archives`, `apps/release` | `pkg/tar` (pure, `caps: []`) | In `package.lock`, allowed for `archives` and `apps/release` | **Adopted** (`46c8d70`, `20efde1`) |
| ZIP archives | `packages/platform/archives/zip_reader.blood` | `pkg/zip` (whole-buffer only) | Not in `allowed_deps` or `package.lock` | **Keep custom** streaming `pread` reader ([ADR 0006](adr/0006-streaming-plugin-archives.md), [ADR 0025](adr/0025-kept-custom-codecs-and-boundaries.md), `EXT-44`) |
| SemVer & TOML | `apps/release` | `pkg/semver`, `pkg/toml` (pure, `caps: []`) | In `package.lock`, allowed for `apps/release` | **Adopted** (`20efde1`) |
| Markdown scanning | `apps/release/docs_links.blood` | `pkg/md` (pure, `caps: []`, transitive `pkg/ansi` + `pkg/html`) | In `package.lock`, allowed for `apps/release` | **Adopted** (`7599d6f`) |
| ELF symbol floor | `apps/policy/symbol_floor.blood` | `pkg/binfmt` (pure, `caps: []`) | In `package.lock`, allowed for `apps/policy` | **Adopted** (`be8783c`) |
| URL parsing / SSRF policy | `packages/platform/network_policy/url.blood` | `std.url.{parse, parse_view, resolve, origin}` | Allowed (`std`) | **Keep custom** (strict SSRF rejection of credentials, zone IDs, non-canonical IPv4, control bytes) |

### Locked `pkg/*` packages at `e8506a0` (historical)

At the time of the refreshed survey, `package.lock` pinned packages from
`https://github.com/anomalyco/blood.git` at commit
`c3b7430d145ebedb7248e0b92a86780d14c8c211` (`v0.0.28`), with direct entries for `binfmt`,
`http`, `md`, `semver`, `tar`, `tls`, `toml` and `verify`, and transitive entries including
`ansi`, `html`, `schedule` and `tls.io`. That set has changed since (release tooling added
`pkg/git` and its transitive packages, among others).

Do not copy a count or package list from this snapshot. Read the current `package.lock` and
`package-licenses.json`, and let `zerodeck-policy license` (run by `just check-policy` and the
`blood` CI job via `just check-blood`) validate the locked set.

## 2. Language-construct survey (`B28-C-18`)

Comparison between the original audit baseline (`8906fe0`, `2026-12-30`) and the refreshed
line-based scan at `e8506a0` (`2026-12-31`). Both columns are historical snapshots; the `.blood`
file set has grown since and is not counted here.

| Construct | Audit `8906fe0` (historical) | Refreshed `e8506a0` (historical) | Notes |
|---|---:|---:|---|
| `trait` declarations | 0 | 0 | Service interfaces use `needs`/`provide` layers instead of traits. |
| `impl` blocks | 1 | 1 | `packages/contracts/wire.blood:155` (`impl std.Json for WsMessage`, integer `type` discriminator). |
| Generic functions | 1 | 6 | `apps/release/http_api.blood` (`decode_body<T: std.Json>`) plus 5 `Load.*` helpers in `packages/terminal/model.blood`. |
| `@derive(...)` uses | 566 | 615 | Top sets at `e8506a0`: `Eq` (376), `Copy, Eq` (156), `std.Json, Eq` (24), `Eq, Show` (23), `std.Json, Eq, Show` (11), `Copy, Eq, Show` (9), `Eq, Show, Copy` (7). |
| `match` expressions | 5,579 | 6,167 | Includes expression and statement matches after stripping `//` line comments. |
| Wildcard arms (`_ =>`) | 864 (15.5%) | 773 (12.5%) | Ratio fell after targeted enum/match cleanups in B9/B10. |
| `enum` declarations | 265 | 270 | Typed enums used for wire codes, IPC codes, and state phases. |
| `fails {` clauses | 327 | 364 | Typed error effects alongside `Result`. |
| `Result<` uses (`Result<_, str>`) | 1,443 (275) | 1,520 (307) | String-error `Result` remains in CLI/release/policy boundaries. |
| `defer` / `errdefer` | 723 / 0 | 820 / 0 | Cleanup uses `defer`; `errdefer` is not yet adopted. |
| `priv fn` / `pub fn` / bare `fn` | 1,711 / 1,949 / 1,396 | 2,824 / 2,078 / 671 | `priv fn` grew and bare `fn` shrank substantially during B9/B10 visibility sweeps. |
| `pub struct` / bare `struct` | 438 / 88 | 488 / 19 | Most internal structs are now explicitly `pub` or `priv`. |
| `const` declarations | 695 | 881 | Limits and wire constants centralized in `packages/contracts/limits.blood`. |
| `while` / `for` loops | 999 / 1,405 | 1,044 / 1,979 | `for` loops increased relative to index-based `while` loops. |
| Attributes (`@target`, `@repr`, `@timeout`, `@overflow`, `@inline`, `@example`, `@name`) | 6 / 3 / 1 / 7 / 3 / 0 / 2 | 6 / 3 / 1 / 1 / 0 / 0 / 0 | Non-comment declarations; `@overflow` dropped after SHA-256/SHA-1 consolidation into `packages/platform/hash`. |

Takeaway: ZeroDeck intentionally stays conservative with traits and `impl` blocks, relying on
Blood's effect/service system (`needs`/`provide`) for dependency injection. The main trend between
`8906fe0` and `e8506a0` is tighter visibility (`priv fn`), more `@derive(std.Json)`, fewer
wildcard match arms as a share of total matches, and broader adoption of pure `pkg/*` crates where
policy allows them.
