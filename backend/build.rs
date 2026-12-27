use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-env-changed=IBAR_ANGULAR_INDEX");
    let html = if let Some(path) = env::var_os("IBAR_ANGULAR_INDEX") {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        let html = fs::read_to_string(path).expect("read built Angular index");
        assert!(
            html.contains("<app-root>") && html.contains("<script") && html.contains("</head>"),
            "the Angular index must contain the bootstrapping assets"
        );
        html
    } else {
        // Local development serves Angular routes and bundles with ng serve.
        r#"<!doctype html><html lang="pt-BR"><head><meta charset="utf-8"><title>Ibaretama</title><base href="/"></head><body><app-root></app-root></body></html>"#.into()
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    fs::write(out.join("storefront-index.html"), html).expect("embed storefront index");
}
