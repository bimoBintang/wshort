# ADR-0004: JSON-RPC 2.0 sebagai protokol bridge

**Status:** Accepted

## Context
Butuh protokol request/response + notifikasi antara Rust dan JS, yang bisa dipakai ulang
untuk HTTP/WS add-in, dan mudah di-debug.

## Decision
JSON-RPC 2.0. Di dalam proses: `op2(async)` membawa string JSON. Di luar proses: `POST /rpc`
dan WebSocket untuk event.

## Alternatives
| Opsi | + | − |
|---|---|---|
| REST lokal | Familiar | Banyak endpoint, tidak ada notifikasi standar |
| gRPC | Skema kuat, streaming | Binary, butuh protoc, berat untuk add-in (browser) |
| MessagePack/CBOR | Kompak | Tidak bisa dibaca manusia, tooling kurang |
| Custom binary | Cepat | Biaya implementasi & debugging tinggi |

## Consequences
- (+) Satu format untuk tiga transport; bisa di-`curl`; error code standar.
- (−) Overhead JSON (~1–3 µs/req) — tidak relevan karena bottleneck di COM.
- (−) Butuh disiplin skema (validasi params) agar tidak menjadi "stringly typed".

Kontrak plugin di runtime tetap request/response melalui `invoke()`. Plugin tidak membuat
background task; host-op yang sudah diterima dijalankan dan dilacak sebagai task milik host.
Membatalkan waiter hanya membuang response, dan tidak menjamin mutasi dokumen dibatalkan.
