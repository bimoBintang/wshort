# WShort — SYSTEM DESIGN

Dokumen ini menjawab "bagaimana bagian-bagian bekerja" untuk: runtime Rust↔JS, Word
abstraction layer, plugin system, error handling, performance, dan testing.

---

# 1. RUST ↔ JAVASCRIPT RUNTIME

## 1.1 Pilihan runtime

| Opsi | Kelebihan | Kekurangan | Verdict |
|---|---|---|---|
| `deno_core` (V8) | TS via `deno_ast`, ekosistem modern, `op2` async, satu isolate per plugin | Binary besar (~25–40 MB), build V8 berat; satu isolate memakai satu worker thread | **Dipilih** |
| Node.js sidecar | Ekosistem npm penuh | Proses terpisah, IPC, startup lambat, memori besar, kontrol sandbox lemah | Ditolak |
| QuickJS (`rquickjs`) | Kecil, mudah di-embed, isolasi murah per plugin | Ekosistem TS lemah, performa rendah, JIT tidak ada | Cadangan untuk isolasi fase 2 |
| Boa (Rust JS engine) | Murni Rust, mudah di-audit | Belum cukup matang untuk produksi | Ditolak |
| Lua/Rhai | Sandbox baik | Bukan JavaScript; requirement menyebut JS/TS | Ditolak |

## 1.2 Lifecycle runtime

```mermaid
stateDiagram-v2
  [*] --> Created
  Created --> Initialized: create isolate + snapshot + ops
  Initialized --> Running: run_event_loop
  Running --> Running: dispatch op / resolve promise
  Running --> Draining: shutdown requested
  Draining --> Stopped: onDeactivate selesai (3s/plugin), terminate lalu grace 1s
  Running --> Terminated: hard timeout / fatal error
  Terminated --> Stopped: isolate dropped
  Stopped --> [*]
```

Tahapan:

1. **Snapshot.** Saat build, jalankan `deno_core` snapshot berisi prelude SDK (`wshort-sdk-js`
   yang sudah di-bundle). Manfaat: startup isolate turun dari ~30–60 ms ke ~5–10 ms `[POC]`.
2. **Isolate.** `JsRuntime::new` dengan `RuntimeOptions`; extension berisi op WShort.
3. **Module loader.** Custom `ModuleLoader` (lihat 1.4).
4. **Event loop.** `runtime.run_event_loop(Default::default()).await` di thread T4,
   di-drive oleh tokio runtime single-thread khusus.

**Aturan:** `JsRuntime` **tidak** `Send`; seluruh akses hanya dari T4. Komunikasi masuk
lewat channel, bukan dengan menyentuh runtime dari thread lain.

## 1.3 TypeScript transpilation

`deno_core` **tidak** men-transpile TypeScript. Pipeline:

```
plugin.ts → deno_ast::parse_module (SWC) → transpile() → source map
          → cache: {content_hash}.js di %LOCALAPPDATA%/WShort/cache
```

- Cache key: SHA-256 isi file + versi transpiler + target ES. Bukan mtime (mtime tidak stabil
  setelah copy/restore).
- Source map disimpan agar stack trace menunjuk ke `.ts` asli.
- Type checking **tidak** dilakukan saat load (mahal). Dilakukan di `wshort plugin check`
  (CLI) dan CI plugin author. Alasan: `deno_core` tidak membawa checker; menambahkan `tsc`
  berarti membawa Node/Deno penuh.

## 1.4 Module loading & permission

```rust
impl ModuleLoader for WshortLoader {
    fn resolve(&self, specifier: &str, referrer: &str, _kind: ResolutionKind) -> Result<ModuleSpecifier> {
        // 1. Tolak skema selain file:/wshort:/plugin:
        // 2. "wshort:*" → modul SDK internal (dari snapshot, read-only)
        // 3. resolve relatif terhadap root plugin
        // 4. saat load, buka handle dan cocokkan final path dengan final path root
        // 5. baca bytes dari handle yang sama; jangan buka ulang lewat path
        // 5. Tolak jika ekstensi bukan .ts/.js/.json
    }
}
```

