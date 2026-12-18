fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/duo_encoder.m");
        cc::Build::new()
            .file("src/duo_encoder.m")
            .flag("-fobjc-arc")
            .compile("duo_encoder");
        for framework in ["Foundation", "VideoToolbox", "CoreMedia", "CoreVideo"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
