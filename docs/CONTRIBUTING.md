# CONTRIBUTING

## Struktur repository (target)

```
wshort/
├─ Cargo.toml                     # workspace
├─ crates/
│  ├─ wshort-app/                 # composition root
│  ├─ wshort-core/                # use cases
│  ├─ wshort-domain/              # pure logic
│  ├─ wshort-input-win/           # belum dibuat
│  ├─ wshort-word-com/            # belum dibuat
│  ├─ wshort-runtime/             # deno_core
│  ├─ wshort-plugin/              # belum dibuat
│  ├─ wshort-config/
│  └─ wshort-api/                 # belum dibuat
├─ apps/
│  ├─ desktop/                    # Tauri + React
│  ├─ addin/                      # Office.js
│  └─ web/                        # registry + docs
├─ packages/
│  └─ sdk/                        # SDK JS/TS
├─ api/schema/                    # JSON Schema (sumber kontrak)
├─ data/                          # word-defaults, field-aliases
├─ tests/fixtures/docs/           # dokumen uji
├─ docs/                          # dokumen ini + ADR
└─ xtask/                         # build snapshot, codegen, bench
```

## Aturan kode Rust

1. **Tanpa `unwrap`/`expect`/`panic!`** di jalur produksi:
   `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` per crate.
2. `unsafe` hanya di crate platform (`wshort-input-win`, `wshort-word-com`) saat dibuat, wajib `// SAFETY:` + review dua orang.
3. Error: `thiserror` untuk library, `anyhow` hanya di binary/CLI. Setiap error domain punya
   kode `WSH-*` stabil.
4. Tipe yang menyeberang batas (`serde`) wajib punya golden JSON di `tests/golden/`.
5. `#[serde(deny_unknown_fields)]` hanya untuk config & manifest.
6. Jangan menambah dependency tanpa ADR singkat (ukuran binary & lisensi).

## Aturan TypeScript

1. `strict: true`, tanpa `any` di kode aplikasi (`unknown` + narrowing).
2. Tipe lintas batas **tidak** ditulis tangan dua kali: generate dari schema/`ts-rs`.
3. Tidak ada logika bisnis di komponen React; semua lewat SDK.
4. Semua string UI lewat catalog i18n.

## Branch & alur promosi

Model 3 stage:

| Branch | Peran | PR target | Catatan |
|---|---|---|---|
| `development` | Integrasi harian | feature/fix branch -> `development` | Default untuk kerja aktif; CI wajib hijau |
| `staging` | Pra-rilis / verifikasi | `development` -> `staging` | Tempat regresi, uji rilis, dan stabilisasi |
| `production` | Rilis stabil | `staging` -> `production` | Hanya menerima promosi yang sudah lolos staging; tag rilis dibuat dari sini |

Aturan:
- Jangan commit langsung ke `production` atau `staging` kecuali hotfix darurat yang disetujui; hotfix harus di-backport ke `development`.
- Feature branch dibuat dari `development`, diberi nama singkat `feat/...`, `fix/...`, `chore/...`.
- Hapus branch feature setelah merge.
- `main` adalah branch lama; `production` adalah branch rilis kanonik.

## Commit & PR

- Format: `type(scope): ringkasan` (`feat`, `fix`, `refactor`, `test`, `docs`, `perf`, `chore`).
- Satu PR = satu perubahan yang bisa dijelaskan dalam satu kalimat.
- PR wajib menyertakan: apa yang berubah, kenapa, cara menguji, dan risiko.
- Perubahan pada algoritma wajib menyertakan test properti baru.
- Perubahan pada kontrak (schema) wajib bump versi + update golden + changelog.

## Versi dan tag Git

- Tag rilis baru mengikuti `V-MAJOR.MINOR.PATCH.BUILD`, misalnya `V-1.0.0.11`.
- Buat annotated tag dan isi deskripsinya dengan ringkasan perubahan, bukti tes, dan batasan
  yang belum diverifikasi. Contoh serta aturan menaikkan tiap komponen ada di
  [`VERSIONING.md`](VERSIONING.md).
- Catat perubahan di root [`CHANGELOG.md`](../CHANGELOG.md); selama belum dirilis, gunakan
  bagian `Unreleased`.
- Jangan menulis ulang atau memindahkan tag yang sudah diterbitkan. Jangan membuat tag rilis
  sebelum perubahan ada di commit dan working tree bersih.
- Versi Git produk berbeda dari versi SemVer paket Cargo; perubahan nomor `BUILD` saja tidak
  otomatis mengubah `Cargo.toml`.

## Vendor `wshort-v8` dan `deno_v8`

`vendor/wshort-v8` adalah crate engine `v8` yang dipin `Cargo.lock`, di-rename
menjadi package `wshort-v8`, lalu `build.rs`-nya di-patch untuk symlink lintas
drive Windows. `vendor/deno-v8` adalah fork kecil facade `deno_v8` yang
dependency engine-nya diarahkan ke `wshort-v8` (ADR-0019).

```bash
cargo xtask sync-vendor-v8
cargo xtask sync-vendor-v8 --check
cargo xtask sync-vendor-v8 --patch-only
```

Jangan mengedit kedua vendor secara manual. Setelah upgrade `deno_core`:

```bash
cargo fetch
cargo xtask sync-vendor-v8 --allow-version-change
```

CI menjalankan `--check` pada Windows dan macOS. Exit code 2 berarti salah satu
vendor berbeda dari hasil sinkronisasi.

Verifikasi graph setelah sinkronisasi:

```bash
cargo tree -i wshort-v8
```

Output harus menunjukkan `wshort-v8` di bawah `deno_v8`, bukan package `v8`.

## Gate CI

| Gate | Perintah | Wajib |
|---|---|---|
| Format | `cargo fmt --check` | Ya |
| Lint | `cargo clippy -- -D warnings` | Ya |
| Test unit | `cargo test --workspace` | Ya |
| Vendor `wshort-v8`/`deno_v8` | `cargo xtask sync-vendor-v8 --check` | Ya (jika `vendor/wshort-v8` ada) |
| Test TS | `pnpm test` | Ya |
| Kontrak | `cargo test -p wshort-api --test contract` | Ya |
| Audit | `cargo deny check` | Ya |
| Bench (regresi) | `cargo bench -- --baseline` | M5+ |
| Windows integration | self-hosted runner + Word | M6+ |

## Proses ADR

1. Setiap keputusan yang mengubah arsitektur/kontrak butuh ADR.
2. Format: Context → Decision → Alternatives → Consequences → Status.
3. Status: `Proposed` → `Accepted` / `Rejected` / `Superseded`.
4. ADR tidak dihapus; yang salah ditandai `Superseded by ADR-XXXX`.

## Definisi "selesai"

Sebuah task selesai bila:
1. Kode + test ada dan hijau.
2. Error path diuji (bukan hanya happy path).
3. Log & metrik tersedia untuk didiagnosis.
4. Dokumentasi diperbarui (termasuk batasan).
5. Tidak ada klaim performa tanpa angka hasil pengukuran.

## Etika pengujian

- **Jangan pernah** menjalankan test terhadap dokumen user.
- Semua test memakai salinan fixture di tempdir, dengan guard path.
- Test yang membutuhkan Word wajib di-skip (bukan gagal) bila Word tidak tersedia, kecuali
  di job khusus `windows-word`.
