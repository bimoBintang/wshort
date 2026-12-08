# ADR-0018: Registry method sebagai sumber tunggal

**Status:** Accepted

## Context

Permission table, SDK method table, dan dokumentasi harus konsisten. Tipe per
struct dari `ts-rs` tidak menghasilkan tabel method.

## Decision

- Satu registry method di Rust (enum + descriptor table) menjadi sumber tunggal.
- Registry menghasilkan tabel permission Rust dan `methods.ts` untuk SDK.
- Drift test membandingkan hasil generasi, bukan menulis ulang tabel manual.
- API tidak memakai `u64`/`i64`; nilai 64-bit dikirim sebagai string.
- `Option` direpresentasikan sebagai `null` di JSON, bukan field opsional yang
  berbeda antara Rust dan TypeScript.

## Consequences

- Menambah method wajib lewat registry.
- Perubahan kontrak terdeteksi oleh drift test.
