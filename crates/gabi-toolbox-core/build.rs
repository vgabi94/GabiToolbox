use std::{env, fs, path::PathBuf};
fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../catalog")
        .canonicalize()
        .unwrap();
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "json"))
        .collect();
    files.sort_by_key(|p| p.file_stem().unwrap().to_owned());
    let mut src = String::from("&[");
    for path in files {
        let icon = path.with_extension("png");
        let stem = path.file_stem().unwrap();
        src.push_str(&format!(
            "({stem:?},include_bytes!({path:?}),include_bytes!({icon:?})),"
        ));
    }
    src.push(']');
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("catalog.rs"),
        src,
    )
    .unwrap();
}
