# Word COM Adapter (`wshort-word-com`)

Dokumen ini adalah kontrak kerja untuk adapter Word Host A (Windows COM).
Tujuannya: hal-hal yang tidak terlihat di macOS tetap tercatat sebagai
persyaratan dan test sebelum `WordComAdapter` ditulis.

Status singkat: skeleton STA worker + contract suite sudah ada; implementasi
COM nyata belum. Semua bagian bertanda **[Windows]** belum bisa dijalankan di
macOS.

## 1. Urutan implementasi (setiap langkah digerbangi Word sungguhan)

1. `probe_capabilities()` — hanya baca, paling aman.
2. Jalankan contract suite Windows terhadap adapter (lihat §2).
3. `read_context()` — dokumen aktif, selection, read-only.
4. Satu `apply_op` ujung ke ujung, termasuk undo group dan pemulihan state.
5. Operasi `DocumentOp` sisanya.
6. Hook shortcut global (Fase 2) — terpisah dari adapter COM.

Jangan lanjut ke langkah berikutnya sebelum suite kontrak langkah saat ini
lulus terhadap Word nyata. Rekam transkrip hasil panggilan nyata sebagai
fixture (lihat §7).

## 2. Contract suite

Satu suite generik di `crates/wshort-word-com/tests/contract.rs` menerima
pabrik adapter (`Fn() -> Box<dyn WordPort>`). Fake dan adapter COM memanggil
fungsi yang sama.

| Kasus | Fake (macOS) | COM (Windows) |
|---|---|---|
| Word tidak tersedia: `WSH-WORD-0101`, retryable | otomatis | `#[ignore]`, Word harus ditutup |
| Context stabil untuk dua pembacaan | otomatis | `#[ignore]`, Word + dokumen |
| Word sibuk (RPC_E_CALL_REJECTED) → retry backoff dalam batas | otomatis | `#[ignore]`, manual (dialog modal) |
| Word menutup/crash (RPC_E_DISCONNECTED) → attach ulang | otomatis | `#[ignore]`, manual (tutup Word) |
| Word hang → `WSH-WORD-0103`, lalu degraded `WSH-WORD-0105` (tidak retryable), tidak menumpuk antrean | otomatis | `#[ignore]`, manual (hang dengan debugger) |
| Terputus saat `apply_op` → `WSH-WORD-0106` hasil tidak diketahui, tidak di-retry | otomatis | `#[ignore]`, manual (kill WINWORD saat apply) |
| Capability tidak tersedia: `WSH-SYS-0805`, dokumen **tidak berubah** | otomatis | manual (capability bergantung fitur) |
| Protected View / read-only / protected document / versi tidak didukung | — | manual, lihat §5 |
| `apply_op` gagal → `ScreenUpdating` dan opsi kembali ke nilai awal | — | manual, lihat §6 |
| Hook callback tidak pernah memanggil COM/RPC/plugin | review/test sink | review eksplisit |

Test Windows yang butuh Word memakai `#[ignore]` dengan alasan yang jelas.
CI menghitung dan menampilkan jumlah test yang di-skip di ringkasan job
(`GITHUB_STEP_SUMMARY`), jadi skip tidak pernah diam-diam.

## 3. Matriks kegagalan COM yang wajib ditangani

