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

Two things differ from the published source, both of them crashes that a
document could cause and that nothing outside the crate can catch:

- `src/device/native.rs`: `begin_layer`, `begin_structure` and
  `begin_metatext` take the text MuPDF gives them with `to_string_lossy`
  rather than `to_str().unwrap()`. MuPDF passes on names and text that are not
  UTF-8, and a panic in a function C calls aborts the process.
- `src/document.rs`: `walk_outlines` takes the null title of an outline entry
  that has none as an empty string rather than reading it.

Upstream has fixed the first since 0.8.0 but not released it, and had not
fixed the second as of December 2026. The copy can go, and `[patch.crates-io]`
with it, once a release has both. Until then, copy a new release in here before
moving to it: the patch is used only while its version is one `Cargo.toml`
asks for. Whenever `Cargo.lock` changes with it, regenerate what
[`packaging/README.md`](../packaging/README.md) says to.
