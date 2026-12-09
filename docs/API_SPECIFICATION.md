# WShort — API SPECIFICATION

Tujuan: **satu kontrak logis**, tiga transport, capability eksplisit, versi eksplisit.

---

## 1. Prinsip

1. **Kontrak logis ≠ transport.** Method yang sama (`document.applyStyle`) tersedia lewat
   Tauri IPC (desktop), JSON-RPC HTTP/WS (add-in), dan SDK JS (plugin).
2. **Capability-first.** Client wajib `initialize` dan membaca `capabilities` sebelum
   memanggil method yang bergantung platform.
3. **Tidak ada method implisit.** Setiap aksi punya nama, skema params, skema result.
4. **Error terstruktur.** Kode numerik (JSON-RPC) + kode string stabil (`WSH-*`) + `traceId`.
5. **Idempoten bila bisa.** Mutasi menerima `idempotencyKey`; duplikat dalam 60 s
   mengembalikan hasil sebelumnya, bukan menerapkan ulang.

---

## 2. Transport

| Transport | Pemakai | Format | Auth |
|---|---|---|---|
| Tauri `invoke`/`emit` | Desktop UI (WebView2) | JSON (serde) | In-process (tanpa token) |
| `POST /rpc` (HTTP) | Add-in task pane, tooling | JSON-RPC 2.0 | Bearer token + Origin allowlist |
| `GET /events` (WebSocket) | Add-in, desktop (opsional) | JSON-RPC notification | Bearer token (subprotocol) |
| `GET /health` | Diagnostik | JSON | Tanpa auth, hanya `127.0.0.1` |
| Public HTTPS API | Web app | REST + JSON | OAuth 2.0 |

Binding: **hanya** `127.0.0.1` (bukan `0.0.0.0`). Port default `47321`, dicari port bebas
berikutnya bila terpakai; port aktual ditulis ke `%APPDATA%/WShort/runtime.json` (0600).

Kenapa bukan named pipe / shared memory untuk add-in: WebView2 add-in **hanya** bisa
HTTP(S)/WS. Satu transport untuk semua lebih sederhana daripada dua implementasi.

---

## 3. Handshake

### 3.1 `initialize`

```json
// request
{ "jsonrpc": "2.0", "id": 1, "method": "initialize",
  "params": {
    "clientName": "wshort-addin",
    "clientVersion": "0.3.0",
    "protocolVersion": "1.0",
    "host": "officejs",
    "platform": "PC",
    "requirementSets": { "WordApi": "1.9", "WordApiDesktop": "1.3" },
    "locale": "id-ID"
  } }
```

```json
// result
{ "jsonrpc": "2.0", "id": 1,
  "result": {
    "serverVersion": "0.3.0",
    "protocolVersion": "1.0",
    "sessionId": "s_9f2c...",
    "capabilities": { "document.readContext": true, "shortcut.register": false, "...": true },
    "limits": { "maxPayloadBytes": 1048576, "requestTimeoutMs": 10000 },
    "degraded": ["pageNumbering", "sections"]
  } }
```

Aturan: `protocolVersion` major mismatch → error `-32010 UNSUPPORTED_PROTOCOL`, client harus
menampilkan pesan "perbarui WShort".

### 3.2 Token & pairing (add-in)

1. Desktop menampilkan kode 6 digit + QR (sekali pakai, TTL 120 s).
2. Add-in mengirim `POST /pair {code, clientName, origin}`.
3. Core memverifikasi origin ada di allowlist + kode valid → mengembalikan token
   (opaque, 32 byte, TTL default 24 jam, disimpan di `localStorage` add-in per mesin).
4. Token disimpan **tidak** di `Office.context.roamingSettings` (akan berpindah mesin).

Penyimpanan token: `localStorage` add-in (per-origin, per-mesin) atau
`Office.context.document.settings` untuk scope dokumen. Tidak ada token di URL.

### 3.3 Origin & CSRF

- `Origin` header wajib ada dan cocok dengan allowlist (default: origin add-in resmi +
  `https://localhost:*` untuk dev).
- Request tanpa `Origin` (mis. `curl`) hanya diizinkan dengan token + header
  `X-WShort-Client: cli`.
- Tidak ada `Access-Control-Allow-Origin: *`. Preflight ditangani eksplisit.
- Token dikirim lewat header `Authorization: Bearer`, **bukan** cookie → tidak rentan CSRF
  klasik.

