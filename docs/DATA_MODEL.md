# WShort — DATA MODEL

Aturan umum:

1. **Satu sumber kebenaran**: tipe Rust adalah sumber; TypeScript di-generate (`ts-rs`) atau
   ditulis manual dan diverifikasi oleh test kompatibilitas skema.
2. **Wire format** memakai `camelCase`; tipe internal Rust `snake_case` dengan
   `#[serde(rename_all = "camelCase")]` pada struct yang menyeberang batas.
3. **Enum** diserialisasi sebagai string `snake_case` (bukan angka) agar stabil & terbaca.
4. **Field baru** harus `Option<T>` + `#[serde(default)]`; field yang dihapus tidak boleh
   dipakai ulang namanya.
5. **Versi** ada di root setiap artefak yang dipersistensi (`schemaVersion`).

---

## 1. Identifier

| Entitas | Format | Contoh | Alasan |
|---|---|---|---|
| Command | dot-namespace lowercase | `format.heading1` | Stabil, mudah di-autocomplete, dipakai di config |
| Plugin | `@scope/name` | `@wshort/caption-pro` | Mencegah tabrakan nama |
| Binding | ULID | `01J8Z...` | Sortable, unik, tidak perlu counter |
| Op | ULID | `01J8Z...` | Idempotency key |
| Trace | 16 hex | `9f2c...` | Korelasi log ↔ UI |
| Session (API) | 32 byte random base64url | — | Token loopback |

ULID dipilih (bukan UUIDv4) karena sortable secara leksikografis → index DB efisien dan
urutan log natural. UUIDv7 setara; ULID dipilih karena crate matang & string-friendly.

---

## 2. Shortcut & Command

```rust
// crates/wshort-domain/src/shortcut/model.rs
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub id: BindingId,
    pub chord: ChordSpec,
    pub command: CommandId,
    #[serde(default)] pub params: serde_json::Value,
    #[serde(default)] pub scope: BindingScope,
    #[serde(default)] pub source: BindingSource,
    #[serde(default)] pub allow_repeat: bool,
    #[serde(default)] pub enabled: bool,          // default true lewat impl Default
    #[serde(default)] pub requires_document: bool,
    #[serde(default)] pub plugin_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum BindingScope { Global, Application, Document }

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum BindingSource { Builtin, Preset, User, Plugin }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum ChordSpec {
    Single { chord: String },                    // "Ctrl+Alt+1"
    Sequence { sequence: Vec<String> },          // ["Ctrl+K","Ctrl+1"]
}
```

```ts
// packages/sdk/src/types/shortcut.ts  (mirror, diverifikasi test)
export type BindingScope = "global" | "application" | "document";
export type BindingSource = "builtin" | "preset" | "user" | "plugin";

export interface Binding {
  id: string;
  chord: { chord: string } | { sequence: string[] };
  command: string;
  params?: unknown;
  scope: BindingScope;
  source: BindingSource;
  allowRepeat: boolean;
  enabled: boolean;
  requiresDocument: boolean;
  pluginId?: string;
}
```

### 2.1 Command

```rust
pub struct CommandSpec {
    pub id: CommandId,
    pub title: String,                  // sudah dilokalisasi saat dikirim ke UI
    pub category: CommandCategory,      // Format | Insert | Reference | Layout | Plugin | System
    pub description: String,
    pub requires: Vec<Capability>,      // mis. DocumentWrite, SelectionNormal
    pub args_schema: Option<serde_json::Value>,  // JSON Schema untuk params
    pub undo_label: String,             // "WShort: Heading 1"
    pub risk: RiskLevel,                // Low | Medium | High (High = butuh konfirmasi/dry-run)
    pub idempotent: bool,
}

pub enum Capability {
    DocumentRead, DocumentWrite, DocumentStructure,
    SelectionNormal, DocumentEditable, NotProtectedView,
    FieldUpdate, SectionWrite, BibliographyWrite,
}
```

`requires` adalah kontrak: executor menolak command bila capability host tidak tersedia
**sebelum** menyentuh dokumen. Ini mencegah error setengah jalan.

---

## 3. Plugin