Aturan keamanan modul:
- Default **tidak ada** `http:`/`https:`/`npm:` import. Network import hanya jika permission
  `net.fetch` diberikan dan host mengaktifkan `allow_remote_modules` (default off).
- Import antar-plugin dilarang kecuali dideklarasikan sebagai dependency dan di-resolve ke
  entry resmi plugin tersebut.
- `node:` builtins tidak tersedia (tidak ada Node compat layer di fase 1).

## 1.5 Ops & async

```rust
// crates/wshort-runtime/src/ops.rs
#[op2(async)]
#[serde]
async fn op_wshort_call(
    state: Rc<RefCell<PluginCtx>>,
    #[serde] req: RpcRequest,
) -> Result<RpcResponse, JsErrorBox> {
    let plugin_id = state.borrow().plugin_id.clone();
    // 1. validasi bentuk request (method dikenal, params sesuai skema)
    // 2. cek permission (Rust, bukan JS)
    // 3. kirim ke executor (channel ke T2) dan await oneshot
    // 4. map error domain → JSON-RPC error object
    state.borrow().executor.call(plugin_id, req).await.map_err(Into::into)
}
```

Kenapa `#[op2(async)]` dan bukan plumbing promise manual: op async mengembalikan future yang
di-poll oleh event loop V8; host cukup mengirim hasil lewat channel. Tidak ada manipulasi
`v8::Promise` manual (rawan UB & kebocoran handle).

**Backpressure:** channel ke executor bounded (kapasitas 64). Jika penuh, op mengembalikan
error `-32005 BUSY` (bukan memblokir event loop). Plugin harus retry dengan backoff.

## 1.6 Error propagation

| Lapisan | Representasi | Konversi |
|---|---|---|
| Domain | `WShortError` (enum, `thiserror`) | → kode stabil |
| Bridge | JSON-RPC `error { code, message, data }` | `data` berisi `WShortError` terserialisasi |
| SDK JS | `WShortError extends Error` dengan `code`, `remediation`, `details` | Throw, bukan return `null` |
| UI | Tampilkan pesan + aksi (retry / buka log / nonaktifkan plugin) | — |

Stack trace JS **tidak** dikirim ke UI mentah; disimpan di log dengan `trace_id`, UI hanya
menampilkan `trace_id`.

## 1.7 Timeout, cancellation, dan "hard kill"

| Kasus | Mekanisme |
|---|---|
| Op lambat (COM) | `tokio::time::timeout` per op (default 5 s; update field 120 s) |
| Plugin `onActivate` lambat | timeout 3 s → plugin `FAILED` |
| Loop JS sinkron (`while(true)`) | **Tidak bisa** dihentikan dengan cancellation kooperatif |
| Solusi hard | `Isolate::terminate_execution()` → runtime harus dibuang & dibuat ulang |

Konsekuensinya, infinite loop menghentikan worker dan isolate plugin tersebut melalui
`terminate_execution`; plugin lain memakai isolate terpisah. Operasi ini kasar; state isolate
tidak bisa dipercaya dan ID tetap dikarantina sampai worker serta task host selesai.
Isolate melindungi heap dan global JS antar-plugin, tetapi tidak memberi batas proses atau OS.

## 1.8 Memory

- Batas heap V8 di-set saat create (mis. 128 MB) bila API mengizinkan `[POC]`.
- `JsRuntime` dibuang seluruhnya saat reload plugin (tidak ada "unload module" di V8).
  Artinya reload = restart isolate + re-init plugin aktif. Ini konsekuensi desain yang
  harus tercermin di UI ("mengaktifkan ulang plugin akan memuat ulang runtime").
- Metrik: `v8 heap used`, RSS proses, waktu GC (via `v8::Isolate` statistics bila tersedia).

---

# 2. WORD ABSTRACTION LAYER

## 2.1 Kontrak

