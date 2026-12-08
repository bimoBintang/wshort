# ADR-0010: Error taxonomy dengan kode stabil

**Status:** Accepted

## Context
Error datang dari COM (HRESULT), JS (exception), config, plugin, dan Word state. Tanpa
taksonomi, UI menampilkan pesan mentah dan dukungan sulit.

## Decision
Enum `WShortError` (thiserror) + kode string `WSH-<DOMAIN>-<NNNN>` yang **stabil**, plus
klasifikasi (`transient|retryable_later|recoverable|configuration|fatal|bug`), `retryable`, `traceId`.
`retryable_later` dipakai untuk worker/task yang masih dikarantina dan bisa pulih lewat reaper;
pesannya menyarankan restart hanya jika kondisi berlanjut.
JSON-RPC code untuk hal yang bisa ditindaklanjuti client.

## Alternatives
1. **HRESULT langsung** — tidak stabil antar versi Word, tidak bisa dilokalisasi.
2. **String bebas** — tidak bisa di-test, tidak bisa dipetakan ke aksi UI.
3. **Satu kode per pesan** — meledak jumlahnya, tidak berguna.

## Consequences
- (+) UI bisa memberi aksi (retry/buka settings/lapor) berbasis kode.
- (+) Test bisa memastikan setiap error path punya kode.
- (−) Kode tidak boleh berubah → butuh disiplin saat refactor (test menjaga).
