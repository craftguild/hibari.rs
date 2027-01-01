use std::{fs, path::PathBuf};

fn japanese_fonts() -> std::io::Result<()> {
    let mut faces = Vec::new();
    for file in fs::read_dir(".generated")? {
        let file = file?;
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("ibm-plex-sans-jp-") && name.ends_with(".woff2") {
            println!("cargo:rerun-if-changed={}", file.path().display());
            faces.push(format!(
                "{name:?} => Some(include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/.generated/\", {name:?})).as_slice()),"
            ));
        }
    }
    assert!(
        !faces.is_empty(),
        "Run make build to prepare the Japanese fonts"
    );
    faces.sort_unstable();
    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("fonts.rs");
    fs::write(
        output,
        format!("match name {{ {} _ => None }}", faces.join("\n")),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    craftguild_cli_build::emit(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), "hibari")?;
    japanese_fonts()?;
    for asset in [
        ".generated/app.js",
        ".generated/eq-worklet.js",
        ".generated/eq.wasm",
        ".generated/style.css",
        ".generated/ibm-plex-sans.woff2",
    ] {
        println!("cargo:rerun-if-changed={asset}");
        assert!(
            std::fs::metadata(asset)?.is_file(),
            "Run make build to prepare the Web UI"
        );
    }
    Ok(())
}
