# Implementation status

Last updated: 2026-12-04. Evidence labels: `[REAL]` implemented and covered by tests,
`[STUB]` compiles but does nothing, `[DOC]` design only, `[WINDOWS]` cannot run on this
machine (macOS), `[LIMIT]` known limitation.

## Verified in this repository

| Area | State | Evidence |
|---|---|---|
| Workspace: 9 crates + xtask | `[REAL]` | `cargo test --workspace`, `cargo check --workspace --all-targets` |
| Error taxonomy with stable `WSH-*` codes | `[REAL]` | 9 tests in `wshort-domain` (codes unique, shape, retryability) |
| Chord parsing/formatting (Ctrl/Alt/Shift/Win/AltGr, named keys, F-keys, numpad) | `[REAL]` | 14 tests in `wshort-shortcut` |
| Shortcut index: priority resolution, duplicate detection | `[REAL]` | 4 tests in `wshort-shortcut` |
| Config model (camelCase, `deny_unknown_fields`) + embedded defaults | `[REAL]` | default TOML round-trips to `Config::default()` |
| JSON Schema generated from Rust types | `[REAL]` | schema rejects unknown fields and wrong types |
| Semantic validation with human messages | `[REAL]` | 7 tests (ports, origins, chords, command ids, duplicates) |
| Migration chain v1→v2→v3, idempotent, golden fixtures | `[REAL]` | 6 unit + 4 integration tests; backup + rewrite verified |
| Atomic write (temp + fsync + rename) | `[REAL]` | no temp files left; crash-safety by construction |
| Config watcher (poll 500 ms, debounce 300 ms, content hash) | `[REAL]` | 3 tests (change, removal, no false positive) |
| Rotating log writer + path redaction | `[REAL]` | rotation/pruning test; home path becomes `~` in real log output |
| Composition root: ordered start, reverse shutdown, rollback | `[REAL]` | 4 tests including failure rollback |
| `wshort-core` use cases: typed `document.*`, capability/permission gates, timeout, per-principal idempotency | `[REAL]` | 22 unit + 21 integration tests with an in-process test double in `tests/support` |
| Plugin discovery, strict manifest validation, dependency graph, lifecycle FSM | `[REAL]` | 26 unit + 4 integration tests over real temp directories; symlink, size, and path-escape cases covered |
| Plugin host wiring: discover/plan/load into runtime with lifecycle transitions | `[REAL]` | 6 runtime host tests (real deno_core + temp dirs); doctor reports discover/plan |
| Plugin strike/quarantine WS-1106/WS-1107 | `[REAL]` | Activation timeout 3s + strike policy (3 strikes/10 min) with quarantine; command fault strike test |
| Local loopback JSON-RPC API (`wshort-api`) | `[REAL]` | 28 unit + 12 integration tests: auth/pairing, Host/Origin, payload/rate limits, batch reject, protocol mismatch, dispatch to core, idempotency replay. App runs with `UnavailableWordPort` until Word adapter exists |
| Word adapter through `WordPort` | `[WINDOWS]` | `wshort-word-com` belum dibuat; real COM path is M6 |
| Safe mode (`--safe-mode`) | `[REAL]` | ignores user config, verified end-to-end with a broken config |
| `wshort doctor` (human + JSON, exit 0/1/2) | `[REAL]` | 4 tests; verified against missing/valid/broken config |
| Plugin runtime (`deno_core`, local behavior) | `[REAL]` | 18 runtime tests: lifecycle/reaper, host-op drain, quotas, permission gates, path handle checks, 100 load/unload cycles |
| Plugin runtime (Windows termination + path jail) | `[WINDOWS]` | full Windows runtime test blocked by the prebuilt V8 download; final-path/junction verification remains pending |

