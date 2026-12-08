# ADR-0008: TOML untuk config user, JSON untuk mesin

**Status:** Accepted

## Context
Config harus bisa diedit manusia (komentar, sedikit noise) tetapi juga divalidasi ketat dan
dipakai lintas bahasa.

## Decision
- `config.toml` untuk user (komentar, trailing comma tidak ada, tabel jelas).
- JSON untuk manifest, payload API, golden test, snapshot.
- Validasi: TOML → `serde_json::Value` → JSON Schema (draft 2020-12).

## Alternatives
1. **JSON saja** — validasi mudah, tapi komentar tidak didukung, edit manual rawan.
2. **YAML** — komentar, tapi ambigu (Norway problem, indentasi), parser besar.
3. **TOML saja** — manifest plugin butuh JSON (ekosistem tooling), API butuh JSON.
4. **Binary (ron/bincode)** — tidak bisa diedit user.

## Consequences
- (+) UX editing baik; validasi satu sumber.
- (−) Dua parser (toml + serde_json) → dua jalur error; disatukan lewat konversi.
- (−) Konversi TOML→JSON harus hati-hati dengan datetime (TOML punya tipe datetime).
