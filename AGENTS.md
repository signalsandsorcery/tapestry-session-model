# Notes for agents and contributors

The crash-safe project store, `tapestry-store`. The session model is planned.

Read [README.md](README.md) first: it says what exists today and what is planned. Do not use or document a planned API.

## Rules

- **A save is whole or not there.** Every change to the store runs against the crash simulator.
- **Unknown versions are refused,** never guessed.
- **No product's own concepts** in the store or the model.
- **Unsafe code is denied** in the store and forbidden in the other crates.
- **A change comes with the test that fails without it.**

## Before you push

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo test --workspace --locked --no-fail-fast
```

These are the commands of [the CI workflow](.github/workflows/ci.yml). `rust-toolchain.toml` pins the Rust version, and `rustup` installs it on first use.

For the web, build without the default features:

```sh
cargo build --workspace --lib --locked --target wasm32-unknown-unknown --no-default-features --features serde
```
