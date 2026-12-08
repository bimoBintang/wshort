# WShort — ROADMAP

Setiap milestone memakai template 12 poin. Estimasi bersifat relatif (ideal engineer-days),
bukan komitmen tanggal.

**Critical path:** M0 → M1 → M6 (COM) → M7 → M8. M6 adalah risiko terbesar; PoC-nya
dikerjakan di M0, bukan di M6.

---

## M0 — Architecture Research

1. **Tujuan:** membuktikan/menyangkal asumsi teknis yang menopang seluruh arsitektur.
2. **Problem:** brief mengasumsikan shortcut, COM, dan Office.js bisa bekerja dengan cara
   yang sama; verifikasi awal menunjukkan tidak.
3. **Pendekatan:** 10 PoC terpisah, masing-masing dengan hipotesis + kriteria lulus, di
   Windows 11 + Word 365 (VM). Tidak ada kode produksi.
4. **Algoritma:** belum ada; fokus pengukuran (latency histogram, memory).
5. **Data structures:** hanya skrip benchmark.
6. **Dependensi:** tidak ada.
7. **Tasks:** lihat tabel PoC di bawah; tulis ADR-0001..0006 setelah hasil.
8. **Unit tests:** tidak ada (ini riset).
9. **Integration tests:** PoC itu sendiri, dengan skrip reproduksi.
10. **Acceptance:** semua PoC punya hasil terukur + keputusan go/no-go tertulis.
11. **Risiko:** PoC menunjukkan hook tidak stabil / COM terlalu lambat → arsitektur berubah
    (rencana cadangan: `KeyBindings` mode, atau batasi ke add-in).
12. **DoD:** `docs/poc/RESULTS.md` berisi angka, bukan opini; ADR diperbarui.

### PoC wajib

| ID | Hipotesis | Metode | Lulus bila |
|---|---|---|---|
| P1 | LL hook bisa swallow `Ctrl+Alt+1` hanya saat Word foreground | App Win32 + Word | Word tidak menerima karakter; app lain normal; 8 jam tanpa hook dicabut |
| P2 | Hook tetap berfungsi saat Word elevated | Jalankan Word as admin | Terdeteksi & dilaporkan; tidak crash |
| P3 | `GetActiveObject("Word.Application")` + late-bound `IDispatch` bisa set style | Rust `windows` crate | Style berubah < 100 ms, tanpa early binding |
| P4 | Enumerasi `KeyBindings` cukup cepat & akurat | 500 binding | < 300 ms, cache hit < 5 ms |
| P5 | `deno_core` + snapshot + `op2` async round-trip | Runtime minimal | Init < 30 ms; round-trip < 1 ms |
| P6 | TS transpile via `deno_ast` + cache | 50 file plugin | Cold < 500 ms, warm < 50 ms |
| P7 | Add-in WebView2 bisa `fetch` ke `https://127.0.0.1` dengan token + CORS | Add-in sideload | Request sukses, tanpa error mixed-content/CORS |
| P8 | `InsertCaption` + `SEQ` menghasilkan nomor yang benar & auto-update | Fixture docx | Renumber benar setelah insert di tengah |
| P9 | `UndoRecord` mengelompokkan 5 edit jadi 1 undo | Fixture | Satu Ctrl+Z membatalkan semua |
| P10 | Isolate kedua menambah RAM & startup berapa | 5 isolate | Data untuk keputusan M11 |
| P11 | Field code terlokalisasi (Word ID) bisa dibaca & ditulis | Word UI bahasa Indonesia | Baca/tulis benar |

---

## M1 — Rust Host

1. **Tujuan:** kerangka aplikasi yang bisa dijalankan, dengan config, logging, tray, dan
   dependency injection manual.
2. **Problem:** belum ada tempat untuk meletakkan komponen; tanpa ini semua milestone lain
   menumpuk di satu binary yang tidak terstruktur.
3. **Pendekatan:** workspace cargo multi-crate sesuai `ARCHITECTURE.md` §3; `wshort-app`
   sebagai composition root; Tauri shell minimal (tray + window kosong).
