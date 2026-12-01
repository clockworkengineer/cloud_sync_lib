use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=frontend");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let frontend_dir = manifest_dir.join("frontend");
    println!("cargo:frontend_dir={}", frontend_dir.display());
}
