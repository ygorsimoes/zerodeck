# Frontend protocol bindings

`frontend/src/protocol/generated/` is generated from the neutral DTO descriptions in
`contracts/dto/*.json` by the Blood `tools/dto-gen` package (43 DTO files plus `index.ts`). The
golden files are committed; `blood test --engine native tools/dto-gen` fails if any generated file
differs byte-for-byte.

## Check and regenerate TypeScript types

Run from the repository root (Docker is the default; set `ZERODECK_NATIVE=1` to use host Blood
`0.0.24`):

```sh
just check-protocol
just update-protocol
```

`just check-protocol` builds `tools/dto-gen`, regenerates all 44 files into `.blood/dto-gen-out`,
asserts that both `.blood/dto-gen-out` and `frontend/src/protocol/generated` contain exactly 44
`.ts` files (43 DTO files plus `index.ts`), and diffs them byte-for-byte against the committed
goldens; it fails on any drift and is also part of `just check` and `just check-blood`.
`just update-protocol` runs the same generator and copies `.blood/dto-gen-out/*.ts` over
`frontend/src/protocol/generated/` after deleting old `.ts` files, so commit the regenerated files.

The generator reads `contracts/dto/*.json` and writes `contracts/dto` output to
`.blood/dto-gen-out` by default. Every wire `u64` maps to TypeScript `number` (matching the JSON
wire format; no wire change) and imports use explicit `.ts` extensions. JavaScript cannot represent
all `u64` values exactly, so the runtime parsers in `validation.ts` reject any integer outside the
IEEE-754 safe-integer range (`Number.isSafeInteger`) before UI state sees it. UUIDs are `string`.
The generated `index.ts` barrel is emitted by the same generator, and regenerated files carry the
`// biome-ignore-all format` header so they stay clean under the repository's Biome check.

## Fixtures

Fixtures live in `frontend/tests/fixtures/protocol/` as checked-in JSON vectors. TS tests consume
those files for valid/invalid responses, `{}` rejection, unknown enum handling, unsafe `u64`
rejection and static plugin-summary compatibility; the Blood contract tests
(`packages/contracts/contracts_tests.blood` and `parity_tests`) cover the same DTO shapes and
byte-exact frames.

## Runtime validation

`validation.ts` provides `ProtocolValidationError` and parsers for `SystemStatus`, `AdminPlan`,
`AdminOperation`, `AdminAction`, `ReleaseTarget`, `AdminCheckResult`, `UpdateStatus`/installed,
`AdminCancelResult`, `PluginSummary`/`PluginState`, health entries and CEF status replies. Parsers
check full nested shape, closed enums, required fields, optional/null fields, schema versions and
JavaScript-safe integers. Unknown plugin states are rejected, never coerced to `Running`.
