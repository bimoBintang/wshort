# Changelog

Perubahan penting WShort dicatat di sini. Format Git tag dan aturan versi ada di
[`docs/VERSIONING.md`](docs/VERSIONING.md).

## Unreleased

### Added

- `wshort-api` loopback JSON-RPC surface (Opsi A, axum): `POST /rpc`, `GET /health`,
  `POST /pair` pada `127.0.0.1`, Bearer token 32-byte CSPRNG per sesi (TTL config),
  pairing kode 6 digit (TTL 120s, 5 percobaan, lockout 60s), Host/Origin validation,
  payload 1 MiB, rate limit 20 req/s burst 40/token. Dispatch `initialize`,
  `system.ping`, `context.get`, `command.list`, `command.execute`, dan `document.*`
  ke `wshort-core`; batch ditolak `-32600`. `wshort-app` menulis `runtime.json`
  (pid/port/version, 0600) dan menyediakan `wshort api serve`.
- `wshort-core` use-case slice: `WordPort`/`Clock` ports, typed
  `document.*` method table, permission and capability gates, request timeout,
  and a per-principal idempotency table. Mutations require a client-supplied
  key; adapter errors and timeouts leave the result `IdempotencyUnknown`
  instead of replaying a partial mutation.
- Domain types `CommandSpec`/`CommandRegistry`, `Permission`/`Capability` sets,
  `DocumentOp`, `DocumentContext`, and `ExecutionResult`.
- `wshort-plugin` nyata: validasi `plugin.json` yang ketat (`deny_unknown_fields`,
  schema version, id `@scope/name`, semver, path relatif, chord), discovery satu
  level dengan penolakan symlink dan batas 20 MiB/512 plugin, dependency graph
  deterministik (blocked vs cycle), dan lifecycle FSM dengan transisi ilegal
  yang fail closed.
- `wshort-runtime` host wiring: `load_directory` melakukan discover/plan/load ke
  `RuntimeHandle` dengan transisi lifecycle, konversi permission domain ke host-op
  grant, dan laporan per-plugin (blocked/failed/active/quarantined). `wshort doctor` melapor
  discover+plan plugin nyata; CLI `wshort plugin list/check/load` ditambah.
- WS-1106/WS-1107: `onActivate` timeout 3s diberi strike, command/script fault
  non-domain dicatat sebagai strike, dan 3 strike dalam 10 menit mengarantina
  plugin (load diblokir, worker dihentikan).
- New stable errors `WSH-SYS-0803` (invalid params), `0804` (unknown method),
  and `0805` (capability unavailable).
- ADR-0020 records the port, async, registry, and idempotency decisions and
  updates the architecture diagrams.
- New runtime errors `WSH-RT-0520` through `0526` for API version and
  idempotency failures.
- `wshort:api` now validates parameters, snapshots them as JSON text before the
  op, uses an explicit `ok` response discriminator, rate-limits console output,
  and exposes a frozen `WshortError` class.
- Host-side per-plugin console token bucket (1000 lines/s, 256 KiB/s) covers
  activation, deactivation, commands, and microtasks.
- ADR-0016/0017/0018 cover the JS bundle, SDK type-only contract, and method
  registry.
- Frozen benchmark thresholds (`docs/BENCHMARK_THRESHOLDS.toml`), a phase-aware
  `bench-check` gate tool, Windows/macOS runtime CI, and a results ledger.
- `cargo xtask sync-vendor-v8` menggantikan skrip PowerShell untuk sinkronisasi
  `vendor/wshort-v8` dan `vendor/deno-v8`, dengan mode `--check`,
  `--patch-only`, dan `--allow-version-change`. CI memeriksa drift kedua vendor
  pada Windows dan macOS.
- Runtime plugin memakai isolate dan worker tersendiri, cancellation-safe load reservation,
  worker completion signaling, pelacakan task host yang tetap berjalan setelah waiter dibatalkan,
  karantina ID, dan reaper untuk pemulihan terlambat.
- Shutdown runtime async, paralel, idempoten, serta menghasilkan status per plugin
  (`Clean`, `Forced`, atau `Quarantined`).
