# ADR-0014: JSON Schema dibangkitkan dari tipe Rust

**Status:** Accepted

## Context
Config TOML divalidasi dengan JSON Schema. Skema bisa ditulis tangan sebagai file `.json`,
atau dibangkitkan dari struct Rust.

## Decision
Skema dibangkitkan dengan `schemars` dari `wshort_config::Config` dan di-cache sekali per
proses (`OnceLock`). Validasi memakai `jsonschema` (tanpa fitur resolusi HTTP).

## Alternatives
1. **Skema JSON manual** — bisa lebih longgar/ketat dari model, dan pasti melenceng seiring
   waktu. Butuh test sinkronisasi tambahan yang tetap tidak menjamin konsistensi.
2. **Hanya serde, tanpa skema** — pesan error serde tidak punya path yang konsisten dan tidak
   bisa dipakai ulang untuk manifest plugin / payload API.
3. **Skema manual + test** — dua sumber kebenaran; setiap perubahan field harus diubah di dua
   tempat.

## Consequences
- (+) Satu sumber kebenaran: ubah struct → skema ikut berubah. `deny_unknown_fields`
  diterjemahkan menjadi `additionalProperties: false`, sehingga typo ditolak.
- (+) Skema yang sama bisa diekspor untuk editor (autocomplete TOML) dan untuk manifest plugin.
- (−) Kualitas pesan error bergantung pada `jsonschema`; karena itu ada lapisan validasi
  semantik terpisah dengan pesan yang ditulis manusia (dan kode `WSH-CFG-*`).
- (−) Menambah dependency build-time (`schemars`) dan runtime (`jsonschema`). Ukuran dan waktu
  kompilasi diterima; keduanya tidak masuk ke jalur input latency.
