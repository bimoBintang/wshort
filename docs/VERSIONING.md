# Versioning and Git release tags

## Canonical Git tag

Mulai penerapan konvensi ini, tag rilis Git memakai format:

```text
V-MAJOR.MINOR.PATCH.BUILD
```

Contoh: `V-1.0.0.11`.

- `V-` adalah prefix tetap dan harus memakai huruf `V` kapital.
- `MAJOR` naik untuk perubahan kontrak atau perilaku yang tidak kompatibel.
- `MINOR` naik untuk kemampuan baru yang kompatibel; reset `PATCH` dan `BUILD` ke `0`.
- `PATCH` naik untuk perbaikan kompatibel; reset `BUILD` ke `0`.
- `BUILD` naik untuk tiap rilis tambahan pada nilai `MAJOR.MINOR.PATCH` yang sama.
- Semua bagian adalah bilangan bulat non-negatif tanpa leading zero, kecuali nilainya `0`.

Tiga bagian pertama adalah versi produk yang mengikuti SemVer. Bagian `BUILD` adalah nomor
rilis WShort dan bukan bagian dari SemVer. Jangan mengganti versi paket Cargo secara otomatis
hanya karena nomor `BUILD` berubah. Paket Cargo yang dipublikasikan tetap memakai versi SemVer
di workspace `Cargo.toml`.

Tag lama seperti `v0.1.0.1` dipertahankan apa adanya. Jangan memindahkan atau menulis ulang tag
yang sudah diterbitkan. Gunakan format kapital `V-...` untuk tag rilis baru.

## Deskripsi tag

Gunakan annotated tag. Deskripsi harus menyebut perubahan yang dirilis, bukti pengujian, dan
batasan penting yang belum diverifikasi. Tag rilis dibuat dari branch `production` setelah
promosi staging lulus. Jangan membuat tag sebelum perubahan yang dimaksud sudah tercatat di
commit dan working tree bersih.

Contoh:

```bash
git tag -a V-1.0.0.11 \
  -m "WShort 1.0.0 build 11" \
  -m "Plugin runtime: cancellation, host-op drain, quarantine/reaper, permissions, and handle-based path jail." \
  -m "Verified: cargo test -p wshort-domain -p wshort-runtime; cargo check --workspace --all-targets." \
  -m "Limit: Windows termination and junction path-jail checks are still pending."
```

Push tag secara eksplisit setelah review:

```bash
git push origin V-1.0.0.11
```

Jangan membuat tag kedua dengan nama yang sama untuk menunjuk commit berbeda. Bila rilis perlu
diperbaiki setelah tag dibuat, naikkan nomor `BUILD` atau komponen versi yang sesuai.

## Deskripsi rilis minimum

Deskripsi annotated tag atau catatan rilis wajib memiliki:

1. Ringkasan perubahan yang bisa dibaca pengguna.
2. Perubahan kontrak atau migrasi yang perlu diketahui integrator.
3. Perintah dan hasil pengujian yang benar-benar dijalankan.
4. Batasan platform, fitur, dan verifikasi yang masih tertunda.
5. Referensi ke bagian `CHANGELOG.md` untuk versi tersebut.

Gunakan `Unreleased` di changelog selama perubahan belum ditag. Pindahkan catatan ke nomor tag
yang tepat saat rilis dibuat; jangan menulis tanggal atau hasil pengujian yang belum diverifikasi.