The previously reported M1 baseline was **72 tests**. The latest targeted M2 run passed
**18 runtime tests** and **9 domain tests**; `cargo check --workspace --all-targets` also passed.
The core slice adds **22 unit tests** in `wshort-core` and **21 integration tests** against
an in-process test double that is compiled only into `crates/wshort-core/tests/`. The plugin
slice adds **26 unit tests** and **4 integration tests** with real temporary directories.
Workspace-wide totals are not recomputed here. This is not a claim that the
workspace lint gate is green: `cargo clippy --workspace --all-targets -- -D warnings` still
reports pre-existing `await_holding_lock` findings in runtime tests, while
`cargo clippy -p wshort-domain -p wshort-core --all-targets -- -D warnings` is clean.
Library crates deny `unwrap_used`, `expect_used`, and `panic`. There is no mock adapter crate:
`wshort-word-mock` was removed, and test doubles never enter the shipped surface.

## Deliberately not implemented yet

| Area | State | Why |
|---|---|---|
| Tauri shell (tray, single instance, window) | `[DOC]` | WS-108 deferred to M4; adds a heavy build to a headless macOS environment and cannot be verified without a display |
| Word COM adapter | `[WINDOWS]` | needs Windows + desktop Word (M6); `doctor` reports `skip` |
| Plugin signature, multi-version resolution, strike/quarantine | `[DOC]` | M11 lanjutan; discovery/graph/FSM sudah ada |
| `WH_KEYBOARD_LL` hook + context gate | `[WINDOWS]` | needs Windows (M6) |
| JSON-RPC WebSocket/events, TLS add-in, public HTTPS API | `[DOC]` | M3 lanjutan; loopback HTTP `/rpc,/health,/pair` sudah `[REAL]` |
| Office.js add-in | `[DOC]` | M7 |
| SQLite cache | `[DOC]` | M9; config is the only persistence needed today |
| Live config reload | `[LIMIT]` | watcher detects and logs changes; applying them is M5. The log line says so explicitly |

## Deviations from the blueprint (and why)

1. **Config wire format uses camelCase** (`schemaVersion`, `lateModifierWindowMs`) to match the
   API contract and `DATA_MODEL.md`; the early `ALGORITHMS.md` snippet used snake_case. Docs
   updated.
2. **Bindings are an array of tables** (`[[shortcuts.bindings]]`) instead of a flat
   `command = "chord"` map. Reason: a map cannot express `id`, `scope`, `params`, `allowRepeat`
   or sequences without a second parallel table. Docs updated.
3. **`chord` accepts a string or an array**, via an untagged `ChordSpec`. Reason: TOML should
   read like TOML; `chord = { chord = "..." }` is noise.
4. **Schema validation runs after migration**, not before. A v1 document cannot satisfy the v3
   schema, so validating first would reject every old config. `docs/ALGORITHMS.md` §1.6.2
   updated with the reasoning.
5. **Log rotation is by size with a UTC epoch-day in the filename**, not by wall-clock date
   formatting. Avoids a date/time dependency for no user-visible benefit.
6. **Config watcher polls** instead of using OS notifications — ADR-0013.
7. **`jsonschema` is built without default features** (no HTTP/file reference resolution).
   The generated schema is self-contained; disabling resolution removes a network stack from
   the trust boundary.

## Next

M2 runtime memiliki isolate per plugin, host-op request/response, worker/task-host tracking,
drain, quarantine/reaper, dan handle-based loader. Tes lokal runtime lulus. Modul handle-path
lolos type-check terisolasi untuk target Windows. Kompilasi silang runtime Windows terhambat
unduhan archive prebuilt V8 dari GitHub. Verifikasi Windows untuk
`terminate_execution` dan path jail (final path handle + junction) **belum lulus/belum
dijalankan**; jangan tandai dua kemampuan itu `[REAL]` sebelum tes Windows tersebut lulus.
Hard link tidak terdeteksi. Update/uninstall plugin perlu unload lebih dulu karena root handle
Windows tidak berbagi delete. Lanjut verifikasi Windows dan benchmark sebelum klaim produksi.
