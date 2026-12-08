# ADR-0019: Vendor `wshort-v8` dan fork `deno_v8` untuk build Windows lintas drive

**Status:** Accepted

## Context

`v8` 150.4.0 membuat symlink `gn_root` di target directory ketika source crate
dan target directory berada di drive Windows yang berbeda. Pembuatan directory
symlink membutuhkan admin atau Developer Mode, sehingga checkout di `D:`/`E:`
dengan `CARGO_HOME` di `C:` gagal dengan error 1314 meskipun archive V8 yang
dipakai adalah prebuilt.

Upstream melacak gejala ini di denoland/rusty_v8#1563. Workaround lama adalah
meminta user mengaktifkan Developer Mode, menjalankan build sebagai admin, atau
memindahkan `CARGO_HOME`/`CARGO_TARGET_DIR`, tetapi semuanya menambah syarat
setup yang tidak terlihat.

WShort juga ingin seluruh dependency engine memakai nama package
`wshort-v8`, bukan package upstream `v8`. `deno_core` tidak bergantung langsung
ke `v8`; ia memakai facade `deno_v8`. Karena itu rename package saja tidak
cukup: facade tersebut juga harus diarahkan ke package hasil vendor.

## Decision

- Salin source crate `v8` yang dipin `Cargo.lock` ke `vendor/wshort-v8` dan
  ubah nama package manifest menjadi `wshort-v8`.
- Vendor source crate `deno_v8` ke `vendor/deno-v8`. Package tetap bernama
  `deno_v8` supaya `deno_core` tidak perlu di-fork, tetapi dependency
  `rusty_v8` diarahkan ke package `wshort-v8` melalui path
  `../wshort-v8`.
- Pertahankan versi manifest `wshort-v8` sama dengan versi `v8` di
  `Cargo.lock`, karena URL archive prebuilt dihitung dari `CARGO_PKG_VERSION`.
- Patch `vendor/wshort-v8/build.rs`:
  - build prebuilt: jika symlink gagal, tulis warning dan gunakan real path;
  - `V8_FROM_SOURCE=1`: tetap gagal dengan pesan yang menjelaskan syarat
    same-drive.
- Patch `vendor/deno-v8/Cargo.toml` agar dependency engine memakai
  `package = "wshort-v8"` dan `path = "../wshort-v8"`. Dependency key tetap
  `rusty_v8` agar source upstream tidak perlu diubah.
- `[patch.crates-io]` hanya mengganti `deno_v8` ke `vendor/deno-v8`.
  `wshort-v8` masuk ke graph sebagai path dependency dari fork tersebut.
- Sinkronisasi kedua vendor dilakukan oleh `cargo xtask sync-vendor-v8`, bukan
  skrip PowerShell, supaya Windows, macOS, dan Linux memakai implementasi yang
  sama.
- Archive prebuilt V8 tidak disimpan di repo. Build script tetap mengunduhnya
  dari GitHub ke target directory.

## Consequences

- Build Windows lintas drive tidak membutuhkan admin atau Developer Mode.
- Graph dependency tidak lagi berisi package `v8`; engine selalu datang dari
  `wshort-v8`.
- Repo menyimpan dua source crate yang harus disinkronkan setiap kali
  `deno_core` mengganti versi `v8` atau `deno_v8`.
- `cargo xtask sync-vendor-v8 --check` menjadi drift gate untuk kedua vendor di
  CI.
- `V8_FROM_SOURCE=1` tidak didukung oleh vendor copy yang dipangkas ini; build
  dari source tetap membutuhkan checkout dan target di drive yang sama.
- Archive prebuilt tetap membutuhkan network atau `RUSTY_V8_ARCHIVE` untuk build
  offline.
- Fork `deno_v8` harus dipertahankan dekat dengan upstream. Kalau format
  manifest upstream berubah, patch akan gagal dan harus diperbarui di xtask.

## Alternatives considered

- **Minta Developer Mode/admin:** tidak portabel dan gagal diam-diam di CI.
- **`CARGO_HOME`/`CARGO_TARGET_DIR` same-drive:** berhasil, tetapi mengubah
  setup global user dan tidak terlihat dari repo.
- **Vendor archive prebuilt:** ukurannya ratusan MB per platform dan tidak
  cocok untuk Git biasa.
- **Rename folder saja tanpa rename package:** tidak memenuhi keinginan seluruh
  graph memakai `wshort-v8`.
- **Fork penuh `rusty_v8` tanpa facade:** `deno_core` tetap bergantung pada
  package `v8`, jadi rename package tidak akan terpakai.
- **Fork `deno_core` juga:** menambah beban maintenance lebih besar dan tidak
  diperlukan karena `deno_core` tidak menyebut package `v8` secara langsung.
