# WShort — ALGORITHMS

Prinsip: **algoritma paling sederhana yang memenuhi requirement, dengan kompleksitas yang
bisa dijelaskan.** Setiap pemilihan disertai alternatif, alasan, dan biaya.

Aturan kerja:
1. Tidak ada struktur data "keren" tanpa kebutuhan yang terukur.
2. Setiap algoritma non-trivial wajib punya test properti (bukan hanya contoh).
3. Setiap algoritma yang menyentuh dokumen wajib punya jalur "batal" (undo/rollback).

---

## 0. Ringkasan kompleksitas

| Operasi | Struktur | Waktu | Ruang | Frekuensi |
|---|---|---|---|---|
| Lookup chord tunggal | `HashMap<ChordId, SmallVec<BindingRef,1>>` | O(1) avg | O(n) | Setiap keydown (~10/s) |
| Lookup chord berurutan | Prefix map (`HashMap` per node) | O(d) d≤3 | O(n·d) | Jarang |
| Deteksi konflik | Inverted index | O(n + k²) | O(n) | Saat config load |
| Resolusi prioritas | Total order sort | O(k log k) | O(k) | Saat config load |
| Context check | Cache + event invalidation | O(1) amortized | O(1) | Setiap keydown |
| Nomor caption | Diserahkan ke Word (field engine) | O(1) kita, O(n) Word | — | Saat insert/update |
| Validasi caption | Satu pass paragraf | O(n) | O(n) | On-demand |
| Resolusi dependensi plugin | Kahn topological sort | O(V+E) | O(V+E) | Saat startup |
| Migrasi config | Chain function | O(v) | O(1) | Saat versi berubah |
| Parse bibliografi | Linear scan + scoring | O(n·L) | O(n) | On-demand |

---

# 1. SHORTCUT ENGINE

## 1.1 Model data & normalisasi

```rust
// crates/wshort-domain/src/shortcut/chord.rs
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Modifiers(u8);           // CTRL=0b0001 ALT=0b0010 SHIFT=0b0100 WIN=0b1000
                                    // ALTGR=0b10000 (sintetis, lihat 1.1.3)

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyCode(u16);            // 0x0000..=0x00FF: karakter logis (A-Z, 0-9, punctuation)
                                    // 0x0100..=0x0FFF: named (F1..F24, arrows, Home, Numpad*)
                                    // 0x1000..=0x1FFF: media/consumer

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord { pub mods: Modifiers, pub key: KeyCode }

impl Chord {
    /// Packing deterministik: 8 bit mods + 16 bit key → u32. Dipakai sebagai key HashMap.
    #[inline]
    pub fn id(self) -> ChordId { ChordId(((self.mods.0 as u32) << 16) | self.key.0 as u32) }
}
```

**Kenapa packed u32, bukan tuple/hash string:** lookup di jalur terpanas (setiap keydown),
string hashing ~10–20× lebih mahal dan mengalokasi. `u32` hash identity → bebas alokasi.
Alternatif `BTreeMap` ditolak: O(log n) tanpa manfaat karena kita tidak butuh range query.

### 1.1.1 Aturan normalisasi (wajib, ini sumber bug paling umum)

| Aturan | Contoh | Alasan |
|---|---|---|
| Modifier disimpan sebagai bitmask, bukan urutan | `Ctrl+Alt+1` == `Alt+Ctrl+1` | Urutan penekanan tidak bermakna |
| Shift adalah modifier, bukan karakter | `Ctrl+Shift+1`, **bukan** `Ctrl+!` | Layout US/ID/DE menghasilkan karakter berbeda |
| Huruf dinormalisasi ke uppercase logis | `ctrl+a` → `CTRL + A` | Case-insensitive; CapsLock tidak boleh mengubah arti |
| CapsLock **diabaikan** dalam matching | CapsLock on + `Ctrl+A` tetap cocok | CapsLock mengubah teks, bukan shortcut |
| Numpad dipisah dari row utama | `NumPad1` ≠ `Digit1` | User mengharapkan perbedaan; ada opsi `numpad_equiv` |
| AltGr tidak dianggap Ctrl+Alt | Di layout DE, `AltGr+Q` = `@` | Mencegah hijack karakter `@`, `€`, `{` |
| Tombol OEM (`;`, `/`, `[`) dipetakan per layout | `VK_OEM_1` → `;` di US, `ö` di DE | Berbasis `MapVirtualKeyEx` + `GetKeyboardLayout` |
| Binding bisa `physical: true` | `Ctrl+KeyQ` posisi fisik | Untuk user multi-layout (QWERTY ↔ Colemak) |

### 1.1.2 Konversi VK → KeyCode

```
KeyCode = f(vk, scanCode, layout, flags)
1. Jika vk ∈ {VK_F1..VK_F24, VK_LEFT.., VK_HOME.., VK_NUMPAD0..} → named code (layout-independent)
2. Jika vk == VK_OEM_* atau 0x30..0x5A → MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, layout)
   - hasil 0 → fallback ke scanCode (tombol tak dikenal)
   - hasil > 0xFFFF → dead key / kombinasi → tandai DeadKey
3. Simpan (logical, physical) berpasangan agar mode `physical` bisa dipakai
```

### 1.1.3 AltGr detection

AltGr dilaporkan Windows sebagai `Ctrl+Alt`. Deteksi:
`layout_has_altgr(layout) && (mods == CTRL|ALT) && key_menghasilkan_karakter(layout)`.
Jika benar → set flag `ALTGR`, dan **jangan** cocokkan dengan binding `Ctrl+Alt+<key>`.
Konsekuensi: user di layout AltGr tidak bisa memakai `Ctrl+Alt+<huruf>`; UI harus
memperingatkan dan menyarankan `Ctrl+Shift+Alt`. `[ASSUMPTION]` perlu POC di layout DE/PL.

