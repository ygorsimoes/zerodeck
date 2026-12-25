# Blood Idioms and Package Layout for the ZeroDeck Migration

Research companion to `zerodeck-blood-analysis.md`, checked against Blood `0.0.22` (`#22a8a91f`). `blood:` paths refer to that tree (`/root/zd-analysis/blood` in this workspace). It records what the language docs recommend, where ZeroDeck's draft and Blood code diverge, and the rules the port should follow. No runtime code changes here.

## 1. Package structure

One `package.blood` per package; `workspace.blood` groups members (`members`, `grants`, `toolchain`, optional `default`). Only `name` is required; names use up to 128 ASCII letters, digits, `_`, `-`, `.` with each dot part starting with a letter or `_`. `.Blood` resolves at the compiler release tag; `.Path { path }` names a workspace folder; `.Git` pins a commit; `package.lock` pins fetched contents (`blood:docs/guide/packages.md`, `blood:docs/blood-defaults.md`).

Recommended layout (`blood:docs/blood-style.md`, `blood:docs/guide/style.md`):

- Match real boundaries: `Package { name: "ui.desktop" }` in `pkg/ui/desktop` with `namespace ui.desktop`. A child `package.blood` exists only across a capability, FFI or optional-dependency boundary; independent nouns stay flat (`http`, `toml`, `regex`), never umbrellas (`pkg/text/toml`). Plain internal folders keep the parent namespace, carry no manifest, and avoid `util/`, `misc/`, `helpers/`, `common/`, stutter (`foo/foo.blood`) and catch-alls. Aim for ~15 non-test files per folder: CI warns at 41–60 and fails above 60; split by concepts, not line counts. Fold 3+ `x_*` files into `x/`.
- Apps/tools use kebab-case directories and package names with a snake_case source namespace/entry (`apps/blood-loc`, `entry: "blood_loc.main"`), and `main` lives in `main.blood`. Tests are sibling `*_tests.blood` files in a `"tests"` batch. Without `batches`, test files get their own batch that builds skip; with `batches`, declare `Batch { name: "tests", marks: [.Test, .Leaf], include: [...] }` and the first matching batch claims the file. `unloaded` excludes files/fixtures from loading and testing (`blood:pkg/watch/README.md`; `blood:docs/guide/packages.md`).
- Manifests also carry `caps`, `test_caps`, `deps`, `test_deps`, `grants`, `ffi`, `batches`, `unloaded`, `version`, `src`, `trust`. `test_caps` adds capability access for tests; a workspace dependency's coverage includes your `test_caps` for `test_deps` (`blood:docs/guide/packages.md`).

**ZeroDeck delta.** Names are flat snake_case, not dotted capability children (`journal_fs` over pure `journal`, `storage_pure` over `storage`), and app package `cli` has entry `zerodeck_cli.main` (`apps/cli/package.blood`), unlike the doc's matching folder/package/entry convention. Decide dotted names (`journal.fs`, `storage.pure`) and app names (`zerodeck-cli` with `zerodeck_cli.main`) before adding more files, or the rename spreads through the graph.

## 2. Effects and capabilities

Signatures put the return type first: `fn f(x: T) -> U needs { S } fails { E }`. `needs { .. }` names services/bundles the body uses (never a layer, value or fn); `fails { .. }` is a closed set of error types satisfying `Discard`; a missing failure is `unhandled_failure`. `fail .Variant` infers the type from the unique variant; `?` propagates and `??` defaults; `try { .. } catch` maps variants while `try f()`/`try { .. }` without `catch` produces `Result`. Catch guards are pure read-only; cover every failure or end `_ => ?`/`_ => v`; never silently discard catch-alls (`blood:docs/guide/effects.md`). `defer` runs on fallthrough, `return`, `?`, `fail`, `break`, `continue` in LIFO order; `errdefer` runs only on failure and cannot fail. **Traps skip both**, and cleanup errors must be handled before returning a linear value or the compiler reports `linear_not_consumed`/`jump_out_of_defer`.

`main` and tests are roots that own `provide { L } { .. }`; `main` leaves what it provides out of `needs`, and helpers can only use authority wired at a root. Providers sort deps and drop stateful layers LIFO; wrapping layers stack left to right above the base. A layer may take `view`/`move` state, declare `fails`, bind `let` steps and register one direct call in `defer`/`errdefer`, but parameters cannot be `mut`. `main` gets a service's `default` layer only when it is stateless, parameterless, non-generic, cannot fail and fits grants. Tests name the layer (`provide { std.sys.Clock.Fixed } { ... }`); fresh state comes from `MemFs`, `Clock.Test`, `Env.Test`, `Stdio.Capture`. `Shared<Mutex<T>>` auto-releases at `provide` exit unless holding raw handles/`?Discard` (`blood:docs/blood-style.md` §3, `blood:docs/guide/effects.md`).

