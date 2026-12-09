# WShort — TASKS

Format ID: `WS-<milestone><nn>`. Estimasi dalam engineer-days (ideal).
Status: `TODO` | `WIP` | `BLOCKED` | `DONE`. Tidak ada task tanpa DoD yang bisa diuji.

## Dependency graph (ringkas)

```mermaid
flowchart LR
  M0 --> M1 --> M2 --> M3 --> M4
  M1 --> M5
  M0 --> M6 --> M7 --> M8
  M5 --> M6
  M3 --> M9
  M3 --> M11
  M10 --> M11
  M7 --> M9
  M8 --> M9
  M5 --> M12
  M11 --> M12 --> M13
```

---

## M0 — Research (5 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-001 | Setup VM Windows 11 + Word 365 + toolchain Rust | — | 0.5 | `cargo build` sukses, Word jalan |
| WS-002 | P1: LL hook swallow + soak 8 jam | WS-001 | 1.0 | Laporan latency + hook tidak hilang |
| WS-003 | P2: hook vs Word elevated | WS-002 | 0.5 | Perilaku terdokumentasi |
| WS-004 | P3: `GetActiveObject` + IDispatch set style | WS-001 | 1.0 | Style berubah < 100 ms |
| WS-005 | P4: enumerasi `KeyBindings` + cache | WS-004 | 0.5 | < 300 ms, cache < 5 ms |
| WS-006 | P5/P6: `deno_core` snapshot + `deno_ast` cache | WS-001 | 1.0 | Init < 30 ms, warm < 50 ms |
| WS-007 | P7: add-in → `https://127.0.0.1` | WS-001 | 1.0 | Request sukses + token |
| WS-008 | P8/P9/P11: caption field, UndoRecord, locale | WS-004 | 1.5 | Renumber benar, 1 undo, locale OK |
| WS-009 | P10: biaya isolate kedua | WS-006 | 0.5 | RAM/startup terukur |
| WS-010 | Tulis `docs/poc/RESULTS.md` + update ADR | semua | 0.5 | Angka + keputusan |

## M1 — Rust Host (8 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-101 | Workspace 6 crate + `cargo deny` | — | 0.5 | Build + lint hijau |
| WS-102 | `WShortError` + kode `WSH-*` | WS-101 | 1.0 | Semua varian punya kode + test |
| WS-103 | `Config` + serde + default ter-embed | WS-101 | 1.0 | Golden test default |
| WS-104 | JSON Schema validation | WS-103 | 1.0 | Config invalid ditolak dengan path |
| WS-105 | Migration chain v1→v3 + fixture | WS-104 | 1.0 | Idempoten, backup dibuat |
| WS-106 | Atomic write + file watcher (debounce) | WS-103 | 0.5 | Crash saat write tidak korup |
| WS-107 | `tracing` + rotasi + redaksi path | WS-101 | 0.5 | Log tidak memuat isi dokumen |
| WS-108 | Tauri shell: tray, single instance, window | WS-101 | 1.0 | Tray + window + quit bersih |
| WS-109 | Composition root + shutdown ordering | WS-108 | 1.0 | Shutdown < 2 s, tanpa hang |
| WS-110 | Safe mode | WS-109 | 0.5 | `--safe-mode` melewati plugin & hook |
| WS-111 | CLI `wshort doctor` (diagnostik) | WS-107 | 0.5 | Output JSON + exit code |

### Status M1 (2026-11-28)

