# WShort Add-in (Scaffold)

Task pane Office.js add-in untuk Word (Host B). Add-in ini menghubungkan Word ke local API WShort (`/pair`, `/rpc`) memakai token pairing.

## Status

Scaffold awal (Fase 5). Belum produksi.

## Jalankan (dev)

```bash
cd apps/addin
npm install
npm run dev
```

Buka `https://localhost:3000` (untuk sideload Office butuh HTTPS; dev awal bisa pakai browser untuk UI).

## Sideload (Word)

1. Jalankan WShort desktop/API lokal.
2. Ambil pairing code 6 digit dari log/API desktop.
3. Sideload `manifest.xml` ke Word (Windows/Mac sesuai mekanisme sideload Office).
4. Di task pane: isi base URL (`http://127.0.0.1:17890`), pairing code, lalu Pair.

## Catatan

- Add-in tidak punya shortcut engine (sesuai arsitektur Host B).
- Token disimpan di memori sesi saja.
- Integrasi Word COM/native ada di jalur desktop Windows (Host A).