Capabilities (`blood:docs/guide/packages.md`, `blood:docs/blood-defaults.md`): without `caps`, `needs` is the ceiling; with `caps`, only the listed subset of `.Fs .Net .Process .Env .Stdio .Tty .Clock .Random .Db .Scheduler` is allowed (`[]` allows none). Fetched packages get nothing by default: a direct dependency gets its `Dep { caps }`; a transitive dependency needs a root `Grant { via: ["http", "tls"], caps: [...] }`. Grants live in `workspace.blood` (or root `package.blood` without a workspace); grants inside a fetched package do not count, and its `test_deps` are not fetched. C code also needs `ffi`, `allow_ffi: true` on `Dep`/`Grant`, and exact `allow_callbacks` names for `@export`/`@c_fn` (`blood:docs/guide/ffi.md`).

**Do not use `needs` in domain code.** Keep transformations pure, pass inputs as parameters, and keep reads/cache writes/OS facts at adapters (`blood:docs/blood-style.md` §3). Pure packages declare `caps: []` and no `needs`; only main/tests `provide`, and only adapters hold E/S capabilities. `trust`, `journal`, `backup`, `replay`, `ws_session`, `steam` and `steam_bundle` already follow this. The exception is `gateway_http`: its manifest lists `[.Clock, .Fs, .Net, .Process, .Random, .Scheduler]` only because workspace coverage requires mirroring `pkg/http`'s declared caps, though its code uses only Net/Clock. Move `pkg/http` behind one transport adapter package and keep routing/auth/policy in a smaller-capability package. Also treat `caps: []` + `ffi` (`platform/notify`) as a manifest statement, not a sandbox: `allow_ffi` runs trusted native code with all process rights (`blood:docs/blood-defaults.md`, “What a package may do”).

## 3. Minimal FFI

FFI is a package boundary, not a kernel facility. Declare exact symbols and build links in the manifest (`blood:docs/guide/ffi.md`):

```blood
Package {
    name: "processes"
    ffi: Ffi {
        symbols: ["zc_spawn", "zc_wait_kill"]
        linux: Link { c_sources: ["spawn.c"] c_flags: ["-std=c11", "-Wall", "-Wextra", "-Werror"] }
    }
}
```

`Ffi.{common,macos,linux,windows}` are `Link`s with `c_sources`, `include_dirs`, `c_flags`, `libs`, `lib_dirs`, `frameworks`, `ld_flags`. `symbols` matches exact names or a trailing `*`; Objective-C selectors/classes and `"_Block_copy"` are listed, and `"@indirect"` is never matched by `*`. Only `std.os.Libc` needs `Ffi {}`. External dependencies using FFI, even indirectly, need `Dep { allow_ffi: true }` or a root `Grant { via, allow_ffi: true }`; callback exports require exact `allow_callbacks`. A root may `provide` a direct dependency's C service without its own `ffi` block only from a `main` or test body (not a helper/closure/fork) and not for `@indirect`, `std.os.Libc`, `std.Unsafe`, the root's own C code, `test_deps`, dependencies of dependencies or another package; those need an `ffi` block (`blood:docs/guide/ffi.md`, `blood:docs/blood-defaults.md`).

Imports use `extern service Name { fn op(p: T) -> R = "c_symbol"; }`. Keep it `priv` and expose a `pub bundle` (the pattern in `packages/platform/processes/spawn.blood` and `platform/notify/notify.blood`), with `@target(os = "linux")` where applicable. ABI rules (`blood:docs/guide/ffi.md`):

- `[T]`/`mut [T]` cross as `(ptr, size_t)`; `@ptr [T]`/`Option<[T]>` as a flat `T *` (`None` → `NULL`). `(NULL, 0)` is empty; `(NULL, n > 0)` traps. No slice returns: return `Ptr<u8>` plus a `mut u32`, or pack a `u64`.
- Flat `@repr(C)` structs/tagged enums pass `s: S` as `const S *`, `mut s: S` as `S *`, and `move s: S` by value; `@repr(transparent)` passes by value unless `mut`; returns are by value. Unions/tagged enums with inaccessible private fields need `std.Unsafe`.
- `std.ffi.CStr` is NUL-terminated `const char *`; `c"..."` is static; `from_str`/`from_bytes` need `std.mem.Arena` and fail `std.Malformed` on an embedded NUL. A null `CStr` traps on entry, so use `Option<CStr>` when nullable.
- `std.ffi.{Ptr, MutPtr}`: `raw`, `null`, `is_null` are safe; `from_raw`, `read`, `write` and pointer arithmetic need `std.Unsafe` (local `ffi` only). `CSize.from_u64`/`to_u64` convert sizes; `fails { std.os.Errno }` turns a negative result into errno.
- `@export`/`@c_fn` are non-generic, cannot fail, and declare `needs` only for non-`@indirect` extern services. Only `@c_fn` marked `signal_safe: true` can be a signal handler. Native staticlib/cdylib entries return zero on a trap; read `blood_last_trap_code()` immediately on the same thread.