| ID | Status | Bukti / catatan |
|---|---|---|
| WS-101 | DONE | 11 crate + 2 app + xtask; `cargo clippy --all-targets` bersih; `cargo-deny` belum dijalankan (butuh instalasi tool) |
| WS-102 | DONE | 17 varian, kode unik, `ErrorInfo` camelCase, 9 test |
| WS-103 | DONE | `Config` + `DEFAULT_CONFIG_TOML` ter-embed; test memastikan keduanya identik |
| WS-104 | DONE | Skema dibangkitkan (`schemars`) + validasi semantik terpisah; pesan membawa path |
| WS-105 | DONE | Rantai v1→v2→v3, idempoten, backup `config.toml.bak-<ts>`, 2 fixture golden |
| WS-106 | DONE | Atomic write (temp+fsync+rename) + watcher polling/debounce/hash (ADR-0013) |
| WS-107 | DONE | Rotasi ukuran + prune, redaksi home → `~` (diverifikasi pada log nyata) |
| WS-108 | DEFERRED | Ditunda ke M4: build Tauri tidak bisa diverifikasi tanpa display, dan belum ada UI untuk dijalankan |
| WS-109 | DONE | `App` start berurutan, shutdown reverse, rollback saat gagal, 4 test |
| WS-110 | DONE | `--safe-mode` mengabaikan config user; diuji dengan config rusak |
| WS-111 | DONE | Human + `--json`, exit 0/1/2; 4 test; `word.com`/`input.hook` = `skip` di non-Windows |

Test total: **72** (`cargo test --workspace`). Batas implementasi lengkap ada di `STATUS.md`.

## M2 — Deno Core (10 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-201 | `JsRuntime` + extension + ops kosong | WS-101 | 1.0 | Runtime start/stop |
| WS-202 | Custom `ModuleLoader` + path guard | WS-201 | 1.5 | Traversal ditolak (test) |
| WS-203 | `deno_ast` transpile + source map | WS-202 | 1.5 | Error TS menunjuk file:line |
| WS-204 | Cache content-hash | WS-203 | 0.5 | Warm load < 50 ms |
| WS-205 | Snapshot build script | WS-202 | 1.0 | Snapshot reproducible |
| WS-206 | Event loop driver di T4 + channel | WS-201 | 1.0 | Tidak ada akses lintas thread |
| WS-207 | Shutdown + restart isolate | WS-206 | 1.0 | Tidak ada leak (RSS stabil 100×) |
| WS-208 | Hard terminate untuk infinite loop | WS-207 | 1.0 | Runtime bisa dipulihkan |
| WS-209 | Batas heap (jika API tersedia) | WS-201 | 0.5 | OOM plugin tidak mematikan app |
| WS-210 | Benchmark init/load/eval | WS-205 | 0.5 | Angka masuk `RESULTS.md` |

### Status M2 (2026-11-29)

| ID | Status | Bukti / catatan |
|---|---|---|
| WS-201 | DONE | Isolate `deno_core` per plugin, worker thread, extension dan lifecycle lokal diuji |
| WS-202 | WIP | Handle final-path, baca dari handle terverifikasi, dan hook race deterministik diuji lokal; junction Windows belum diverifikasi |
| WS-203 | DONE | Transpile TypeScript lewat `deno_ast`; test loader TypeScript lulus |
| WS-204 | DONE | Cache memakai content hash dari byte modul yang dibaca dari handle |
| WS-205 | TODO | Snapshot ditunda sampai build dan benchmark Windows tersedia |
| WS-206 | DONE | Command dan event loop berjalan di worker per isolate; host-op memakai channel async |
| WS-207 | DONE | Test 100 siklus load/unload; tidak ada worker tertinggal dan RSS dalam toleransi lokal |
| WS-208 | WIP | Termination dan completion signaling diuji lokal; `terminate_execution` Windows belum diverifikasi |
| WS-209 | WIP | Heap limit dan termination callback diimplementasikan; isolasi OOM belum diuji di Windows |
| WS-210 | TODO | Benchmark init/load/eval belum dicatat di `RESULTS.md` |

Perintah verifikasi lokal terakhir: `cargo test -p wshort-domain -p wshort-runtime` dan
`cargo check --workspace --all-targets`. Rincian batas platform ada di `STATUS.md`.

