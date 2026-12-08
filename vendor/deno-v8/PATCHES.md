# Patches applied to vendor/deno-v8

Source: https://github.com/denoland/deno
Crate: deno_v8 0.5.0 (MIT). Original files are copied with LF normalization.

## Cargo.toml - engine dependency

Upstream `deno_v8` depends on the crates.io package `v8`:

```toml
[dependencies.rusty_v8]
version = "150.4.0"
optional = true
default-features = false
package = "v8"
```

WShort uses the vendored engine crate `wshort-v8`, so the manifest is patched
to:

```toml
[dependencies.rusty_v8]
version = "150.4.0"
optional = true
default-features = false
package = "wshort-v8"
path = "../wshort-v8"
```

The dependency key stays `rusty_v8` so the upstream `lib.rs` line
`pub use rusty_v8::*;` continues to compile without a code change. The package
resolved by Cargo is `wshort-v8`, and all further uses of the engine through
`deno_v8` therefore use the vendored package.

## Preconditions

- `vendor/deno-v8/Cargo.toml` must track the `deno_v8` version pinned in
  `Cargo.lock`.
- `vendor/deno-v8` must stay next to `vendor/wshort-v8`; the dependency path is
  relative to this manifest.
- The optional `v8x` dependency is kept for upstream QuickJS compatibility.
  WShort does not enable it.

## Re-sync

```bash
cargo fetch
cargo xtask sync-vendor-v8
cargo xtask sync-vendor-v8 --check
```

After upgrading `deno_core`:

```bash
cargo xtask sync-vendor-v8 --allow-version-change
```

`--check` exits with code 2 when this manifest drifts from a fresh sync.
