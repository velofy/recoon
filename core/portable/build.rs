//! Erases the Rattle contracts of `src/kernel.rt`, so rustc can read it.
//! Lines keep their numbers. Nothing else in `src/` needs a change.
use std::{env, fs, path::Path};

const GHOST: &[&str] = &["requires {", "ensures {", "#[total]", "#[never_panics]", "ghost ", "prove! {", "//!"];

fn main() {
    println!("cargo:rerun-if-changed=src");
    let source = fs::read_to_string("src/kernel.rt").expect("src/kernel.rt");
    let mut out = String::new();
    for line in source.lines() {
        if !GHOST.iter().any(|ghost| line.trim_start().starts_with(ghost)) {
            out.push_str(line);
        }
        out.push('\n');
    }
    let dir = env::var("OUT_DIR").expect("OUT_DIR");
    fs::write(Path::new(&dir).join("kernel.rs"), out).expect("write kernel.rs");
}
