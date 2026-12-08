# ADR-0011: Permission berbasis capability di Rust

**Status:** Accepted

## Context
Plugin harus dibatasi, tetapi embedded JS runtime bukan sandbox. SDK JS bisa dibypass.

## Decision
Gate permission dan dispatcher Rust memakai satu descriptor table exhaustive
`HostMethod → permission → allowed_in_deactivate`. Grant disediakan host dari konfigurasi
atau persetujuan user; manifest hanya meminta grant. Grant tetap sepanjang satu load dan
pencabutan memerlukan unload/reload.

`plugin.state.*` punya grant tersendiri dan namespace penyimpanan berasal dari `PluginContext.id`.
`settings.*` adalah konfigurasi global dengan grant tersendiri dan tidak boleh dipanggil saat
`onDeactivate`. State plugin dibatasi 4 MiB terserialisasi dan 500 operasi per jendela 60 detik.

## Alternatives
1. **Gate di SDK JS** — bisa dibypass dengan `Deno.core.ops`.
2. **Tanpa permission (percaya plugin)** — tidak acceptable untuk plugin pihak ketiga.
3. **OS sandbox (AppContainer/job object)** — kuat, tapi tidak bisa memberi akses COM ke Word
   dengan mudah; ditunda ke fase 2/3.

## Consequences
- (+) Satu titik penegakan, mudah diuji.
- (+) Izin state milik plugin tidak membuka konfigurasi global.
- (−) Bukan isolasi: plugin masih bisa menghabiskan CPU/heap.
- (−) Perlu UX permission yang jelas agar user tidak "klik setuju" tanpa membaca.
