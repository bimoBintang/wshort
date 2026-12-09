# WShort — SECURITY

Dokumen ini tidak menjanjikan "aman". Ia mendefinisikan **apa yang dilindungi**, **dari siapa**,
**dengan batas apa**, dan **apa yang secara jujur tidak terlindungi**.

---

## 1. Aset yang dilindungi

| Aset | Dampak bila bocor/rusak | Prioritas |
|---|---|---|
| Isi dokumen Word user | Kebocoran data pribadi/organisasi | **Tertinggi** |
| Integritas dokumen | Kerusakan pekerjaan user | **Tertinggi** |
| Token API loopback | Eksekusi command oleh proses lokal lain | Tinggi |
| Config & binding | Perubahan perilaku diam-diam | Sedang |
| Kredensial registry | Akses akun user | Sedang |
| Log | Kebocoran path/nama dokumen | Sedang |

---

## 2. Trust boundary

```
┌─────────────── TRUSTED (kode kita, di-review) ───────────────┐
│ wshort-domain · wshort-core · wshort-shortcut · wshort-api   │
│ wshort-runtime (host-side permission and lifecycle enforcement)│
│ wshort-word-com · wshort-input-win                           │
└───────────────────────────┬──────────────────────────────────┘
                            │  validasi + permission gate
┌───────────────────────────▼──────────────────────────────────┐
│ PLUGIN: satu isolate + worker thread per plugin (ADR-0015)    │
│  - grant host membatasi host-op; isolate memisahkan heap/JS    │
│  - bukan sandbox OS; proses dan hak OS tetap dibagi            │
└───────────────────────────┬──────────────────────────────────┘
┌───────────────────────────▼──────────────────────────────────┐
│ UNTRUSTED: plugin pihak ketiga, add-in webview, web app,      │
│            proses lokal lain, isi dokumen (bisa berisi field  │
│            aneh), jaringan                                  │
└──────────────────────────────────────────────────────────────┘
```

`wshort-api`, `wshort-word-com`, dan `wshort-input-win` adalah target boundary;
crate-nya belum dibuat. Saat ini hanya crate yang tercantum di `Cargo.toml`
yang ada.

**Pernyataan jujur:** embedded JS runtime **bukan** sandbox OS. Setiap plugin punya isolate
sendiri, jadi `globalThis`, heap, dan termination tidak dibagi dengan plugin lain. Plugin tetap
berjalan dalam proses dan hak OS WShort yang sama, serta dapat memanggil op runtime langsung;
karena itu setiap op host wajib melewati grant dan validasi Rust. Verifikasi Windows untuk
termination dan path jail masih tertunda.

---

## 3. Model ancaman