```rust
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginManifest {
    pub schema_version: u32,                 // manifest schema, bukan versi plugin
    pub id: String,                          // "@scope/name"
    pub name: String,
    pub version: semver::Version,
    pub api_version: semver::VersionReq,     // kompatibilitas dengan core
    pub author: Author,
    #[serde(default)] pub description: String,
    pub entry: String,                       // relatif, wajib .ts/.js
    #[serde(default)] pub dependencies: BTreeMap<String, semver::VersionReq>,
    #[serde(default)] pub permissions: Vec<Permission>,
    #[serde(default)] pub commands: Vec<PluginCommand>,
    #[serde(default)] pub contributes: Contributions,
    #[serde(default)] pub engines: Engines,   // min core version
}

pub struct PluginCommand {
    pub id: String,                          // tanpa prefix; di-namespace saat registrasi
    pub title: String,
    pub default_chord: Option<String>,
    pub requires: Vec<Capability>,
    pub risk: RiskLevel,
}

pub struct Author { pub name: String, pub url: Option<String>, pub email: Option<String> }

pub struct Contributions {
    pub settings: Option<String>,            // path ke JSON Schema
    pub presets: Vec<String>,
    pub snippets: Vec<String>,
}

pub struct Engines { pub wshort: Option<semver::VersionReq> }
```

`deny_unknown_fields` dipakai **hanya** untuk manifest & config: typo pada manifest harus
error, bukan diabaikan diam-diam. Untuk payload API, unknown fields diabaikan (forward compat).

### 3.1 Status runtime plugin

```rust
pub struct PluginState {
    pub id: String,
    pub version: semver::Version,
    pub status: PluginStatus,
    pub error: Option<PluginErrorInfo>,
    pub strikes: u8,
    pub loaded_at: Option<OffsetDateTime>,
}

pub enum PluginStatus {
    Discovered, Validated, Loaded, Initialized, Active,
    Disabled, Blocked, Failed, Rejected, Unloaded,
}
```

Implementasi discovery, validasi manifest, dependency graph, dan FSM ada di
`crates/wshort-plugin`. Field runtime (`error`, `strikes`, `loaded_at`) dan
signature belum diimplementasikan; tipe di atas tetap target kontrak.

```ts
export type PluginStatus =
  | "discovered" | "validated" | "loaded" | "initialized" | "active"
  | "disabled" | "blocked" | "failed" | "rejected" | "unloaded";

export interface PluginState {
  id: string; version: string; status: PluginStatus;
  error?: { code: string; message: string; traceId: string };
  strikes: number; loadedAt?: string;   // RFC 3339
}
```

---

## 4. Document Context

```rust
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DocumentContext {
    pub document: DocumentInfo,
    pub selection: SelectionInfo,
    pub cursor: CursorInfo,
    pub section: SectionInfo,
    pub state: DocumentState,
    pub captured_at: OffsetDateTime,     // untuk deteksi basi
    pub generation: u64,                 // naik setiap invalidasi
}

pub struct DocumentInfo {
    pub name: String,                    // nama tampilan
    pub path: Option<PathBuf>,           // None untuk dokumen belum disimpan
    pub is_saved: bool,
    pub format: DocumentFormat,          // docx | doc | docm | rtf | pdf_view | unknown
}

pub struct SelectionInfo {
    pub kind: SelectionKind,             // normal | insertion_point | table_cell | shape | none | block
    pub text_preview: Option<String>,    // maks 1 KB, hanya bila diminta
    pub length: u32,
    pub in_table: bool,
    pub in_content_control: bool,
    pub content_control_locked: bool,
    pub story: StoryType,                // body | header | footer | footnote | endnote | textbox
}

pub struct CursorInfo {
    pub paragraph_index: usize,          // 1-based, dalam story
    pub style_name: String,
    pub style_builtin: Option<String>,   // mis. "wdStyleHeading1"
    pub outline_level: Option<u8>,
    pub page_number: Option<u32>,        // bisa None bila Word belum menghitung
}

pub struct SectionInfo {
    pub index: usize,
    pub count: usize,
    pub page_numbering: PageNumberingInfo,
}

pub struct DocumentState {
    pub read_only: bool,
    pub read_only_reason: Option<ReadOnlyReason>, // protected_view | read_only_recommended | form_protected | final
    pub track_revisions: bool,
    pub protection: ProtectionType,      // none | forms | comments | tracked_changes | read_only
    pub has_unsaved_changes: bool,
}
```

```ts
export interface DocumentContext {
  document: { name: string; path?: string; isSaved: boolean; format: string };
  selection: {
    kind: "normal" | "insertion_point" | "table_cell" | "shape" | "none" | "block";
    textPreview?: string; length: number;
    inTable: boolean; inContentControl: boolean; contentControlLocked: boolean;
    story: "body" | "header" | "footer" | "footnote" | "endnote" | "textbox";
  };
  cursor: { paragraphIndex: number; styleName: string; styleBuiltin?: string;
            outlineLevel?: number; pageNumber?: number };
  section: { index: number; count: number;
             pageNumbering: { style: string; restartAt?: number; startNumber?: number } };
  state: { readOnly: boolean; readOnlyReason?: string; trackRevisions: boolean;
           protection: string; hasUnsavedChanges: boolean };
  capturedAt: string; generation: number;
}
```