## M3 — Bridge (10 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-301 | Skema JSON-RPC + tipe Rust | WS-201 | 1.0 | Golden JSON test |
| WS-302 | `op_wshort_call` async | WS-301 | 1.5 | Round-trip < 2 ms P99 |
| WS-303 | Permission gate (tabel statis) | WS-302 | 1.0 | Denied test per method |
| WS-304 | Correlation + timeout + cancel | WS-302 | 1.5 | 1000 call paralel OK |
| WS-305 | Backpressure (bounded + BUSY) | WS-304 | 0.5 | Tidak ada deadlock |
| WS-306 | Error mapping domain → JSON-RPC | WS-303 | 1.0 | Semua `WSH-*` punya code |
| WS-307 | Idempotency table (ULID, TTL 60 s) | WS-304 | 0.5 | Double-apply dicegah |
| WS-308 | SDK TS: client + types + error class | WS-301 | 1.5 | `tsc --noEmit` bersih |
| WS-309 | Generator tipe Rust→TS (`ts-rs`) | WS-301 | 1.0 | Drift test hijau |
| WS-310 | Progress notification | WS-304 | 0.5 | Update field mengirim progress |
| WS-311 | Test kontrak golden (Rust ↔ TS) | WS-309 | 0.5 | Gagal bila skema berubah tanpa bump |

## M4 — Desktop UI (14 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-401 | Shell React + Tailwind + routing | WS-108 | 1.0 | Build produksi |
| WS-402 | Tauri command wrappers (typed) | WS-308 | 1.0 | Tanpa `any` |
| WS-403 | Halaman Shortcut: list + recorder | WS-402 | 2.0 | Rekam chord, tampilkan normalized |
| WS-404 | Conflict panel + resolusi | WS-403 | 1.5 | Pilih policy, tersimpan |
| WS-405 | Halaman Plugins (list, enable, permission) | WS-402 | 2.0 | Perubahan state tercermin |
| WS-406 | Settings (general, document, API) | WS-402 | 1.5 | Validasi inline |
| WS-407 | Command palette + eksekusi | WS-402 | 1.5 | Jalankan command dari UI |
| WS-408 | Onboarding + pairing add-in (kode+QR) | WS-406 | 1.5 | Pairing berhasil |
| WS-409 | Error surface (code, remediation, trace) | WS-402 | 1.0 | Tidak ada error mentah |
| WS-410 | i18n (id-ID, en-US) | WS-401 | 1.0 | Semua string lewat catalog |
| WS-411 | Playwright smoke | WS-401 | 1.0 | 5 alur utama |

## M5 — Shortcut Engine (15 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-501 | `Chord`/`Modifiers`/packing + parser | WS-101 | 1.0 | Property test round-trip |
| WS-502 | Normalisasi layout (VK→KeyCode) | WS-501 | 1.5 | US/DE/ID layout test |
| WS-503 | AltGr detection | WS-502 | 0.5 | `@` tidak ter-hijack |
| WS-504 | LL hook thread + message loop | WS-001 | 1.0 | Event masuk, app tetap responsif |
| WS-505 | Watchdog re-install | WS-504 | 1.0 | Simulasi timeout → pulih |
| WS-506 | FSM + pressed/swallowed set | WS-504 | 1.5 | Tidak ada karakter nyasar |
| WS-507 | Repeat policy | WS-506 | 0.5 | `allow_repeat` dihormati |
| WS-508 | Injected filter | WS-506 | 0.5 | Tidak ada rekursi |
| WS-509 | IME/dead-key guard | WS-506 | 1.0 | Mengetik JP/AR tidak terganggu |
| WS-510 | `ShortcutIndex` HashMap + dispatch | WS-501 | 1.0 | Lookup O(1), bench |
| WS-511 | Multi-step prefix map (opsional) | WS-510 | 1.5 | Timeout 1200 ms |
| WS-512 | Context: foreground/process/class | WS-504 | 1.0 | Deteksi Word akurat |
| WS-513 | Context: cache + WinEvent invalidation | WS-512 | 1.0 | Tidak ada polling |
| WS-514 | Context dalam via COM (opsional per binding) | WS-513, WS-601 | 1.0 | Read-only/protected ditolak |
| WS-515 | Conflict detection (4 sumber) | WS-510 | 1.5 | Semua kategori terdeteksi |
| WS-516 | Dataset default Word + provenance | WS-515 | 1.0 | 100 shortcut terkurasi |
| WS-517 | Resolusi prioritas + policy | WS-515 | 1.0 | Deterministik (test) |
| WS-518 | Probe OS `RegisterHotKey` | WS-515 | 0.5 | Tidak dijalankan saat startup |
| WS-519 | Fail-open + error path | WS-506 | 0.5 | Error → pass-through |
| WS-520 | Soak 8 jam + metrik | WS-519 | 0.5 | Angka masuk laporan |