---

## 4. Envelope

```json
{ "jsonrpc": "2.0", "id": "01J8Z...", "method": "document.applyStyle",
  "params": { "target": {"kind":"selection"}, "style": "Heading 1",
              "idempotencyKey": "01J8Z..." } }
```

- `id`: string (ULID) atau number. Wajib untuk request.
- Batch: array request; didukung, tapi **tidak** untuk mutasi dokumen (hindari urutan ambigu).
- Progress: notification `progress` dengan `{requestId, percent, message}` untuk operasi
  panjang (update semua field, bibliography massal).
- Cancel: `$/cancelRequest {id}` — best-effort; op yang sudah memutasi dokumen tidak dibatalkan
  (hanya di-rollback bila belum commit).

---

## 5. Katalog method

| Method | Params | Result | Capability | Permission |
|---|---|---|---|---|
| `initialize` | ClientInfo | ServerInfo | — | — |
| `system.ping` | — | `{pong, uptimeMs}` | — | — |
| `system.shutdown` | `{force?}` | `{}` | — | (desktop only) |
| `context.get` | `{fields?, maxPreviewBytes?}` | `DocumentContext` | `document.readContext` | `document.read` |
| `context.subscribe` | `{debounceMs?}` | `{subscriptionId}` | `document.readContext` | `document.read` |
| `document.applyStyle` | `{target, style}` | `ExecutionResult` | `document.applyStyle` | `document.write` |
| `document.setFont` | `{target, font}` | `ExecutionResult` | `document.applyStyle` | `document.write` |
| `document.setParagraph` | `{target, paragraph}` | `ExecutionResult` | `document.applyStyle` | `document.write` |
| `document.insertCaption` | `{target, caption}` | `ExecutionResult` | `document.caption.insert` | `document.write` |
| `document.insertList` | `{kind, at}` | `ExecutionResult` | `document.list.insert` | `document.structure` |
| `document.updateFields` | `{scope}` | `ExecutionResult` | `document.field.updateAll` | `document.write` |
| `document.numbering.apply` | `{plan}` | `ExecutionResult` | `document.pageNumbering.configure` | `document.structure` |
| `document.section.insert` | `{at, kind}` | `ExecutionResult` | `document.section.manage` | `document.structure` |
| `document.bibliography.format` | `{style, selector, dryRun}` | `ExecutionResult` | `document.bibliography.format` | `document.write` |
| `document.captions.validate` | `{spec}` | `ValidationReport` | `document.caption.insert` | `document.read` |
| `shortcut.list` | `{includeDisabled?}` | `Binding[]` | `shortcut.register` | `settings` |
| `shortcut.set` | `{binding}` | `{binding, conflicts}` | `shortcut.register` | `settings` |
| `shortcut.remove` | `{id}` | `{}` | `shortcut.register` | `settings` |
| `shortcut.detectConflicts` | `{bindings?, probeOs?}` | `ConflictInfo[]` | `shortcut.register` | `settings` |
| `command.list` | `{category?}` | `CommandSpec[]` | — | — |
| `command.execute` | `{id, params?, idempotencyKey?}` | `ExecutionResult` | sesuai command | sesuai command |
| `plugin.list` | — | `PluginState[]` | — | `settings` |
| `plugin.enable` / `plugin.disable` | `{id}` | `PluginState` | `plugin.manage` | `settings` |
| `plugin.reload` | `{id}` | `PluginState` | `plugin.manage` | `settings` |
| `plugin.permissions` | `{id}` | `Permission[]` | `plugin.manage` | `settings` |
| `config.get` | `{path?}` | `Config` | — | `settings` |
| `config.set` | `{patch, idempotencyKey?}` | `{config, validation}` | — | `settings` |
| `config.export` | `{includePlugins?}` | `{blobBase64}` | — | `settings` |
| `config.import` | `{blobBase64, dryRun?}` | `{diff, validation, applied}` | — | `settings` |
| `config.reset` | `{}` | `{ok: true}` | — | `settings` |
| `preset.list` | `{}` | `Preset[]` | — | `settings` |
| `preset.apply` | `{id, idempotencyKey}` | `{applied, idempotencyKey, replayed}` | — | `settings` |
| `preset.remove` | `{id}` | `{deleted}` | — | `settings` |

Catatan: `command.execute` adalah jalur generik; method `document.*` adalah **shortcut
bertipe** untuk plugin. Keduanya memanggil executor yang sama — tidak ada logika ganda.

