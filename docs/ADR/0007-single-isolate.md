# ADR-0007: Satu isolate untuk semua plugin (fase 1)

**Status:** Superseded by ADR-0015 (per-plugin isolate)

## Context
Isolasi per plugin memberi keamanan & ketahanan, tapi menambah RAM dan waktu start.

## Decision
Fase 1: satu isolate, hanya plugin first-party/tepercaya. Fase 2: isolate per plugin untuk
plugin pihak ketiga, dengan opsi proses terpisah untuk plugin berisiko tinggi.

## Alternatives
| Opsi | RAM | Isolasi | Kompleksitas |
|---|---|---|---|
| 1 isolate semua | Rendah | Tidak ada | Rendah |
| 1 isolate/plugin | Sedang–tinggi | Heap & crash | Sedang |
| 1 proses/plugin | Tinggi | Penuh | Tinggi (IPC, lifecycle) |

## Consequences
- (+) Fase 1 cepat dibangun; cukup untuk plugin internal.
- (−) Satu plugin infinite loop mematikan semua plugin (`terminate_execution`).
- (−) Tidak boleh disebut "sandbox" di UI/dokumentasi.
- Wajib: P10 mengukur biaya isolate kedua sebelum memutuskan fase 2.
