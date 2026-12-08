# ADR-0016: Bundle `wshort:api` sebagai satu berkas

**Status:** Accepted

## Context

Bootstrap menangkap `Deno.core.ops` di lexical scope modul `wshort:api`, lalu
menghapus `Deno` dari global. Memecah API menjadi beberapa modul menambah graf
modul yang harus diamankan sebelum penghapusan tersebut.

## Decision

- `wshort:api` tetap satu berkas hasil gabungan pada compile time.
- `createApi(ops)` adalah fungsi internal, tidak diekspor pada build produksi.
- Tidak memakai top-level await dan tidak mendefinisikan global baru selain
  `console` dan `queueMicrotask` yang sudah disepakati.
- Hanya `wshort:api` yang dapat di-resolve dari kode plugin.

## Consequences

- Permukaan import plugin tetap satu.
- Test Fase 1 (allowlist global, console, terminate) wajib dijalankan ulang
  setelah refactor.
