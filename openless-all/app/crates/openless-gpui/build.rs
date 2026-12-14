use std::{collections::BTreeMap, env, fs, path::Path};

#[path = "../../hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    println!("cargo:rustc-env=OPENLESS_APP_VERSION={}",env!("CARGO_PKG_VERSION"));
    if env::var_os("OPENLESS_BUNDLE_ID").is_some() || env::var_os("OPENLESS_APP_DIR_NAME").is_some()
    {
        build_namespace::emit("com.openless.app", true);
    } else {
        println!("cargo:rerun-if-env-changed=OPENLESS_BUNDLE_ID");
        println!("cargo:rerun-if-env-changed=OPENLESS_APP_DIR_NAME");
    }
    for (key, source, default) in [
        (
            "OPENLESS_APP_ID",
            "OPENLESS_BUNDLE_ID",
            "com.openless.app.gpui.dev",
        ),
        (
            "OPENLESS_DATA_DIR_NAME",
            "OPENLESS_APP_DIR_NAME",
            "OpenLess GPUI Dev",
        ),
    ] {
        let value = env::var(source).unwrap_or_else(|_| default.into());
        println!("cargo:rustc-env={key}={value}");
    }
    let root = Path::new(file!()).parent().unwrap();
    let file = root.join("resources/icons.json");
    println!("cargo:rerun-if-changed={}", file.display());
    let icons: BTreeMap<String, String> = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let mut source = String::from("match path {\n");
    for (name, svg) in icons {
        source.push_str(&format!(
            "    \"openless/{name}.svg\" => Some({svg:?}.as_bytes()),\n"
        ));
    }
    source.push_str("    _ => None,\n}\n");
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("icons.rs"),
        source,
    )
    .unwrap();
}
