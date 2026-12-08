# WShort — ARCHITECTURE

Dokumen ini menjelaskan **struktur**, **batas komponen**, **pola desain yang dipilih/ditolak**,
dan **cara komponen berkomunikasi**. Algoritma detail ada di `ALGORITHMS.md`; kontrak data di
`API_SPECIFICATION.md`; model data di `DATA_MODEL.md`.

---

## 1. Constraint yang membentuk arsitektur

Arsitektur WShort tidak dimulai dari "ingin pakai Clean Architecture", tetapi dari constraint
keras berikut. Setiap keputusan di bawah bisa dilacak ke salah satu constraint ini.

| # | Constraint | Konsekuensi |
|---|---|---|
| C1 | Office.js tidak bisa mendaftarkan keyboard shortcut `[VERIFIED]` | Interception harus native; add-in hanya UI + operasi dokumen |
| C2 | COM hanya Windows `[DOC]` | Ada host kedua (Office.js) untuk platform lain |
| C3 | Word adalah STA COM server, single UI thread `[DOC]` | Semua panggilan Word diserialisasi di satu thread khusus |
| C4 | LL hook bisa dicabut diam-diam bila lambat `[VERIFIED]` | Callback hook tidak boleh blocking; butuh watchdog |
| C5 | Add-in berjalan di WebView2/browser sandbox | Satu-satunya jalur ke core: HTTPS/WSS loopback + token |
| C6 | Browser tidak boleh diberi akses ke core lokal | Web app hanya bicara ke public API |
| C7 | V8 single-threaded per isolate | Semua JS di satu thread; komunikasi lintas thread via channel |
| C8 | Plugin pihak ketiga tidak dipercaya | Permission gate di sisi Rust, bukan di sisi JS |
| C9 | Dokumen user tidak boleh rusak | Semua mutasi dibungkus `UndoRecord` + verifikasi pasca-operasi |
| C10 | Word field bersifat lazy-update | Caption/TOC harus berbasis field, bukan teks statis |

---

## 2. Layered + Hexagonal view

Empat layer dengan **dependency rule**: layer atas boleh bergantung ke bawah, tidak sebaliknya.
Domain tidak tahu apa-apa tentang COM, V8, HTTP, atau WebView.

```
┌──────────────────────────────────────────────────────────────────────┐
│ L4  DELIVERY / INTERFACE                                             │
│     Tauri commands · Local JSON-RPC server · Office.js client        │
│     React (Desktop) · React (Add-in) · React (Web)                   │
├──────────────────────────────────────────────────────────────────────┤
│ L3  APPLICATION (use cases / orchestration)                          │
│     ExecuteCommand · ResolveShortcut · LoadPlugin · ApplyPreset      │
│     ReadDocumentContext · UpdateFields · ImportExportConfig          │
├──────────────────────────────────────────────────────────────────────┤
│ L2  DOMAIN (pure, no I/O)                                            │
│     shortcut::{Chord, Binding, Matcher, ConflictGraph, Policy}       │
│     command::{CommandSpec, Registry, Capability}                     │
│     numbering::{CaptionSpec, FieldCode, NumberingPlan}               │
│     plugin::{Manifest, DepGraph, Lifecycle}                          │
│     config::{Schema, Migration}                                      │
├──────────────────────────────────────────────────────────────────────┤
│ L1  ADAPTERS (implement ports)                                       │
│     ComWordAdapter · OfficeJsWordAdapter(proxy)                      │
│     DenoRuntime · FileConfigStore · SqliteStore · HttpRegistryClient │
│     Win32Input · Win32Foreground · Clock · Logger                    │
├──────────────────────────────────────────────────────────────────────┤
│ L0  PLATFORM                                                         │
│     Win32 · COM/OLE · V8 · WebView2 · OS filesystem · Network        │
└──────────────────────────────────────────────────────────────────────┘
```

**Port (trait) inti** — dimiliki application layer, bukan domain:

