# Fuzzing in ZeroDeck (Blood)

The legacy Rust `libFuzzer` / `cargo-fuzz` workspace (`fuzz/Cargo.toml`, `fuzz/fuzz_targets/*.rs`)
was removed in block 15 of the Blood migration. Fuzzing now uses Blood's built-in seeded VM fuzzer:

```sh
just fuzz packages/runtime/ws_session 60
just fuzz packages/platform/archives 60
just fuzz-all 30
```

Or directly inside the pinned Blood image:

```sh
blood test --fuzz 60s packages/runtime/ws_session
blood test --fuzz 60s packages/platform/archives
```

The nightly workflow (`.github/workflows/fuzz-nightly.yml`) runs `just fuzz-all 300` and uploads
`.blood/fuzz-logs/**` (including `--replay` tokens on failure).

## Former Rust fuzz target mapping

| Former target | Purpose | Blood replacement |
| --- | --- | --- |
| `ws_client_message.rs` | Arbitrary `/ws` client frames never crash the parser | `packages/runtime/ws_session` (`properties_tests.blood` via `blood test --fuzz`) and `packages/contracts` (`contracts_property_tests.blood`) |
| `ipc_from_worker.rs` | Untrusted plugin worker IPC lines never crash the parser | `packages/contracts` (`contracts_property_tests.blood`) |
| `manifests.rs` | `plugin.json` / `package.json` parsing and derived flags | `packages/runtime/plugins` and `packages/contracts` tests |
| `zip_extract.rs` | Arbitrary archives never escape destination or leave staging debris | `packages/platform/archives` (`zip_reader_tests.blood` fuzzed path-jail test via `blood test --fuzz`) |
