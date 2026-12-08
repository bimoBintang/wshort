# Patches applied to vendor/wshort-v8

Source: https://github.com/denoland/rusty_v8
Crate: v8 150.4.0 (MIT), republished locally as `wshort-v8`.
Original files are copied with LF normalization; only `build.rs` has a
behavioral change.

## build.rs - `maybe_symlink_root_dir`

Original code panics when the `gn_root` symlink cannot be created. On Windows a
directory symlink needs admin rights or Developer Mode, so any checkout whose
target directory lives on a different drive than `%CARGO_HOME%` fails to build
even though the prebuilt V8 archive is used (see denoland/rusty_v8#1563).

Patched behavior:

- Windows, `V8_FROM_SOURCE` unset, symlink creation fails:
  log a warning and keep the real crate path. Prebuilt builds only read
  `gen/src_binding_*.rs` from the crate root, so the symlink is not needed.
- Windows, `V8_FROM_SOURCE` set, symlink creation fails:
  panic with a clear message. GN produces invalid paths across drives, so
  building V8 from source still requires the project and target directory on
  the same drive (or admin rights / Developer Mode).

## Preconditions

- `vendor/wshort-v8` and the cargo target directory must be on the same
  Windows drive. The default target directory (`<repo>/target`) satisfies this,
  so the repo builds from `D:`, `E:`, `F:`, and so on without admin rights.
- `V8_FROM_SOURCE=1` is not supported by this trimmed vendor copy (it omits
  `v8/` and `third_party/`).
- `vendor/wshort-v8/Cargo.toml` tracks the version pinned in `Cargo.lock`
  because the prebuilt archive URL is derived from `CARGO_PKG_VERSION`. Re-run
  `cargo xtask sync-vendor-v8 --allow-version-change` after upgrading
  `deno_core`.

## Re-sync

```bash
cargo xtask sync-vendor-v8
cargo xtask sync-vendor-v8 --check
cargo xtask sync-vendor-v8 --patch-only
```

After upgrading `deno_core`:

```bash
cargo fetch
cargo xtask sync-vendor-v8 --allow-version-change
```

`--check` is used by CI and does not write files. It exits with code 2 when
either vendor tree differs from a fresh sync.

`pwsh` (PowerShell 7) is not required anymore. The Rust task runs on Windows,
macOS, and Linux.

The task copies the crate from the cargo registry, re-applies the patch, and
fails if the expected source snippet changed or the version does not match
`Cargo.lock`.