4. **Algoritma:** config load → validate → migrate (§1.6 `ALGORITHMS.md`); atomic write.
5. **Data structures:** `Config`, `WShortError`, `AppState`, `ServiceRegistry` (struct biasa).
6. **Dependensi:** `serde`, `toml`, `jsonschema`, `tracing`, `thiserror`, `tauri`.
7. **Tasks:** WS-101..WS-118 (`TASKS.md`).
8. **Unit tests:** config parse/validate/migrate; atomic write; error code mapping.
9. **Integration tests:** start → tray → shutdown bersih; safe mode.
10. **Acceptance:** startup P95 < 1.5 s; config korup tidak membuat app gagal start;
    `--safe-mode` berfungsi.
11. **Risiko:** over-engineering crate (terlalu banyak crate kosong) → mulai 6 crate, pecah
    hanya bila perlu.
12. **DoD:** app jalan di Win11, log terstruktur, test hijau, README dev.

---

## M2 — Deno Core Integration

1. **Tujuan:** runtime JS/TS embedded yang bisa memuat modul dan menjalankan kode dengan
   batas yang jelas.
2. **Problem:** `deno_core` tidak menyediakan module loader, transpiler, atau permission
   model siap pakai.
3. **Pendekatan:** custom `ModuleLoader` + `deno_ast`; satu isolate per plugin dan satu worker
   thread per isolate. Snapshot ditunda sampai pengukuran Windows tersedia (lihat `STATUS.md`).
4. **Algoritma:** content-hash cache; resolve lalu buka handle, verifikasi final path, dan
   hash/transpile byte yang dibaca dari handle tersebut. Windows junction race test wajib.
5. **Data structures:** `WshortLoader`, `ModuleCache`, `RuntimeHandle`.
6. **Dependensi:** `deno_core`, `deno_ast`, `tokio`.
7. **Tasks:** WS-201..WS-212.
8. **Unit tests:** resolve menolak traversal; cache hit/miss; transpile error reporting.
9. **Integration tests:** load `main.ts` yang mengimpor `wshort:api`; eval error; shutdown.
10. **Acceptance:** init < 30 ms dengan snapshot; plugin TS 50 file load < 500 ms cold.
11. **Risiko:** ukuran binary & waktu build V8 → terima; dokumentasikan requirement toolchain.
12. **DoD:** runtime bisa load/eval/unload (restart) tanpa leak yang terukur.

---

## M3 — Rust-JS Bridge

1. **Tujuan:** kontrak request/response yang aman, ter-serialisasi, dan bisa di-debug.
2. **Problem:** tanpa bridge, plugin tidak bisa melakukan apa pun; bridge yang salah menjadi
   sumber deadlock & kebocoran.
3. **Pendekatan:** JSON-RPC 2.0 di atas `op2(async)`; permission gate di Rust; error mapping.
4. **Algoritma:** correlation map; timeout; backpressure (bounded channel).
5. **Data structures:** `RpcRequest`, `RpcResponse`, `RpcError`, `PendingCalls`.
6. **Dependensi:** M2, `serde_json`.
7. **Tasks:** WS-301..WS-315.
8. **Unit tests:** envelope validation; error mapping; timeout; cancel.
9. **Integration tests:** 1000 call paralel; 1 call yang menggantung → timeout, runtime tetap
   hidup; permission denied.
10. **Acceptance:** round-trip P99 < 2 ms (tanpa COM); tidak ada deadlock pada 10k call.
11. **Risiko:** op async + re-entrancy V8 → uji dengan plugin yang memanggil op dari dalam op.
12. **DoD:** SDK TS bisa `await word.context()` end-to-end ke mock adapter.

---

## M4 — Desktop UI

1. **Tujuan:** UI untuk shortcut, plugin, settings, command palette.
2. **Problem:** config TOML tidak bisa diedit manusia biasa; konflik shortcut butuh visual.
3. **Pendekatan:** React + TS + Tailwind; state via TanStack Query + Zustand; semua data dari
   Tauri IPC; tidak ada logika bisnis di UI.
4. **Algoritma:** conflict visualization (graph sederhana); debounce pencarian 150 ms.
5. **Data structures:** mirror tipe dari `DATA_MODEL.md` (generated).
6. **Dependensi:** M1, M3, M5 (untuk menampilkan shortcut).
7. **Tasks:** WS-401..WS-420.
8. **Unit tests:** komponen kritis (shortcut recorder, conflict list) dengan Vitest.
9. **Integration tests:** Playwright terhadap WebView2 (via Tauri driver).
10. **Acceptance:** user bisa menambah shortcut, melihat konflik, menyimpan; tanpa reload app.
11. **Risiko:** WebView2 vs hook interplay (fokus) → uji P1 ulang dengan app berjalan.
12. **DoD:** alur "install → tambah shortcut → jalankan" selesai tanpa edit file manual.