**Catatan desain:** context **tidak** memuat isi dokumen penuh. Preview dibatasi 1 KB dan
hanya dikirim bila diminta eksplisit — mengurangi transfer, log, dan risiko privasi.

---

## 5. Configuration

```rust
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub general: GeneralConfig,
    pub shortcuts: ShortcutConfig,
    pub document: DocumentConfig,
    pub plugins: PluginConfig,
    pub api: ApiConfig,
    pub logging: LoggingConfig,
}

pub struct GeneralConfig {
    pub language: String,                // "id-ID" | "en-US" | "auto"
    pub start_with_windows: bool,
    pub theme: Theme,                    // system | light | dark
    pub check_updates: bool,
}

pub struct ShortcutConfig {
    pub enabled: bool,
    pub capture_mode: CaptureMode,       // hook | word_keybindings | disabled
    pub late_modifier_window_ms: u32,    // default 0
    pub multistep_timeout_ms: u32,       // default 1200
    pub conflict_policy: ConflictPolicy, // reject | shadow | override | remap | namespace
    pub bindings: Vec<Binding>,
}

pub struct DocumentConfig {
    pub style_first: bool,               // wajib true; ada untuk dokumentasi
    pub caption: CaptionDefaults,
    pub numbering: NumberingDefaults,
    pub bibliography: BibliographyDefaults,
    pub respect_track_changes: bool,     // default true → konfirmasi sebelum edit
}

pub struct ApiConfig {
    pub enabled: bool,
    pub port: u16,                       // default 47321
    pub allowed_origins: Vec<String>,    // default: origin add-in resmi
    pub token_ttl_minutes: u32,
}

pub struct PluginConfig {
    pub enabled: bool,
    pub allow_untrusted: bool,           // default false
    pub max_plugins: usize,
    pub disabled: Vec<String>,
}
```

Binding dan bentuk chord (implementasi: `crates/wshort-config/src/model.rs`):

```rust
pub struct BindingConfig {
    pub id: Option<String>,          // opsional; diisi user untuk plugin/override
    pub chord: ChordSpec,
    pub command: String,             // "format.heading1" (lihat API_SPECIFICATION)
    pub params: serde_json::Value,   // default null; tidak diserialisasi bila null
    pub scope: BindingScope,         // global | application | document
    pub allow_repeat: bool,          // default false
    pub requires_document: bool,     // default false
    pub plugin_id: Option<String>,
}

#[serde(untagged)]
pub enum ChordSpec {
    Single(String),                  // "Ctrl+Alt+1"
    Sequence(Vec<String>),           // ["Ctrl+K", "Ctrl+1"]
}
```

TOML (user-facing) memakai struktur yang sama; key `camelCase` untuk konsistensi dengan API:

```toml
schemaVersion = 3

[[shortcuts.bindings]]
command = "format.heading1"
chord = "Ctrl+Alt+1"
```

`params = null` tidak valid di TOML, karena itu `params` yang kosong dihilangkan saat
serialisasi (`skip_serializing_if`). Saat deserialisasi, field yang hilang menjadi `null`.

---

## 6. Permission

```rust
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase", tag = "kind", content = "scope")]
pub enum Permission {
    DocumentRead,
    DocumentWrite,
    DocumentStructure,
    FsRead(FsScope),
    FsWrite(FsScope),
    NetFetch(Vec<String>),     // host allowlist, tanpa wildcard
    Clipboard,
    Settings,
    NativeRaw(Vec<String>),    // allowlist DocumentOp::Raw method
}

pub struct FsScope { pub roots: Vec<PathBuf>, pub recursive: bool }
```

```ts
export type Permission =
  | { kind: "documentRead" } | { kind: "documentWrite" } | { kind: "documentStructure" }
  | { kind: "fsRead"; scope: { roots: string[]; recursive: boolean } }
  | { kind: "fsWrite"; scope: { roots: string[]; recursive: boolean } }
  | { kind: "netFetch"; scope: string[] }
  | { kind: "clipboard" } | { kind: "settings" }
  | { kind: "nativeRaw"; scope: string[] };
```

---

## 7. Execution Result & Error