| Risiko | Perilaku yang diwajibkan | Kode |
|---|---|---|
| Word sibuk / menolak panggilan (`RPC_E_CALL_REJECTED`, `RPC_E_SERVERCALL_RETRYLATER`) | Hanya aman di-retry jika panggilan **ditolak sebelum diproses**. Retry dengan backoff eksponensial + jitter dan batas total waktu (bukan tunggu tanpa batas) | `WSH-WORD-0104` bila batas habis |
| Word menutup/crash pada panggilan baca (`RPC_E_DISCONNECTED` dan sejenis) | Lepas referensi COM, worker tetap hidup, attach ulang pada panggilan berikutnya | `WSH-WORD-0101` (transient) |
| Word menutup/crash di tengah `apply_op` | **Jangan retry otomatis**: hasil mutasi tidak diketahui. Lepas referensi, laporkan agar user memeriksa dokumen | `WSH-WORD-0106` (tidak retryable) |
| Word menggantung | Batas waktu di sisi pemanggil **longgar dan bisa dikonfigurasi** (`WSH_WORD_HANG_TIMEOUT_MS`, default 30 dtk, minimum 1 dtk): dokumen besar yang sah tidak boleh memicu degraded. Setelah batas, adapter ditandai **degraded** permanen untuk proses ini; panggilan baru langsung ditolak (bukan "sibuk") dan antrean tidak menumpuk | `WSH-WORD-0105` |
| Panggilan COM tidak bisa dibatalkan sembarangan | Sebelum menyatakan degraded, coba `CoEnableCallCancellation` di STA lalu `CoCancelCall` dari pemanggil, dan tunggu grace period. Degraded hanya jika tetap terblokir. **[Windows, verifikasi]** | `WSH-WORD-0105` |
| STA worker butuh message pump | Worker memompa pesan saat menunggu. Bila adapter hanya polling dan tidak memakai event sink Word, pastikan **tidak ada** sink event yang dipasang. **[Windows, verifikasi]** | — |
| Attach, jangan launch | Gunakan instance Word yang sudah berjalan (ROT/`GetActiveObject`). Jangan `CreateObject`/`Word.Application` baru. **[Windows, verifikasi]** | `WSH-WORD-0101` |
| Beberapa instance Word | Definisikan pilihan (instance dengan dokumen aktif terakhir / jendela foreground) dan dokumentasikan. Jangan menebak diam-diam. | — |
| Elevation mismatch | Word sebagai admin tidak terlihat/ditolak oleh WShort non-admin. Laporkan dengan pesan yang bisa ditindaklanjuti. | `WSH-WORD-0101` |
| Referensi menahan `WINWORD.EXE` | Jangan simpan objek COM antar-perintah kecuali perlu; lepas saat idle. | — |
| Protected View / read-only / protected | `probe_capabilities` membedakan: Word tidak berjalan, tidak ada dokumen aktif, Protected View, dokumen terproteksi, versi tidak didukung — masing-masing pesan UI yang berbeda | `WSH-WORD-0101` / `WSH-DOC-0201` / `WSH-DOC-0202` |
| Efek samping `apply_op` | Bungkus satu grup undo (`UndoRecord`) agar gagal setengah jalan bisa dibatalkan satu langkah. Pulihkan `ScreenUpdating` dan opsi lain lewat RAII walau error. **[Windows, verifikasi `UndoRecord`]** | `WSH-DOC-0410` |

Catatan semantik cancel: efek yang sudah terjadi tidak di-rollback otomatis,
tetapi dengan satu grup undo pengguna dapat membatalkannya dengan satu Ctrl+Z.

## 4. Worker STA

- Satu thread STA khusus, `CoInitializeEx(COINIT_APARTMENTTHREADED)`.
- Semua panggilan COM lewat channel request; tidak ada COM dari thread lain.
- Message pump saat menunggu (atau jaminan tidak ada event sink).
- Status worker: `Attached`, `Detached`, `Degraded`.
- **Ambang hang:** default 30 detik, dapat diubah lewat
  `WSH_WORD_HANG_TIMEOUT_MS` (minimum 1 detik). Nilai default sengaja longgar
  agar operasi sah pada dokumen besar tidak mematikan integrasi. Turunkan hanya
  setelah mengukur latensi Word di mesin target.
- **Urutan sebelum degraded:** `CoEnableCallCancellation` di STA, lalu
  `CoCancelCall` dari pemanggil, lalu tunggu grace period. Degraded hanya jika
  panggilan masih terblokir; pembatalan yang berhasil tidak menandai degraded.
- **Kebijakan degraded: permanen sampai aplikasi di-restart.** Thread STA yang
  terblokir di dalam panggilan COM tidak bisa dihentikan dengan aman, sama
  seperti thread V8. Kami **tidak** membuat worker STA baru: worker lama akan
  bocor dan jumlahnya tidak terbatas. Karena itu degraded mengembalikan
  `WSH-WORD-0105` (Fatal, `retryable() == false`). UI menampilkan penyebab
  (Word tidak menjawab dalam N ms) dan satu tindakan jelas: **restart
  aplikasi**. Jumlah thread bocor karena kebijakan ini: 0.
- Hasil yang tidak diketahui (`WSH-WORD-0106`) diteruskan ke tabel idempotency
  host sebagai entri **Unknown**. Retry dengan kunci yang sama mengembalikan
  `WSH-RT-0525`, bukan mengeksekusi ulang operasi.