---

## M5 — Shortcut Engine

1. **Tujuan:** mesin shortcut yang cepat, aman, dan tidak mengganggu aplikasi lain.
2. **Problem:** butuh interception yang bisa di-swallow, sadar konteks, dan tahan terhadap
   hook dicabut Windows.
3. **Pendekatan:** `WH_KEYBOARD_LL` di thread khusus + FSM + HashMap matcher + watchdog;
   context gate 2 tingkat (proses, lalu COM).
4. **Algoritma:** `ALGORITHMS.md` §1.2–§1.5.
5. **Data structures:** `KeyState`, `ShortcutIndex`, `PrefixNode`, `ConflictGraph`.
6. **Dependensi:** M1 (config), sebagian M6 (context dalam).
7. **Tasks:** WS-501..WS-522.
8. **Unit tests:** normalisasi (property-based), FSM transisi, matching, konflik, prioritas.
9. **Integration tests:** `SendInput` sintetis (dengan flag test), Word foreground/background,
   hook re-install setelah simulasi timeout.
10. **Acceptance:** latency hook P99 < 1 ms; tidak ada karakter nyasar; Word tidak terganggu;
    8 jam soak tanpa hook hilang; fail-open saat error.
11. **Risiko:** antivirus menandai hook (false positive) → code signing + dokumentasi; hook
    dicabut saat debug → watchdog + log.
12. **DoD:** 50 binding aktif, 0 konflik tak terdeteksi, soak test lulus.

---

## M6 — Word COM Integration

1. **Tujuan:** adapter Word yang aman, serialized, dan bisa dipulihkan.
2. **Problem:** COM adalah bagian paling rapuh: STA, HRESULT, dialog modal, Word keluar
   tiba-tiba.
3. **Pendekatan:** satu thread STA + message pump; late binding `IDispatch` untuk kompatibilitas
   lintas versi; newtype `!Send` untuk pointer; timeout watchdog.
4. **Algoritma:** retry untuk `RPC_E_CALL_REJECTED`; deteksi modal; attach/detach lifecycle.
5. **Data structures:** `ComApartment`, `WordApp`, `DispatchRef`, `DocumentContext`.
6. **Dependensi:** M1; P3 lulus.
7. **Tasks:** WS-601..WS-625.
8. **Unit tests:** HRESULT → `WShortError` mapping; retry policy; state machine attach/detach.
9. **Integration tests:** Word tidak jalan; Word jalan tanpa dokumen; protected view; Word
   ditutup saat command; dokumen read-only.
10. **Acceptance:** 1000 operasi berturut tanpa crash; tidak ada `RPC_E_WRONG_THREAD`; Word
    keluar → WShort mendeteksi < 1 s.
11. **Risiko:** Word versi lama beda perilaku → matriks uji versi; dialog modal menggantung →
    watchdog + pesan.
12. **DoD:** `context.get` akurat untuk 10 skenario dokumen; semua error terklasifikasi.

---

## M7 — Word Formatting Engine

1. **Tujuan:** operasi formatting berbasis style, konsisten, dan reversible.
2. **Problem:** formatting manual merusak konsistensi; style tidak ada di dokumen.
3. **Pendekatan:** style-first; `UndoRecord`; verifikasi; batch untuk mengurangi round-trip.
4. **Algoritma:** resolve style (builtin → nama → impor); verifikasi pasca; reset terbatas.
5. **Data structures:** `DocumentOp`, `StyleId`, `FontSpec`, `ParagraphSpec`.
6. **Dependensi:** M6.
7. **Tasks:** WS-701..WS-716.
8. **Unit tests:** resolusi style; pemetaan spec → op; guard read-only.
9. **Integration tests:** fixture `headings.docx`, `tracked.docx`, `rtl.docx`; 200 halaman.
10. **Acceptance:** apply style P50 < 150 ms; dokumen tidak berubah di luar target
    (dibuktikan diff `document.xml`); satu undo per command.
11. **Risiko:** style name lokal → gunakan enum builtin; track changes → konfirmasi.
12. **DoD:** 6 operasi formatting lulus golden test + tidak ada formatting manual.

---

## M8 — Caption & Numbering Engine