- Host method memakai descriptor table bertipe dan grant dari host. `plugin.state.*` terpisah
  dari `settings.*`, identitas namespace berasal dari konteks plugin, dan state memiliki batas
  ukuran serta laju operasi.
- Path jail memverifikasi final path dari handle OS dan membaca byte modul dari handle yang sama.
- Error runtime stabil untuk konflik ID, karantina, kapasitas runtime, method host tidak dikenal,
  operasi host tertunda, dan shutdown.
- Build workspace dari drive Windows mana pun tanpa hak admin: crate `v8` 150.4.0 di-vendor ke
  `vendor/v8` dan dipakai lewat `[patch.crates-io]`, sehingga symlink direktori `gn_root` lintas
  drive tidak lagi dibuat (`os error 1314`). `build.rs` ter-vendor menurunkan panic menjadi warning
  untuk build prebuilt dan tetap gagal jelas saat `V8_FROM_SOURCE` diset.
- `scripts/sync-vendor-v8.ps1` menyalin ulang vendor dari registry, menerapkan kembali patch,
  memverifikasi versi ter-pin, dan menjaga lisensi MIT; `vendor/v8/PATCHES.md` mencatat delta.
- `docs/BUILD.md` (toolchain, batasan symlink lintas drive, re-sync vendor) dan ADR-0019.

### Fixed

- Config watcher tidak lagi membuang perubahan yang teramati saat file sedang
  ditulis: setelah debounce, signature stabil dibandingkan dengan baseline
  terakhir dan event tetap dikirim. Sebelumnya snapshot antara (mis. file
  ter-truncate) dijadikan baseline baru sehingga `Changed` hilang.

### Changed

- Nama wire `Permission` dan `Capability` di `wshort-domain` memakai titik
  (`document.read`, `document.readContext`) agar cocok dengan tabel method,
  manifest, dan `API_SPECIFICATION.md`; sebelumnya camelCase.
- Domain `Permission` menambah `plugin.state` (wire) untuk gate host-op
  `plugin.state.*`; lifecycle FSM mengizinkan `Loaded -> Failed`.
- Engine crate kini vendored sebagai package `wshort-v8`; `deno_v8` di-fork ke
  `vendor/deno-v8` agar seluruh graph memakai `wshort-v8`, bukan package `v8`.
- `WSH-RT-0506` kini berarti `PluginQuarantined`; `OutstandingHostOps` memakai
  `WSH-RT-0507`.
- Kontrak plugin mendokumentasikan request/response tanpa background task plugin. Host-op yang
  sudah dimulai tetap berjalan setelah waiter dibatalkan; error pembatalan tidak menjamin mutasi
  belum terjadi.
- Update atau uninstall plugin di Windows mensyaratkan unload karena root handle menahan
  penghapusan/rename selama plugin hidup.

### Removed

- Crate `wshort-word-mock` dihapus dan `wshort-core::testing` tidak lagi menjadi
  bagian API publik. Test double `TestWord`/`TestClock` hanya dikompilasi ke
  `crates/wshort-core/tests/support/`; tidak ada mock adapter yang dikirim.

### Validation

- Lulus: `cargo test -p wshort-core --all-targets` (22 unit + 21 integration).
- Lulus: `cargo test -p wshort-plugin` (26 unit + 4 integration) dan
  `cargo clippy -p wshort-plugin --all-targets -- -D warnings`.
- Lulus: `cargo test -p wshort-domain -p wshort-runtime` (9 tes domain dan 18 tes runtime).
- Lulus: `cargo check --workspace --all-targets` dan `git diff --check`.
- Tes lokal mencakup 100 siklus load/unload, host-op drain, promise yang tidak settle, cancellation,
  karantina/reaper, kuota, permission gate, dan shutdown bersamaan dengan call.
- Verifikasi Windows untuk `terminate_execution` serta final-path/junction path jail masih
  tertunda. Jangan mengklaim keduanya terverifikasi produksi sampai tes Windows lulus.
