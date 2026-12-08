# ADR-0005: Interception shortcut via low-level keyboard hook

**Status:** Accepted (dengan opsi `word_keybindings`)

## Context
Shortcut harus (a) hanya aktif saat Word foreground, (b) bisa menelan kombinasi agar Word
tidak ikut memproses, (c) mendukung kombinasi yang tidak dimiliki Word.

## Decision
`WH_KEYBOARD_LL` di thread khusus dengan message loop, context gate, watchdog re-install,
dan fail-open. Mode alternatif `word_keybindings` (via `Application.KeyBindings`) disediakan
sebagai opsi tanpa hook.

## Alternatives
| Opsi | Bisa swallow? | Scope Word? | Catatan |
|---|---|---|---|
| `RegisterHotKey` | Ya (global) | Tidak | Merebut kombinasi dari semua aplikasi → ditolak |
| Raw Input | **Tidak** | Ya | Tidak bisa mencegah Word memproses tombol |
| `Application.KeyBindings` | Ya | Ya | Hanya Word command/macro; menulis ke Normal.dotm; butuh VBA shim untuk aksi kita |
| Office.js | Tidak ada API | — | Tidak mungkin |
| LL hook | Ya | Ya | Bisa dicabut Windows bila lambat `[VERIFIED]` |

## Consequences
- (+) Kontrol penuh, termasuk chord multi-step dan aksi non-Word.
- (−) Perlu watchdog; AV bisa curiga; butuh code signing.
- (−) Callback harus sangat cepat (target P99 < 1 ms) — tidak boleh COM di hook.
- (−) Word elevated + WShort non-elevated: perilaku harus diuji (P2), kemungkinan butuh
  dokumentasi "jalankan dengan hak yang sama".