1. **Tujuan:** caption, daftar, dan page numbering yang benar dan bisa di-update.
2. **Problem:** nomor harus mengikuti struktur dokumen, bukan snapshot.
3. **Pendekatan:** field Word (`SEQ`, `STYLEREF`, `TOC`); `InsertCaption` native; validasi
   tanpa auto-fix.
4. **Algoritma:** `ALGORITHMS.md` §2–§4.
5. **Data structures:** `CaptionSpec`, `NumberingScheme`, `SectionNumberingPlan`.
6. **Dependensi:** M6, M7; P8, P9, P11 lulus.
7. **Tasks:** WS-801..WS-822.
8. **Unit tests:** komposisi field code; parsing hasil; deteksi gap/duplikat; plan validation.
9. **Integration tests:** insert 10 caption → renumber; hapus satu → gap terdeteksi; TOC/TOF
   update; 4 section numbering; RTL.
10. **Acceptance:** caption "Gambar 2.1" benar di dokumen 5 bab; update field < 5 s untuk 200
    halaman; daftar tidak duplikat saat dipanggil 2×.
11. **Risiko:** Word ID melokalisasi field → alias map; sub-caption ambigu → butuh keputusan user.
12. **DoD:** fixture `captions.docx` + `sections.docx` lulus semua acceptance, plus dokumen
    contoh "skripsi" end-to-end.

---

## M9 — Office.js Adapter

1. **Tujuan:** add-in yang berguna untuk subset fitur, dengan ekspektasi yang jujur.
2. **Problem:** Office.js tidak punya field, section, page numbering, atau shortcut.
3. **Pendekatan:** implementasi `DocumentOps` subset di TS; capability negotiation; UI
    menonaktifkan fitur yang tidak ada.
4. **Algoritma:** mapping op → Office.js call; batching `context.sync()`.
5. **Data structures:** `OfficeJsAdapter`, `CapabilitySet`.
6. **Dependensi:** M3 (SDK), M7/M8 (semantik op), P7.
7. **Tasks:** WS-901..WS-918.
8. **Unit tests:** mapping table lengkap (setiap op punya entri); error mapping Office.js.
9. **Integration tests:** Word on the web + Word desktop add-in; sideload; offline core.
10. **Acceptance:** 5 operasi inti bekerja di add-in; fitur tak didukung tersembunyi (bukan
    error); token pairing berhasil.
11. **Risiko:** perbedaan Word web vs desktop → matriks uji; manifest validation Marketplace.
12. **DoD:** add-in lulus uji di 2 platform, dokumentasi batasan terbit.

---

## M10 — Web Interface

1. **Tujuan:** registry plugin, dokumentasi, preset, konfigurasi akun.
2. **Problem:** distribusi plugin tanpa registry tidak scalable; user butuh contoh preset.
3. **Pendekatan:** Next.js (atau Vite SPA + API), Tailwind, ISR untuk halaman plugin; API
   terpisah dari core.
4. **Algoritma:** pencarian (Postgres FTS), paginasi cursor, signature verification saat publish.
5. **Data structures:** `PluginListing`, `Preset`, `User`.
6. **Dependensi:** M11 (format manifest), M12 (signing).
7. **Tasks:** WS-1001..WS-1016.
8. **Unit tests:** validasi manifest saat publish; paginasi.
9. **Integration tests:** publish → unduh → verifikasi signature di client.
10. **Acceptance:** plugin bisa ditemukan, diunduh, dipasang di desktop dengan verifikasi.
11. **Risiko:** moderation konten → review manual + laporan.
12. **DoD:** alur publish→install end-to-end di staging.

---

## M11 — Plugin System

1. **Tujuan:** plugin yang aman, bisa diisolasi, dan bisa dipulihkan dari kegagalan.
2. **Problem:** satu plugin buruk tidak boleh mematikan aplikasi.
3. **Pendekatan:** manifest + dep graph + lifecycle FSM + permission; runtime isolate per plugin
   sudah menjadi implementasi M2 (ADR-0015). M11 melengkapi manajemen manifest, dependency,
   review, dan lifecycle; proses terpisah tetap opsi untuk plugin berisiko tinggi.
4. **Algoritma:** `ALGORITHMS.md` §6 (Kahn, cycle detect, semver).
5. **Data structures:** `PluginManifest`, `PluginState`, `DepGraph`, `Permission`.
6. **Dependensi:** M2, M3, M10; P10.
7. **Tasks:** WS-1101..WS-1124.
8. **Unit tests:** graph (siklus, missing, versi konflik), lifecycle transisi ilegal, permission.
9. **Integration tests:** plugin throw saat activate; infinite loop → terminate; 3 strike →
   disabled; dependency gagal → blocked.