### 1.1.4 Representasi teks (display)

`format(chord, locale, platform)` menghasilkan `"Ctrl+Alt+1"`, `"Strg+Alt+1"` (DE),
`"⌃⌥1"` (gaya macOS, tidak dipakai di Windows). Disimpan **terpisah** dari identitas chord;
jangan pernah parse string untuk mendapatkan chord — parsing hanya untuk input user.

Parser input user: grammar kecil `MOD+MOD+KEY` atau `MOD MOD KEY` (gaya Word), toleran
spasi, case-insensitive, dengan pesan error posisi. Diimplementasikan sebagai parser rekursif
turun ~60 baris (bukan regex, karena butuh pesan error yang berguna).

---

## 1.2 Pemrosesan event keyboard

### 1.2.1 Pipeline

```
RawInput (KBDLLHOOKSTRUCT)
  → Filter (injected? dead key? IME composing?)
  → Normalize (VK→KeyCode, mods, altgr)
  → Dedup (pressed set, repeat detection)
  → StateMachine (idle / chord-pending)
  → Match
  → Policy (context, priority, conflict)
  → Dispatch (async, ke dispatcher)
  → Return: 1 (swallow) atau CallNextHookEx
```

### 1.2.2 Finite State Machine

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Idle: keydown tanpa match → pass
  Idle --> Swallowing: keydown match & allowed
  Idle --> Pending: keydown = prefix multi-step
  Pending --> Swallowing: chord kedua match
  Pending --> Idle: timeout (1200 ms) / Esc / chord salah
  Swallowing --> Swallowing: auto-repeat (swallow terus)
  Swallowing --> Idle: keyup (swallow) 
  Idle --> Idle: keyup
```

State yang disimpan:

```rust
struct KeyState {
    pressed: HashSet<KeyCode>,        // untuk deteksi repeat & simultaneous
    swallowed: HashSet<KeyCode>,      // tombol yang keydown-nya sudah kita telan
    pending: Option<PendingChord>,    // multi-step
    last_event_at: Instant,           // untuk debounce/timeout
}
```

**Kenapa FSM eksplisit, bukan `if` bertingkat:** state "swallowed" harus bertahan antar
event (keydown → repeat → keyup), dan salah kelola state ini menyebabkan karakter nyasar
masuk ke dokumen. FSM membuat transisi bisa diuji satu per satu.

### 1.2.3 Duplikasi & auto-repeat

- LL hook mengirim satu `WM_KEYDOWN` per tekanan fisik, lalu `WM_KEYDOWN` berulang saat
  ditahan (tidak ada flag repeat di `KBDLLHOOKSTRUCT`).
- Deteksi repeat: `pressed.contains(&key)` sebelum insert.
- **Kritis:** bila keydown pertama ditelan, repeat-nya juga **harus** ditelan, dan keyup-nya
  juga. Jika tidak, Word menerima karakter yatim. Karena itu `swallowed` disimpan sampai keyup.
- Binding punya flag `allow_repeat` (default `false`). Untuk command idempoten seperti
  "next paragraph" boleh `true`; untuk "insert caption" wajib `false`.

### 1.2.4 Input sintetis (injected)

`KBDLLHOOKSTRUCT.flags & LLKHF_INJECTED` → abaikan total. WShort sendiri kadang mengirim
`SendInput` (mis. memicu `F9` untuk update field). Tanpa filter ini, terjadi rekursi tak
berujung. `[DOC]` flag terdokumentasi di `KBDLLHOOKSTRUCT`.

### 1.2.5 Simultaneous press (modifier datang belakangan)

Kasus: user menekan `1` lalu `Ctrl` dalam < 30 ms (rollover). Pendekatan:

| Opsi | Perilaku | Biaya |
|---|---|---|
| A. Tanpa buffer (default) | Hanya match saat keydown non-modifier dengan mods sudah lengkap | 0 ms tambahan; sesekali gagal pada user cepat |
| B. Deferred window 25–40 ms | Tunda dispatch chord tanpa modifier selama window, batalkan bila modifier menyusul | +25–40 ms latency pada **semua** ketikan |
| C. Hanya untuk binding terdaftar | Buffer hanya bila chord tersebut bagian dari binding | Kompleks, tapi tanpa dampak ke ketikan biasa |

**Keputusan: A default, C opsional (`late_modifier_window_ms`, default 0).** Alasan: B
menambah latency ke seluruh pengalaman mengetik dan berisiko double-action (karakter sudah
terkirim lalu command jalan). C adalah kompromi yang aman karena hanya mengaktifkan buffer
untuk kombinasi yang memang dipakai WShort.

### 1.2.6 Dead key, IME, dan CapsLock

- **Dead key**: `MapVirtualKeyEx` mengembalikan kode > 0xFFFF atau 0 → jangan pernah
  intercept kecuali ada binding eksplisit dengan `allow_dead_key: true`.
- **IME composing**: jika `ImmGetContext(hwndFocus)` menunjukkan komposisi aktif, teruskan
  semua input (kecuali chord dengan `Ctrl`/`Alt`/`Win`). Salah intercept saat mengetik
  bahasa Jepang/Arab adalah bug kelas berat.
- **CapsLock**: diabaikan (lihat tabel normalisasi).

### 1.2.7 Kapan debounce relevan

Debounce **tidak** dipakai untuk keydown (akan menambah latency). Debounce hanya dipakai untuk:
- Event `selection changed` dari Word (bisa puluhan/detik saat drag) → coalesce 120 ms.
- Reload config dari file watcher → 300 ms.
- Update UI context panel → 150 ms.

---

## 1.3 Matching

### 1.3.1 Chord tunggal — HashMap (dipilih)

```
match(chord):
  ids = index.get(chord.id())          // O(1)
  if empty → Pass
  candidates = ids.filter(policy.allows)
  winner = max_by(candidates, priority) // biasanya 1 elemen