```rust
pub enum DocumentOp {
    ApplyStyle       { target: Target, style: StyleId },
    SetFont          { target: Target, font: FontSpec },
    SetParagraph     { target: Target, para: ParagraphSpec },
    InsertCaption    { target: Target, spec: CaptionSpec },
    InsertSection    { at: Target, kind: SectionBreakKind },
    ApplyNumbering   { plan: SectionNumberingPlan },
    InsertList       { kind: ListKind, at: Target },
    UpdateFields     { scope: FieldScope },
    FormatBibliography { style: CitationStyle, entries: RangeSelector },
    Raw              { op: String, params: serde_json::Value }, // escape hatch, permission-gated
}

pub struct OpOutcome {
    pub changed: bool,
    pub affected_ranges: Vec<RangeRef>,   // untuk verifikasi & highlight di UI
    pub warnings: Vec<Warning>,
    pub duration_ms: u64,
}
```

`Target` = `Selection | ParagraphRange | WholeDocument | InlineShape(id) | Bookmark(name)`.
Semua target di-resolve **di dalam** adapter (bukan di domain), karena hanya adapter yang
tahu representasi Word.

## 2.2 Matriks capability

| Operasi | COM (Word desktop) | Office.js | Mock |
|---|---|---|---|
| Baca context | ✅ penuh | ✅ sebagian | ✅ |
| Apply style | ✅ | ✅ (`paragraph.style`) | ✅ |
| Font/paragraph | ✅ penuh | ✅ sebagian | ✅ |
| Caption insert | ✅ (`InsertCaption`) | ⚠️ manual (insert text + field terbatas) | ✅ |
| Cross-reference | ✅ | ❌ `[LIMIT]` | ✅ |
| Section management | ✅ | ❌ (tidak ada API section break) `[LIMIT]` | ✅ |
| Page numbering | ✅ | ❌ `[LIMIT]` | ✅ |
| Update semua field | ✅ | ⚠️ terbatas | ✅ |
| Bibliography formatting | ✅ | ⚠️ (bibliography API desktop-only) | ✅ |

Tabel ini **hidup** di `api/schema/capabilities.json` dan diuji: setiap `DocumentOp` wajib
punya entri untuk setiap host. Test gagal bila ada op tanpa entri → mencegah UI menjanjikan
fitur yang tidak ada.

## 2.3 Membaca context

Urutan & biaya (perkiraan, `[ASSUMPTION]` perlu diukur):

| Field | Sumber | Biaya relatif |
|---|---|---|
| `document.name`, `path` | `Document.Name/FullName` | 1 round-trip |
| `selection.type` | `Selection.Type` | 1 |
| `selection.text` (opsional, dibatasi 1 KB) | `Selection.Text` | 1 + transfer |
| `paragraph.style` | `Selection.Paragraphs(1).Style.NameLocal` | 2 |
| `section.index` | `Selection.Sections(1).Index` | 1 |
| `document.protection` | `Document.ProtectionType` | 1 |
| `track_revisions` | `Document.TrackRevisions` | 1 |
| `saved` | `Document.Saved` | 1 |

Aturan: **satu** `DocumentContext` per command, bukan per field. Ambil hanya field yang
dibutuhkan command (lazy per-field, tapi dalam satu batch COM call bila memungkinkan).

## 2.4 Formatting: style-first, bukan manual

```
apply_style(target, style):
  1. Resolve style: cari by builtin enum dulu (wdStyleHeading1), fallback by NameLocal.
  2. Jika style tidak ada di dokumen → tawarkan import dari template WShort, JANGAN buat
     style baru dengan nama mirip (menyebabkan duplikat "Heading 1" vs "Heading1").
  3. Set target.Style = style.
  4. Hapus override manual yang menghalangi style:
       - ParagraphFormat.Reset? TIDAK (menghapus setting user yang sah)
       - Hanya reset properti yang secara eksplisit di-set oleh WShort (lihat 2.5)
  5. Verifikasi: baca ulang Style.NameLocal == expected.
```

**Larangan eksplisit:** WShort tidak boleh melakukan formatting manual (set font size per
run, spasi manual, tab manual) untuk hal yang bisa dicapai lewat style. Alasan: konsistensi
dokumen, TOC/caption bergantung pada style, dan perubahan template global harus berlaku.

