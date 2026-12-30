fn main() {
    // The layout tests locate elements by their `.slint` id, which only works
    // when the compiler emits debug info. Kept off for normal builds.
    let debug_info = std::env::var_os("CARGO_FEATURE_TESTING").is_some();
    let mut config = slint_build::CompilerConfiguration::new().with_debug_info(debug_info);
    // Slint's default Fluent style looks like Windows, so macOS gets its own
    // look, the dark variant as the app is dark whatever the system's scheme.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        config = config.with_style("cupertino-dark".into());
    }
    slint_build::compile_with_config("ui/app.slint", config).expect("failed to compile Slint UI");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

/// Gives the binary its icon and the details Explorer shows of it, which on
/// Windows are part of the file rather than of what is installed around it.
/// The version comes from Cargo.toml by itself.
fn embed_windows_resources() {
    const ICON: &str = "packaging/windows/MelkkiPDF.ico";
    println!("cargo:rerun-if-changed={ICON}");
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "MelkkiPDF")
        // What Open With and the Task Manager call the program.
        .set("FileDescription", "MelkkiPDF")
        .set("LegalCopyright", "Copyright © 2026 Maximilian Remming. GNU AGPL 3.0 or later.")
        .compile()
        .expect("failed to embed the Windows resources");
}
