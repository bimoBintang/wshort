# ADR-0001: Dual document host (COM + Office.js)

**Status:** Accepted

## Context
Tiga interface diminta: desktop, Word add-in, web. Office.js tidak punya API keyboard
shortcut dan tidak mengekspos field/section/page-numbering `[VERIFIED]`. COM hanya Windows.
Tidak ada satu API pun yang menutup semua kebutuhan.

## Decision
Definisikan **satu kontrak logis** (`DocumentOps` + `Command` + `Capability`) dan
implementasikan oleh **dua host**: Rust/COM (Windows desktop) dan TypeScript/Office.js
(add-in). Keduanya berbagi skema dan test kontrak, tetapi capability-nya berbeda dan
dinegosiasikan saat handshake.

## Alternatives
1. **Hanya COM** — fitur penuh, tapi Windows-only, tidak ada add-in, distribusi sulit.
2. **Hanya Office.js** — cross-platform, tapi tidak ada shortcut, caption bernomor, section,
   page numbering. Requirement inti gagal.
3. **COM + VSTO** — VSTO hanya .NET, tidak bisa dipakai Rust, deployment berat.
4. **COM + add-in yang memerintah core** — arah kontrol salah: core butuh akses Word,
   bukan sebaliknya.

## Consequences
- (+) Fitur penuh di Windows; add-in berguna untuk platform lain dengan ekspektasi jelas.
- (+) Capability matrix memaksa kejujuran UI.
- (−) Dua implementasi adapter; biaya test ganda.
- (−) Semantik harus dijaga sinkron lewat test kontrak (golden JSON).
- (−) Beberapa fitur **tidak akan pernah** ada di add-in; harus didokumentasikan.
