#!/usr/bin/env bash
# Cross-compile checks for Windows-only code from macOS/Linux.
#
# Strict (must pass):
#   - wshort-word-com: the COM adapter and its contract tests. This crate has
#     no heavy build scripts, so checking it from macOS/Linux is reliable.
#
# Best effort (reported, not fatal by default):
#   - wshort-desktop: its cfg(windows) wiring. This crate pulls Tauri/WebView2
#     and wshort-runtime -> deno_core -> v8. On macOS/Linux the build usually
#     stops in native build scripts: the gnu v8 prebuilt is not published and
#     psm/stacker need Windows SDK headers (windows.h). wshort-desktop's
#     cfg(windows) code is still compiled natively by the windows-latest CI
#     job, so this cross-check is a bonus, not the source of truth. Set
#     WSH_STRICT_DESKTOP=1 to make the cross-check fatal anyway.
#
# This script does NOT replace running the contract suite against real Word on
# Windows. It only proves that cfg(windows) code type-checks.
set -euo pipefail

TARGET="${1:-x86_64-pc-windows-gnu}"

if ! command -v rustup >/dev/null 2>&1; then
  echo "error: rustup not found; install Rust via https://rustup.rs first." >&2
  exit 2
fi

if ! rustup target list --installed | grep -qx "$TARGET"; then
  echo "error: Rust target '$TARGET' is not installed." >&2
  echo "       install it with: rustup target add $TARGET" >&2
  exit 2
fi

if ! cargo clippy --version >/dev/null 2>&1; then
  echo "error: clippy is not installed." >&2
  echo "       install it with: rustup component add clippy" >&2
  exit 2
fi

echo "== wshort-word-com: cargo check (target: $TARGET)"
cargo check --locked -p wshort-word-com --all-targets --target "$TARGET"

echo "== wshort-word-com: cargo clippy -D warnings (target: $TARGET)"
cargo clippy --locked -p wshort-word-com --all-targets --target "$TARGET" -- -D warnings

echo "== wshort-desktop: cargo check (best effort, target: $TARGET)"
if cargo check --locked -p wshort-desktop --all-targets --target "$TARGET"; then
  echo "wshort-desktop cross-target check: OK"
else
  echo "wshort-desktop cross-target check: FAILED"
  echo "Known limitation: wshort-desktop pulls Tauri/WebView2 and"
  echo "wshort-runtime -> deno_core -> v8. Cross-checking from macOS/Linux"
  echo "usually stops in native build scripts: no gnu v8 prebuilt, and"
  echo "psm/stacker need Windows SDK headers (windows.h). wshort-desktop's"
  echo "cfg(windows) code is still compiled natively on the windows-latest CI"
  echo "job; coverage for the cross-check is only claimed when this passes."
  if [[ "${WSH_STRICT_DESKTOP:-0}" == "1" ]]; then
    exit 1
  fi
fi
