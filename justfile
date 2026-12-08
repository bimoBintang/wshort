# WShort developer tasks
default:
    @just --list

test:
    cargo test --workspace

eval path:
    cargo run -p wshort-runtime --example eval -- {{path}}

test-runtime:
    cargo test -p wshort-runtime

lint:
    cargo fmt --check
    cargo clippy --workspace --all-targets -- -D warnings

run:
    cargo run -p wshort-app

doctor:
    cargo run -p wshort-app -- --doctor

ci: lint test

doc:
    cargo doc --workspace --no-deps --open

sync-v8:
    cargo xtask sync-vendor-v8

check-v8:
    cargo xtask sync-vendor-v8 --check