### 5.1 Host method plugin (runtime bridge)

Method berikut dipanggil plugin lewat `invoke(method, params)` (bukan JSON-RPC desktop).

| Method | Params | Result | Permission |
|---|---|---|---|
| `host.ping` / `host.echo` | `{}` / any | `{pong:true}` / echo | — |
| `plugin.state.get` | `{key}` | value / `null` | `plugin.state` |
| `plugin.state.set` | `{key, value}` | `{ok:true}` | `plugin.state` |
| `plugin.state.delete` | `{key}` | `{deleted}` | `plugin.state` |
| `cache.get` | `{namespace, key}` | value / `null` | `plugin.state` |
| `cache.set` | `{namespace, key, value, ttlMs?}` | `{ok:true}` | `plugin.state` |
| `cache.delete` | `{namespace, key}` | `{deleted}` | `plugin.state` |
| `cache.clear` | `{namespace}` | `{cleared}` | `plugin.state` |

Catatan cache:
- `cache.*` **dicakup permission `plugin.state`** (cache terkurung di namespace plugin sendiri, tidak menambah kemampuan baru). Jika cache kelak punya semantik bersama/lintas plugin, permission dipisah bersamaan dengan kenaikan `apiVersion`.
- Namespace dipaksa host menjadi `plugin:{pluginId}:{namespace}`; plugin tidak bisa membaca/menulis namespace host/plugin lain.
- `namespace` dan `key` dari plugin divalidasi (1..=128 char, ASCII alnum/`._:-`, tanpa NUL/kontrol).
- Kuota cache dihitung **per plugin** (rate + jumlah/ukuran), bukan global; storage tetap punya batas global sebagai backstop.

Catatan uninstall:
- Uninstall state/cache dilakukan lewat CLI (`wshort plugin uninstall <id>`) untuk saat ini.
- Bila RPC uninstall ditambah, method harus **host/UI-only** (tidak bisa dipanggil plugin) dan registry method harus punya atribut "siapa yang boleh memanggil".

---

## 6. Error codes

### 6.1 JSON-RPC (transport/protocol)

| Code | Nama | Arti |
|---|---|---|
| -32700 | ParseError | JSON tidak valid |
| -32600 | InvalidRequest | Envelope salah |
| -32601 | MethodNotFound | Method tidak dikenal |
| -32602 | InvalidParams | Skema params gagal |
| -32603 | InternalError | Bug (traceId wajib) |
| -32001 | Unauthorized | Token hilang/invalid/kedaluwarsa |
| -32002 | ForbiddenOrigin | Origin tidak di allowlist |
| -32003 | PermissionDenied | Permission plugin tidak cukup |
| -32004 | CapabilityUnavailable | Host tidak mendukung (cek `capabilities`) |
| -32005 | Busy | Backpressure / antrean penuh |
| -32006 | Timeout | Op melewati batas waktu |
| -32007 | Cancelled | Dibatalkan client |
| -32008 | RateLimited | Terlalu banyak request |
| -32010 | UnsupportedProtocol | Major version mismatch |
| -32011 | PayloadTooLarge | > `maxPayloadBytes`; HTTP 413 dengan `Connection: close`, badan dikuras berbatas agar klien yang masih menulis tetap membaca respons |

### 6.2 Domain (`WSH-*`) — dipakai di `error.data.wshortCode`