| # | Ancaman | Vektor | Mitigasi | Residual risk |
|---|---|---|---|---|
| T1 | Proses lokal lain memanggil API WShort | `POST 127.0.0.1:47321/rpc` | Token bearer acak per sesi + `Origin` check + `Host` check | Proses dengan hak baca memori user bisa mencuri token → terima, dokumentasikan |
| T2 | Website jahat memicu request ke localhost | Browser fetch/WebSocket (DNS rebinding / CSRF) | `Host` harus `127.0.0.1:<port>`; `Origin` allowlist; token tidak di cookie; preflight eksplisit | Browser lama tanpa preflight → tetap butuh token |
| T3 | Plugin berbahaya membaca seluruh dokumen | `document.read` | Permission eksplisit + tampil saat instalasi + bisa dicabut; default `allow_untrusted=false` | Plugin dengan izin baca bisa mengirim data keluar bila juga punya `netFetch` → UI harus menandai kombinasi berbahaya |
| T4 | Plugin merusak dokumen | host-op mutasi | Permission gate; task mutasi host tetap utuh saat waiter dibatalkan; drain dan karantina ID sampai task selesai | Error pembatalan tidak menjamin dokumen tidak berubah; Word/COM yang hang tetap perlu recovery |
| T5 | Path traversal (plugin import, config import) | `../../` di specifier/path zip | Buka handle, validasi final path handle, baca dari handle sama; junction diuji deterministik | Hard link tidak terdeteksi; Windows perlu verifikasi sebelum klaim `[REAL]` |
| T6 | Supply chain plugin | Registry compromise | Signature Ed25519 + hash; verifikasi sebelum load; publish butuh 2FA | User bisa bypass dengan flag dev |
| T7 | Update binary dibajak | Update channel | Tauri updater signature (minisign) + TLS pinning opsional | Compromised signing key |
| T8 | Hook disalahgunakan untuk keylogging | Kode kita sendiri | Hook hanya aktif saat Word foreground; tidak menulis buffer keydown ke disk; hanya chord yang match yang dicatat | Kode kita adalah permukaan serangan → code review wajib |
| T9 | Log membocorkan isi dokumen | Logging | Tidak pernah log `Selection.Text`/isi paragraf; redaksi path ke `~`; rotasi + retensi 7 hari | Crash dump bisa memuat memori → nonaktifkan upload otomatis |
| T10 | ReDoS di parser | Regex pada input user | Tidak memakai regex backtracking pada input panjang; batas panjang input; parser manual untuk kasus kompleks | — |
| T11 | COM injection / dokumen jahat mengeksploitasi Word | Membuka dokumen user | WShort tidak membuka dokumen yang tidak diminta user; tidak menjalankan macro; `AutomationSecurity` tidak diubah | Kerentanan Word itu sendiri di luar kendali |
| T12 | Add-in memalsukan identitas | Manifest add-in | Token pairing + origin allowlist; add-in resmi di-host di domain kita | Add-in sideload jahat bisa mencoba pairing → butuh kode dari desktop |

---

## 4. Penegakan permission

```rust
// Satu-satunya pintu masuk op dari JS
fn authorize(ctx: &PluginCtx, req: &RpcRequest) -> Result<(), WShortError> {
    let need = permission_for(&req.method)?;          // tabel statis, bukan input user
    if !ctx.permissions.contains(&need) {
        return Err(WShortError::PermissionDenied { perm: format!("{need:?}"), plugin: ctx.id.clone() });
    }
    if let Some(limit) = ctx.rate_limit(&req.method) { // token bucket per method class
        limit.try_consume()?;
    }
    Ok(())
}
```

Aturan:
1. Satu descriptor table typed `HostMethod` mengatur parsing method, grant, dispatch, dan fase deactivate.
2. Grant berasal dari host (konfigurasi/persetujuan); manifest plugin hanya meminta grant.
3. Grant imutabel selama satu load; pencabutan mengharuskan unload/reload.
4. `plugin.state.*` mendapat grant khusus dan namespace dari ID `PluginContext`; `settings.*`
   adalah grant konfigurasi global yang terpisah. State dibatasi 4 MiB dan 500 operasi/60 detik.
5. `NativeRaw` memakai allowlist method (`DocumentOp::Raw` hanya untuk daftar putih).
6. Perubahan grant memerlukan persetujuan host baru; permission `netFetch` mencocokkan host persis.

---

## 5. Keamanan API lokal

| Kontrol | Implementasi |
|---|---|
| Bind address | `127.0.0.1` saja; tidak ada opsi `0.0.0.0` |
| Token | 32 byte CSPRNG, base64url, TTL 24 jam, rotasi saat restart, disimpan di memori (bukan file) |
| Pairing | Kode 6 digit, TTL 120 s, sekali pakai, maks 5 percobaan → lockout 60 s |
| Host header | Wajib `127.0.0.1:<port>` atau `localhost:<port>` (blokir DNS rebinding) |
| Origin | Allowlist eksplisit; `null` origin ditolak |
| CORS | Preflight eksplisit, tanpa wildcard, `Vary: Origin` |
| Body limit | 1 MiB, ditolak sebelum parsing |
| Rate limit | 20 req/s per token, burst 40 |
| TLS | Wajib untuk add-in (WebView2 butuh secure context untuk banyak API); sertifikat lokal via mkcert, atau dev cert Tauri |
| Log | Token tidak pernah dilog; header di-redaksi |