```rust
// crates/wshort-core/src/ports.rs  (kontrak, bukan implementasi)
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

pub trait WordPort: Send + Sync {
    fn capabilities(&self) -> CapabilitySet;
    fn context(&self) -> PortFuture<'_, DocumentContext>;
    fn apply(&self, op: DocumentOp) -> PortFuture<'_, OpOutcome>;
}

pub trait Clock { fn now_ms(&self) -> u64; }   // injeksi waktu -> testable
```

Port hidup di `wshort-core` karena memakai `Future` dan `Result` milik layer
aplikasi; `wshort-domain` tetap murni tanpa async. Adapter
(`wshort-word-com`, saat dibuat) bergantung ke `wshort-core` dan
mengimplementasikan trait tersebut. Alasan dan konsekuensinya ada di
`docs/ADR/0020-core-layer-ports.md`.

Alasan `WordPort` memakai `DocumentOp` (enum tertutup) alih-alih `fn set_style(&str)`:
satu titik validasi, satu titik audit log, satu titik permission check, dan mudah di-replay
untuk test. Ini **Command Pattern** pada level domain.

---

## 3. Inventaris komponen

Baris bertanda **(rencana)** belum ada di workspace. Jangan mengimpor atau
mengasumsikan crate tersebut sampai benar-benar dibuat.

| Komponen | Tanggung jawab | Tidak boleh | Bergantung pada |
|---|---|---|---|
| `wshort-app` | Bootstrap, wiring, lifecycle | Logika domain | semua crate |
| `wshort-core` | Use case orchestration | Panggilan COM langsung | domain + port milik sendiri |
| `wshort-domain` | Aturan murni, tipe, algoritma | I/O, `std::fs`, `unsafe` | — |
| `wshort-shortcut` | Normalisasi, matching, konflik | Menyentuh Word | domain |
| `wshort-input-win` **(rencana)** | LL hook, watchdog, context detect | Menjalankan command | domain, Win32 |
| `wshort-word-com` **(rencana)** | IDispatch, adapter Word | Kebijakan bisnis | core (port), domain, `windows` |
| `wshort-runtime` | `deno_core`, loader, op bridge | Menyentuh Word | domain, `deno_core` |
| `wshort-plugin` | Discovery, manifest, graph, lifecycle FSM | Eksekusi JS langsung | domain, shortcut |
| `wshort-config` | Schema, migrasi, persistensi | — | domain |
| `wshort-api` **(rencana)** | JSON-RPC/HTTP/WS server | Logika domain | core |
| `wshort-desktop` **(rencana)** | Tauri shell + React | — | api/core |
| `wshort-sdk-js` **(rencana)** | SDK untuk plugin & add-in | — | api (schema) |
| `wshort-addin` **(rencana)** | Office.js host (TS) | Asumsi akses native | sdk-js |
| `wshort-web` **(rencana)** | Registry/docs/preset | Akses core lokal | public API |

---

## 4. Dual document host (keputusan inti)

Ini bagian yang paling sering salah dipahami di proyek sejenis: **"satu API untuk tiga
interface" tidak berarti "satu proses untuk tiga interface"**.

```
                        ┌──────────────────────────────┐
                        │   Logical Contract (shared)  │
                        │  DocumentOps · Commands      │
                        │  Capabilities · Errors       │
                        └───────┬──────────────┬───────┘
                                │              │
              ┌─────────────────▼──┐        ┌──▼─────────────────────┐
              │ HOST A: Rust/COM   │        │ HOST B: Office.js/TS   │
              │ Windows desktop    │        │ add-in (Win/Mac/Web)   │
              │ - shortcut engine  │        │ - NO shortcut engine   │
              │ - full object model│        │ - WordApi subset       │
              │ - fields, sections │        │ - no KeyBindings       │
              └─────────┬──────────┘        └───────────┬────────────┘
                        │ IDispatch                     │ Office.js
                   ┌────▼─────┐                  ┌──────▼──────┐
                   │ WINWORD  │                  │ WINWORD     │
                   └──────────┘                  └─────────────┘
```