Pengecualian yang diizinkan (tercatat di ADR): perbaikan kecil yang tidak punya padanan
style (mis. `KeepWithNext` pada paragraf caption).

## 2.5 Transaksi, verifikasi, rollback

```rust
// Semua mutasi lewat helper ini
fn with_transaction<F>(word: &dyn WordPort, label: &str, f: F) -> Result<OpOutcome>
where F: FnOnce(&dyn WordPort) -> Result<OpOutcome> {
    let tx = word.begin_transaction(label)?;      // UndoRecord.StartCustomRecord
    match f(word) {
        Ok(outcome) => { word.commit(tx)?; Ok(outcome) }
        Err(e) => { word.rollback(tx)?; Err(e) }  // UndoRecord.EndCustomRecord + Undo
    }
}
```

`UndoRecord` (Word object model) mengelompokkan beberapa edit menjadi satu langkah undo —
ini memberi user satu Ctrl+Z untuk satu command WShort, dan menjadi mekanisme rollback kita
tanpa menyalin dokumen. `[DOC]` objek `UndoRecord` tersedia di Word 2010+.

Verifikasi pasca-operasi (wajib untuk operasi struktural):
- Insert section → `Sections.Count` bertambah tepat 1.
- Insert caption → paragraf baru ada, punya field SEQ, style caption benar.
- Apply numbering → setiap section target punya field PAGE, `StartingNumber` sesuai.
Jika verifikasi gagal → rollback + error `WSH-DOC-0421 VERIFICATION_FAILED` dengan detail.

## 2.6 Batching & performa COM

Setiap akses properti Word adalah panggilan lintas proses (marshal + STA). Prinsip:

1. **Kurangi round-trip**, bukan "optimasi mikro". 20 properti = 20 round-trip = bisa 10–40 ms.
2. `Application.ScreenUpdating = false` selama batch, restore di `Drop` (RAII guard).
3. Gunakan `Range` yang sudah di-cache dalam satu command, jangan re-resolve `Selection`
   berkali-kali (selection bisa berubah jika ada event).
4. Hindari `Selection` untuk operasi massal; pakai `Range`/`Document.Content`.
5. Jangan panggil `Fields.Update` di dalam loop.

---

# 3. PLUGIN SYSTEM

## 3.1 Discovery

```
%APPDATA%/WShort/plugins/
  └─ @author/plugin-name/
       ├─ plugin.json      (manifest, wajib)
       ├─ main.ts|main.js  (entry, wajib)
       ├─ icon.svg
       └─ README.md
```

Aturan: direktori satu level = satu plugin; `plugin.json` wajib; symlink ditolak (kecuali
mode dev dengan flag eksplisit); ukuran total dibatasi (default 20 MB) untuk mencegah
plugin "berisi" payload besar.

## 3.2 Manifest (skema lengkap di `DATA_MODEL.md` §3)

```json
{
  "schemaVersion": 1,
  "id": "@wshort/caption-pro",
  "name": "Caption Pro",
  "version": "1.2.0",
  "apiVersion": "^1.0",
  "author": { "name": "...", "url": "..." },
  "description": "...",
  "entry": "main.ts",
  "dependencies": { "@wshort/core-utils": "^1.0" },
  "permissions": ["document.read", "document.write"],
  "commands": [
    { "id": "caption.insertFigure", "title": "Insert Figure Caption",
      "defaultChord": "Ctrl+Alt+G", "requires": ["document.write"] }
  ],
  "contributes": { "settings": "settings.schema.json" }
}
```

Validasi manifest: JSON Schema + aturan tambahan (id unik, permission dikenal, entry ada,
`apiVersion` kompatibel). Manifest **tidak** boleh mengeksekusi kode saat validasi.

## 3.3 Lifecycle FSM

```mermaid
stateDiagram-v2
  [*] --> Discovered
  Discovered --> Validated: manifest ok + signature ok
  Discovered --> Rejected: manifest invalid
  Validated --> Loaded: modul di-resolve & transpile
  Loaded --> Initialized: onActivate sukses (< 3 s)
  Initialized --> Active: command terdaftar
  Active --> Disabled: user disable / error berulang
  Disabled --> Loaded: user enable (runtime restart)
  Active --> Failed: exception/timeout
  Failed --> Disabled: quarantine (3 strike)
  Loaded --> Unloaded: shutdown
  Active --> Unloaded: shutdown
  Unloaded --> [*]
```

