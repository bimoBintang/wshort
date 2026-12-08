# ADR-0020: Port dan idempotency di `wshort-core`

**Status:** Accepted

## Context

`wshort-core` sebelumnya hanya scaffold 8 baris dan tidak dipakai crate lain.
`wshort-domain` hanya berisi `chord` dan `error`; file `ports.rs` yang disebut
`ARCHITECTURE.md` section 2 tidak pernah ada. Crate adapter (COM, input, API)
dan mock juga belum ada.

Menulis use case sebelum kontraknya ada akan menghasilkan API yang ditemukan
sendiri, lalu dibongkar saat adapter Word dan hook Windows datang. Karena itu
lapisan aplikasi butuh keputusan eksplisit tentang lokasi port, model async,
rumah registry method, dan pemilik idempotency.

## Decision

### 1. Port dimiliki `wshort-core`, bukan `wshort-domain`

- `WordPort` dan `Clock` didefinisikan di `crates/wshort-core/src/ports.rs`.
- Adapter (`wshort-word-com`) bergantung ke `wshort-core` dan
  mengimplementasikan trait tersebut.
- `wshort-core` bergantung pada `Arc<dyn WordPort>`, tidak pernah pada adapter
  konkret.
- Alasan: port memakai `Future`, `WShortError`, dan tipe dokumen milik layer
  aplikasi. Menaruhnya di domain memaksa domain "murni" tahu async, dan domain
  sekarang hanya bergantung pada `serde` dan `thiserror`.
- `ARCHITECTURE.md` section 2 dan 7.2 diperbarui mengikuti keputusan ini.

### 2. Core adalah layer async

- Port mengembalikan `PortFuture<'a, T>` (boxed `Future + Send`), pola yang
  sama dengan `HostFuture` di `wshort-runtime`.
- Request timeout memakai `tokio::time::timeout`; default 10.000 ms sesuai
  `API_SPECIFICATION.md` section 8.
- Transport sinkron (Tauri command, JSON-RPC handler) memblokir di lapisannya
  sendiri, bukan di dalam core.

### 3. Registry method untuk `document.*`

- `wshort-core::methods::DOCUMENT_METHODS` adalah satu tabel untuk nama wire,
  tag `DocumentOp`, permission, dan capability.
- Nama method, permission, dan capability harus cocok dengan
  `API_SPECIFICATION.md` section 5. Test menolak nama duplikat dan method
  tanpa parameter wajib.
- `command.execute` memakai executor yang sama; route builtin hanya menyimpan
  method tujuan dan parameter default, lalu request menimpa parameter tersebut.
- Pembangkitan `methods.ts` dan tabel permission SDK dari registry yang sama
  masih menjadi pekerjaan ADR-0018 berikutnya; ADR ini tidak mengklaim itu
  selesai.

### 4. Idempotency dimiliki core

- Tabel ada di `wshort-core::idempotency`, bukan di transport. Tiga transport
  harus memakai aturan yang sama.
- Kunci selalu datang dari client (plugin/UI); core tidak pernah membuatnya.
  Method yang memutasi dokumen wajib menyertakan kunci dan gagal dengan
  `WSH-RT-0521` bila tidak ada.
- Kunci valid: 8-64 byte `[A-Za-z0-9_-]`.
- Namespace: `(principal, method, key)`. Principal adalah id plugin atau
  `desktop`.
- TTL default 60.000 ms. Kapasitas default 64 entri per principal; tabel penuh
  gagal dengan `WSH-RT-0524` (retryable), bukan mengevict entri yang belum
  kedaluwarsa.
- Hash request dihitung dari method dan params kanonik. Kunci yang sama dengan
  request berbeda menghasilkan `WSH-RT-0522`; kunci yang sama tidak pernah
  diam-diam dipakai ulang.
- Hasil lebih dari 256 KiB tidak disimpan; replay menghasilkan
  `WSH-RT-0526`, bukan pemutaran sebagian.

### 5. Kegagalan setelah mutasi dimulai

- Error adapter dan timeout **tidak** menghapus reservasi. Percobaan ulang
  dengan kunci yang sama menghasilkan `WSH-RT-0525` (`IdempotencyUnknown`),
  sehingga client memeriksa dokumen sebelum mengulang.
- `abort` hanya dipakai bila operasi terbukti belum berjalan.
- Validasi params, permission, dan capability dilakukan **sebelum** reservasi,
  jadi kesalahan client tidak menghabiskan slot tabel.

### 6. Angka waktu di wire

- `ExecutionResult.durationMs` memakai `u32`, sesuai aturan ADR-0018 bahwa API
  tidak memakai `u64`/`i64`.
- `Clock` internal memakai `u64` milidetik; hanya representasi wire yang
  dibatasi.

## Consequences

- `wshort-api` dan `wshort-app` dapat memanggil core tanpa mengetahui adapter
  Word mana yang aktif.
- Test use case berjalan penuh dengan test double in-process tanpa V8, COM,
  atau Windows. Test double hanya dikompilasi ke `crates/wshort-core/tests/`
  dan bukan bagian API publik.
- Menambah method `document.*` wajib lewat `DOCUMENT_METHODS`; menambah
  command builtin wajib punya `CommandSpec` yang cocok dengan descriptor.
- `wshort-domain` bertambah modul `command` dan `document`; error baru
  `WSH-SYS-0803` (params tidak valid), `0804` (method tidak dikenal), dan
  `0805` (capability tidak tersedia).
- Klaim `[REAL]` hanya berlaku untuk jalur test double. Adapter Word dan hook
  tetap `[WINDOWS]` sampai diuji di Windows.
- Tidak ada mock adapter di crate yang dikirim. `wshort-word-mock` dihapus;
  test double hidup di `crates/wshort-core/tests/support/`.
- JSON-RPC, WebSocket, dan Tauri command belum diimplementasikan; crate
  `wshort-api` belum dibuat.
