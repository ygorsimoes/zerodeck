# Frontend protocol bindings

`frontend/src/protocol/generated/` is generated from the neutral DTO descriptions in
`contracts/dto/*.json` by the Blood `tools/dto-gen` package (43 DTO files plus `index.ts`). The
golden files are committed; `blood test --engine native tools/dto-gen` fails if any generated file
differs byte-for-byte.

## Regenerate TypeScript types

```sh
blood build dto_gen.main -o /tmp/zerodeck-dto-gen
/tmp/zerodeck-dto-gen
```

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
