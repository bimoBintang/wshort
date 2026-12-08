# ADR-0009: Local API loopback + token untuk add-in

**Status:** Accepted (Phase C implemented, Opsi A)

## Context
Add-in berjalan di WebView2/browser sandbox; satu-satunya jalur ke core adalah HTTP(S)/WS.
UI desktop memakai Tauri IPC in-process ke Core yang sama (bukan HTTP).

## Decision
HTTP JSON-RPC loopback di `127.0.0.1` untuk add-in/tooling dengan Bearer token 32-byte
CSPRNG per sesi, `Host` check, `Origin` allowlist, dan pairing via kode 6 digit
(TTL 120s, maks 5 percobaan, lockout 60s). Phase C: tanpa TLS, tanpa batch array, single
JSON-RPC object. WebSocket/event dan TLS add-in adalah lanjutan.

## Alternatives
1. **Named pipe** — aman, tapi tidak bisa diakses add-in.
2. **Custom protocol handler** (`wshort://`) — tidak didukung konsisten di WebView2 add-in.
3. **Cloud relay** — menambah privasi & biaya; ditolak untuk data dokumen.
4. **Tanpa koneksi** — add-in berdiri sendiri; kehilangan config/plugin/preset bersama.

## Consequences
- (+) Satu transport untuk add-in & tooling; mudah di-debug.
- (−) Permukaan serangan lokal baru → mitigasi di `SECURITY.md` §5 (token, Origin, Host,
  rate limit, payload limit).
- (−) Add-in production perlu keputusan TLS/trust model sebelum deploy; Phase C tidak
  mengklaim TLS.
