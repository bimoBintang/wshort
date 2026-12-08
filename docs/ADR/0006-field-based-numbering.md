# ADR-0006: Numbering berbasis Word field

**Status:** Accepted

## Context
Caption ("Gambar 2.1"), TOC, dan nomor halaman harus tetap benar saat dokumen berubah.

## Decision
Gunakan field Word: `SEQ`, `STYLEREF`, `TOC`/`TOC \c`, `PAGE`, dan API native
(`Range.InsertCaption`, `TablesOfContents.Add`, `PageNumbers`). WShort tidak menghitung nomor
untuk ditulis sebagai teks.

## Alternatives
1. **Hitung sendiri, tulis teks** — selalu "benar" saat ditulis, salah setelah edit; tidak
   mendukung cross-reference/daftar.
2. **Hitung sendiri + update on save** — menambah hook save, tetap tidak kompatibel dengan
   fitur Word (cross-ref, TOF).
3. **Field + auto-update setiap edit** — benar tapi lambat pada dokumen besar.

## Consequences
- (+) Renumber otomatis, cross-reference bekerja, daftar otomatis bekerja.
- (+) Kompatibel dengan dokumen yang dibuat manual oleh user.
- (−) Field bisa menampilkan nilai basi sampai di-update → butuh UX "perlu update".
- (−) Nama field/style terlokalisasi → butuh alias map + enum builtin.
- (−) Di Office.js tidak ada API field → fitur ini tidak tersedia di add-in.