## M6 — Word COM (18 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-601 | COM apartment thread + pump | WS-004 | 1.5 | `CoInitializeEx` benar, shutdown bersih |
| WS-602 | `GetActiveObject` + attach/detach | WS-601 | 1.5 | Word keluar terdeteksi < 1 s |
| WS-603 | Late-binding `IDispatch` wrapper | WS-602 | 2.0 | Get/Put method + named args |
| WS-604 | HRESULT → `WShortError` | WS-603 | 1.0 | Semua kode umum terpetakan |
| WS-605 | Retry `RPC_E_CALL_REJECTED` | WS-604 | 0.5 | Backoff 50/150/400 |
| WS-606 | Deteksi modal dialog | WS-601 | 1.0 | Tidak menggantung |
| WS-607 | `DocumentContext` reader | WS-603 | 2.0 | 10 skenario akurat |
| WS-608 | `UndoRecord` transaksi | WS-603 | 1.5 | 1 undo untuk 5 edit |
| WS-609 | Verifikasi pasca-operasi | WS-608 | 1.0 | Gagal → rollback |
| WS-610 | Batch + `ScreenUpdating` guard | WS-603 | 1.0 | Round-trip turun ≥ 50% |
| WS-611 | Word events (selection/doc change) | WS-602 | 2.0 | Context cache invalid |
| WS-612 | Test double in-process untuk core | WS-607 | 1.5 | Hanya di `tests/`, bukan crate adapter |

## M7 — Formatting (12 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-701 | `DocumentOp` + executor | WS-608 | 1.0 | Satu jalur eksekusi |
| WS-702 | Resolusi style (builtin→nama→impor) | WS-603 | 1.5 | Tidak membuat duplikat style |
| WS-703 | Apply style + verifikasi | WS-702 | 1.0 | P50 < 150 ms |
| WS-704 | Font/paragraph spec | WS-703 | 1.5 | Semua properti terpetakan |
| WS-705 | Guard read-only/protected/track changes | WS-607 | 1.0 | Ditolak dengan pesan |
| WS-706 | Golden test `document.xml` diff | WS-703 | 1.0 | Tidak ada mutasi liar |
| WS-707 | Performance test 200 halaman | WS-706 | 0.5 | Angka tercatat |

## M8 — Caption & Numbering (18 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-801 | `CaptionSpec` + komposisi field | WS-701 | 1.0 | Unit test semua skema |
| WS-802 | `InsertCaption` native + konfigurasi label | WS-801 | 1.5 | Nomor benar + bookmark |
| WS-803 | Chapter-based (`STYLEREF`+`SEQ \s`) | WS-802 | 1.5 | "Gambar 2.1" benar |
| WS-804 | Style caption via builtin enum | WS-802 | 0.5 | Locale ID benar |
| WS-805 | Cross-reference | WS-802 | 1.5 | Nomor ikut update |
| WS-806 | Validasi caption (gap/duplikat/urutan) | WS-802 | 1.5 | Laporan tanpa auto-fix |
| WS-807 | Update field per story + progress | WS-806 | 1.5 | 200 hlm < 5 s |
| WS-808 | TOC/TOF/TOT insert + idempoten | WS-802 | 2.0 | Tidak duplikat |
| WS-809 | Page numbering plan + apply | WS-807 | 2.0 | 4 section skema campuran |
| WS-810 | Section insert + verifikasi | WS-809 | 1.5 | Count +1, rollback bila gagal |
| WS-811 | Header/footer link handling | WS-810 | 1.5 | Tidak menyebar ke section lain |
| WS-812 | Alias field terlokalisasi | WS-801 | 1.0 | Word UI ID lulus |
| WS-813 | Fixture + E2E dokumen skripsi | WS-808 | 1.5 | End-to-end lulus |

