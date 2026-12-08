# ADR-0021: Discovery, dependency graph, dan lifecycle plugin

Status: Accepted
Tanggal: 2026-12-03
Konteks: milestone M11 (WS-1101..WS-1105), setelah `wshort-core`.

## Konteks

Scaffold `wshort-plugin` hanya berisi `pub const CRATE_NAME`; tidak ada satu pun
aturan plugin yang bisa diuji. Manifest sudah dirancang di `DATA_MODEL.md` dan
lifecycle di `SYSTEM_DESIGN.md` 3.3, tetapi belum ada kode yang menegakkannya.
Runtime sudah punya isolate per plugin, jadi lapisan berikutnya yang berguna
adalah kebijakan host: apa yang boleh ditemukan, divalidasi, dan dimuat, dalam
urutan apa.

## Keputusan

### 1. Satu crate murni untuk kebijakan plugin

`wshort-plugin` berisi `manifest`, `discover`, `graph`, dan `lifecycle`. Crate
ini tidak mengeksekusi kode plugin, tidak menyentuh Word, dan tidak memulai
thread. Runtime tetap di `wshort-runtime`. Dengan pemisahan ini, seluruh aturan
bisa diuji di macOS dan Windows tanpa COM/V8.

### 2. Manifest ketat dan fail closed

- `plugin.json` diparse dengan `deny_unknown_fields`; typo adalah error, bukan
  field yang diabaikan.
- `schemaVersion` harus `1`. Versi lain ditolak sampai ada migrasi eksplisit.
- `id` wajib berbentuk `@scope/name`, scope/name lowercase ASCII (maks 64 byte).
- `version` dan `apiVersion` memakai `semver`; `apiVersion` harus cocok dengan
  versi API host, dan `engines.wshort` (bila ada) harus cocok dengan versi app.
- `permissions` dan `requires` memakai tipe domain, sehingga permission asing
  gagal saat parse. Nama wire memakai titik (`document.read`,
  `document.readContext`), bukan camelCase, agar konsisten dengan tabel method
  dan manifest.
- `entry` dan path di `contributes` wajib relatif, tanpa `..`, backslash,
  drive letter, atau NUL. Entry harus `.ts`/`.js`; settings harus `.json`.
- Command id divalidasi dengan `CommandId`; duplikat dalam satu manifest
  ditolak; `defaultChord` divalidasi oleh `wshort-shortcut`.
- Validasi tidak pernah mengeksekusi kode. File entry hanya dicek keberadaan
  dan jenisnya.

### 3. Discovery deterministik dengan batas

- Root yang tidak ada berarti "belum ada plugin" dan bukan error. Root yang ada
  tetapi bukan direktori, symlink, atau tidak bisa dibaca adalah error.
- Satu direktori level satu = satu plugin. Symlink ditolak di root, direktori
  plugin, manifest, entry, dan saat penghitungan ukuran.
- Batas default: 512 plugin, 20 MiB per plugin, 256 KiB manifest. Batas bisa
  diturunkan lewat `DiscoveryLimits` untuk test dan packaging.
- Hasil diurutkan berdasarkan id manifest lalu path, sehingga urutan tidak
  bergantung pada urutan `read_dir`.
- Entry yang tidak ada atau mengarah keluar direktori plugin ditolak saat
  discovery, sebelum runtime melihatnya.

### 4. Dependency: blocked bukan failed, cycle adalah error

- Dependency yang hilang atau versinya tidak cocok membuat plugin itu
  `Blocked`, bukan `Failed`; plugin lain tetap dimuat.
- Status blocked menjalar ke dependent (A butuh B, B blocked, maka A blocked).
- Id duplikat dan siklus adalah error keras karena tidak ada urutan valid.
- Urutan memakai Kahn dengan antrean `BTreeSet`, jadi deterministik:
  dependency dulu, tie-break leksikografis.
- `LoadPlan::ensure_loadable` memberi error eksplisit saat pemanggil mencoba
  memuat plugin yang blocked.

### 5. Lifecycle FSM eksplisit

- State dan transisi mengikuti `SYSTEM_DESIGN.md` 3.3, dengan tambahan
  `Validated -> Blocked` dan `Validated -> Rejected`.
- Transisi ilegal mengembalikan `WSH-PLUG-0407` dan tidak mengubah state.
- Setiap transisi menulis log `plugin.state_changed` dan menyimpan history
  in-memory untuk test/UI.
- `Discovered -> Rejected` dipakai untuk manifest invalid; `Blocked` untuk
  dependency yang belum tersedia; `Unloaded` terminal.

## Kode error baru

| Kode | Arti |
|---|---|
| `WSH-PLUG-0401` | Manifest invalid (parse, field, path, chord, duplikat command) |
| `WSH-PLUG-0402` | Siklus dependency |
| `WSH-PLUG-0403` | Dependency wajib tidak ada saat load diminta |
| `WSH-PLUG-0406` | Id plugin duplikat |
| `WSH-PLUG-0407` | Transisi lifecycle ilegal |
| `WSH-PLUG-0408` | `apiVersion`/`engines.wshort` tidak cocok |
| `WSH-PLUG-0409` | Discovery ditolak (symlink, ukuran, root salah) |

`0404` (activation failed) dan `0405` (ID already loaded) tetap seperti
sebelumnya.

## Konsekuensi

- `wshort-plugin` sekarang crate nyata dengan 26 unit test dan 4 integration
  test yang memakai direktori temporer sungguhan, bukan mock.
- Perubahan wire: `Permission`/`Capability` di `wshort-domain` kini
  diserialisasi dengan nama bertitik. Ini memperbaiki ketidakcocokan dengan
  `API_SPECIFICATION.md` dan manifest; belum ada rilis yang memakai bentuk
  lama.
- Yang belum dikerjakan: signature manifest, resolusi multi-versi dependency,
  permission grant/runtime enforcement, hook `onActivate`/`onDeactivate`,
  strike/quarantine, dan wiring ke `wshort-app`. Itu tetap milik M11
  berikutnya dan runtime.
- Verifikasi Windows tidak relevan untuk slice ini karena tidak ada COM, hook,
  atau I/O platform-specific di luar `std::fs`.