Tabel transisi + efek samping wajib eksplisit di kode (`enum PluginState` + `fn transition`),
bukan `if` tersebar. Setiap transisi menulis log `plugin.state_changed`.

## 3.4 Error recovery

| Kegagalan | Aksi |
|---|---|
| Manifest invalid | `Rejected`, tampilkan alasan; plugin lain tetap jalan |
| Dependency tidak ada | `Blocked` (bukan `Failed`); resolusi ulang saat dependency muncul |
| `onActivate` throw | `Failed`; strike +1; plugin tidak didaftarkan |
| Command throw | Error dikembalikan ke user; strike +1 (hanya untuk error non-domain) |
| Timeout op | Batalkan op; strike +1 |
| 3 strike dalam 10 menit | `Disabled` + notifikasi "plugin dinonaktifkan" |
| Crash isolate | Restart runtime; plugin yang sedang jalan ditandai `Failed` |

**Safe mode**: `WShort.exe --safe-mode` → tanpa plugin, tanpa hook, config default. Dipakai
bila user tidak bisa membuka UI karena plugin bermasalah.

## 3.5 Permission model

```rust
pub enum Permission {
    DocumentRead, DocumentWrite, DocumentStructure,
    FsRead(PathScope), FsWrite(PathScope),
    NetFetch(HostAllowlist),
    Clipboard, SettingsRead, SettingsWrite, PluginState, NativeRaw,
}
```

Prinsip:
- Grant diputuskan host dari konfigurasi/persetujuan user; manifest plugin hanya meminta grant.
  Grant imutabel selama load; mencabutnya mengharuskan unload/reload.
- `plugin.state.*` terpisah dari `settings.*` global; namespace state berasal dari ID runtime,
  dengan batas 4 MiB dan 500 operasi per 60 detik.
- Pengecekan dilakukan **di Rust** pada setiap op (bukan di SDK JS). SDK JS hanya untuk
  ergonomi & type safety; ia bisa dibypass oleh plugin yang memanggil `Deno.core.ops`
  langsung — jadi gate wajib di host.
- `NativeRaw` (akses `DocumentOp::Raw`) adalah permission paling berbahaya; default tidak
  diberikan, dan op `Raw` memakai allowlist method (bukan "apa saja").
- Satu descriptor table typed mengatur method, grant, dispatch, dan izin saat `Deactivating`.

## 3.6 Isolasi: batas nyata

| Lapisan | Yang diisolasi | Yang **tidak** diisolasi |
|---|---|---|
| Satu isolate, banyak plugin | Namespace modul, permission per plugin | Heap, prototype global, `Deno.core.ops`, waktu CPU |
| Satu isolate per plugin | Heap, globals, crash | Proses (masih bisa OOM bersama), filesystem |
| Satu proses per plugin | Semua di atas + crash & OOM | Biaya IPC & memori |

**Implementasi saat ini:** satu isolate dan worker thread per plugin (ADR-0015). Ini membatasi
heap, global JS, dan crash/termination ke plugin tersebut. Jangan menyebutnya sandbox OS:
plugin masih berbagi proses dan hak akses OS WShort. Opsi proses terpisah tetap menjadi
pertahanan tambahan untuk plugin berisiko tinggi setelah pengukuran memori dan latency.

---

# 4. ERROR HANDLING

## 4.1 Taksonomi

