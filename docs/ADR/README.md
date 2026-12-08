# Architecture Decision Records

| ADR | Judul | Status |
|---|---|---|
| 0001 | Dual document host (COM + Office.js) | Accepted |
| 0002 | Tauri 2 sebagai shell desktop | Accepted |
| 0003 | `deno_core` sebagai runtime JS | Accepted |
| 0004 | JSON-RPC 2.0 sebagai protokol bridge | Accepted |
| 0005 | Interception shortcut via LL hook | Accepted (dengan opsi KeyBindings) |
| 0006 | Numbering berbasis Word field | Accepted |
| 0007 | Satu isolate untuk semua plugin (fase 1) | Superseded by ADR-0015 |
| 0008 | TOML untuk config user, JSON untuk mesin | Accepted |
| 0009 | Local API loopback + token untuk add-in | Accepted |
| 0010 | Error taxonomy dengan kode stabil | Accepted |
| 0011 | Permission berbasis capability di Rust | Accepted |
| 0012 | Penyimpanan lokal: SQLite + file | Accepted |
| 0013 | Config watcher: polling + content hash | Accepted |
| 0014 | JSON Schema dibangkitkan dari tipe Rust | Accepted |
| 0015 | Satu isolate per plugin | Accepted |
| 0016 | Bundle `wshort:api` sebagai satu berkas | Accepted |
| 0017 | SDK tipe-saja dan kontrak `wshort:api` | Accepted |
| 0018 | Registry method sebagai sumber tunggal | Accepted |
| 0019 | Vendor `wshort-v8` dan fork `deno_v8` untuk build Windows lintas drive | Accepted |
| 0020 | Port dan idempotency di `wshort-core` | Accepted |
| 0021 | Discovery, dependency graph, dan lifecycle plugin | Accepted |