- Jangan antrekan panggilan tanpa batas saat worker terblokir.
- Retry hanya untuk penolakan sebelum diproses; setiap loop retry punya batas
  total waktu, backoff eksponensial, dan jitter.

## 5. Probe capability dan dokumen

`probe_capabilities()` harus membedakan minimal:

1. Word tidak berjalan → `WSH-WORD-0101`.
2. Word berjalan, tidak ada dokumen aktif → `WSH-DOC-0201`.
3. Dokumen di Protected View → capability baca terbatas; jangan mencoba bypass.
4. Dokumen read-only → capability tulis false, `WSH-DOC-0202`.
5. Dokumen terproteksi (editing restriction) → tolak edit, pesan jelas.
6. Versi Word tidak didukung → `UnsupportedPlatform` / pesan update.

## 6. Efek samping dan undo

Saat `apply_op`:

1. Simpan nilai `ScreenUpdating` (dan opsi yang diubah) di guard RAII.
2. Mulai `UndoRecord` (satu grup untuk seluruh operasi).
3. Jalankan operasi.
4. Akhiri grup undo; jika gagal, batalkan grup bila memungkinkan.
5. Restore semua opsi lewat `Drop` guard, termasuk saat panic/error.

Uji manual Windows: jalankan `apply_op` yang gagal di tengah, lalu pastikan
`ScreenUpdating` kembali ke nilai awal dan satu Ctrl+Z membatalkan sisa efek.

## 7. Fixture transkrip Word nyata

Saat mesin Windows tersedia:

1. Rekam request → response/error untuk `context`, `apply` (per `DocumentOp`),
   dan probe capability dalam kondisi: normal, read-only, Protected View,
   Word sibuk, Word ditutup.
2. Simpan sebagai fixture JSON di `crates/wshort-word-com/tests/fixtures/`
   (jangan berisi isi dokumen pengguna; redaksi teks).
3. Fake adapter memutar fixture tersebut agar perilakunya tidak menyimpang.

## 8. Prosedur uji manual (Windows + Word)

| Skenario | Langkah | Ekspektasi |
|---|---|---|
| Word tertutup | Tutup Word, jalankan `cargo test -p wshort-word-com -- --ignored word_com_unavailable_contract` | `WSH-WORD-0101`, retryable, tanpa panic/hang |
| Word sibuk | Buka dialog modal Word, jalankan `word_com_busy_retries_contract` | Retry terbatas lalu sukses atau `WSH-WORD-0104` |
| Word ditutup mid-session | Attach, lalu tutup Word, panggil context | `WSH-WORD-0101`, panggilan berikutnya attach ulang |
| Word hang | Bekukan Word (debugger), panggil context | `WSH-WORD-0103`, lalu `WSH-WORD-0105` (tidak retryable) untuk panggilan baru |
| Terputus saat apply | Mulai `apply_op`, kill `WINWORD.EXE` di tengah operasi | `WSH-WORD-0106`, tidak ada retry otomatis; periksa dokumen |
| Protected View | Buka file dari internet (Protected View), probe | Status Protected View, bukan "Word tidak berjalan" |
| Read-only | Buka file read-only, probe + apply | Capability tulis false / `WSH-DOC-0202` |
| Restore state | Paksa `apply_op` gagal, periksa `ScreenUpdating` | Kembali ke nilai awal |

## 9. Di luar cakupan dokumen ini

- Hook global Win32 (Fase 2): aturan keamanan ada di `SECURITY.md` §11.
- Host B (Office.js): `apps/addin`.
- Benchmark latency: butuh mesin fisik/VM tetap, bukan VM laptop.


## 10. Checklist merge PR `WordComAdapter`

Test `#[ignore]` **tidak pernah berjalan di CI** (runner biasa tidak punya
Word). CI hanya menampilkan jumlah yang di-skip. Karena itu PR yang menyentuh
`WordComAdapter` wajib:

1. Menjalankan di mesin Windows dengan Microsoft Word terpasang:
   `cargo test -p wshort-word-com -- --ignored`
2. Melampirkan log lengkap perintah itu ke deskripsi PR (termasuk hasil
   `word_com_unavailable_contract`, `word_com_connected_contract`, dan test
   manual yang relevan).
3. Mencatat versi Word dan target build (x64/ARM64) di PR.
4. Menjalankan ulang prosedur manual §8 yang berubah.

Tanpa lampiran itu, PR belum memenuhi definisi selesai meskipun CI hijau.