Catatan TLS: add-in **wajib** di-serve lewat HTTPS. Untuk loopback, sertifikat self-signed
yang dipasang di trust store mesin (mkcert) adalah pendekatan yang bisa diterima untuk
aplikasi lokal; alternatifnya memakai domain `*.localhost` dengan sertifikat dev. Ini harus
divalidasi di POC (P7).

---

## 6. Keamanan runtime JS

| Kontrol | Status |
|---|---|
| Tanpa `node:` builtins | Ya (tidak ada compat layer) |
| Tanpa `eval` dari string yang tidak tepercaya | `eval` tersedia di JS; tidak kita pakai untuk config |
| Module resolve dibatasi ke root plugin | Ya |
| `http(s):` import diblokir default | Ya |
| Timeout op | Ya |
| Batas heap | `[POC]` apakah API V8/deno_core memungkinkan |
| Isolasi antar plugin | **Tidak** (fase 1) |
| Terminate infinite loop | `terminate_execution` (kasar, seluruh isolate) |

---

## 7. Keamanan dokumen

Prinsip: **dokumen user tidak boleh rusak, dan tidak boleh berubah tanpa jejak.**

1. Setiap mutasi dalam `UndoRecord` → satu Ctrl+Z.
2. Verifikasi pasca-operasi untuk operasi struktural (section, numbering, caption).
3. Operasi `RiskLevel::High` (bibliography massal, numbering seluruh dokumen) wajib
   `dryRun` dulu, dan menampilkan jumlah perubahan.
4. Track changes aktif → konfirmasi sebelum edit (config `respect_track_changes`).
5. Protected view / read-only → tolak dengan pesan jelas, jangan mencoba bypass.
6. Tidak pernah `Document.Save` otomatis.
7. Tidak pernah mengubah `AutomationSecurity`, macro setting, atau trust center.

---

## 8. Privasi

| Data | Dikumpulkan? | Catatan |
|---|---|---|
| Isi dokumen | **Tidak pernah** | Tidak dikirim, tidak dilog, tidak di-cache |
| Nama/path dokumen | Hanya di log lokal (di-redaksi) | Retensi 7 hari |
| Daftar plugin terpasang | Hanya bila telemetry opt-in | Tanpa nama dokumen |
| Crash report | Opt-in, manual | User melihat isi sebelum kirim |
| Penggunaan shortcut (counter) | Opt-in, agregat | Tanpa isi dokumen |

---

## 9. Supply chain & build

- Dependency: `cargo deny` (lisensi + sumber) dan `cargo audit` (advisory) di CI.
  `deny.toml` membatasi registry ke crates.io, menolak git/registry tak dikenal,
  dan memakai allowlist lisensi permissif (MIT, Apache-2.0, BSD, ISC, MPL-2.0,
  Unicode-3.0, Zlib, OpenSSL, dan setara).
- `cargo audit` juga dijadwalkan mingguan (cron Senin 03:00 UTC) karena
  advisory baru muncul tanpa perubahan kode.
- Advisory yang di-ignore: **tidak ada** saat ini. Bila suatu saat perlu,
  `deny.toml`/job audit wajib mencantumkan id advisory, alasan tidak berlaku,
  dan tanggal tinjau ulang.
- Paket path (mis. V8/vendor) tidak punya checksum crates.io. `cargo audit`
  tetap memindai nama/versi di `Cargo.lock`, tetapi CVE upstream V8 tidak
  dipetakan oleh RustSec karena paket di-vendor dengan nama `wshort-v8`.
  Karena itu upgrade V8 ditinjau manual di PR dependensi, bukan diasumsikan
  tercakup advisory Rust.