**ZeroDeck delta.** `processes/spawn.blood` and `platform/notify/notify.blood` already use this small shape: explicit symbols, `@repr(C)` request/result shapes, slice pointer/length pairs or `CStr`, private extern service plus public bundle. Keep `ffi` limited to those adapters, keep `std.Unsafe` inside them, and do not add pointer arithmetic to callers. Correct the `notify` comment that `caps: []` makes the adapter least-authority: under `allow_ffi` its safety comes from symbol/grant review, not caps.

## 4. Concurrency and cancellation

Task code declares `needs { std.tasks.Tasks }`; `main` omits `Tasks` from its own `needs` and provides `PoolTasks` (`main` or tests) when OS threads are wanted. A pool runs inline at width 1 or on `wasm32`. `blood test --engine vm` supplies `std.tasks.Tasks.Deterministic` over fibers; add `std.tasks.SimClock` for virtual time. Native deterministic forks run inline (the first `race` arm can beat a shorter sleep), and `SimClock` stays at zero while skipping sleeps; `std.tasks.sleep` can block (`blood:docs/guide/concurrency.md`).

- `scope { ... }` joins children at exit; `scope(max_concurrency = N)` takes a literal `N` (use `std.tasks.for_n_bounded` for runtime limits). `fork { expr }` yields a linear `Task<T, E>`; consume it with `Task.join(move t)`, `Task.join_ok(move t)` when it cannot fail, or `Task.cancel(move t)`. `all` cancels siblings and joins on first failure; `race` cancels siblings on first result; `race_ok` waits for first success or first error.
- `with_timeout(d) { ... }` cancels, joins and fails `std.tasks.Timeout` (`d <= 0` fails immediately); blocked work needs a concurrent `Tasks` implementation to observe cancellation. Scope tokens and `CancelSource` wake `sleep`, `CancelToken.wait`, `WaitFlag.wait_cancel`, `Channel.recv`/`send` and (except VM fibers) `wait_any`; they do **not** wake `Semaphore.acquire` or `Latch.wait` (use `_timeout`).
- CPU parallelism: `Tasks.width()`; `par_map` preserves order; `par_for` visits every item even when cancelled; `par_map_dynamic` work-steals; `par_for_chunks_mut` passes `(chunk_index, disjoint mut slice)` and traps on `chunk_len == 0`. Workers reach only `shareable` services/state (`Mutex`, `Atomic`); channels, locks and most `std.sys` I/O lend the slot while threads remain, while most `std.os` calls, `Bytes.read_from_fd` and C calls do not.
- `std.sync.Mutex<T>` is a linear zero-heap lock: `new(move v)`, `with { mut v => ... }` (borrows without `mut`), `into_inner(move m)`. Re-entry/poison traps; a failure inside unlocks. `Shared<T>` is linear atomic RC: `new`, `share` inside `fork`, `with`, `new_mutex`, `with_mutex` (forwards `fails`), `try_with_mutex`; release with `Shared.release`/`release_mutex`/`release_with`. `Channel<T>` is a linear MPMC FIFO (`T: ?Discard + std.Portable`), `new(cap)` with `0` unbounded; `try_send` returns `.Full { item }`/`.Closed { item }` without copying, `send` blocks, `recv` fails `ChannelClosed`; `close` wakes waiters while drains run via `release`, `close_drain` or `into_vec`; `Sink.close` closes all producers. Close inputs before joining, and bounded outputs before joining blocked senders.

