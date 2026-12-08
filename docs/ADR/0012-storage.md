# ADR-0012: Penyimpanan lokal — SQLite + file

**Status:** Accepted

## Context
Butuh menyimpan config (kecil, human-editable), cache (manifest, field alias, Word keybindings),
log, dan state plugin.

## Decision
- Config: TOML file (sumber kebenaran user).
- Cache & state: SQLite (`rusqlite`, WAL) di `%APPDATA%/WShort/wshort.db`.
- Log: file terpisah dengan rotasi.
- Plugin: file di disk (bukan DB) agar bisa di-inspect & di-diff.

## Alternatives
1. **Semua JSON file** — sederhana, tapi cache besar & concurrent write rawan.
2. **Semua SQLite** — config tidak lagi human-editable/diff-able.
3. **Registry (Windows)** — sulit di-backup/di-port, tidak transparan.

## Consequences
- (+) Config tetap transparan; cache cepat & transaksional.
- (−) Dua mekanisme persistensi → dua jalur migrasi.
- (−) SQLite menambah ~1 MB binary; WAL butuh perhatian saat crash (auto-recover).
