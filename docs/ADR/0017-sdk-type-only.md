# ADR-0017: SDK tipe-saja dan kontrak `wshort:api`

**Status:** Accepted

## Context

Path jail hanya mengizinkan berkas di root plugin dan `wshort:api`. Runtime SDK
yang di-bundle ke plugin akan membuat salinan kelas error sendiri, sehingga
`instanceof` tidak cocok dengan error dari host.

## Decision

- SDK adalah tipe saja; implementasi runtime ada di `wshort:api`.
- SDK menyediakan `declare module "wshort:api"` agar editor dapat memeriksa
  `import { invoke } from "wshort:api"`.
- Import non-tipe ke `@wshort/sdk` harus gagal dengan pesan jelas.
- `WshortError` hanya satu salinan per isolate; `instanceof` sah di dalam satu
  plugin. `err.code` dan `err.name` dipakai untuk error lintas batas.
- `apiVersion` ada di manifest plugin dan `wshort:api`; host menolak versi yang
  tidak kompatibel saat load.

## Consequences

- Penulis plugin memakai `import type` untuk SDK dan `import` biasa untuk
  `wshort:api`.
- Ketidakcocokan versi terdeteksi saat load, bukan saat runtime.