| Rentang | Domain | Contoh |
|---|---|---|
| `WSH-WORD-0xxx` | Word availability/COM | `WSH-WORD-0101` Word not running / disconnected (transient, re-attach); `0102` COM call rejected; `0103` caller-side timeout (Word hung); `0104` Word busy, rejected before processing (transient, bounded retry); `0105` adapter degraded, permanent until restart (not retryable); `0106` disconnect during a mutating call, outcome unknown (never auto-retried) |
| `WSH-DOC-0xxx` | Dokumen & seleksi | `WSH-DOC-0201` no active document; `WSH-DOC-0202` read-only; `WSH-DOC-0203` invalid selection; `WSH-DOC-0421` verification failed |
| `WSH-SHORT-0xxx` | Shortcut | `WSH-SHORT-0301` duplicate; `WSH-SHORT-0302` Word conflict; `WSH-SHORT-0303` OS reserved; `WSH-SHORT-0304` unsupported |
| `WSH-PLUG-0xxx` | Plugin | `WSH-PLUG-0401` invalid manifest; `0402` dependency cycle; `0403` missing dependency; `0404` activation failed; `0405` ID already loaded; `0406` duplicate ID; `0407` illegal lifecycle transition; `0408` manifest version incompatible; `0409` discovery rejected (symlink/size/root) |
| `WSH-RT-0xxx` | Runtime/JS | `WSH-RT-0501` script exception; `WSH-RT-0502` terminated; `WSH-RT-0503` module resolve denied; `WSH-RT-0504` init/snapshot failure; `WSH-RT-0505` runtime busy (retryable); `WSH-RT-0506` plugin quarantined (retryable later); `WSH-RT-0507` outstanding host ops; `WSH-RT-0508` runtime unhealthy (retryable later); `WSH-RT-0509` unknown host method; `WSH-RT-0510` runtime shutting down; `WSH-RT-0520` API version mismatch; `0521` idempotency key required; `0522` key conflict; `0523` key invalid; `0524` table full (retryable); `0525` result unknown (retryable); `0526` result too large |
| `WSH-CFG-0xxx` | Config | `WSH-CFG-0601` schema/parse invalid; `WSH-CFG-0602` migration failed; `WSH-CFG-0603` generated schema broken (internal); `WSH-CFG-0604` version mismatch after migration; `WSH-CFG-0605` config missing (defaults used); `WSH-CFG-0610..0617` semantic: language, timeout, command id, duplicate id, sequence length, chord, scope; `WSH-CFG-0620..0625` caption/bibliography; `WSH-CFG-0630..0633` API; `WSH-CFG-0640..0641` plugins; `WSH-CFG-0650..0651` logging |
| `WSH-SEC-0xxx` | Keamanan | `WSH-SEC-0701` token invalid; `WSH-SEC-0702` path traversal blocked; `WSH-SEC-0703` permission denied; `WSH-SEC-0704` plugin state quota exceeded |
| `WSH-SYS-0xxx` | Sistem/OS | `WSH-SYS-0801` i/o error; `WSH-SYS-0802` unsupported platform; `WSH-SYS-0803` invalid params; `WSH-SYS-0804` unknown method; `WSH-SYS-0805` capability unavailable; `WSH-SYS-0899` internal error |

Aturan: kode numerik untuk **apa yang bisa dilakukan client** (retry, minta izin, update);
kode string untuk **apa yang salah** (diagnostik & dukungan).

---

## 7. Event stream

```json
{ "jsonrpc": "2.0", "method": "event", "params": { "type": "contextChanged", "context": {...} } }
```

- Tidak ada `id` (notification).
- `context.subscribe` mengembalikan `subscriptionId`; event difilter per subscription.
- Setelah reconnect, client mengirim `{since: generation}`; core mengirim snapshot terbaru
  bila `generation` terlalu lama (bukan replay penuh — event tidak disimpan).
- Rate: context event di-coalesce maks 8/detik.

---

## 8. Batas & timeout

| Batas | Nilai default | Bisa dikonfigurasi |
|---|---|---|
| `maxPayloadBytes` | 1 MiB | Ya |
| `requestTimeoutMs` | 10 000 | Ya |
| Timeout `updateFields` | 120 000 | Ya |
| Request/detik per token | 20 | Ya |
| Panjang `textPreview` | 1 024 byte | Ya |
| Jumlah event/detik | 8 | Tidak |
| Ukuran plugin | 20 MiB | Ya |

---

## 9. SDK JavaScript

```ts
// packages/sdk/src/index.ts  (permukaan publik)
export interface WShortApi {
  readonly capabilities: Capabilities;
  readonly word: {
    context(opts?: { fields?: string[] }): Promise<DocumentContext>;
    setStyle(style: string, target?: Target): Promise<ExecutionResult>;
    insertCaption(spec: CaptionSpec, target?: Target): Promise<ExecutionResult>;
    updateFields(scope?: FieldScope): Promise<ExecutionResult>;
  };
  readonly shortcuts: {
    list(): Promise<Binding[]>;
    set(binding: Binding): Promise<{ binding: Binding; conflicts: ConflictInfo[] }>;
  };
  readonly commands: {
    list(): Promise<CommandSpec[]>;
    execute(id: string, params?: unknown): Promise<ExecutionResult>;
  };
  readonly config: { get(): Promise<Config>; set(patch: DeepPartial<Config>): Promise<Config> };
  on(event: "contextChanged" | "commandExecuted" | "pluginStateChanged", cb: (e: WShortEvent) => void): () => void;
}
```