Kontrak logis didefinisikan **sekali** sebagai skema (`api/schema/document-ops.json`), lalu:
- Host A mengimplementasikannya di Rust (`ComWordAdapter`).
- Host B mengimplementasikannya di TypeScript (`OfficeJsWordAdapter`).
- Test memakai test double in-process di `crates/wshort-core/tests/support`.
  Test double itu bukan adapter yang dikirim dan tidak menjadi bagian API publik.

Yang **tidak** dilakukan: memaksa host B memanggil host A. Add-in tidak bisa memerintah
proses Rust untuk "lakukan formatting" karena Rust-lah yang butuh akses ke Word — arah
kontrolnya terbalik. Untuk kasus itu, jalur yang benar adalah: add-in memanggil core hanya
untuk **resolusi** (config, preset, plugin metadata), lalu mengeksekusi operasi dokumen
sendiri lewat Office.js.

### 4.1 Capability negotiation

Setiap host mempublikasikan `CapabilitySet`. UI men-disable fitur yang tidak didukung,
alih-alih menampilkan tombol yang gagal.

```json
{
  "host": "officejs",
  "wordVersion": "16.0.17928",
  "platform": "PC",
  "requirementSets": { "WordApi": "1.9", "WordApiDesktop": "1.3" },
  "capabilities": {
    "document.readContext": true,
    "document.applyStyle": true,
    "document.caption.insert": true,
    "document.caption.crossReference": false,
    "document.section.manage": false,
    "document.pageNumbering.configure": false,
    "document.field.updateAll": false,
    "shortcut.register": false,
    "plugin.execute": false
  },
  "degraded": ["pageNumbering", "sections", "shortcuts"]
}
```

Aturan: **tidak ada fitur yang boleh diasumsikan ada**. Kode pemanggil wajib memeriksa
capability; `false` berarti UI menampilkan penjelasan, bukan error runtime.

---

## 5. Pemilihan design pattern (dan yang ditolak)

| Pattern | Dipakai? | Di mana | Alasan | Alternatif |
|---|---|---|---|---|
| Clean Architecture | **Ya (disederhanakan)** | 4 layer + dependency rule | Memisahkan logika Word yang sulit dites dari aturan yang mudah dites | Layered biasa (terlalu longgar), vertical slice (overhead) |
| Hexagonal / Ports & Adapters | **Ya** | `WordPort`, `InputPort`, `ScriptRuntime` | Adapter COM/Office.js/mock bisa ditukar; ini yang membuat test E2E tidak wajib punya Word | Tanpa port → test butuh Word selalu |
| DDD penuh (aggregate, domain event, repository) | **Tidak** | — | Domain WShort kecil & prosedural (transformasi dokumen). Aggregate/event sourcing menambah biaya tanpa invariants yang rumit | "Domain module" dengan newtype + validasi di konstruktor |
| Dependency Injection | **Ya, manual** | Constructor injection, `Arc<dyn Port>` | Rust tidak butuh container; container menyembunyikan dependency | `shaku`/`di` crate (ditolak: kompleksitas runtime) |
| Event-Driven | **Ya, terbatas** | State change notifications (selection, plugin state, config reloaded) | UI butuh reaktif; core tidak butuh event bus untuk eksekusi | Event bus untuk semua (ditolak: sulit dilacak, ordering tidak jelas) |
| Plugin architecture | **Ya** | `wshort-plugin` | Requirement inti | Monolitik (ditolak) |
| Adapter | **Ya** | Word, config store, registry client | — | — |
| Command | **Ya** | `CommandSpec` + `DocumentOp` | Audit, permission, undo, replay | RPC langsung per method (tidak bisa di-audit) |
| Strategy | **Ya** | Matcher (exact/prefix/sequence), conflict policy, numbering strategy | Perilaku berubah tanpa `if` berlapis | Enum + match (setara; dipakai bila varian sedikit) |
| Observer | **Ya** | `EventSink` untuk UI + logger | Decoupling UI dari core | Polling (ditolak: latency & CPU) |
| CQRS / Event Sourcing | **Tidak** | — | Tidak ada kebutuhan audit trail historis dokumen | — |
| Microservices | **Tidak** | — | Aplikasi desktop single-user; IPC jaringan menambah failure mode | — |
| Service Locator | **Tidak** | — | Menyembunyikan dependency, sulit dites | — |