```rust
#[derive(Debug, thiserror::Error)]
pub enum WShortError {
    #[error("Word not available")]                 WordUnavailable { detail: String },
    #[error("No active document")]                 NoActiveDocument,
    #[error("Document is read-only")]              DocumentReadOnly { reason: ReadOnlyReason },
    #[error("Invalid selection: {kind:?}")]        InvalidSelection { kind: SelectionKind },
    #[error("Shortcut conflict: {chord}")]         ShortcutConflict { chord: String, with: Vec<String> },
    #[error("Plugin {id} failed: {reason}")]       PluginFailure { id: String, reason: String },
    #[error("Script error: {message}")]            ScriptError { message: String, trace_id: String },
    #[error("COM failure: {hresult:#x}")]          ComFailure { hresult: i32, context: String },
    #[error("Permission denied: {perm}")]          PermissionDenied { perm: String, plugin: String },
    #[error("Document modification failed: {op}")] DocModificationFailed { op: String, detail: String },
    #[error("Operation timed out after {ms} ms")]  Timeout { ms: u64, op: String },
    #[error("Verification failed: {expected} != {actual}")] VerificationFailed { expected: String, actual: String },
}
```

Kode stabil `WSH-<DOMAIN>-<NNNN>` (lihat `API_SPECIFICATION.md` §5). Kode **tidak boleh**
berubah antar versi; pesan boleh.

## 4.2 Klasifikasi & kebijakan

| Kelas | Contoh | Retry | User action |
|---|---|---|---|
| `Transient` | COM busy `RPC_E_CALL_REJECTED`, Word modal | Ya, backoff 50/150/400 ms, max 3 | "Coba lagi" |
| `Recoverable` | Selection invalid, doc read-only | Tidak | Panduan konkret |
| `Configuration` | Shortcut conflict, plugin invalid | Tidak | Buka settings |
| `Fatal` | Isolate terminated, COM mati | Restart komponen | Restart WShort |
| `Bug` | Verification failed, panic tertangkap | Tidak | Kirim log (trace_id) |

## 4.3 Panic policy

- `panic = abort` **tidak** dipakai; gunakan `unwind` + `catch_unwind` di batas:
  op bridge, hook callback, command executor, Tauri command.
- `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` pada crate non-test.
- `unsafe` hanya di crate platform (`wshort-input-win`, `wshort-word-com`), dengan
  `#![deny(unsafe_op_in_unsafe_fn)]` dan komentar `// SAFETY:` wajib.

## 4.4 Retry & timeout

```
retry_policy(Transient) = exponential backoff { 50, 150, 400 } ms, max 3, hanya untuk
                          operasi idempoten (baca context, update field tunggal)
tidak pernah retry: mutasi dokumen yang sudah mulai dieksekusi (risiko double-apply)
```

Idempotensi ditegakkan dengan `OpId` (ULID) per operasi: adapter menolak menerapkan op yang
sama dua kali dalam satu sesi (dedup table ber-TTL 60 s).

## 4.5 Rollback & keamanan dokumen

Urutan prioritas saat gagal di tengah operasi:
1. `UndoRecord` rollback (paling murah, paling aman).
2. Jika rollback gagal → jangan coba "memperbaiki" dokumen otomatis; tandai dokumen
   "perlu diperiksa", tampilkan apa yang berubah.
3. Untuk operasi berisiko tinggi (bibliography massal, numbering seluruh dokumen):
   tawarkan **dry-run** yang menghitung rencana perubahan tanpa menerapkan, plus opsi
   "kerjakan pada salinan dokumen" (`SaveCopyAs` ke temp, buka, terapkan, verifikasi).

---

# 5. PERFORMANCE

## 5.1 Anggaran (target awal, wajib diukur dulu)

| Metrik | Target | Cara ukur |
|---|---|---|
| Startup → tray siap | P95 < 1.5 s | `tracing` span `startup.*` |
| Hook callback | P99 < 1 ms | timestamp di hook + histogram |
| End-to-end shortcut → Word berubah | P95 < 120 ms | timestamp hook → COM return |
| Command formatting sederhana | P50 < 150 ms | span per command |
| Plugin load (manifest only) | < 20 ms/plugin | span |
| Runtime init (snapshot) | < 30 ms | span |
| Idle RAM | < 150 MB | RSS sampling |
| Idle CPU | < 0.5% | ETW/perf counter 60 s |

Angka di atas adalah **hipotesis**, bukan klaim. Harus diganti hasil benchmark (M0/M5).