```rust
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionResult {
    pub op_id: String,
    pub command: String,
    pub status: ExecStatus,              // ok | partial | failed | cancelled | skipped
    pub changed: bool,
    pub duration_ms: u64,
    pub warnings: Vec<Warning>,
    pub error: Option<ErrorInfo>,
    pub affected: Vec<AffectedRange>,
    pub undo_group: Option<String>,      // label UndoRecord
}

pub struct Warning {
    pub code: String,                    // "WSH-DOC-0301"
    pub message: String,
    pub severity: Severity,              // info | warning | error
    pub remediation: Option<String>,
}

pub struct ErrorInfo {
    pub code: String,                    // stabil, "WSH-<DOMAIN>-<NNNN>"
    pub message: String,                 // untuk user, sudah dilokalisasi
    pub class: ErrorClass,               // transient | retryable_later | recoverable | configuration | fatal | bug
    pub retryable: bool,
    pub details: Option<serde_json::Value>,
    pub trace_id: String,
}
```

Runtime plugin memakai kode stabil `WSH-PLUG-0405` (ID aktif), `WSH-RT-0505` (load sedang
berjalan, retryable), `WSH-RT-0506` (ID dikarantina, retryable-later), `WSH-RT-0507`
(host-op masih berjalan), `WSH-RT-0508` (kapasitas karantina penuh, retryable-later),
`WSH-RT-0509` (method tidak dikenal), `WSH-RT-0510` (runtime sedang shutdown), dan
`WSH-SEC-0704` (kuota state plugin terlampaui). Runtime sehat kembali ketika jumlah slot
karantina worker maupun task host turun di bawah kapasitasnya.

```ts
export interface ExecutionResult {
  opId: string; command: string;
  status: "ok" | "partial" | "failed" | "cancelled" | "skipped";
  changed: boolean; durationMs: number;
  warnings: { code: string; message: string; severity: "info"|"warning"|"error"; remediation?: string }[];
  error?: { code: string; message: string; class: string; retryable: boolean;
            details?: unknown; traceId: string };
  affected: { kind: string; start: number; end: number; story: string }[];
  undoGroup?: string;
}
```

---

## 8. Event

```rust
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Event {
    ContextChanged { context: DocumentContext },
    CommandExecuted { result: ExecutionResult },
    ShortcutFired { binding_id: String, chord: String, command: String },
    ShortcutConflict { conflicts: Vec<ConflictInfo> },
    PluginStateChanged { plugin: PluginState },
    ConfigReloaded { generation: u64 },
    WordAttached { version: String },
    WordDetached { reason: String },
    RuntimeRestarted { reason: String },
    ErrorRaised { error: ErrorInfo },
}
```

```ts
export type WShortEvent =
  | { type: "contextChanged"; context: DocumentContext }
  | { type: "commandExecuted"; result: ExecutionResult }
  | { type: "shortcutFired"; bindingId: string; chord: string; command: string }
  | { type: "shortcutConflict"; conflicts: ConflictInfo[] }
  | { type: "pluginStateChanged"; plugin: PluginState }
  | { type: "configReloaded"; generation: number }
  | { type: "wordAttached"; version: string }
  | { type: "wordDetached"; reason: string }
  | { type: "runtimeRestarted"; reason: string }
  | { type: "errorRaised"; error: ErrorInfo };
```

Event dikirim **setelah** state berubah (bukan sebelum), dan membawa `generation` agar
client bisa mendeteksi event yang datang tidak berurutan (mis. setelah reconnect WebSocket).

---

## 9. Versioning & kompatibilitas

| Artefak | Field versi | Kebijakan |
|---|---|---|
| Config | `schemaVersion` | Migrasi berantai; versi lama selalu bisa dibaca |
| Manifest plugin | `schemaVersion` | Hanya versi yang didukung; selain itu `Rejected` |
| API | `apiVersion` di handshake | Semver; breaking = major baru di path (`/v2/rpc`) |
| Snapshot plugin | hash | Tidak ada kompatibilitas; dihapus saat versi berubah |
| DB lokal | `user_version` (SQLite) | Migrasi SQL berurutan |

Aturan tambahan: **API tidak pernah menghapus method** tanpa masa deprecation minimal satu
minor version, dengan warning di response (`deprecation` field) dan log.

---

## 10. Test kompatibilitas model

```rust
// tests/contract.rs
// 1. Setiap tipe yang menyeberang batas punya golden JSON di tests/golden/*.json
// 2. Golden file di-parse ke tipe Rust dan ke tipe TS (via JSON Schema) → harus valid dua-duanya
// 3. Perubahan yang memecah golden harus disertai bump versi (dicek oleh test)
#[test] fn golden_models_are_stable() { /* ... */ }
```

Tujuan: mencegah drift Rust ↔ TS yang biasanya baru ketahuan saat runtime.