Contoh pemakaian plugin (yang diinginkan di brief):

```ts
import { word } from "wshort:api";

export async function onActivate() {
  await word.setStyle("Heading 1");           // → document.applyStyle
  const ctx = await word.context({ fields: ["cursor"] });
  if (ctx.cursor.outlineLevel !== 1) throw new Error("Bukan heading level 1");
}
```

SDK **tidak** melakukan validasi bisnis; ia hanya:
1. membangun request JSON-RPC,
2. memanggil op,
3. memetakan error ke `WShortError`,
4. menyediakan tipe.

Validasi & permission tetap di Rust (lihat `SECURITY.md` §4).

---

## 10. Pemetaan ke Office.js (host B)

| Method logis | Office.js | Status |
|---|---|---|
| `context.get` | `context.document.getSelection()`, `paragraph.style`, `document.getSelection().type` | Sebagian |
| `document.applyStyle` | `paragraph.style = "Heading 1"` | Ya `[POC]` untuk nama style lokal |
| `document.setFont` | `font.name/size/bold/...` | Ya |
| `document.setParagraph` | `alignment`, `firstLineIndent`, `lineSpacing`, `spaceBefore/After` | Ya |
| `document.insertCaption` | Tidak ada API caption/field | **Tidak** — harus insert teks; nomor tidak auto-update `[LIMIT]` |
| `document.updateFields` | Tidak ada API field | **Tidak** `[LIMIT]` |
| `document.numbering.apply` | Tidak ada API section/page numbering | **Tidak** `[LIMIT]` |
| `document.section.insert` | Tidak ada API section break | **Tidak** `[LIMIT]` |
| `document.bibliography.format` | `Word.Bibliography` (WordApiDesktop) | Sebagian, desktop-only |
| `shortcut.*` | Tidak ada API | **Tidak** `[LIMIT]` |
| `plugin.*` | Tidak ada runtime plugin di add-in | **Tidak** |

Konsekuensi produk: add-in adalah **mode terbatas**. UI wajib menyembunyikan/menonaktifkan
fitur yang tidak didukung (bukan menampilkan error). Ini juga alasan WShort butuh komponen
native untuk fitur inti.

**Wajib diverifikasi di POC:** apakah Office.js mengekspos field code sama sekali (untuk
caption). Bila tidak, caption di add-in hanya bisa berupa teks statis — dan itu harus
dinyatakan di UI.

---

## 11. Public API (web app)

| Endpoint | Method | Auth | Keterangan |
|---|---|---|---|
| `/v1/plugins` | GET | — | Daftar plugin (paginasi, filter) |
| `/v1/plugins/{id}` | GET | — | Detail + versi |
| `/v1/plugins/{id}/{version}/download` | GET | — | Unduh bundle (signature) |
| `/v1/presets` | GET | — | Preset komunitas |
| `/v1/presets/{id}` | GET/PUT | OAuth | Buat/ubah preset milik sendiri |
| `/v1/auth/device` | POST | — | Device flow |
| `/v1/me/plugins` | GET | OAuth | Plugin milik user |

Prinsip: web **tidak pernah** memanggil core lokal. Semua data yang dipakai web berasal dari
API publik. Preset diunduh sebagai JSON bertanda tangan, lalu diterapkan oleh desktop setelah
validasi skema + konflik.

---

## 12. Offline & sinkronisasi

| Skenario | Perilaku |
|---|---|
| Core offline (tidak ada internet) | Semua fitur lokal jalan; registry memakai cache (TTL 7 hari) |
| Add-in tidak bisa menghubungi core | Tampilkan status "WShort Core tidak berjalan" + tombol retry; fitur Office.js murni tetap jalan |
| Token kedaluwarsa | Re-pairing (kode baru), bukan silent refresh |
| Web offline | PWA cache untuk dokumentasi; preset tidak bisa diunggah |

Sinkronisasi preset: **pull-based**, tidak ada background sync otomatis tanpa izin user.

---

## 13. Deprecation

- Method ditandai `deprecatedSince` di `command.list`/schema.
- Response menyertakan `"deprecation": {"since":"1.2","removeIn":"2.0","alternative":"..."}`.
- Minimal satu minor version sebelum dihapus; dihapus hanya di major.
