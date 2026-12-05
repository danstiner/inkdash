fn main() {
    // Read by the patched Slint compiler (patches/): these families get hinted 1-bit glyphs.
    std::env::set_var("SLINT_1BIT_FONTS", "Zen Kaku Gothic Antique 1bit,Shippori Mincho B1 1bit");
    println!("cargo:rerun-if-changed=ui");
    // Glyphs are pre-rendered at build time for the panel's fixed scale factor, so the
    // device needs no font engine.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer)
        .with_scale_factor(inkcore_scale());
    slint_build::compile_with_config("ui/screen.slint", config).unwrap();
}

/// 1872 px across an 800 px wide layout (the E1003 panel, 226 ppi).
fn inkcore_scale() -> f32 {
    2.34
}
