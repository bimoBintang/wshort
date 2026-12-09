# WShort — Technical Blueprint (Index)

> Dokumen blueprint ini berisi rancangan dan acceptance criteria. Status fitur yang sudah
> diimplementasikan harus mengikuti `../STATUS.md`, bukan disimpulkan dari blueprint ini.

> Status implementasi terkini: lihat `../STATUS.md` (batas nyata antara
> yang sudah berjalan dan yang masih desain).

## 0. Label bukti

| Label | Arti |
|---|---|
| `[DOC]` | Dinyatakan di dokumentasi resmi (sumber dicantumkan). |
| `[VERIFIED]` | Dibuktikan lewat pembacaan dokumentasi resmi pada sesi ini. |
| `[ASSUMPTION]` | Asumsi desain yang masuk akal, belum diuji. |
| `[POC]` | Harus dibuktikan lewat eksperimen (`ROADMAP.md` §M0). |
| `[LIMIT]` | Batasan platform yang tidak bisa diakali. |

## 1. Koreksi terhadap brief (hasil verifikasi)

1. **Office.js tidak punya API keyboard shortcut.** Add-in commands hanya ribbon button/menu/
   task pane `[VERIFIED: learn.microsoft.com/office/dev/add-ins/design/add-in-commands]`.
   `Word.Application` Office.js juga tidak mengekspos key binding
   `[VERIFIED: learn.microsoft.com/javascript/api/word/word.application]`.
   → Interception **wajib native (Win32)**. `[LIMIT]`

2. **Word punya `Application.KeyBindings`** (macro/style/built-in command/font/AutoText)
   `[VERIFIED: learn.microsoft.com/office/vba/api/word.keybindings.add]`, tetapi koleksi itu
   hanya berisi **custom assignment**, bukan default Word
   `[VERIFIED: learn.microsoft.com/office/vba/api/word.keybindings]`.
   → Alternatif "no-hook mode" yang sah; default Word butuh dataset berversi.

3. **Low-level hook bisa dicabut Windows tanpa pemberitahuan** bila melewati
   `LowLevelHooksTimeout`; wajib punya message loop di thread sendiri
   `[VERIFIED: learn.microsoft.com/windows/win32/winmsg/lowlevelkeyboardproc]`.
   Microsoft menyarankan Raw Input, tetapi Raw Input **tidak bisa swallow**.
   → Butuh watchdog + callback non-blocking. `[LIMIT]`

Konsekuensi: **dua document host** (COM/Rust dan Office.js/TS) dengan satu kontrak logis.
Lihat `ARCHITECTURE.md` §4 dan `ADR/0001`.

## 2. Asumsi lingkungan

| Aspek | Keputusan | Catatan |
|---|---|---|
| Platform utama | Windows 10 21H2+ / 11, x64+arm64 | COM hanya Windows `[DOC]` |
| Word | 2016+ desktop, M365 | Word Online: subset Office.js |
| macOS | Tidak didukung untuk COM; hanya dev core non-COM | Lingkungan kerja saat ini macOS → butuh VM/runner Windows `[LIMIT]` |
| Shell desktop | Tauri 2 (WebView2) | `[DOC]` |
| JS runtime | `deno_core` (V8) + `deno_ast` | `deno_core` tidak transpile TS |
| Config user | TOML + JSON Schema | `ADR/0008` |
| Artefak mesin | JSON | Manifest, payload, golden |

## 3. Peta dokumen

```
00-INDEX.md            ← temuan, asumsi, decision register, pertanyaan terbuka
ARCHITECTURE.md        ← layer, pattern, diagram, komunikasi, threading
ALGORITHMS.md          ← shortcut engine, caption/numbering, bibliography, plugin graph
SYSTEM_DESIGN.md       ← bridge, Word abstraction, plugin system, error, perf, testing
DATA_MODEL.md          ← Rust structs + TS interfaces + versioning
API_SPECIFICATION.md   ← JSON-RPC, capability, error codes, SDK, Office.js mapping
SECURITY.md            ← threat model, permission, batas sandbox (jujur)
WORD_ADAPTER.md        ← kontrak adapter COM, risiko COM, urutan implementasi, uji manual
ROADMAP.md             ← M0–M13 (12 poin each), PoC, metrik, risiko
TASKS.md               ← WS-xxx + dependency graph + DoD
BUILD.md               ← toolchain, symlink gn_root lintas drive, vendor wshort-v8/deno-v8, perintah build
CONTRIBUTING.md        ← konvensi engineering & gate CI
VERSIONING.md          ← format tag Git `V-MAJOR.MINOR.PATCH.BUILD` dan deskripsi rilis
ADR/                   ← Architecture Decision Records
```

Riwayat perubahan: `../CHANGELOG.md`. Format tag dan checklist deskripsi rilis:
`VERSIONING.md`.

## 4. Decision register

| # | Keputusan | Alternatif ditolak | Alasan |
|---|---|---|---|
| D1 | Dual document host, satu kontrak logis | Satu jalur untuk semua | Tidak ada API yang menutup semua platform |
| D2 | LL hook + context gate | `RegisterHotKey`, Raw Input, Office.js | Hanya LL hook yang bisa swallow ter-scope |
| D3 | `deno_core` dengan isolate per plugin | Node, QuickJS, Boa | V8+TS+ekosistem; batas heap dan worker per plugin |
| D4 | JSON-RPC 2.0 | REST lokal, gRPC, biner | Debuggable, standar, biaya adaptor rendah |
| D5 | Field `SEQ`/`STYLEREF` | Hitung nomor sendiri | Word yang renumber; correctness |
| D6 | Isolate dan worker per plugin (ADR-0015) | Satu isolate bersama; proses terpisah | Isolasi heap/crash; proses terpisah tetap opsi untuk plugin berisiko tinggi |
| D7 | TOML (user) + JSON (mesin) | Satu format | Ergonomi edit vs ekosistem schema |
| D8 | Loopback HTTP + token | Named pipe, shared memory | Add-in hanya HTTP(S)/WS |
| D9 | Command pattern + registry | Event bus sebagai jalur eksekusi | Audit, undo, replay |
| D10 | `UndoRecord` untuk rollback | Snapshot dokumen | Murah, native, satu Ctrl+Z |

## 5. Pertanyaan terbuka (butuh keputusan Anda)

1. **Distribusi**: boleh memasang proses native + hook global, atau harus 100% add-in?
   Tanpa komponen native, brief §2 (shortcut engine) tidak mungkin dipenuhi.
2. **Word versi minimum**: 2016 (banyak di Indonesia) atau 2019/365 saja? Memengaruhi strategi
   late-binding dan matriks uji.
3. **"Gambar 2.1"**: chapter-based (Heading 1) atau sub-gambar hierarkis? Mengubah spesifikasi
   field (`ALGORITHMS.md` §2.6).
4. **Komersial/lisensi**: memengaruhi code signing, kebijakan plugin, dan distribusi.

## 6. Glosarium

| Istilah | Arti |
|---|---|
| Chord | Satu kombinasi tombol (`Ctrl+Alt+1`) |
| Binding | Pemetaan chord/urutan chord → command |
| Command | Unit kerja bernama (`format.heading1`) |
| Host | Proses yang punya akses Word (Rust/COM atau TS/Office.js) |
| Capability | Kemampuan konkret yang didukung host |
| Story | Range cerita Word (body/header/footer/footnote) |
| Field code | Instruksi Word seperti `{ SEQ Gambar \* ARABIC }` |