## M9 — Office.js (12 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-901 | Add-in scaffold + manifest | WS-308 | 1.0 | Sideload sukses |
| WS-902 | `OfficeJsAdapter` (context, style, font) | WS-901 | 2.0 | 5 op inti |
| WS-903 | Capability reporting | WS-902 | 0.5 | UI menyesuaikan |
| WS-904 | Pairing + token storage | WS-901 | 1.0 | Reconnect tanpa pairing ulang |
| WS-905 | Task pane React (reuse komponen) | WS-904 | 2.0 | Satu codebase UI |
| WS-906 | Ribbon commands | WS-905 | 1.0 | Tombol memicu command |
| WS-907 | Degraded mode UI | WS-903 | 1.0 | Fitur tak didukung tersembunyi |
| WS-908 | Uji Word web + desktop | WS-907 | 1.0 | Matrix lulus |

## M10 — Web (14 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-1001 | Next.js scaffold + Tailwind | — | 1.0 | Deploy staging |
| WS-1002 | Registry API + DB | WS-1001 | 2.0 | CRUD + paginasi |
| WS-1003 | Halaman plugin + pencarian | WS-1002 | 2.0 | FTS < 100 ms |
| WS-1004 | Publish flow + validasi manifest | WS-1002 | 2.0 | Manifest invalid ditolak |
| WS-1005 | Signature verification | WS-1004 | 1.0 | Signature salah ditolak |
| WS-1006 | Docs site | WS-1001 | 1.5 | MDX + search |
| WS-1007 | Preset CRUD + auth | WS-1002 | 2.0 | OAuth device flow |
| WS-1008 | Unduh + verifikasi di client | WS-1005 | 1.0 | E2E staging |

## M11 — Plugin System (18 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-1101 | Manifest schema + validator | WS-302 | 1.5 | `deny_unknown_fields` |
| WS-1102 | Discovery + limits (size, symlink) | WS-1101 | 1.0 | Symlink ditolak |
| WS-1103 | Dep graph + Kahn + siklus | WS-1102 | 1.5 | Deterministik |
| WS-1104 | Semver resolution + konflik | WS-1103 | 1.0 | Error eksplisit |
| WS-1105 | Lifecycle FSM + log transisi | WS-1102 | 1.5 | Transisi ilegal ditolak |
| WS-1106 | `onActivate`/`onDeactivate` + timeout | WS-1105 | 1.0 | Timeout 3 s |
| WS-1107 | Strike/quarantine/disabled | WS-1106 | 1.0 | 3 strike → disabled |
| WS-1108 | Permission UI + revoke | WS-1107 | 1.0 | Revoke langsung berlaku |
| WS-1109 | Batas proses terpisah untuk plugin berisiko tinggi (opsional; isolate per plugin sudah di M2) | WS-207 | 2.0 | Crash/OOM proses terisolasi |
| WS-1110 | Plugin contoh `caption-pro` | WS-1106 | 2.0 | End-to-end |
| WS-1111 | CLI `wshort plugin check` | WS-1101 | 1.0 | Typecheck + lint |

### Status M11 (2026-12-03)

| ID | Status | Bukti / catatan |
|---|---|---|
| WS-1101 | DONE | Manifest strict + validator; unknown field/permission/chord/path ditolak (`WSH-PLUG-0401`) |
| WS-1102 | DONE | Discovery satu level, symlink ditolak, batas 20 MiB / 512 plugin / 256 KiB manifest |
| WS-1103 | DONE | Kahn deterministik; dependency hilang/mismatch menjadi blocked dan menjalar |
| WS-1104 | WIP | Kompatibilitas semver dan alasan konflik eksplisit; resolusi multi-versi belum |
| WS-1105 | DONE | FSM eksplisit dengan transisi ilegal `WSH-PLUG-0407` dan history |
| WS-1106 | TODO | `onActivate`/`onDeactivate` tetap di runtime |
| WS-1107 | TODO | Strike/quarantine tetap di runtime |
| WS-1108 | TODO | Permission UI/revoke butuh API + UI |
| WS-1110 | TODO | Plugin contoh butuh runtime wiring |
| WS-1111 | TODO | CLI `plugin check` belum ada |

