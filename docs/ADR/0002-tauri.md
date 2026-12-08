# ADR-0002: Tauri 2 sebagai shell desktop

**Status:** Accepted

## Context
Butuh shell desktop dengan WebView2 di Windows, integrasi native Rust, ukuran installer
kecil, dan akses ke tray/autostart.

## Decision
Tauri 2 + React/TS. Core WShort adalah library crate yang di-embed; Tauri hanya delivery.

## Alternatives
| Opsi | + | − |
|---|---|---|
| Electron | Ekosistem, mudah | ~100 MB+, Node runtime kedua, memori besar |
| WPF/WinUI | Native | UI stack terpisah dari add-in/web (tidak reuse React) |
| Custom Win32 + WebView2 | Kontrol penuh | Semua plumbing (updater, IPC, tray) ditulis sendiri |
| Tauri 2 | Kecil, Rust-native, WebView2 | WebView berbeda antar OS; ekosistem lebih muda |

## Consequences
- (+) Satu bahasa untuk core; IPC typed; updater & signing tersedia.
- (−) WebView2 ≠ browser user; perilaku CSS/JS bisa berbeda → test di WebView2, bukan Chrome.
- (−) Tauri di macOS memakai WKWebView → UI harus tetap jalan (tanpa fitur native).