The documented service pattern is one I/O reactor thread (`std.sys.Poller`; epoll/kqueue/WSAPoll; `pkg/http`'s `Client.Reactor` uses one poller) plus a bounded worker pool for mutations (`WorkerPool` requires `Tasks`; `blood:pkg/http/README.md`). Keep locks out of I/O and callbacks, keep critical sections short and infallible, and put `with_timeout` around waiting for a result, never around work already started.

**ZeroDeck delta.** The proposed “1-thread reactor + fixed `PoolTasks` + bounded `Channel`” model matches the docs. `gateway_http/ws_loop.blood` already owns one `Poller`, uses `Shared<Mutex<Vec<QueuedDetach>>>` for the detach hand-off and releases it with `Shared.release_with`. Make three rules explicit in review: never hold a `Mutex` across I/O/await (a trap kills the process, not just a request), close channel inputs before `Task.join`, and provide `PoolTasks` plus a concurrent scheduler in tests that expect `with_timeout` to cancel blocked work. Because traps cannot be caught, do not rely on “a failure unlocks” as error recovery for untrusted input.

## 5. Derived JSON and the DOMs

`@derive(std.Json)` reads/writes structs and enums; options are set with `@std.Json(..)` on the header, field or variant (`blood:std/json.blood`; `blood:pkg/http/README.md` shows the common shape):

```blood
@derive(std.Json, std.Eq)
@std.Json(rename_all: "camelCase", deny_unknown_fields: true)
struct Note { id: u64, note_text: str, labels: Vec<str> }

@derive(std.Json)
@std.Json(tag: "type")
enum Event { Added { id: u64 }, Removed { id: u64 } }
```

The `0.0.22` `std.json.Attrs` docs actually provide (`blood:std/json.blood`): `rename_all` (struct fields or enum variant names), `rename_all_fields` (enum header only: variant fields), `rename` and `alias` (wire names; `alias` is not allowed on variants or flattened fields), `default`, `omit_empty`, `flatten` (inline a struct field's keys), `raw` (a `str` holding one JSON value as raw text, validated on read/write), `transparent` (single-field struct encoded as its sole field), `tag` (internally tagged enum, `{"type":"Wire",...}`) and `deny_unknown_fields` (header only). There is **no `untagged` attribute in 0.0.22**: an enum without `tag` is externally tagged (`{"Variant":{..}}` or `"Variant"`). `untagged`/adjacent tagging needs a hand-written `impl std.Json` or wrapper DTO. `flatten` refuses `deny_unknown_fields` targets, linear/recursive/transparent structs and `std.*` structs; `tag` and `deny_unknown_fields` have similar restrictions.

Derived semantics (`blood:std/json.blood` `std.Json` docs): a missing field uses its default (or `.None` for `Option`; otherwise required fields fail); unknown keys are skipped by default (and count toward depth); a recognized field given twice **fails**; a wrong type fails even when the field has a default; a `()` field is omitted and never required; named-less variant fields use `"0"`, `"1"`; struct keys are emitted in declaration order.

DOM traps:
- `std.json.Value` is an owned tree keeping member order, duplicates and exact number text (`std.json.Number { text }`): equality includes member order and the exact lexeme, so `1`, `1.0`, `1e0` and `-0` are distinct. `get`/`get_view` are last-key-wins; `get_first_view` is first-key-wins; `Value.get`/`at` clone on a hit (`blood:docs/guide/traps.md`). The writer validates the number grammar and emits `null` for invalid text; parse numbers with range care and respect the TS/JS 53-bit integer boundary.
- `std.json.Doc` is a parse-once flat arena tape. `Doc.parse`/`parse_bytes` keep input spans zero-copy (the document must not outlive the input; `parse_into` copies/reuses), `parse` trusts `str` UTF-8 while `parse_bytes` validates `[u8]`; lone surrogates default to `Replace`, pass `ParseOptions { surrogates: .Reject }` to refuse. `DocNode.get` is last-key-wins like `Value`, while `DocNode.fields` and `Cursor`/`Pull` are source-order (`Cursor` lookup is first-key-wins). Integers/finite floats are stored inline, but overflow, underflow and out-of-range numbers are raw lexeme nodes: read exact text intentionally instead of assuming an `f64` round trip. `std.json.Framer` splits chunked input into validated top-level values.
- `std.Map<str, T>` emits dense map entry order, not sorted (`remove` swaps the last entry into the hole). `serde_json` without `preserve_order` sorts object keys; Blood derived records/`Value` preserve declaration or source order. Byte-for-byte parity therefore needs explicit sorting (as `packages/runtime/replay/dedup_key.blood` does) or golden fixtures.

**ZeroDeck delta.** Persistence codecs (`journal`, `trust`, `backup`, `recover_reader`, host manifests) deliberately write compact JSON by hand with fixed field order to match Rust bytes; keep that for signed/byte-exact documents. Update analysis §6.1 before deriving DTOs broadly: `untagged` is not available, a duplicate recognized field **fails** in derived codecs (analysis said last-wins for DTOs), and `Value` keeps duplicates while lookups are last-wins. Freeze the differential corpus for `1`, `1.0`, `1e0`, `-0`, duplicate/missing/unknown keys and 53-bit boundaries.

## 6. Tests and verification

Tests live in sibling `*_tests.blood` files and may `provide` layers and use `?`. `test "name" { ... }`; `test "name" (seed: u64)` runs seeds `0..7`; `mut t: std.Tape` enables VM shrinking and native replay uses `std.tape.fresh(seed)`. Test layers are fresh per `provide`: `std.sys.MemFs` (also owned `MemFs.new()` with `write`, `read_text`, `list`, `remove_tree`), `TempDir` (linear disk: `new`, `with_prefix`, `new_in`, `join`, `close`/`keep`), `Clock.Test`/`Clock.Fixed`, `Env.Test`, `Stdio.Capture`/`Null`/`BrokenPipe`/`Full`, `Random.Fixed`, `Fs.Empty`, steered through matching `*Control` types (`blood:docs/guide/testing.md`). `pkg/tui`'s `TestApp` follows the same headless pattern for frames; `pkg/jsonrpc`/`pkg/proto` exercise borrowed zero-alloc views and byte-exact vectors, and `pkg/tar` uses incremental chunk draining rather than whole-buffer fixtures.

`pkg/verify` is the proof layer (`blood:pkg/verify/README.md`):

```blood
test "zigzag" {
    verify.property(seed: 494, trials: 200) { mut t =>
        let bits = t.draw<u64>()
        zigzag_decode(zigzag_encode(bits)) == bits
    }
}
```

- `verify.property`/`verify.check` run tape properties with ShortLex shrinking and `replay:`/`regress:`; `verify.compare` shrinks differential failures. `Model<S, A>` (`init`, `actions`, `step`, `check`) bound once with `verify.spec<M, S, A>(model)` drives `explore`/`liveness`/`conform`/`refine`/`linearizable`/`campaign`/`sweep`/`walk`; `try_*` returns raw outcomes while asserting shells assert `Proof` or `BreakVerdict`. `Proof` is `Proved`, `Bounded`, `Sampled`, `Violated` or `Unknown`; only `Proved` (or `Sampled` where allowed) counts, never `Bounded`. `verify.breaks(...)` is the fail-first mutation gate (`assert_caught`).
- CLI flags (`blood:docs/guide/testing.md`): target files run sibling tests and 1-hop callers (`--all-reaching` widens); `-k` filter/`--list`; `--seeds START:COUNT`/`--seed` (not with named plain tests or fuzz/replay); `--fuzz N|Ns`; `--replay TOKEN` (the test must have the exact root name and take `(seed: u64)`, optionally trailing `mut t: std.Tape`); `--trace TEST|TOKEN`; `--engine vm|native`; `--dev`/`--release`; `--guard` rejects `--fuzz`; no matching tests exits 2. Sanitizer builds support `--asan`, `--tsan`, `--ubsan` one at a time (`blood:docs/compiler-workflow.md`); `--asan` skips the freed-block cache and `blood test --tsan` sets `BLOOD_RT_NOCACHE=1` (`blood:docs/blood-defaults.md`). Put runtime `@budget(max_heap_allocs: 0)` on a private test wrapper, not a hot leaf (`blood:docs/guide/perf.md`).

**ZeroDeck delta.** `ci-status.md` reports 394 listed tests, but none use `verify`, seeded roots, `--fuzz`, `--replay` or sanitizers; `window_tests.blood` and `activation/package.blood` defer `verify` because `pkg/verify` is not cached in the pinned offline dev image. Fix that cache/toolchain gap before adding more parity code. Storage tests already use `MemFs`/`TempDir` well; extend that (`Clock.Test`, `Env.Test`, `Stdio.Capture`) to journal, trust, backup, host, admin, replay, ws_session and DTO codecs. Add model/property suites for durable invariants (trust never retreats, window 299/300/301 and 899/900/901, mutation not re-executed after replay, ACK removes only its own completion). Every property needing `--replay` must be a top-level `test "..." (seed: u64)`.

## 7. Style and naming

From `blood:docs/blood-style.md`, `blood:docs/guide/style.md` and `blood:docs/guide/naming.md`:

- Keep only words that inform: omit `;`, `let mut` (plain `let` is mutable), binder types/generic arguments/numeric suffixes fixed by context, and dot-call receivers (`s.len()`, `names.sort()`). Write `.Some(v)`/`.None`/`.Err(e)` when the type is known, use leading-dot patterns and `if x is .Some(v)` for one case; name closed enum arms (no wildcard dispatch). `for x in xs` borrows, `for x in mut xs` edits, `for x in move xs` consumes, `match move x` hands ownership on. There are no imports: use full paths or `@prelude` names; type aliases refine values (`type Percent = u64 where self <= 100`) and trap on violation (`blood:docs/guide/language.md`).
- Ownership is visible at call sites: parameters borrow by default; write `mut`/`move` arguments (`f(mut x)`, `f(move v)`), never hide `move`/`clone`. Do not write `let mut`. Clone ladder: borrow first (`v[i]`, `get_view`, `get_view_str`), then `move` into a single-caller sink, then `.to_owned()`/`.to_vec()` from a view, and only then `.clone()` for an owned duplicate (`blood:docs/guide/ownership.md`, `blood:docs/guide/traps.md`). Reuse `Vec`/`Bytes` with `clear()`/`truncate(0)`.
- Naming: `snake_case` files/functions/fields, `UpperCamel` types/variants, kebab-case app folders/packages, `*_tests.blood` tests. Methods are `T.f(t: T, ...)` (first parameter), constructors `T.new`/`T.from_*`/`T.open`; `as_*` borrows another view (no `to_*` twin; `.to_owned()` to copy), `to_*` returns an owned value, `into_*` consumes and reuses storage, `from_*` constructs/validates (may fail `fails`; never add `try_from_*` for validation). `try_*` is only for immediate non-blocking/non-growing attempts (`try_send`, `try_with`, `Vec.try_push`), not ordinary parsers. `with_*` borrows a `Copy` receiver and consumes an owning one; `take`/`pop`/`remove` follow the lexicon; builders end in `finish`; predicates are `is_*`/`has_*`/`contains`; use `len()`/`capacity()`. Spell out `Options`, `Config`, `Context` and `Error`; errors are bare package names such as `sql.Error` (never `*Err`), shared-field errors use `kind: Error.Kind`; a type's helpers are `Owner.Companion`; never add file-scope prefixes (`osw_`, `dm_`).
- Visibility: write `pub` on exports and exported fields and `priv` on hidden ones today; sibling files in a package share private lookup, but a private companion method is file-local. One qualified name per package; no duplicate names across files. `///` docs explain contract/invariant/range/order/ownership, not restate names; tests are sentences with one assert per fact, real data and defaults before literals (`blood:docs/blood-style.md` §§7–9).

**ZeroDeck delta.** Most code follows basic syntax, but a cleanup pass is needed before more code is written: ~60 public functions return `Result<T, E>` where the docs prefer `fails { E }` with `?`/`??` (e.g. `journal.parse`, `trust.parse`, `backup.parse`, `SafePath.new`/`resolve`/`open`, `GenerationLayout.open`); package errors use `JournalError`, `BackupError`, `PlatformError`, `BootError`, `ManifestError`, `RequestError`, `ScopeError`, `DedupError`; 19 `Enum.as_str(...) -> str` helpers are the retiring copying-`as_str` form (use `to_str` or return a borrowed `view str`); trailing semicolons remain after block expressions (`};` in `admin/window.blood`, `activation.blood`); and free helpers such as `platform_error_message`/`layout_error_message` should move onto their error type to avoid stutter. `@derive(Copy)` belongs on small `Eq` value records; the lint warns above 64 bytes.

## 8. Traps and gotchas

Compile-time refusals (`blood:docs/guide/traps.md`): no `/* */` comments; only `//` and `///`; `region`/`recur` need `r#`; parenthesize trailing-brace closures in `if`/`while`/`for`/`match` headers; loops must end every path in `continue(..)`/`break`/`return`; no `let mut`; no `as` (write `.to_u64()`, `.to_i64()`, `.to_u8()` etc.); no arithmetic operator overloads (only `==`/`!=` via `std.Eq` and comparisons via `std.Ord`); no bare `Some(x)`/`Ok(x)`; no range/slice patterns; no imports; second-class closures cannot name failures and cannot be stored in locals/fields; `blood check`/`test`/`build` exit 2 outside a project and `--frozen` needs an accepted head.

Runtime traps (`blood:docs/guide/traps.md`, `blood:docs/blood-defaults.md`, `blood:docs/guide/perf.md`): checked `+ - *`, unary `-`, shift counts and division trap (`integer_overflow`, `shift_out_of_bounds`, `division_by_zero`); `@overflow(wrap)` wraps arithmetic and masks shifts, but `/ 0` and `MIN / -1` still trap, and release builds keep checks. Integer conversions never trap: out-of-range values wrap; clamp first (`std.num.max`, `std.num.clamp`). Floats clamp at type limits and NaN converts to 0. Bounds checks (`v.get(i)?`), contracts (`requires`/`ensures`), `assert`, ownership faults (`empty_read`, `use_after_free`, `double_free`, `change_under_view`) and `@budget` overruns all trap. Traps exit 101 on native programs, print `blood trap: <code>` in tests, and **skip `defer`/`errdefer`, graceful drain and cleanup**; a trap in an HTTP handler or pool worker takes the whole process down (`blood:pkg/http/README.md`). There are no guaranteed tail calls; use `loop` + `continue(...)`.

Other traps: `Mutex` re-entry/poison traps; unseeded `std.Map`/`Set`/`OrderedMap` can be made quadratic by hostile keys (`std.SecureMap` for untrusted keys); large `@derive(Copy)` structs (>64 bytes), value copies, `Vec.remove(0)` in loops and `.clone()` on hot paths are flagged/reviewed; `Map.get`/`Vec.get`/`std.json.Value.get` clone on a hit, while `buf.get` borrows and traps; `@budget` runtime checks can block inlining; `pkg/tls` and `std.crypto` are explicitly unaudited pre-alpha and must not enter production paths without the native TLS/crypto decision in the analysis; `BLOOD_CPU` defaults to x86-64-v3 on x86-64, and map order/memory caches are runtime defaults to verify in CI. `blood test --fuzz` runs on the VM, not libFuzzer; combine it with corpus/replay and sanitizer builds.

## 9. Final checklist: 10 rules for ZeroDeck Blood code

1. **Pure domain packages declare `caps: []` and no `needs`; only adapters touch Fs/Net/Process/Clock; `main` and tests are the only `provide` roots.** (effects.md, blood-style.md §3)
2. **Do not widen a domain package's `caps` to satisfy a dependency; split the capability/FFI boundary into its own package with explicit caps and `Dep { caps }`.** (packages.md, style.md)
3. **FFI lives only in small adapter packages with exact `ffi.symbols`/`Link`, declared `allow_ffi`/`allow_callbacks`, slice/`CStr`/`@repr(C)` rules and `std.Unsafe` confined there; `allow_ffi` is trusted native code, not a sandbox.** (ffi.md, blood-defaults.md)
4. **Declare recoverable errors in `fails { E }`, compose with `?`/`??`/`try`/`catch`, and clean up with `defer`/`errdefer`; never use traps for expected failures.** (effects.md, naming.md, style.md)
5. **Use one `Poller` reactor thread for I/O plus a bounded `PoolTasks`/`Channel` pool for mutations; never hold a lock across I/O/callbacks; close inputs before join and outputs before senders; wrap waits in `with_timeout`.** (concurrency.md, pkg/http README)
6. **Keep shared state in `Mutex`/`Shared`/`Atomic` with short infallible critical sections; respect `Shared` linearity/auto-release and avoid re-entry; prove determinism with `Tasks.Deterministic`/`SimClock`.** (concurrency.md, blood-style.md §3)
7. **Choose JSON representation deliberately: derived records preserve declaration order and reject repeated recognized fields; `Value`/`Doc` preserve exact number text and order; no `untagged` attribute in 0.0.22; test duplicates, `1`/`1.0`/`1e0`/`-0`, missing/unknown fields and 53-bit boundaries.** (std/json.blood, traps.md, analysis §6.1)
8. **Every changed durable/codec rule gets a `*_tests.blood` proof: seeded `(seed: u64)` roots, `MemFs`/`Clock.Test`/`Env.Test`/`Stdio.Capture`, `TempDir` only for real disk, `verify` property/model/linearizability/mutation gates, plus `--fuzz`/`--replay` and `--asan`/`--tsan`/`--ubsan` runs.** (testing.md, pkg/verify README, compiler-workflow.md, blood-defaults.md)
9. **Follow the lexicon: omit redundant syntax, pass `mut`/`move` at call sites, use the clone ladder with explicit `.clone()` only for owned duplicates, `T.new`/`T.from_*`/`T.try_*`/`T.as_*`/`T.to_*`/`T.into_*`, bare `Error` names, no file-scope prefixes, explicit `pub`/`priv`.** (style.md, naming.md, blood-style.md §7)
10. **Treat every trap as a process exit that skips cleanup: use checked/Option paths for untrusted input, clamp conversions, bound arithmetic with `@overflow(wrap)` only where wrapping is intended, avoid hostile-key `Map` and large `Copy` structs, and keep unaudited `pkg/tls`/`std.crypto` out of production.** (traps.md, blood-defaults.md, perf.md, pkg/tls README)

## 10. Rules applied in the CLI, graph, version and DTO tooling correction pass

The following rules are now enforced in code and scripts, not only described:

- **Single version writer.** Root `VERSION` is the only declared version. `tools/gen-version.sh`
  writes every Blood `package.blood` `version:` field, the marked `DECLARED_VERSION` /
  `DECLARED_PYTHON_VERSION` constants in `packages/contracts/version.blood`, and the independent
  generated `apps/recover/version.blood` constant. `apps/cli/main.blood` consumes
  `contracts.version.DECLARED_VERSION`; `apps/recover/cli.blood` consumes its generated
  `DECLARED_VERSION`. Neither binary reads a `VERSION` file from the cwd nor keeps a literal
  `VERSION_TEXT`. `tools/check-version.sh` runs `tools/gen-version.sh --check` and rejects those
  forbidden patterns from any cwd.
- **CLI JSON parity.** `status_public_json` renders the real `PublicStatus` fields (`pending`,
  `preview`, `update`, plus all scalar fields), never hardcoded nulls. The five
  `UpdateCheckReport` shapes (`available`, `unavailable`, `pinned`, `preview`, `error`) and the
  preview-bearing error are rendered explicitly; the preview object keeps the sorted key order of
  Rust's `serde_json::Value` (BTreeMap without `preserve_order`).
- **Clap-compatible CLI parsing.** An option expecting a separate value rejects a following option
  token (`--output --json`) instead of swallowing it, including when the next token is a global
  flag; duplicate global or subcommand flags are rejected with `DuplicateArgument`; `--` is
  consumed uniformly as the option terminator. Public `uninstall` does not require local `--yes`:
  it forwards the plain command and lets the controller own confirmation/exit `2`. `repair` is a
  direct installer flow (`install --force-reinstall --root --keys --config-dir` plus optional
  `--check`/`--yes` and metadata/targets URLs read from `<config-dir>/update.env`); `reset-cef` is
  modeled as a direct daemon flow.
- **Permission-matrix graph gate.** `tools/check-graph.sh` parses `package.blood` manifests,
  `workspace.blood`, and `package.lock` (including nested `Dep`/caps blocks) and enforces the §5.2
  matrix: allowed direct/test dependencies per app/package (seven apps: `daemon`, `cli`,
  `controller`, `installer`, `recover`, `release`, `signer`; external `test_deps` only for lock
  `test_only` providers), declared `caps` within the role ceiling, `test_caps` within the
  effective role ceiling, mandatory `caps: []` for pure domain packages, `Dep` caps not exceeding
  the target package or lock ceiling (including external `test_only` providers), `pkg/http` only from
  `packages/runtime/gateway*`, transitive unreviewed-crypto blocking (including through `pkg/http`
  outside the gateway exception), `apps/recover` independence (only `recover_reader`), FFI only in
  `packages/platform/*` and the audited `packages/lifecycle/trust_crypto` boundary with explicit
  `symbols` matching every `extern` declaration and only the
  `spawn.c`/`safe_open.c`/`tls_native.c`/`dns_native.c`/`sodium_ed25519.c` C shims on disk and in
  manifests, `allow_ffi: true` only from apps/platform/`gateway_fetch->{tls,dns}_native`/
  `host_fs->storage` to an allowed FFI provider, audited `workspace.blood` grants, TLS source
  references blocked, and `std.crypto` banned across the entire graph (no exceptions).
- **DTO generator metadata and atomic output.** `tools/dto-gen` validates every metadata field it
  reads: `rename_all` must derive the declared wire names from `rust_name`; `optional_fields_nullable`
  derives `nullable = optional && optional_fields_nullable`; `skip_serializing_if_none` requires an
  optional field; `default` is validated (field default is metadata-only for TS, variant default is
  only valid on a single `string_enum` variant); `untagged` must match `untagged_enum`; `tag` is
  required only for `tagged_enum`; `flatten` is only valid on structs with struct targets and is
  cycle-detected. Output is written with atomic `write_durable` and orphan `.ts` files are removed;
  the 44 golden TypeScript files remain byte-for-byte identical.
- **Current workspace state.** 7 apps, 35 packages under `packages/`, 1 tool (`tools/dto-gen`), 43
  `package.blood` manifests, 77 `*_tests.blood` files and 652+ native tests passing, with
  `check-graph: ok (43 pacotes)` and `check-version: ok (0.1.7)`.
