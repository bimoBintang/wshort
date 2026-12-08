# ADR-0003: `deno_core` sebagai runtime JS

**Status:** Accepted

## Context
Plugin harus JavaScript/TypeScript, dapat di-sandbox sebagian, dengan startup cepat dan
kemampuan async.

## Decision
`deno_core` (V8) + `deno_ast` untuk transpile. Setiap plugin mendapat satu isolate pada satu
thread worker sendiri (lihat ADR-0015). Snapshot ditunda sampai pengukuran Windows tersedia.

## Alternatives
| Opsi | + | − |
|---|---|---|
| Node sidecar | npm, matang | Proses terpisah, ~50 MB+, IPC, sandbox lemah |
| QuickJS | Kecil, isolasi murah | Tanpa JIT, ekosistem TS terbatas |
| Boa | Rust murni | Belum produksi |
| V8 langsung (`rusty_v8`) | Kontrol penuh | Menulis ulang runtime (module loader, ops) |

## Consequences
- (+) TS native, `op2(async)` bersih, snapshot mempercepat init.
- (−) Binary besar (~25–40 MB), build V8 berat (CI butuh cache).
- (−) Tidak ada unload modul → reload = restart isolate.
- (−) Isolate per plugin bukan sandbox OS; plugin masih berbagi proses dan hak OS WShort.

Host-op dijalankan sebagai task milik runtime host dan dilacak terpisah dari waiter JS.
Pembatalan waiter membuang respons, bukan kerja mutasi yang sudah dimulai; hasil “dibatalkan”
tidak menjamin dokumen tidak berubah. Plugin tetap memakai kontrak request/response dan tidak
mendapat API untuk membuat background task sendiri. Op tersisa didrain sebelum command selesai.

Shutdown menjalankan deactivate paralel, lalu memakai terminate V8 bila deadline terlewati.
Worker di-join hanya setelah sinyal selesai; jika worker atau task host masih berjalan, ID tetap
dikarantina dan reaper melepasnya setelah keduanya benar-benar selesai. Hasil shutdown per plugin
adalah `Clean`, `Forced`, atau `Quarantined`.

Path jail membaca modul dari handle yang final path-nya diverifikasi. Root handle ditahan selama
plugin hidup; di Windows handle tidak berbagi delete, sehingga update/uninstall plugin mensyaratkan
unload. Hard link tetap tidak terdeteksi. Klaim `[REAL]` untuk termination dan path jail menunggu
tes Windows lulus.