## 5.2 Urutan optimasi (jangan dibalik)

1. **Ukur** (benchmark + trace). Tanpa data, tidak ada optimasi.
2. Kurangi round-trip COM (dampak terbesar).
3. Cache context dengan invalidasi event.
4. Lazy load plugin & UI.
5. Baru kemudian: micro-optimization (alokasi, hashing).

## 5.3 Yang **tidak** dioptimalkan di awal

- SIMD/paralel untuk matching shortcut (n kecil, O(1) lookup).
- Zero-copy IPC (volume data kecil).
- Custom allocator.
- Precompiled semua plugin.
Alasan: semua ini menambah kompleksitas tanpa bukti bottleneck.

---

# 6. TESTING

## 6.1 Piramida

| Tingkat | Cakupan | Alat | Wajib di CI |
|---|---|---|---|
| Unit | domain, matcher, config, numbering plan, dep graph | `cargo test`, `proptest` | Ya |
| Property | normalisasi chord, parse/format round-trip, migrasi idempoten | `proptest` | Ya |
| Golden | field code generation, manifest validation | fixture JSON | Ya |
| Integration (tanpa Word) | bridge Rust↔V8, plugin lifecycle, API | `tokio::test` | Ya |
| Integration (dengan Word) | COM, dokumen nyata | Windows runner + fixture docx | Ya (self-hosted) |
| E2E | shortcut → dokumen berubah | UI automation / SendInput | Nightly |
| Compatibility | Word 2016/2019/365, Win10/11 | matrix runner | Release gate |

## 6.2 Property test yang wajib

```rust
proptest! {
    // 1. Normalisasi idempoten
    fn normalize_idempotent(c in any_chord()) { prop_assert_eq!(normalize(normalize(c)), normalize(c)); }
    // 2. Parse/format round-trip (format stabil untuk locale en-US)
    fn parse_format_roundtrip(c in any_chord()) { prop_assert_eq!(parse(&format(c))?, c); }
    // 3. Tidak ada binding yang lolos validasi tapi menghasilkan konflik
    fn validated_config_has_no_duplicate(bindings in any_bindings()) { ... }
    // 4. Migrasi v_n → v_current selalu menghasilkan skema valid
    fn migration_chain_valid(v in any_config_v1()) { ... }
}
```

## 6.3 Fixture dokumen

`tests/fixtures/docs/`:
- `empty.docx` — dokumen kosong
- `headings.docx` — 3 level heading, 5 bab
- `captions.docx` — 10 gambar + 5 tabel dengan caption
- `sections.docx` — 4 section dengan numbering berbeda
- `bibliography-50.docx` — 50 entri referensi campuran gaya
- `protected.docx` — read-only + protected view
- `tracked.docx` — track changes aktif
- `rtl.docx` — teks Arab/Hebrew (uji bidi)
- `large-200p.docx` — 200 halaman (uji performa)

Aturan anti-destruktif:
1. Setiap test menyalin fixture ke `tempdir` dan membuka **salinan**.
2. Guard: test menolak berjalan jika path dokumen tidak berada di bawah tempdir test.
3. Tidak ada test yang membuka dokumen user; tidak ada `Save` ke path asli.
4. Setelah test: bandingkan `word/document.xml` dengan baseline (normalisasi timestamp) untuk
   memastikan tidak ada mutasi tak terduga.

## 6.4 Uji yang sulit dan cara menghadapinya

| Uji | Kesulitan | Pendekatan |
|---|---|---|
| LL hook + swallow | Butuh input nyata, tidak bisa di-mock penuh | Layer 1: unit test FSM; Layer 2: `SendInput` sintetis + flag `LLKHF_INJECTED` diabaikan → butuh flag test khusus; Layer 3: manual checklist |
| COM | Butuh Word terpasang | Test double in-process di `crates/wshort-core/tests/support` untuk logika orchestration; self-hosted Windows runner untuk sisanya |
| Field update | Hasil bergantung versi Word | Golden test yang toleran (parse hasil, bukan string persis) |
| Office.js | Butuh add-in sideload | Playwright + Office on the web untuk subset API |
