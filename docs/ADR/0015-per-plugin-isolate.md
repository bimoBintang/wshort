# ADR-0015: Satu isolate per plugin

**Status:** Accepted

## Context

M2 awalnya merencanakan satu isolate untuk semua plugin. Implementasi M2 memakai satu isolate V8 per plugin, satu thread OS per isolate, untuk isolasi memori dan heap limit yang aman.

## Decision

- Setiap plugin mendapat `JsRuntime` sendiri pada thread OS sendiri.
- Identitas plugin berada di `OpState` melalui `PluginContext`; JavaScript tidak dapat memalsukannya.
- Heap limit wajib dan callback mengembalikan `current_limit * 2`.
- Termination memakai dua jalur: watchdog thread untuk JS sinkron dan `tokio::sync::watch` untuk host-op async.
- Sinyal worker selesai dikirim dari guard `Drop` sehingga unwind panic tetap terpantau.
- ID tidak dapat dipakai ulang sampai worker dan task host selesai; reaper melepas karantina yang pulih terlambat.
- Shutdown async berjalan paralel dan mengembalikan status per plugin. Kapasitas karantina worker dan task host dipisah, masing-masing tiga slot.
- Modul dibaca dari handle final-path terverifikasi; root handle menahan rename/delete di Windows selama plugin hidup.
- Snapshot ditunda; pengukuran awal dilakukan di Windows.

## Consequences

- Konsumsi memori lebih besar, tetapi isolasi dan keamanan lebih baik.
- ADR-0007 ditandai superseded.
