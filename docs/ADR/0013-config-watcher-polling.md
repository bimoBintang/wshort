# ADR-0013: Config watcher — polling + content hash

**Status:** Accepted

## Context
Config harus bisa diedit saat aplikasi berjalan, dan perubahan harus terdeteksi tanpa
me-restart. Kandidat: OS notification API (`ReadDirectoryChangesW`, `FSEvents`, inotify)
atau polling.

## Decision
Polling dengan interval 500 ms, debounce 300 ms, dan signature `(len, mtime, content-hash)`.
Implementasi: `crates/wshort-config/src/watch.rs`.

## Alternatives
1. **`notify` crate (OS notifications)** — latency ~0 ms, tapi:
   - tiga jalur kode platform yang berbeda;
   - perilaku aneh pada network drive, WSL, dan editor yang menulis via replace-rename;
   - satu dependency baru dengan riwayat bug platform-specific.
2. **Polling mtime saja** — lebih murah, tapi gagal ketika granularitas timestamp kasar
   (HFS+, beberapa SMB share) atau editor mempertahankan mtime.
3. **Tidak ada watcher (restart manual)** — paling sederhana, tapi UX buruk dan bertentangan
   dengan "edit config, langsung berlaku".

## Consequences
- (+) Satu jalur kode, deterministik, mudah diuji (test memakai interval 20 ms).
- (+) Content hash menghilangkan seluruh kelas bug timestamp; file config ~2 KB sehingga
  biaya baca 2×/detik tidak terukur.
- (−) Deteksi terlambat hingga ~800 ms (poll + debounce). Dapat diterima: config bukan
  jalur kritis, dan reload tidak boleh mengganggu input.
- (−) Jika file sangat besar (tidak akan terjadi; config dibatasi oleh skema), polling
  membaca seluruh isi. Mitigasi: batas ukuran file saat load (lihat SECURITY.md).
- Catatan: watcher ini **tidak** dipakai untuk context detection (foreground window), di
  mana polling 100 ms ditolak karena alasan berbeda — lihat ALGORITHMS.md §1.5.2.