## M12 — Security & Testing (14 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-1201 | Fuzz parser chord + manifest + biblio | WS-501 | 2.0 | 24 jam tanpa crash |
| WS-1202 | Test ancaman T1–T6 | WS-1201 | 3.0 | Semua lulus |
| WS-1203 | Path traversal & zip-slip | WS-1201 | 1.0 | Ditolak |
| WS-1204 | Rate limit + payload limit | WS-1201 | 0.5 | 429/413 benar |
| WS-1205 | `cargo audit` + `cargo deny` di CI | — | 0.5 | 0 advisory |
| WS-1206 | Coverage gate > 80% domain | WS-1202 | 1.0 | CI gagal bila turun |
| WS-1207 | Soak 8 jam (hook + COM + plugin) | WS-1202 | 1.0 | Tanpa leak/crash |
| WS-1208 | Matriks Word 2016/2019/365 | WS-1207 | 2.0 | Hasil terdokumentasi |

## M13 — Release (10 d)

| ID | Task | Dep | Est | DoD |
|---|---|---|---|---|
| WS-1301 | Installer MSI/MSIX + uninstall bersih | WS-1207 | 1.5 | Tidak ada sisa hook |
| WS-1302 | Auto-update bertanda tangan | WS-1301 | 1.5 | Upgrade N-1 → N |
| WS-1303 | Crash report opt-in | WS-1301 | 1.0 | Preview sebelum kirim |
| WS-1304 | Changelog + migrasi config | WS-1302 | 0.5 | Upgrade tanpa kehilangan config |
| WS-1305 | Dokumentasi pengguna + troubleshooting | WS-1304 | 2.0 | Termasuk batasan |
| WS-1306 | Rilis beta → stable | WS-1305 | 1.0 | Rollback tersedia |

---

## Debt & regression notes

| ID | Utang | Alasan / tautan | Rencana |
|---|---|---|---|
| WS-D01 | Tiga `#[allow(clippy::too_many_arguments)]` pada fungsi thread plugin (`spawn_plugin_thread` 10 arg, `run_plugin_thread` 9, `command_loop` 9) | Ditambahkan di komit `0c9c45c` (PR lint runtime terpisah) agar gate clippy tetap `-D warnings` | Refaktor ke struct konfigurasi saat M2; hapus allow setelahnya |
| WS-D02 | `WordComAdapter` memakai `mpsc::recv_timeout` di dalam future (memblokir executor saat menunggu Word) | Skeleton Fase 1; belum ada panggilan COM nyata | Pindahkan ke `spawn_blocking`/worker async saat Fase 1 Windows |
| WS-D03 | Test `#[ignore]` Word belum punya log dari mesin Windows+Word | CI tidak punya Word | Jalankan `cargo test -p wshort-word-com -- --ignored`, lampirkan log + versi Windows/Word/mesin di PR |

### Status M12 (2026-12-09)

| ID | Status | Bukti / catatan |
|---|---|---|
| WS-1203 | DONE | Zip slip (traversal/absolut/backslash/drive), symlink, dan zip bomb (jumlah entri + ukuran entri/total) ditolak di `wshort-config` |
| WS-1204 | DONE | Payload melebihi batas mengembalikan HTTP 413 + `Connection: close`; badan dikuras berbatas agar klien Windows tidak melihat reset. Rate limit 429 tetap |
| WS-1205 | DONE | `cargo audit` + `cargo deny check licenses sources`; cron mingguan; tidak ada advisory yang di-ignore |