10. **Acceptance:** 10 plugin aktif, satu crash tidak memengaruhi yang lain (fase 2), startup
    tidak melambat > 200 ms.
11. **Risiko:** isolasi per-plugin menaikkan RAM → ukur, batasi jumlah.
12. **DoD:** plugin contoh (caption-pro) jalan end-to-end + dokumentasi authoring.

---

## M12 — Security & Testing

1. **Tujuan:** menutup celah yang diketahui dan membuktikan kualitas lewat test.
2. **Problem:** fitur sudah ada, tapi belum diuji terhadap skenario adversarial.
3. **Pendekatan:** threat model → test per ancaman; fuzzing parser; audit dependency.
4. **Algoritma:** fuzz target untuk parser chord, manifest, bibliografi.
5. **Data structures:** corpus fuzz; fixture dokumen.
6. **Dependensi:** M5–M11.
7. **Tasks:** WS-1201..WS-1220.
8. **Unit tests:** semua error code punya test; tidak ada `unwrap` di jalur produksi.
9. **Integration tests:** path traversal, token salah, origin salah, plugin jahat, dokumen
    rusak, 8 jam soak.
10. **Acceptance:** 0 temuan kritis/high terbuka; coverage domain > 80%; fuzz 24 jam tanpa crash.
11. **Risiko:** waktu; prioritaskan ancaman T1–T6.
12. **DoD:** laporan keamanan internal + checklist rilis.

---

## M13 — Public Release

1. **Tujuan:** rilis yang bisa dipasang, di-update, dan didukung.
2. **Problem:** distribusi, signing, dukungan, dan rollback.
3. **Pendekatan:** installer (MSI/MSIX) + auto-update bertanda tangan; channel stable/beta;
   crash reporting opt-in.
4. **Algoritma:** verifikasi signature update; rollback ke versi sebelumnya.
5. **Data structures:** `ReleaseManifest`.
6. **Dependensi:** semua.
7. **Tasks:** WS-1301..WS-1314.
8. **Unit tests:** verifikasi signature; manifest.
9. **Integration tests:** upgrade dari versi N-1; downgrade; config migration saat upgrade.
10. **Acceptance:** install bersih di Win10/11; upgrade tanpa kehilangan config; uninstall
    bersih (tanpa sisa hook/service).
11. **Risiko:** SmartScreen/AV → signing + reputasi; dukungan Word 2016 → matriks.
12. **DoD:** rilis 1.0 dengan dokumentasi, changelog, dan jalur dukungan.

---

## Metrik yang harus diukur (bukan diklaim)

| Metrik | Target awal | Diukur di |
|---|---|---|
| Startup → tray | < 1.5 s P95 | M1 |
| Runtime init | < 30 ms | M2 |
| Bridge round-trip | < 2 ms P99 | M3 |
| Hook callback | < 1 ms P99 | M5 |
| Shortcut → dokumen berubah | < 120 ms P95 | M5+M6 |
| Apply style | < 150 ms P50 | M7 |
| Update fields (200 hlm) | < 5 s | M8 |
| Plugin load | < 20 ms/plugin | M11 |
| Idle RAM | < 150 MB | M5+ |
| Idle CPU | < 0.5% | M5+ |

---

## Risk register

| Risiko | Prob. | Dampak | Mitigasi |
|---|---|---|---|
| Hook dicabut Windows | Sedang | Tinggi | Watchdog re-install + fail-open + log |
| COM tidak stabil di Word versi tertentu | Sedang | Tinggi | Late binding + matriks versi + retry |
| Office.js tidak bisa caption bernomor | **Tinggi** | Sedang | Nyatakan batasan; caption teks + peringatan |
| Antivirus false positive | Sedang | Tinggi | Code signing + submit whitelist |
| Scope creep (fitur dokumen tak terbatas) | Tinggi | Sedang | Non-goals di `ARCHITECTURE.md` §11 |
| Plugin ekosistem tidak tumbuh | Sedang | Rendah | Registry + contoh + dokumentasi |
| Word 2016 tidak mendukung API tertentu | Sedang | Sedang | Capability matrix + fallback |
| Tim belum punya mesin Windows | **Tinggi (saat ini)** | Tinggi | VM Windows / runner self-hosted sebelum M6 |