- Update dependensi lewat PR terjadwal, bukan otomatis.
- Lockfile di-commit; update dependensi via PR terjadwal, bukan otomatis.
- Build reproducible sedapat mungkin (pin toolchain, `--locked`).
- Setiap penambahan dependensi wajib dijelaskan di PR (fungsi, lisensi,
  advisory), dan diff `Cargo.lock` diperiksa agar pin eksak (`=x.y.z`) tidak
  bergeser tanpa alasan. Lock yang hanya menambah paket tetap harus melalui
  `cargo audit`.
- Code signing: Authenticode untuk binary Windows (SmartScreen), signature terpisah untuk
  updater.
- Plugin: signature Ed25519; registry memverifikasi saat publish; client memverifikasi saat
  install (kecuali mode dev).
- Arsip `.wshort` adalah masukan tidak tepercaya: entri dengan `..`, path
  absolut, backslash, drive letter, symlink, nama yang tidak bisa didekode,
  jumlah entri berlebih, atau ukuran entri/total berlebih ditolak sebelum data
  diproses. Tidak ada ekstraksi ke disk.

---

## 10. Yang tidak dilindungi (dinyatakan terbuka)

1. Plugin berbagi proses dan hak OS WShort; bug runtime atau OOM proses dapat berdampak ke semua plugin. Isolate memisahkan heap/global JS, tetapi bukan batas proses.
2. Proses dengan hak yang sama (user yang sama) dapat membaca memori WShort.
3. Word sendiri dapat dieksploitasi oleh dokumen jahat; WShort tidak menambah/mengurangi.
4. User dapat menginstal plugin bertanda tangan yang berbahaya (signature = identitas, bukan
   jaminan kualitas). Karena itu permission + review registry + tombol cabut izin.
5. Hook keyboard, secara desain, melihat semua keydown saat Word foreground. Kami membatasi
   apa yang **diproses dan disimpan**, bukan apa yang **terlihat** oleh OS.

---

## 11. Global shortcut hook (Fase 2, Windows)

Hook keyboard tingkat rendah (`WH_KEYBOARD_LL`) hanya akan dipakai bila
`RegisterHotKey` tidak cukup (mis. butuh chord yang tidak bisa didaftarkan OS).
Aturan yang mengikat implementasi:

1. **Callback hanya mencocokkan chord terdaftar**, menaruh event ke antrean
   lock-free/kanal, lalu langsung kembali. Tidak ada COM, RPC, filesystem,
   plugin, logging, atau alokasi berat di dalam callback. Windows melepas hook
   yang lambat.
2. **Tidak menyimpan/meneruskan tombol lain.** Keydown yang tidak cocok dengan
   chord terdaftar dibuang seketika. Tidak ada keylog, buffer, atau replay ke
   plugin. Hanya chord terdaftar yang pernah menjadi event di sistem WShort.
3. **Cakupan Word.** Aksi shortcut hanya dijalankan saat jendela Word aktif
   (foreground process + window class dicek di sisi worker, bukan di callback).
4. **Preferensi `RegisterHotKey`** untuk chord sederhana; hook adalah jalur
   terakhir dan harus bisa dimatikan user. Ini juga mengurangi false positive
   antivirus/EDR, yang sering menandai low-level keyboard hook sebagai
   keylogger.
5. **Proses elevated.** Windows tidak mengirim input dari proses berhak lebih
   tinggi ke hook proses biasa. Jika Word berjalan sebagai administrator,
   shortcut WShort tidak akan terlihat; UI harus menjelaskan ini, bukan gagal
   diam-diam.
6. **Test/review.** Setiap perubahan callback hook wajib disertai bukti bahwa
   callback tidak memanggil COM/RPC/plugin (unit test dengan fake sink atau
   review eksplisit pada PR).