---

## 6. Matriks komunikasi

| Dari → Ke | Transport | Arah | Auth | Catatan |
|---|---|---|---|---|
| Keyboard → Hook thread | Win32 message (`WM_KEYDOWN`) | push | — | Harus < 50 µs pemrosesan |
| Hook thread → Dispatcher | `mpsc` bounded (64) | push | — | Drop-oldest untuk repeat |
| Dispatcher → Command | in-process call | sync | — | Timeout per command |
| Command → Word | COM `IDispatch` di thread STA | sync (blocking) | — | Serialized; tidak boleh dari tokio worker |
| Rust core → V8 | `deno_core` op (`#[op2(async)]`) | async | capability check | Future diselesaikan host |
| V8 → Rust core | `op_wshort_call(json)` | async | token plugin | JSON-RPC 2.0 |
| Desktop UI → core | Tauri `invoke` / `emit` | req/resp + event | in-process | Paling cepat, tanpa serialisasi jaringan |
| Add-in → core | HTTPS `127.0.0.1` + WSS | req/resp + event | Bearer token + Origin allowlist | Butuh sertifikat lokal tepercaya |
| Web UI → public API | HTTPS | req/resp | OAuth | **Tidak pernah** ke core lokal |
| Core → Registry | HTTPS | req/resp | API key (opsional) | Offline-first, cache |

Detail kontrak: `API_SPECIFICATION.md`.

---

## 7. Diagram

### 7.1 System architecture

```mermaid
flowchart TB
  subgraph OS["Windows Desktop"]
    KB[Keyboard] --> HOOK["Input Hook Thread<br/>WH_KEYBOARD_LL + watchdog"]
    HOOK --> DISP["Dispatcher<br/>matcher + policy"]
    DISP --> CMD["Command Registry<br/>Command Pattern"]
    CMD --> COM["COM STA Worker<br/>IDispatch"]
    COM <--> WORD["WINWORD.EXE"]
    subgraph APP["WShort.exe (Tauri)"]
      DISP
      CMD
      COM
      RT["Deno Runtime Thread<br/>deno_core isolate"]
      PLG["Plugin Manager"]
      CFG["Config Store<br/>TOML + JSON Schema"]
      API["Local API<br/>JSON-RPC over HTTP/WS"]
      WEBVIEW["WebView2<br/>React Desktop UI"]
    end
    WEBVIEW <--> API
    RT <--> CMD
    PLG --> RT
    CFG --> CMD
  end
  subgraph WORDADDIN["Word Add-in host"]
    PANE["Task Pane React<br/>Office.js"]
  end
  PANE -->|"HTTPS 127.0.0.1 + token"| API
  PANE -->|"Office.js (langsung)"| WORD
  subgraph CLOUD["Cloud (opsional)"]
    REG["Plugin Registry / Docs"]
  end
  APP -->|HTTPS| REG
```

### 7.2 Component diagram (dependency)

```mermaid
flowchart LR
  app[wshort-app] --> core[wshort-core]
  app --> desktop[wshort-desktop]
  app --> api[wshort-api]
  core --> domain[wshort-domain]
  core --> sc[wshort-shortcut]
  app --> plug[wshort-plugin]
  core --> cfg[wshort-config]
  api --> core
  plug --> sc
  plug --> domain
  rt[wshort-runtime] --> domain
  inp[wshort-input-win] --> sc
  com[wshort-word-com] --> domain
  com -->|"impl WordPort"| core
  core -.->|"Arc<dyn WordPort>"| com
  desktop -->|"tauri::command"| api
```