```

### 1.3.2 Multi-step (chord berurutan) — Prefix map

Requirement: `Ctrl+K, Ctrl+1` (gaya VS Code). Struktur:

```rust
struct PrefixNode {
    action: Option<BindingRef>,               // aksi bila berhenti di sini
    next: HashMap<ChordId, PrefixNode>,       // lanjutan
}
struct MultiStepIndex {
    root: PrefixNode,
    prefixes: HashSet<ChordId>,               // chord yang punya children (untuk Pending)
}
```

Lookup O(d), d = panjang urutan (dibatasi 3). **Trie per-tombol (bukan per-chord) ditolak**:
itu untuk editor seperti Emacs dengan keymap karakter; di sini unit alaminya chord, dan trie
per-tombol akan membuat `Ctrl+K` vs `Ctrl+Shift+K` bercabang tidak natural.

**Kapan trie benar-benar perlu:** hanya jika ada >200 binding multi-step atau kebutuhan
"keymap mode" (mis. mode vim). Untuk <50, prefix map sudah lebih dari cukup. Karena itu
multi-step dibuat **opsional dan off by default** (menambah state + timeout + risiko).

### 1.3.3 Strategi pencocokan (Strategy Pattern)

| Strategi | Kapan | Catatan |
|---|---|---|
| `Exact` | Default | Semua binding fase 1 |
| `PrefixSequence` | Bila ada binding multi-step | Butuh timer + state `Pending` |
| `Physical` | User multi-layout | Berbasis scanCode |
| `PassthroughMonitor` | Mode "deteksi konflik" | Tidak swallow; hanya mencatat |

---

## 1.4 Deteksi konflik

### 1.4.1 Sumber konflik

| Sumber | Cara mendapat data | Akurasi |
|---|---|---|
| Antar-binding WShort | Inverted index dari config | Pasti |
| Antar-plugin | Sama (binding plugin masuk index yang sama) | Pasti |
| Custom binding Word | Enumerasi `Application.KeyBindings` `[VERIFIED]` | Tinggi (hanya custom) |
| Default Word | Dataset statis per versi/locale | Sedang (butuh kurasi) |
| Reserved OS | Probe `RegisterHotKey` + blocklist statis | Tinggi |
| Tidak didukung | Blocklist + aturan (tanpa modifier, dll.) | Pasti |

Catatan penting `[VERIFIED]`: `KeyBindings` adalah "custom key assignments in the current
context", jadi **default Word tidak muncul di sana**. Mendeteksi konflik dengan `Ctrl+B`
bawaan Word memerlukan dataset terpisah.

### 1.4.2 Algoritma

```rust
// 1) Bangun inverted index: chord → daftar binding
let mut idx: HashMap<ChordId, SmallVec<[BindingRef; 2]>> = HashMap::with_capacity(n);
for b in bindings { idx.entry(b.chord.id()).or_default().push(b.id); }

