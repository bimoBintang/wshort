# WShort — BUILD

Panduan membangun workspace dari source. Fokus dokumen ini pada **syarat lingkungan**
dan **batasan yang memaksa keputusan build** — bukan penjelasan arsitektur (lihat
[`ARCHITECTURE.md`](ARCHITECTURE.md)).

Pemetaan dokumen lain ada di [`00-INDEX.md`](00-INDEX.md). Aturan commit, tag, dan gate CI
ada di [`CONTRIBUTING.md`](CONTRIBUTING.md).

---

## 1. Toolchain

| Kebutuhan | Nilai | Catatan |
|---|---|---|
| Rust | stabil, `rust-version = "1.79"` di `Cargo.toml` | versi minimum workspace; versi runtime diuji di CI |
| Toolchain file | `rust-toolchain.toml` | sejajarkan toolchain lokal dengan CI |
| CMake | versi terbaru | untuk build V8 dari source (tidak didukung oleh vendor terpangkas ini) |
| Visual Studio 2022 | workload C++ | Windows |

`build.rs` `wshort-v8` yang di-vendor membaca variabel lingkungan V8 seperti `CC`,
`CXX`, `AR`, `CLANG_BASE_PATH`, `GN`, `NINJA`, `OUT_DIR`, `RUSTY_V8_ARCHIVE`,
`RUSTY_V8_MIRROR`, `RUSTY_V8_SRC_BINDING_PATH`, `V8_FORCE_DEBUG`, `V8_FROM_SOURCE`,
dan `PYTHON`. Lihat `vendor/wshort-v8/README.md` untuk arti tiap variabel.

---

## 2. Batasan: symlink `gn_root` lintas drive di Windows

`v8` 150.4.0 membuat symlink direktori `gn_root` di direktori target ketika
**sumber crate dan direktori target berada di drive berbeda**. Di Windows,
membuat symlink direktori butuh hak admin atau Developer Mode. Akibatnya
checkout di `D:`/`E:`/`F:` dengan `CARGO_HOME` di `C:` bisa gagal dengan:

```text
os error 1314  ("A required privilege is not held by the client")
```

meskipun arsip V8 prebuilt dipakai. Masalah yang sama dilacak upstream di
`denoland/rusty_v8#1563`.

### Keputusan: vendor `wshort-v8` + fork `deno_v8`

1. Vendor crate engine `v8` ke `vendor/wshort-v8` dan ubah nama package menjadi
   `wshort-v8`. Versi tetap `150.4.0` karena URL arsip prebuilt diturunkan dari
   `CARGO_PKG_VERSION`.
2. Fork facade `deno_v8` ke `vendor/deno-v8`. Package tetap bernama `deno_v8`
   agar `deno_core` tidak perlu di-fork, tetapi dependency engine diarahkan ke
   `package = "wshort-v8"` dan `path = "../wshort-v8"`.
3. Root `Cargo.toml` memakai:

   ```toml
   [patch.crates-io]
   deno_v8 = { path = "vendor/deno-v8" }
   ```

4. `vendor/wshort-v8/build.rs` di-patch:
   - **Windows, `V8_FROM_SOURCE` tidak diset, symlink gagal dibuat:** catat
     warning dan pertahankan path crate yang sebenarnya. Build prebuilt hanya
     membaca `gen/src_binding_*.rs` dari root crate.
   - **Windows, `V8_FROM_SOURCE` diset, symlink gagal dibuat:** tetap panic
     dengan pesan jelas. GN menghasilkan path tidak valid lintas drive.

Detail patch ada di [`vendor/wshort-v8/PATCHES.md`](../vendor/wshort-v8/PATCHES.md)
dan [`vendor/deno-v8/PATCHES.md`](../vendor/deno-v8/PATCHES.md). Keputusan
arsitektur ada di [`ADR/0019-vendor-v8.md`](ADR/0019-vendor-v8.md).

---

## 3. Sinkronisasi ulang vendor

Jangan mengedit `vendor/wshort-v8` atau `vendor/deno-v8` secara manual.

```bash
cargo xtask sync-vendor-v8
cargo xtask sync-vendor-v8 --check
cargo xtask sync-vendor-v8 --patch-only
```

Setelah menaikkan `deno_core`:

```bash
cargo fetch
cargo xtask sync-vendor-v8 --allow-version-change
```

`--check` keluar dengan code 2 bila vendor drift. CI menjalankannya pada Windows
dan macOS.

---

## 4. Prekondisi build (ringkas)

- `vendor/wshort-v8` dan direktori target cargo harus berada di **drive Windows
  yang sama**.
- Direktori target bawaan (`<repo>/target`) sudah memenuhi syarat itu, sehingga
  repo dapat dibangun dari `D:`, `E:`, `F:`, dan seterusnya **tanpa hak admin**.
- `V8_FROM_SOURCE=1` **tidak** didukung oleh salinan vendor yang dipangkas ini.
- Build prebuilt tetap butuh network atau `RUSTY_V8_ARCHIVE` untuk build offline.

---

## 5. Perintah harian

```bash
cargo build --workspace
cargo test --workspace
cargo test -p xtask
cargo xtask sync-vendor-v8 --check
cargo run -p wshort-app -- --doctor
```

Perintah `just` tersedia (`justfile`): `just test`, `just lint`, `just ci`,
`just doctor`, `just check-v8`.

Verifikasi runtime Windows (`terminate_execution`, path jail final-path/junction)
masih tertunda — lihat [`STATUS.md`](../STATUS.md). Jangan menandai keduanya
`[REAL]` sebelum tes Windows lulus.