Node `api`, `inp`, dan `com` adalah target arsitektur; crate-nya belum dibuat.
Workspace saat ini hanya berisi crate yang tercantum di `Cargo.toml`.

### 7.3 Data flow — dari tombol sampai dokumen berubah

```mermaid
sequenceDiagram
  autonumber
  participant U as User
  participant H as Hook Thread
  participant M as Matcher
  participant P as Policy/Context
  participant R as Registry
  participant C as COM Worker
  participant W as Word

  U->>H: Ctrl+Alt+1 (WM_KEYDOWN)
  H->>H: normalize (layout, mods, injected?)
  H->>M: RawKeyEvent (t=0)
  M->>M: lookup HashMap<ChordId, Binding>
  alt match & context valid
    M->>P: is_eligible(binding)
    P->>P: foreground=WINWORD? doc editable? focus in body?
    P-->>M: allow
    M-->>H: Swallow (return 1)
    M->>R: dispatch("format.heading1")
    R->>C: DocumentOp::ApplyStyle
    C->>W: Selection.set_Style("Heading 1")
    W-->>C: OK / HRESULT
    C-->>R: OpOutcome
    R-->>M: Result (emit event ke UI)
  else no match
    M-->>H: PassThrough (CallNextHookEx)
    H->>W: key diteruskan normal
  end
```

### 7.4 Sequence — plugin JS memanggil Word

```mermaid
sequenceDiagram
  autonumber
  participant JS as Plugin JS
  participant SDK as wshort-sdk-js
  participant OP as op_wshort_call (Rust)
  participant PM as Permission
  participant EX as Executor
  participant W as WordPort

  JS->>SDK: await word.setStyle("Heading 1")
  SDK->>SDK: build JSON-RPC req {id, method, params}
  SDK->>OP: Deno.core.ops.op_wshort_call(json)
  OP->>PM: check(plugin_id, "document.write")
  alt denied
    PM-->>OP: Err(PermissionDenied)
    OP-->>SDK: response {error:{code:-32003}}
  else allowed
    PM-->>OP: Ok
    OP->>EX: validate schema + enqueue
    EX->>W: DocumentOp::ApplyStyle
    W-->>EX: OpOutcome
    EX-->>OP: response
    OP-->>SDK: resolve Promise
  end
  SDK-->>JS: return value
```

### 7.5 Deployment

```mermaid
flowchart TB
  subgraph WS["Workstation (Windows 10/11)"]
    subgraph P1["WShort.exe"]
      TRAY["Tray + Tauri"]
      WV["WebView2 (Desktop UI)"]
      SRV["Loopback API :47321"]
    end
    subgraph P2["WINWORD.EXE"]
      WD["Document"]
      TASKPANE["WebView2 (Add-in task pane)"]
    end
    CERT["Local TLS cert (mkcert)"]
    DATA["%APPDATA%/WShort<br/>config.toml · plugins/ · logs/"]
  end
  subgraph CLOUD["Cloud"]
    CDN["Add-in static assets (HTTPS)"]
    REG["Registry API"]
  end
  WV --> SRV
  TASKPANE -->|"wss://127.0.0.1:47321"| SRV
  CERT --- SRV
  SRV --- DATA
  TRAY --- DATA
  REG --> CDN
```

---

## 8. Model threading & konkurensi

