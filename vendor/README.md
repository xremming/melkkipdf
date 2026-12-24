# Vendored crates

`mupdf` is the [mupdf](https://crates.io/crates/mupdf) crate 0.8.0, the Rust
bindings to MuPDF, as published on crates.io. `[patch.crates-io]` in
[`Cargo.toml`](../Cargo.toml) has it used in place of the published one.
`mupdf-sys`, which carries MuPDF itself, still comes from crates.io.

Only `src`, `Cargo.toml`, `LICENSE` and `README.md` are kept. The crate's tests
and examples are left out, and with them the `[[test]]`, `[[example]]` and
`[dev-dependencies]` sections of its `Cargo.toml`, so its own unit tests cannot
be run here. It is not a member of a workspace, so `cargo fmt` and
`cargo clippy` leave it as it was published.
