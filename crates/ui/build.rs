use slint_build::{CompilerConfiguration, EmbedResourcesKind};

fn main() {
    // Not EmbedForSoftwareRenderer: that mode bakes glyphs into the code, from the
    // build machine's fonts when no file is imported. Text is drawn from src/fonts.rs.
    let config = CompilerConfiguration::new()
        .embed_resources(EmbedResourcesKind::EmbedFiles)
        .with_edition((1, 19));
    slint_build::compile_with_config("app.slint", config).unwrap();
}