| Thread | Isi | Aturan |
|---|---|---|
| T0 UI | Win32 message loop + Tauri event loop | Tidak boleh blocking |
| T1 Hook | `SetWindowsHookEx` + `GetMessage` | **Tidak boleh** I/O, lock lama, atau panggil COM |
| T2 Dispatcher | Tokio runtime (multi-thread) | Boleh async, tapi tidak boleh COM |
| T3 COM STA | `CoInitializeEx(APARTMENTTHREADED)` + pump | **Satu-satunya** pemilik pointer Word |
| T4 JS | `deno_core::JsRuntime` + event loop | Semua JS di sini; tidak ada `Send` value keluar |
| T5 Blocking pool | FS, HTTP, hashing | `spawn_blocking` |

**Invarian yang diuji di CI** (bukan sekadar konvensi):
- Tidak ada `IDispatch`/`VARIANT` yang melewati batas T3 (dicek lewat newtype `!Send`).
- Tidak ada `v8::Local`/`HandleScope` keluar dari T4 (dijaga oleh lifetime, plus test).
- Hook callback tidak pernah menunggu channel dengan `blocking_send` (dicek lewat review +
  `clippy.toml` disallowed-methods).

Alasan T3 terpisah: Word adalah STA server. Memanggil dari thread acak memaksa marshaling
(lebih lambat) dan berisiko `RPC_E_WRONG_THREAD`/deadlock saat Word menampilkan dialog modal.

---

## 9. Startup & shutdown

Startup (target P95 < 1.5 s sampai tray siap):

1. Parse config (TOML) → validasi skema → migrasi bila perlu. Gagal → safe mode, config default.
2. Buka store (SQLite untuk cache/registry) dengan migrasi.
3. Muat `CommandRegistry` (built-in) — statis, tanpa I/O.
4. Muat plugin **manifest saja** (lazy; tidak ada eksekusi JS).
5. Bangun `ShortcutIndex` dari binding aktif → deteksi konflik → siapkan warning.
6. Nyalakan local API (loopback, token baru per sesi).
7. Pasang hook + watchdog, verifikasi foreground detection.
8. Attach ke Word secara **lazy**: jangan `GetActiveObject` saat startup jika Word belum jalan.
9. Tampilkan tray; UI dimuat on-demand.

Shutdown (urutan penting):

1. Lepas hook (`UnhookWindowsHookEx`) — jangan sampai input user tertahan.
2. Stop menerima command baru; tunggu command in-flight (timeout 2 s).
3. Runtime meminta shutdown semua plugin paralel; `onDeactivate` diberi 3 s per plugin.
   Deadline graceful adalah `max(command_timeout) + 3 s + 2 s margin`; setelah itu worker
   diterminasi, diberi grace 1 s, dan task host didrain paling lama 5 s. Shutdown async
   mengembalikan status `Clean`, `Forced`, atau `Quarantined` per plugin. Worker/task yang
   tertinggal mempertahankan ID sampai reaper melihat keduanya selesai.
4. Lepas referensi COM (`Release`), `CoUninitialize` di T3.
5. Flush log & config; tutup DB.

---

## 10. Cross-cutting

| Aspek | Pendekatan | Catatan |
|---|---|---|
| Logging | `tracing` + span per command (`cmd_id`, `plugin_id`, `duration_ms`) | Rotasi harian, retensi 7 hari, redaksi path user |
| Telemetry | **Opt-in**, tanpa isi dokumen | Hanya counter/error code/durasi |
| Feature flag | Compile-time (`#[cfg(windows)]`) + runtime flag di config | Untuk mematikan fitur berisiko per user |
| Update | Tauri updater + signature | Plugin update terpisah, dengan verifikasi signature |
| Safe mode | `--safe-mode`: tanpa plugin, tanpa hook, config default | Jalan terakhir bila user stuck |

---

## 11. Yang sengaja tidak dibangun (non-goals)

- Kolaborasi real-time / server-side document processing.
- Dukungan Word for Mac untuk fitur native (COM tidak ada; hanya add-in subset).
- Sinkronisasi dokumen ke cloud.
- Makro VBA sebagai jalur utama (hanya sebagai opsi "no-hook mode", lihat `ADR/0005`).