// 2) Kumpulkan konflik: O(n + k²) dengan k = jumlah binding pada chord yang sama (biasanya 1..3)
let mut conflicts = Vec::new();
for (chord, refs) in &idx {
    if refs.len() > 1 { conflicts.push(Conflict::Duplicate { chord, refs }); }
    if word_dataset.contains(chord) { conflicts.push(Conflict::WordDefault { chord }); }
    if os_reserved.contains(chord)  { conflicts.push(Conflict::OsReserved { chord }); }
    if !is_supported(chord)         { conflicts.push(Conflict::Unsupported { chord, reason }); }
}
```

Semua pass O(n); tidak ada nested loop atas seluruh binding. Untuk n=2000 binding, < 1 ms `[ASSUMPTION]`.

### 1.4.3 Konflik dengan default Word

Tiga strategi, dipilih bertahap:

1. **Dataset kurasi** (`data/word-defaults/16.0/*.json`, per locale), berisi
   `{chord, command, category, source_url}`. Dikurasi dari daftar resmi + verifikasi manual.
   Biaya: pemeliharaan; manfaat: tidak butuh Word saat validasi config.
2. **Enumerasi runtime** untuk custom binding: `CustomizationContext = NormalTemplate`,
   iterasi `KeyBindings` (Command, KeyString, KeyCode). Cache ke disk dengan key
   `(WordVersion, NormalTemplateHash)`.
3. **Probe OS** untuk `Win+<key>`: `RegisterHotKey` lalu `UnregisterHotKey` segera.
   `ERROR_HOTKEY_ALREADY_REGISTERED (1409)` = terpakai. **Hanya di jalur "validasi config"**,
   bukan startup, karena sesaat benar-benar merebut hotkey. `[POC]`

### 1.4.4 Shortcut yang tidak didukung

| Kategori | Contoh | Alasan |
|---|---|---|
| Secure Attention Sequence | `Ctrl+Alt+Del` | Ditangkap kernel; tidak mungkin |
| Shell-reserved | `Win+L`, `Ctrl+Alt+Esc`, `Alt+Tab` | Shell menangani lebih dulu |
| Tanpa modifier | `F5`, `Enter` | Akan merusak pengetikan normal |
| Kombinasi yang menghasilkan teks | `AltGr+Q` | Bukan shortcut, itu karakter |
| Reserved oleh WShort sendiri | `Ctrl+Alt+Shift+Q` (panic/disable) | Butuh jalur keluar darurat |

UI wajib menolak saat input, bukan setelah disimpan.

### 1.4.5 Resolusi konflik (total order, deterministik)

```
priority(b) = (scope_rank, source_rank, plugin_priority, binding_id)
  scope_rank : Document=3 > Application=2 > Global=1
  source_rank: User=3 > Preset=2 > Plugin=1
  plugin_priority: i16 dari manifest (default 0)
  binding_id : string (tie-break stabil, tidak pernah acak)
```

Kebijakan yang bisa dipilih user per konflik:

| Kebijakan | Efek | Risiko |
|---|---|---|
| `Reject` (default) | Binding baru ditolak; user pilih chord lain | Paling aman |
| `Shadow` | Binding hanya aktif saat Word foreground; default Word tetap jalan saat app lain | Perilaku berubah berdasarkan konteks — bisa membingungkan |
| `Override` | WShort menelan chord; command Word tidak jalan | Menghilangkan fungsi asli; wajib konfirmasi eksplisit |
| `Remap` | Saran chord bebas terdekat (heuristik) | Butuh daftar kandidat + cek konflik |
| `Namespace` | Plugin memakai prefix (`Ctrl+Alt+Shift+P, ...`) | Menambah langkah; bagus untuk plugin |

Heuristik `Remap`: kandidat = chord sama dengan modifier berbeda (Ctrl→Ctrl+Shift), atau
digit/letter tetangga pada layout; urutkan berdasarkan "jarak" (jumlah modifier berubah +
jarak tombol), ambil yang bebas konflik pertama.

---

## 1.5 Deteksi konteks aplikasi

### 1.5.1 Rantai pemeriksaan (berhenti di kegagalan pertama)

```
1. GetForegroundWindow()                       → HWND           (~1 µs)
2. GetWindowThreadProcessId(hwnd)              → PID, TID       (~1 µs)
3. QueryFullProcessImageNameW(pid)             → "WINWORD.EXE"  (~20 µs)
4. GetClassNameW(hwnd) == "OpusApp"            → Word main window
   (fallback: cek ProcessId milik proses yang punya window class OpusApp)
5. IsWindowEnabled(hwnd)                       → false = dialog modal aktif → tolak
6. GetGUIThreadInfo(tid).hwndFocus             → fokus di body vs dialog
7. COM: Application.ActiveDocument != null     → ada dokumen
8. COM: ProtectedViewWindows.Count == 0        → bukan protected view
9. COM: Document.ProtectionType == wdNoProtection
10. COM: Selection.Type == wdSelectionNormal
11. COM: TrackRevisions / ContentControl lock  → sesuai kebijakan
```

Langkah 7–11 hanya dijalankan bila binding membutuhkan dokumen (`requires_document: true`).
Untuk command global (mis. buka panel WShort), cukup langkah 1–4.

### 1.5.2 Cache & invalidasi

Polling penuh per keydown terlalu mahal (langkah 7–11 = panggilan COM lintas proses).
Desain:

```
ContextCache {
  snapshot: ContextSnapshot,
  generation: u64,
  ttl: Duration,            // default 250 ms untuk field COM
}
Invalidasi:
  - SetWinEventHook(EVENT_SYSTEM_FOREGROUND) → foreground berubah
  - SetWinEventHook(EVENT_OBJECT_FOCUS)      → fokus berubah (debounce 50 ms)
  - Setiap command selesai                   → invalidasi penuh
  - TTL habis                                → refresh field COM saja
```

**Alternatif yang ditolak:** polling 100 ms di background thread. Lebih sederhana, tapi
membangunkan CPU terus-menerus dan tetap bisa salah pada 100 ms pertama setelah pindah window.

### 1.5.3 Deteksi Word dengan aman

`GetActiveObject("Word.Application")` bisa menggantung/menghangatkan Word. Aturan:
- Hanya dipanggil dari thread COM (T3), dengan timeout watchdog.
- Jangan dipanggil saat Word tidak berjalan (cek proses dulu).
- Simpan pointer `IDispatch` dan rilis saat Word keluar (deteksi via `Application.Quit` event
  atau process exit watcher).

### 1.5.4 Jaminan "tidak mengganggu aplikasi lain"

Tiga lapis:
1. **Hook hanya swallow bila** `foreground == WINWORD.EXE` **dan** binding eligible.
2. **Tidak ada `RegisterHotKey`** di jalur normal (global hotkey selalu lintas aplikasi).
3. **Fail-open**: jika context check error/timeout, teruskan input (jangan pernah menelan
   input karena kita tidak yakin). Ini prinsip keselamatan utama.

---

## 1.6 Konfigurasi shortcut

### 1.6.1 Format

TOML untuk user (komentar, mudah diedit), JSON untuk mesin. Lihat `ADR/0008`.

```toml
schemaVersion = 3

[shortcuts]
enabled = true
captureMode = "hook"          # hook | word_keybindings | disabled
lateModifierWindowMs = 0
multistepTimeoutMs = 1200
conflictPolicy = "reject"     # reject | shadow | override | remap | namespace

[[shortcuts.bindings]]
command = "format.heading1"
chord = "Ctrl+Alt+1"

[[shortcuts.bindings]]
id = "my.table"
command = "insert.table"
chord = "Ctrl+Alt+T"
scope = "document"            # global | application | document
allowRepeat = false
params = { rows = 3, cols = 4 }

[[shortcuts.bindings]]
command = "navigation.nextBookmark"
chord = ["Ctrl+K", "Ctrl+1"]  # sequence: 2–3 langkah
```

`chord` menerima string tunggal atau array (2–3 langkah). Dua bentuk ini adalah
`ChordSpec` yang di-`#[serde(untagged)]`, jadi TOML tetap terasa seperti TOML dan tidak ada
pembungkus `{ chord = ... }` yang canggung.

### 1.6.2 Pipeline load & validasi

```
read file → parse TOML (toml crate, error dengan line/col)
          → konversi ke serde_json::Value
          → baca schemaVersion; jika < CURRENT → migrasi berantai (backup dulu)
          → validasi JSON Schema (draft 2020-12) pada hasil migrasi
          → deserialize ke Config (deny_unknown_fields)
          → validasi semantik (chord valid? command id? rentang nilai? duplikat?)
          → bangun ShortcutIndex
```

Urutan ini penting: dokumen v1 **tidak mungkin** memenuhi skema v3, jadi migrasi harus
jalan sebelum validasi skema. Konsekuensinya, field wajib yang hilang di v1 tidak dilaporkan
sebagai error skema melainkan diisi oleh migrasi (atau gagal saat deserialize dengan pesan
field yang jelas).

Kenapa TOML→JSON→Schema: TOML tidak punya ekosistem schema sematang JSON Schema; konversi
ini memungkinkan satu skema dipakai untuk config TOML, payload API, dan manifest plugin.
Skema itu **dibangkitkan dari tipe Rust** (`schemars`), bukan ditulis tangan, sehingga tidak
bisa melenceng dari model — lihat ADR-0014.

### 1.6.3 Migrasi

```rust
type Migration = fn(Value) -> Result<Value, MigrationError>;
const CHAIN: &[(u32, Migration)] = &[(1, v1_to_v2), (2, v2_to_v3)];

fn migrate(mut v: Value) -> Result<Value, MigrationError> {
    let mut ver = v["schema_version"].as_u64().unwrap_or(1) as u32;
    while ver < CURRENT {
        let f = CHAIN.iter().find(|(from, _)| *from == ver)
            .ok_or(MigrationError::NoPath { from: ver })?;
        v = f.1(v)?;
        ver += 1;
        v["schema_version"] = json!(ver);
    }
    Ok(v)
}
```

Aturan: setiap langkah **murni**, idempotent bila diulang dari versi yang sama, dan punya
test dengan fixture `vN.toml` → `vN+1.json`. Sebelum migrasi: backup `config.toml.bak.<ts>`.
Jika migrasi gagal: jangan timpa file; jalankan safe mode dan tampilkan diff.

### 1.6.4 Persistensi & restore

- Tulis atomik: `temp file` → `fsync` → `rename` (mencegah config korup saat crash).
- `config.default.toml` di-embed di binary (`include_str!`); "Restore defaults" menyalin itu,
  bukan menghapus file.
- Import/export: satu file `.wshort` (zip) berisi `config.toml` + `presets/*.json` + `manifest.json`
  dengan checksum. Import memvalidasi sebelum menerapkan, dan menampilkan diff.

---

# 2. WORD NUMBERING & CAPTION ENGINE

## 2.1 Prinsip: Word yang menghitung, kita yang mengarahkan

**Keputusan kunci:** nomor caption **tidak** dihitung lalu ditulis sebagai teks. Nomor
dihasilkan oleh field Word (`SEQ`, `STYLEREF`). Alasan:

| Aspek | Field (dipilih) | Teks hasil hitung sendiri |
|---|---|---|
| Insert gambar baru di tengah | Word renumber saat update | Semua caption setelahnya salah sampai kita hitung ulang |
| Copy-paste antar dokumen | Ikut aturan dokumen tujuan | Nomor duplikat |
| Cross-reference | Word menjaga `_Ref` bookmark | Harus maintain sendiri |
| Daftar gambar | `TOC \c` bekerja | Tidak bekerja |
| Risiko | Field perlu di-update | Selalu "benar" sampai dokumen berubah |

Konsekuensi yang harus diterima: setelah perubahan struktur, field bisa menampilkan nomor
lama sampai di-update. Karena itu WShort menyediakan `document.updateFields` dan
memperingatkan saat caption diinsert/dihapus.

## 2.2 Spesifikasi caption

```rust
pub struct CaptionSpec {
    pub label: String,            // "Gambar" (dilokalisasi user)
    pub seq_id: String,           // "Gambar" — identifier field, HARUS stabil
    pub position: CaptionPosition,// Above (gambar/tabel) | Below
    pub numbering: NumberingScheme,
    pub separator: String,        // ". " atau " - "
    pub style: StyleRef,          // builtin wdStyleCaption (bukan nama!)
}

pub enum NumberingScheme {
    Sequential,                                     // Gambar 1, 2, 3
    ChapterBased { heading_level: u8, sep: String },// Gambar 2.1 (heading 1)
    SectionBased,                                   // per section Word
    RestartPerPage,
}
```

## 2.3 Komposisi field

| Skema | Field code |
|---|---|
| Sequential | `SEQ Gambar \* ARABIC` |
| ChapterBased(1, ".") | `STYLEREF 1 \s` + `.` + `SEQ Gambar \* ARABIC \s 1` |
| ChapterBased(2, ".") | `STYLEREF 2 \s` + `.` + `SEQ Gambar \* ARABIC \s 2` |
| Restart manual | `SEQ Gambar \* ARABIC \r 1` |

Penjelasan switch: `\s <n>` me-reset nomor SEQ setiap kali heading level n muncul;
`\r <n>` memaksa mulai dari n; `\* ARABIC` memaksa format angka Arab.

## 2.4 Algoritma insert (utamakan API native)

```
insert_caption(target_range, spec):
  1. Validasi konteks: dokumen editable, bukan protected view, selection normal.
  2. Tentukan anchor:
       - jika target = InlineShape/Shape → paragraph dari shape, posisi Above/Below
       - jika target = Selection → paragraph aktif
  3. Begin transaction (UndoRecord "WShort: Insert Caption")
  4. Konfigurasi label native (sekali per dokumen):
       CaptionLabels(spec.label).NumberStyle   = wdCaptionNumberStyleArabic
       CaptionLabels(spec.label).ChapterStyleLevel = heading_level   // bila ChapterBased
  5. Panggil Range.InsertCaption(
       Label:=spec.label, Title:=title, Position:=spec.position,
       ExcludeLabel:=False)              // Word membuat SEQ + bookmark _Ref otomatis
  6. Terapkan style caption: gunakan Style.WdBuiltinStyle = wdStyleCaption
       (JANGAN nama string: "Caption"/"Keterangan" berbeda per locale)
  7. Set paragraph format: KeepWithNext (bila Above), SpaceAfter, tidak ada indent manual
  8. Update field caption tersebut (Fields(i).Update) dan verifikasi Field.Result.Text
  9. Commit transaction; jika ada error → rollback
```

**Kenapa `Range.InsertCaption` lebih dulu daripada merakit field manual:** Word membuat
bookmark `_Ref...` yang dibutuhkan cross-reference, dan menangani format label/separator
sesuai locale. Merakit field manual mengharuskan kita mereplikasi logika internal Word —
sumber bug yang tidak perlu. Field manual hanya dipakai bila `InsertCaption` tidak bisa
mengekspresikan skema (mis. sub-caption non-standar).

## 2.5 Algoritma penomoran & konsistensi

Word menghitung nomor, tetapi kita tetap butuh model untuk **validasi** dan **preview**.

```
validate_captions(document, spec):
  1. Kumpulkan paragraf dengan style builtin wdStyleCaption (via Style.WdBuiltinStyle).
  2. Untuk setiap paragraf: baca Field.Code.Text, normalisasi nama field
     (Word menyimpan field dalam bahasa UI → butuh alias map, lihat 2.7).
  3. Parse → (series, chapter_hint).
  4. Bangun urutan per series; bandingkan dengan hasil field (Field.Result.Text).
  5. Laporkan: duplikat, gap, urutan salah, series tak dikenal, caption tanpa field.
  6. JANGAN memperbaiki otomatis; tampilkan daftar + aksi "Update Fields".
```

Kenapa tidak memperbaiki otomatis: nomor salah bisa berarti struktur dokumen user memang
berbeda dari asumsi kita (mis. heading manual, bukan style Heading 1). Menimpa akan merusak
niat user. Ini keputusan produk sekaligus teknis.

## 2.6 Sub-caption ("Gambar 2.1")

Dua interpretasi; **harus dikonfirmasi ke user** (lihat `00-INDEX.md` §5):
- **A. Chapter-based** — `2` = nomor bab (Heading 1), `1` = urutan gambar di bab itu.
  Ini yang dihasilkan `\s 1`. Paling umum di skripsi Indonesia.
- **B. Hierarchical** — `2` = gambar ke-2, `1` = sub-gambar ke-1. Butuh series terpisah
  (`SEQ Gambar` dan `SEQ SubGambar \s 1`) dengan reset manual di setiap caption induk.

Rekomendasi: implementasi A (native, robust), B hanya sebagai preset khusus dengan
peringatan bahwa reset harus dipicu setiap kali caption induk berubah.

## 2.7 Lokalisasi field & style (jebakan nyata)

- Nama field di dokumen mengikuti bahasa UI Word (`SEQ` bisa tersimpan sebagai nama
  terlokalisasi). Saat **membaca** `Field.Code.Text`, cocokkan terhadap alias map
  (`data/field-aliases.json`, key: `LanguageID`).
- Saat **menulis**, gunakan nama Inggris; Word menerjemahkan sendiri.
- Nama style bawaan **wajib** lewat enum `WdBuiltinStyle` (`wdStyleCaption`, `wdStyleHeading1`),
  bukan string. `[DOC]` `Style` mendukung `WdBuiltinStyle`.
- Angka & pemisah mengikuti `Application.LanguageSettings.LanguageID(msoLanguageIDUI)`;
  jangan hardcode "." sebagai pemisah desimal pada nomor.

## 2.8 Update field

| Target | Cara | Catatan |
|---|---|---|
| Satu field | `Field.Update` | Cepat, tidak memicu dialog |
| Semua field di story | `Range.Fields.Update` | Batasi ke story aktif agar tidak lambat |
| TOC/TOF | `TablesOfContents(i).Update` | **Jangan** `Fields.Update` untuk TOC: bisa memunculkan prompt |
| Nomor halaman | `Fields.Update` pada header/footer story | Header tiap section terpisah |

Aturan: update field adalah operasi **mahal** (bisa detik pada dokumen besar). Jalankan
asinkron di thread COM dengan progress, dan jangan pernah otomatis setelah setiap edit.

---

# 3. DAFTAR OTOMATIS (TOC / TOF / TOT / Lampiran)

## 3.1 Pemetaan kebutuhan → field

| Daftar | API | Field yang dihasilkan |
|---|---|---|
| Daftar Isi | `TablesOfContents.Add(range, UseHeadingStyles:=true, UpperHeadingLevel:=1, LowerHeadingLevel:=3, UseFields:=true, RightAlignPageNumbers:=true)` | `TOC \o "1-3" \h \z \u` |
| Daftar Gambar | `TablesOfFigures.Add(range, Caption:="Gambar")` | `TOC \h \z \c "Gambar"` |
| Daftar Tabel | `TablesOfFigures.Add(range, Caption:="Tabel")` | `TOC \h \z \c "Tabel"` |
| Daftar Lampiran | `TablesOfContents.Add` dengan `ExtraHeadingLevel`/`HeadingStyles` khusus, atau `TOC \t "Appendix Heading,1"` | `TOC \t ...` |

## 3.2 Algoritma insert/update

```
ensure_list(kind):
  1. Cari field yang sudah ada (scan story body, cocokkan prefix field code).
  2. Jika ada → update (bukan insert duplikat).
  3. Jika tidak ada → tentukan anchor (setelah section front matter, sebelum body).
  4. Insert pada range kosong; beri style TOC Heading untuk judul daftar.
  5. Verifikasi: field ada, Result tidak kosong (setelah update).
  6. Jika Result kosong → kemungkinan tidak ada heading/caption: beri pesan, bukan error.
```

Idempotensi penting: user menekan tombol dua kali tidak boleh menghasilkan dua daftar.

## 3.3 Kapan daftar "basi"

Field TOC menyimpan hasil terakhir. Deteksi basi:
- Bandingkan `Fields(i).Result.Text` dengan jumlah heading aktual? Tidak akurat.
- Praktis: tampilkan indikator "perlu update" bila `Document.Saved == false` setelah
  perubahan struktur, atau saat user membuka panel WShort. Jangan auto-update.

---

# 4. PAGE NUMBERING & SECTION

## 4.1 Model

```rust
pub struct SectionNumberingPlan {
    pub sections: Vec<SectionRule>,     // dipetakan ke Section index (1-based)
}
pub struct SectionRule {
    pub index: usize,
    pub style: PageNumberStyle,         // Arabic | LowerRoman | UpperRoman | Letters
    pub restart_at: Option<u32>,        // None = lanjut
    pub show_on_first_page: bool,
    pub different_odd_even: bool,
    pub header_link_to_previous: bool,
    pub footer_link_to_previous: bool,
}
```

## 4.2 Algoritma apply

```
apply_page_numbering(plan):
  1. Baca Sections.Count. Jika plan.len() > count → tolak (jangan buat section implisit).
  2. Begin transaction.
  3. Untuk setiap section:
       a. Jika header/footer perlu berbeda dari section sebelumnya:
            set LinkToPrevious = false DULU (jika tidak, edit menyebar ke semua section)
       b. Set PageSetup.DifferentFirstPageHeaderFooter
       c. Set PageSetup.OddAndEvenPagesHeaderFooter
       d. Set PageNumbers.NumberStyle
       e. Set PageNumbers.RestartNumberingAtSection + StartingNumber (bila restart)
       f. Tulis field PAGE di header/footer story yang tepat
          (Primary / FirstPage / EvenPages — masing-masing story terpisah!)
  4. Verifikasi: Sections.Count tidak berubah; setiap section punya field PAGE;
     StartingNumber sesuai; LinkToPrevious sesuai rencana.
  5. Commit; jika verifikasi gagal → rollback + laporkan section mana yang gagal.
```

Jebakan yang harus ditangani eksplisit:
- `LinkToPrevious = true` (default) berarti header/footer **berbagi** dengan section
  sebelumnya. Mengedit header section 2 tanpa memutus link akan mengubah section 1 juga.
- `DifferentFirstPageHeaderFooter` membuat story `FirstPage` terpisah; field PAGE harus
  ditulis di sana juga bila nomor ingin tampil di halaman pertama.
- `OddAndEvenPagesHeaderFooter` membuat story `EvenPages`; jika hanya `Primary` diisi,
  halaman genap tidak punya nomor.
- Restart numbering pada section yang link ke previous tetap bisa jalan, tetapi UI Word
  menampilkannya membingungkan; verifikasi hasil lebih penting daripada setelan.

## 4.3 Section management

```
insert_section_break(at_range, kind):
  1. Pastikan range collapsed (jika tidak → tolak, jangan menebak).
  2. Pastikan bukan di dalam tabel/field/content control terkunci.
  3. Catat Sections.Count (before) + Section index dari range.
  4. InsertBreak(kind) — wdSectionBreakNextPage / Continuous / OddPage / EvenPage.
  5. Verifikasi Sections.Count == before + 1.
  6. Warisi setelan (margin, page setup) secara eksplisit; jangan asumsikan otomatis.
```

Risiko yang diakui: section break mengubah alur halaman dan bisa memecah tabel. Karena itu
operasi ini **selalu** dalam transaksi + verifikasi, dan UI menampilkan preview "section
baru akan dimulai di halaman X".

---

# 5. BIBLIOGRAFI

## 5.1 Kenapa bukan regex saja

Regex tunggal gagal pada: nama korporat ("World Health Organization"), "et al.", tahun di
dalam judul, DOI/URL berisi angka, nama non-Latin, entri multi-baris, pemisah campuran
(`,` `;` `&` `dan`), dan singkatan nama dengan titik. Solusi: **parser bertahap + skor
keyakinan**, bukan satu pola.

## 5.2 Pipeline

```
raw entries (paragraf)
  → 1. Normalize      : NFKC, NBSP→space, en/em dash→"-", trim, gabung baris gantung
  → 2. Segment        : pisahkan entri (pola penulis-tahun / nomor / paragraf kosong)
  → 3. Classify       : {AuthorYear, Numeric(IEEE), Note, Unknown} via fitur ringan
  → 4. FieldExtract   : penulis, tahun, judul, wadah, volume, halaman, DOI/URL
  → 5. Score          : keyakinan per field (0..1)
  → 6. Decide         : high ≥0.85 → autoformat; 0.5–0.85 → usulkan; <0.5 → jangan sentuh
  → 7. Format         : terapkan gaya (APA/MLA/Chicago/IEEE) bila dipilih
  → 8. Sort           : collation locale-aware
```

## 5.3 Field extraction (heuristik, bukan ML)

| Field | Heuristik | Keyakinan |
|---|---|---|
| Tahun | `\((?:19|20)\d{2}[a-z]?\)` (author-year) atau token 4-digit berdiri sendiri | Tinggi |
| Penulis | Rentang token Kapital+ di awal entri, dipisah `,` `;` `&` `and` `dan` | Sedang |
| Judul | Segmen terpanjang setelah penulis/tahun, atau di antara `.` dan `.` | Sedang |
| Wadah (jurnal/penerbit) | Setelah judul, sebelum volume/halaman | Sedang |
| Volume(issue) | `\b\d+\s*\(\d+\)` | Tinggi |
| Halaman | `\b\d+\s*[-–]\s*\d+\b` | Tinggi |
| DOI/URL | `10.\d{4,9}/\S+`, `https?://\S+` | Tinggi |

Nama penulis: parser kecil untuk `Nama Akhir, Inisial.` vs `Inisial Nama Akhir` — deteksi
berdasarkan posisi koma dan panjang token. Jika ambigu → keyakinan turun, jangan ubah.

## 5.4 Aturan keselamatan

1. **Tidak pernah** menimpa teks entri yang keyakinannya < 0.85; tampilkan diff dan minta
   konfirmasi per entri.
2. Perubahan format hanya pada **paragraf format** (hanging indent, spacing, style
   `Bibliography`), bukan menyisipkan spasi manual untuk alignment.
3. Sorting hanya bila semua entri punya kunci sort yang valid; jika tidak, tawarkan sort
   parsial dengan entri "tidak dapat diurutkan" di akhir.
4. Selalu bisa dibatalkan dengan satu undo (satu `UndoRecord` untuk seluruh operasi).

## 5.5 Sorting & collation

Gunakan collation ICU (`icu_collator`) atau `CompareStringEx` dengan `LOCALE_NAME_USER_DEFAULT`.
Alasan: "Ä" harus dekat "A" di locale Jerman, dan "é" setelah "e" di Prancis. `str::cmp`
(binary) salah untuk nama. Biaya: tambahan dependensi ~1 MB; dapat dihindari dengan
`CompareStringEx` bila kita mau Windows-only.

---

# 6. PLUGIN DEPENDENCY RESOLUTION

## 6.1 Graph & algoritma

```
1. Baca semua manifest (tanpa eksekusi kode).
2. Bangun graf: edge dependency → dependent (arah eksekusi).
3. Deteksi siklus: DFS 3-warna (White/Gray/Black). Siklus → error dengan path siklus.
4. Topological sort: Kahn (in-degree queue).
   - Tie-break: (id asc) agar urutan deterministik → reproducible build/test.
5. Resolusi versi: untuk setiap requirement (semver::VersionReq), pilih versi tertinggi
   yang memenuhi di antara kandidat; jika tidak ada → error "missing dependency".
6. Deteksi konflik versi: dua dependent butuh range yang tidak beririsan → error eksplisit
   (jangan diam-diam memilih salah satu).
7. Urutan muat = urutan topologis; plugin dengan dependensi gagal → tandai BLOCKED
   (bukan menghentikan seluruh startup).
```

Kompleksitas O(V+E). Untuk 100 plugin, < 1 ms.

## 6.2 Kenapa Kahn, bukan DFS post-order

Keduanya benar. Kahn dipilih karena: (a) mendeteksi siklus secara alami (jika hasil < V,
ada siklus), (b) mudah dibuat deterministik dengan priority queue, (c) mudah dilaporkan
"plugin mana yang menunggu".

## 6.3 Semver

Gunakan crate `semver` (bukan parser sendiri). Aturan: plugin wajib deklarasikan
`apiVersion` (versi API WShort yang ditargetkan) **dan** `version` (versinya sendiri).
`apiVersion` dicek terhadap rentang yang didukung core; mismatch → plugin `INCOMPATIBLE`,
bukan crash.

---

# 7. CONFIG MIGRATION (lihat juga §1.6.3)

Prinsip: chain function murni, satu langkah per versi, tidak ada "lompat versi".
Alasan: lompat versi memaksa N² fungsi migrasi; chain hanya N.

---

# 8. ALGORITMA YANG SENGAJA TIDAK DIPAKAI

| Kandidat | Kenapa ditolak |
|---|---|
| Trie per-tombol untuk keymap | Unit alami adalah chord; menambah kompleksitas tanpa kebutuhan nyata |
| Regex tunggal untuk bibliografi | Gagal pada kasus nyata (§5.1); parser + skor lebih jujur soal ketidakpastian |
| ML/LLM untuk parsing referensi | Non-deterministik, privasi dokumen, tidak bisa diuji; bisa jadi fitur opt-in nanti |
| Event sourcing untuk state dokumen | Tidak ada kebutuhan replay/audit historis; biaya besar |
| CRDT / kolaborasi | Di luar scope |
| Caching berbasis hash dokumen penuh | Hash dokumen besar mahal; lebih baik invalidasi berbasis event + TTL |
| Debounce pada keydown | Menambah latency seluruh pengetikan |
| Menghitung nomor caption sendiri | Bertabrakan dengan field engine Word (§2.1) |
| `RegisterHotKey` untuk shortcut | Global, tidak bisa di-scope ke Word, merebut kombinasi dari aplikasi lain |
| Sinkronisasi state Word via polling ketat | Boros CPU; event + TTL lebih baik |
