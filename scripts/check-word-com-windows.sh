#!/usr/bin/env bash
set -euo pipefail

# Cross-check Windows-only Word COM adapter from macOS/Linux.
# This validates cfg(windows) code compiles without requiring Word/Windows runtime.
# Note: x86_64-pc-windows-msvc target needs MSVC linker; on mac/linux prefer gnu target.

TARGET="${1:-x86_64-pc-windows-gnu}"
rustup target add "$TARGET" >/dev/null
cargo check -p wshort-word-com --target "$TARGET"
