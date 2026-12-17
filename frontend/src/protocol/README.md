# Frontend protocol bindings

`frontend/src/protocol/generated/` is generated from the public wire DTOs in
`crates/zerodeck-protocol` with `ts-rs` 12 behind the optional `ts` cargo feature. The normal/release
Rust dependency graph does not include `ts-rs`.

## Regenerate TypeScript types

```sh
ZERODECK_UPDATE_TS_BINDINGS=1 cargo test -p zerodeck-protocol --features ts --test ts_bindings --locked
```

The generator uses `Config::with_large_int("number")` so every wire `u64` becomes TypeScript
`number` (matching the JSON wire format; no wire change) and `Config::with_import_extension(Some("ts"))`
for explicit ESM imports. JavaScript cannot represent all `u64` values exactly, so the runtime parsers
in `validation.ts` reject any integer outside the IEEE-754 safe-integer range
(`Number.isSafeInteger`) before UI state sees it. UUIDs generated through `uuid-impl` are `string`.
The generated `index.ts` barrel is emitted by the same test, and running the test without
`ZERODECK_UPDATE_*` fails if committed files are stale. The exporter prepends
`// biome-ignore-all format` so the generated files stay clean under the repository's Biome check
without changing their generated content.

## Regenerate Rust-serialized fixtures

```sh
ZERODECK_UPDATE_PROTOCOL_FIXTURES=1 cargo test -p zerodeck-protocol --test wire_dto --locked
```

Fixtures live in `frontend/tests/fixtures/protocol/` and are serialized by the Rust DTOs. TS tests
consume those files for valid/invalid responses, `{}` rejection, unknown enum handling, unsafe `u64`
rejection and static plugin-summary compatibility.

## Runtime validation

`validation.ts` provides `ProtocolValidationError` and parsers for `SystemStatus`, `AdminPlan`,
`AdminOperation`, `AdminAction`, `ReleaseTarget`, `AdminCheckResult`, `UpdateStatus`/installed,
`AdminCancelResult`, `PluginSummary`/`PluginState`, health entries and CEF status replies. Parsers
check full nested shape, closed enums, required fields, optional/null fields, schema versions and
JavaScript-safe integers. Unknown plugin states are rejected, never coerced to `Running`.
